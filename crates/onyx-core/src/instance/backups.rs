use std::fs::File;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use specta::Type;
use tokio_util::sync::CancellationToken;
use ulid::Ulid;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::error::{CoreError, CoreResult};
use crate::instance::assets::{parse_world_dir, validate_single_segment};
use crate::instance::{
    CLONE_EXCLUDED_TOP_ENTRIES, InstanceManifest, InstanceService, supports_quick_play,
};
use crate::launch::{TaskProgressEvent, TaskState};
use crate::meta::LoaderKind;
use crate::storage::{
    BackupSettings, GlobalSettings, read_json_optional, write_bytes_atomic, write_json_atomic,
};
use crate::instance::assets::WorldSummary;

fn default_true() -> bool {
    true
}

/* ==================== World Backup DTOs ==================== */

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorldBackupEntry {
    pub file_name: String,
    pub folder_name: String,
    pub backup_path: String,
    #[specta(type = f64)]
    pub size_bytes: u64,
    pub created_at_utc: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum WorldRestoreMode {
    Overwrite,
    NewFolder,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorldRestoreInput {
    pub backup_file_name: String,
    pub mode: WorldRestoreMode,
    pub target_folder_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorldRestoreResult {
    pub world: WorldSummary,
    pub backup_file_name: String,
    pub mode: WorldRestoreMode,
}

/* ==================== Instance Snapshot DTOs ==================== */

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum InstanceBackupReason {
    Manual,
    BeforeModpackUpdate,
    BeforeVersionChange,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InstanceBackupEntry {
    pub id: String,
    pub instance_id: String,
    pub instance_name: String,
    pub file_name: String,
    pub backup_path: String,
    pub reason: InstanceBackupReason,
    pub note: Option<String>,
    pub minecraft_version: String,
    pub loader: LoaderKind,
    pub loader_version: Option<String>,
    pub includes_saves: bool,
    pub includes_screenshots: bool,
    pub files_count: u32,
    #[specta(type = f64)]
    pub size_bytes: u64,
    pub created_at_utc: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CreateInstanceBackupInput {
    pub note: Option<String>,
    #[serde(default = "default_true")]
    pub include_saves: bool,
    #[serde(default)]
    pub include_screenshots: bool,
}

impl Default for CreateInstanceBackupInput {
    fn default() -> Self {
        Self {
            note: None,
            include_saves: true,
            include_screenshots: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum InstanceRestoreMode {
    InPlace,
    AsNewInstance,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RestoreInstanceBackupInput {
    pub backup_id: String,
    pub mode: InstanceRestoreMode,
    pub new_name: Option<String>,
    pub group_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RestoreInstanceBackupResult {
    pub manifest: InstanceManifest,
    pub backup_id: String,
    pub mode: InstanceRestoreMode,
    pub files_restored: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PruneBackupsResult {
    pub removed_snapshots: u32,
    #[specta(type = f64)]
    pub freed_bytes: u64,
}

/* ==================== Helpers ==================== */

fn load_backup_settings(paths: &crate::storage::DataPaths) -> BackupSettings {
    GlobalSettings::load_or_default(&paths.settings_file())
        .map(|s| s.backups)
        .unwrap_or_default()
}

pub(super) fn sanitize_zip_rel_path(raw: &str) -> CoreResult<PathBuf> {
    let norm = raw.replace('\\', "/");
    let trimmed = norm.trim_start_matches('/');
    if trimmed.is_empty() {
        return Err(CoreError::validation(
            Some("archivePath".to_string()),
            "empty archive path",
        ));
    }
    let mut clean = PathBuf::new();
    for comp in Path::new(trimmed).components() {
        match comp {
            Component::Normal(seg) => clean.push(seg),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(CoreError::validation(
                    Some("archivePath".to_string()),
                    format!("unsafe archive entry path (path traversal rejected): {raw}"),
                ));
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err(CoreError::validation(
            Some("archivePath".to_string()),
            format!("invalid archive entry path: {raw}"),
        ));
    }
    Ok(clean)
}

/// Parses `<worldFolder>-YYYYMMDD-HHMMSS[...].zip` to recover `folder_name`.
fn infer_world_folder_from_backup_name(file_name: &str) -> String {
    let stem = file_name
        .strip_suffix(".zip")
        .or_else(|| file_name.strip_suffix(".ZIP"))
        .unwrap_or(file_name);
    // Match trailing `-YYYYMMDD-HHMMSS` (optional `-NNN` disambiguator)
    let parts: Vec<&str> = stem.rsplitn(4, '-').collect();
    // Case 1: `<world>-YYYYMMDD-HHMMSS` -> parts = [HHMMSS, YYYYMMDD, <world>]
    if parts.len() >= 3
        && parts[0].len() == 6
        && parts[0].chars().all(|c| c.is_ascii_digit())
        && parts[1].len() == 8
        && parts[1].chars().all(|c| c.is_ascii_digit())
    {
        let suffix_len = 1 + parts[1].len() + 1 + parts[0].len();
        if stem.len() > suffix_len {
            return stem[..stem.len() - suffix_len].to_string();
        }
    }
    // Case 2: `<world>-YYYYMMDD-HHMMSS-<disambig>`
    if parts.len() == 4
        && parts[0].chars().all(|c| c.is_ascii_digit())
        && parts[1].len() == 6
        && parts[1].chars().all(|c| c.is_ascii_digit())
        && parts[2].len() == 8
        && parts[2].chars().all(|c| c.is_ascii_digit())
    {
        let suffix_len = 1 + parts[2].len() + 1 + parts[1].len() + 1 + parts[0].len();
        if stem.len() > suffix_len {
            return stem[..stem.len() - suffix_len].to_string();
        }
    }
    stem.to_string()
}

fn should_include_snapshot_rel_path(
    rel_slash: &str,
    include_saves: bool,
    include_screenshots: bool,
) -> bool {
    let lower = rel_slash.to_ascii_lowercase();
    let top = lower.split('/').next().unwrap_or("");
    if CLONE_EXCLUDED_TOP_ENTRIES.contains(&top) {
        return false;
    }
    if top == "saves" && lower.ends_with("/session.lock") {
        return false;
    }
    match top {
        "saves" => include_saves,
        "screenshots" => include_screenshots,
        _ => true,
    }
}

fn collect_snapshot_files(
    game_root: &Path,
    current_dir: &Path,
    include_saves: bool,
    include_screenshots: bool,
    out: &mut Vec<(PathBuf, String)>,
) -> CoreResult<()> {
    let entries = match std::fs::read_dir(current_dir) {
        Ok(rd) => rd,
        Err(_) => return Ok(()),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(rel) = path.strip_prefix(game_root) else {
            continue;
        };
        let rel_slash = rel.to_string_lossy().replace('\\', "/");
        if path.is_dir() {
            if !should_include_snapshot_rel_path(&rel_slash, include_saves, include_screenshots) {
                continue;
            }
            collect_snapshot_files(
                game_root,
                &path,
                include_saves,
                include_screenshots,
                out,
            )?;
        } else if path.is_file()
            && should_include_snapshot_rel_path(&rel_slash, include_saves, include_screenshots)
        {
            out.push((path, format!("minecraft/{rel_slash}")));
        }
    }
    Ok(())
}

fn collect_prefixed_dir_files(
    base_dir: &Path,
    current_dir: &Path,
    zip_prefix: &str,
    out: &mut Vec<(PathBuf, String)>,
) -> CoreResult<()> {
    let entries = match std::fs::read_dir(current_dir) {
        Ok(rd) => rd,
        Err(_) => return Ok(()),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(rel) = path.strip_prefix(base_dir) else {
            continue;
        };
        let rel_slash = rel.to_string_lossy().replace('\\', "/");
        if path.is_dir() {
            collect_prefixed_dir_files(base_dir, &path, zip_prefix, out)?;
        } else if path.is_file() {
            out.push((path, format!("{zip_prefix}/{rel_slash}")));
        }
    }
    Ok(())
}

fn remove_snapshot_files(entry: &InstanceBackupEntry, move_to_trash: bool) -> CoreResult<u64> {
    let zip_path = PathBuf::from(&entry.backup_path);
    let meta_path = zip_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(format!("{}.meta.json", entry.id));
    let mut freed = 0u64;
    if zip_path.is_file() {
        freed = freed.saturating_add(std::fs::metadata(&zip_path).map(|m| m.len()).unwrap_or(0));
        if move_to_trash {
            trash::delete(&zip_path).map_err(|err| {
                CoreError::storage(format!("failed to move snapshot to recycle bin: {err}"))
            })?;
        } else {
            std::fs::remove_file(&zip_path)?;
        }
    }
    if meta_path.is_file() {
        freed = freed.saturating_add(std::fs::metadata(&meta_path).map(|m| m.len()).unwrap_or(0));
        let _ = std::fs::remove_file(&meta_path);
    }
    Ok(freed)
}

/* ==================== InstanceService Backup Methods ==================== */

impl InstanceService {
    /* ---------- World Backups ---------- */

    pub fn list_world_backups(
        &self,
        instance_id: &str,
        folder_name: Option<&str>,
    ) -> CoreResult<Vec<WorldBackupEntry>> {
        let _ = self.get(instance_id)?;
        let filter_folder = match folder_name {
            Some(f) if !f.trim().is_empty() => Some(validate_single_segment(f, "folderName")?),
            _ => None,
        };
        let backups_dir = self.paths.instance_backups_dir(instance_id);
        if !backups_dir.is_dir() {
            return Ok(Vec::new());
        }

        let mut entries = Vec::new();
        for item in std::fs::read_dir(&backups_dir)?.flatten() {
            let path = item.path();
            if !path.is_file() {
                continue;
            }
            let Some(file_name) = item.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if !file_name.to_ascii_lowercase().ends_with(".zip") {
                continue;
            }
            let inferred_folder = infer_world_folder_from_backup_name(&file_name);
            if let Some(ref wanted) = filter_folder
                && !inferred_folder.eq_ignore_ascii_case(wanted)
            {
                continue;
            }
            let meta = std::fs::metadata(&path)?;
            let created_at_utc = meta
                .modified()
                .ok()
                .map(|t| DateTime::<Utc>::from(t).to_rfc3339())
                .unwrap_or_else(|| Utc::now().to_rfc3339());
            entries.push(WorldBackupEntry {
                file_name,
                folder_name: inferred_folder,
                backup_path: path.to_string_lossy().into_owned(),
                size_bytes: meta.len(),
                created_at_utc,
            });
        }

        // Sort newest first (filename timestamp + created_at_utc tie-breaker)
        entries.sort_by(|a, b| {
            b.created_at_utc
                .cmp(&a.created_at_utc)
                .then_with(|| b.file_name.cmp(&a.file_name))
        });
        Ok(entries)
    }

    pub fn delete_world_backup(
        &self,
        instance_id: &str,
        backup_file_name: &str,
        move_to_trash: bool,
    ) -> CoreResult<()> {
        let _ = self.get(instance_id)?;
        let safe = validate_single_segment(backup_file_name, "backupFileName")?;
        let path = self.paths.instance_backups_dir(instance_id).join(&safe);
        if !path.is_file() {
            return Err(CoreError::not_found("world_backup", safe));
        }
        if move_to_trash {
            trash::delete(&path).map_err(|err| {
                CoreError::storage(format!("failed to move world backup to recycle bin: {err}"))
            })?;
        } else {
            std::fs::remove_file(&path)?;
        }
        Ok(())
    }

    pub fn restore_world_backup(
        &self,
        instance_id: &str,
        input: WorldRestoreInput,
    ) -> CoreResult<WorldRestoreResult> {
        let manifest = self.get(instance_id)?;
        self.ensure_not_running(instance_id, "restore world backup")?;

        let safe_backup = validate_single_segment(&input.backup_file_name, "backupFileName")?;
        let zip_path = self.paths.instance_backups_dir(instance_id).join(&safe_backup);
        if !zip_path.is_file() {
            return Err(CoreError::not_found("world_backup", safe_backup));
        }

        let inferred_folder = infer_world_folder_from_backup_name(&safe_backup);
        let saves_dir = self.paths.instance_game_root(instance_id).join("saves");
        std::fs::create_dir_all(&saves_dir)?;

        let target_folder = match input.mode {
            WorldRestoreMode::Overwrite => match input.target_folder_name.as_deref() {
                Some(name) if !name.trim().is_empty() => {
                    validate_single_segment(name, "targetFolderName")?
                }
                _ => validate_single_segment(&inferred_folder, "folderName")?,
            },
            WorldRestoreMode::NewFolder => match input.target_folder_name.as_deref() {
                Some(name) if !name.trim().is_empty() => {
                    let safe_target = validate_single_segment(name, "targetFolderName")?;
                    if saves_dir.join(&safe_target).exists() {
                        return Err(CoreError::Conflict {
                            message: format!("world folder '{safe_target}' already exists"),
                        });
                    }
                    safe_target
                }
                _ => {
                    let base = format!("{inferred_folder} (Restored)");
                    let mut candidate = base.clone();
                    let mut idx = 2u32;
                    while saves_dir.join(&candidate).exists() {
                        candidate = format!("{inferred_folder} (Restored {idx})");
                        idx += 1;
                    }
                    candidate
                }
            },
        };

        // Pre-validate archive entries against path traversal before touching disk
        {
            let f = File::open(&zip_path)?;
            let mut archive = ZipArchive::new(f).map_err(|err| {
                CoreError::validation(
                    Some("backupFileName".to_string()),
                    format!("invalid world backup zip: {err}"),
                )
            })?;
            for i in 0..archive.len() {
                let entry = archive.by_index(i).map_err(|err| {
                    CoreError::storage(format!("failed reading zip entry {i}: {err}"))
                })?;
                if entry.is_dir() {
                    continue;
                }
                let _ = sanitize_zip_rel_path(entry.name())?;
            }
        }

        let target_dir = saves_dir.join(&target_folder);
        let rollback_dir = if input.mode == WorldRestoreMode::Overwrite && target_dir.exists() {
            let tmp = saves_dir.join(format!(".onyx-restore-rollback-{}", Ulid::new()));
            std::fs::rename(&target_dir, &tmp)?;
            Some(tmp)
        } else {
            None
        };

        let extract_res: CoreResult<()> = (|| {
            std::fs::create_dir_all(&target_dir)?;
            let f = File::open(&zip_path)?;
            let mut archive = ZipArchive::new(f).map_err(|err| {
                CoreError::storage(format!("failed opening world backup zip: {err}"))
            })?;
            for i in 0..archive.len() {
                let mut entry = archive.by_index(i).map_err(|err| {
                    CoreError::storage(format!("failed reading zip entry {i}: {err}"))
                })?;
                if entry.is_dir() {
                    continue;
                }
                let rel = sanitize_zip_rel_path(entry.name())?;
                let mut buf = Vec::new();
                entry.read_to_end(&mut buf)?;
                write_bytes_atomic(&target_dir.join(&rel), &buf)?;
            }
            Ok(())
        })();

        match extract_res {
            Ok(()) => {
                if let Some(rb) = rollback_dir {
                    let _ = std::fs::remove_dir_all(&rb);
                }
                let world = parse_world_dir(
                    &target_dir,
                    target_folder,
                    supports_quick_play(&manifest.minecraft_version),
                );
                Ok(WorldRestoreResult {
                    world,
                    backup_file_name: safe_backup,
                    mode: input.mode,
                })
            }
            Err(err) => {
                let _ = std::fs::remove_dir_all(&target_dir);
                if let Some(rb) = rollback_dir {
                    let _ = std::fs::rename(&rb, &target_dir);
                }
                Err(err)
            }
        }
    }

    pub(super) fn prune_world_backups_for_folder(
        &self,
        instance_id: &str,
        folder_name: &str,
        keep_file_name: &str,
    ) {
        let cfg = load_backup_settings(&self.paths);
        if cfg.max_world_backups_per_world == 0 {
            return;
        }
        let Ok(list) = self.list_world_backups(instance_id, Some(folder_name)) else {
            return;
        };
        let max_keep = cfg.max_world_backups_per_world as usize;
        if list.len() <= max_keep {
            return;
        }
        let mut kept = 0usize;
        for entry in list {
            if entry.file_name == keep_file_name {
                kept += 1;
                continue;
            }
            if kept < max_keep {
                kept += 1;
                continue;
            }
            let _ = std::fs::remove_file(&entry.backup_path);
        }
    }

    /* ---------- Instance Snapshots (<dataDir>/backups/<instanceId>/) ---------- */

    pub fn create_instance_backup<F>(
        &self,
        instance_id: &str,
        input: CreateInstanceBackupInput,
        reason: InstanceBackupReason,
        task_id: &str,
        cancel: &CancellationToken,
        mut on_progress: F,
    ) -> CoreResult<InstanceBackupEntry>
    where
        F: FnMut(TaskProgressEvent),
    {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }

        let manifest = self.get(instance_id)?;
        let inst_dir = self.paths.instance_dir(instance_id);
        let game_root = self.paths.instance_game_root(instance_id);
        let snapshots_dir = self.paths.instance_snapshots_dir(instance_id);
        std::fs::create_dir_all(&snapshots_dir)?;

        on_progress(TaskProgressEvent {
            task_id: task_id.to_string(),
            kind: "instance_backup".to_string(),
            step: "scan".to_string(),
            current: 0,
            total: 1,
            bytes_per_sec: None,
            message: "Coletando arquivos para o snapshot da instancia...".to_string(),
            state: TaskState::Running,
        });

        let mut files: Vec<(PathBuf, String)> = Vec::new();
        let manifest_file = self.paths.instance_manifest_file(instance_id);
        if manifest_file.is_file() {
            files.push((manifest_file, "instance.json".to_string()));
        }
        for meta_dir in ["mrpack", "flame"] {
            let p = inst_dir.join(meta_dir);
            if p.is_dir() {
                collect_prefixed_dir_files(&p, &p, meta_dir, &mut files)?;
            }
        }
        if game_root.is_dir() {
            collect_snapshot_files(
                &game_root,
                &game_root,
                input.include_saves,
                input.include_screenshots,
                &mut files,
            )?;
        }

        let snapshot_id = Ulid::new().to_string();
        let now = Utc::now();
        let file_name = format!("{snapshot_id}.zip");
        let zip_path = snapshots_dir.join(&file_name);
        let tmp_path = snapshots_dir.join(format!("{snapshot_id}.zip.onyx.tmp"));
        let meta_path = snapshots_dir.join(format!("{snapshot_id}.meta.json"));

        let total = files.len().max(1) as u64;
        let mut packed = 0u32;
        let mut last_emit = Instant::now();

        let pack_res: CoreResult<()> = (|| {
            let file = File::create(&tmp_path)?;
            let mut zip = ZipWriter::new(file);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

            for (idx, (src, zip_rel)) in files.into_iter().enumerate() {
                if cancel.is_cancelled() {
                    return Err(CoreError::Cancelled);
                }
                let mut src_file = match File::open(&src) {
                    Ok(f) => f,
                    Err(err) if matches!(err.raw_os_error(), Some(32 | 33)) => continue,
                    Err(err) => return Err(err.into()),
                };
                zip.start_file(&zip_rel, opts).map_err(|err| {
                    CoreError::storage(format!("failed adding '{zip_rel}' to snapshot zip: {err}"))
                })?;
                std::io::copy(&mut src_file, &mut zip)?;
                packed = packed.saturating_add(1);

                let current = (idx + 1) as u64;
                if last_emit.elapsed() >= Duration::from_millis(60) || current == total {
                    last_emit = Instant::now();
                    on_progress(TaskProgressEvent {
                        task_id: task_id.to_string(),
                        kind: "instance_backup".to_string(),
                        step: "pack".to_string(),
                        current,
                        total,
                        bytes_per_sec: None,
                        message: format!("Compactados {packed} arquivo(s)..."),
                        state: TaskState::Running,
                    });
                }
            }

            let mut finished = zip
                .finish()
                .map_err(|err| CoreError::storage(format!("failed finalizing snapshot zip: {err}")))?;
            finished.flush()?;
            Ok(())
        })();

        if let Err(err) = pack_res {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(err);
        }

        crate::storage::atomic::rename_with_retry(&tmp_path, &zip_path)?;
        let size_bytes = std::fs::metadata(&zip_path).map(|m| m.len()).unwrap_or(0);

        let entry = InstanceBackupEntry {
            id: snapshot_id.clone(),
            instance_id: instance_id.to_string(),
            instance_name: manifest.name.clone(),
            file_name,
            backup_path: zip_path.to_string_lossy().into_owned(),
            reason,
            note: input
                .note
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string),
            minecraft_version: manifest.minecraft_version.clone(),
            loader: manifest.loader,
            loader_version: manifest.loader_version.clone(),
            includes_saves: input.include_saves,
            includes_screenshots: input.include_screenshots,
            files_count: packed,
            size_bytes,
            created_at_utc: now.to_rfc3339(),
        };

        write_json_atomic(&meta_path, &entry)?;

        // Apply retention policy, always preserving the newly created snapshot
        let _ = self.prune_instance_backups_internal(Some(instance_id), Some(&snapshot_id));

        on_progress(TaskProgressEvent {
            task_id: task_id.to_string(),
            kind: "instance_backup".to_string(),
            step: "done".to_string(),
            current: total,
            total,
            bytes_per_sec: None,
            message: format!("Snapshot da instancia '{}' concluido.", manifest.name),
            state: TaskState::Succeeded,
        });

        Ok(entry)
    }

    pub fn list_instance_backups(
        &self,
        instance_id: Option<&str>,
    ) -> CoreResult<Vec<InstanceBackupEntry>> {
        let mut dirs: Vec<PathBuf> = Vec::new();
        if let Some(id) = instance_id {
            let d = self.paths.instance_snapshots_dir(id);
            if d.is_dir() {
                dirs.push(d);
            }
        } else {
            let root = self.paths.backups_dir();
            if root.is_dir() {
                for item in std::fs::read_dir(&root)?.flatten() {
                    let p = item.path();
                    if p.is_dir() {
                        dirs.push(p);
                    }
                }
            }
        }

        let mut results = Vec::new();
        for dir in dirs {
            for item in std::fs::read_dir(&dir)?.flatten() {
                let p = item.path();
                if !p.is_file() {
                    continue;
                }
                let os_name = item.file_name();
                let Some(name) = os_name.to_str() else {
                    continue;
                };
                if !name.ends_with(".meta.json") {
                    continue;
                }
                if let Ok(Some(entry)) = read_json_optional::<InstanceBackupEntry>(&p)
                    && Path::new(&entry.backup_path).is_file()
                {
                    results.push(entry);
                }
            }
        }

        // Sort newest first
        results.sort_by(|a, b| {
            b.created_at_utc
                .cmp(&a.created_at_utc)
                .then_with(|| b.id.cmp(&a.id))
        });
        Ok(results)
    }

    pub fn delete_instance_backup(
        &self,
        instance_id: &str,
        backup_id: &str,
        move_to_trash: bool,
    ) -> CoreResult<()> {
        let safe_id = validate_single_segment(backup_id, "backupId")?;
        let entries = self.list_instance_backups(Some(instance_id))?;
        let Some(entry) = entries.into_iter().find(|e| e.id == safe_id) else {
            return Err(CoreError::not_found("instance_backup", safe_id));
        };
        let _ = remove_snapshot_files(&entry, move_to_trash)?;
        Ok(())
    }

    pub fn restore_instance_backup<F>(
        &self,
        instance_id: &str,
        input: RestoreInstanceBackupInput,
        task_id: &str,
        cancel: &CancellationToken,
        mut on_progress: F,
    ) -> CoreResult<RestoreInstanceBackupResult>
    where
        F: FnMut(TaskProgressEvent),
    {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }

        let safe_id = validate_single_segment(&input.backup_id, "backupId")?;
        let entries = self.list_instance_backups(Some(instance_id))?;
        let Some(entry) = entries.into_iter().find(|e| e.id == safe_id) else {
            return Err(CoreError::not_found("instance_backup", safe_id));
        };
        let zip_path = PathBuf::from(&entry.backup_path);
        if !zip_path.is_file() {
            return Err(CoreError::not_found("instance_backup", entry.id));
        }

        if input.mode == InstanceRestoreMode::InPlace {
            self.ensure_not_running(instance_id, "restore instance backup")?;
        }

        // Pre-validate all entries in the snapshot zip
        let total_entries: u64 = {
            let f = File::open(&zip_path)?;
            let mut archive = ZipArchive::new(f).map_err(|err| {
                CoreError::validation(
                    Some("backupId".to_string()),
                    format!("invalid instance snapshot zip: {err}"),
                )
            })?;
            let mut count = 0u64;
            for i in 0..archive.len() {
                let zf = archive.by_index(i).map_err(|err| {
                    CoreError::storage(format!("failed reading snapshot entry {i}: {err}"))
                })?;
                if zf.is_dir() {
                    continue;
                }
                let _ = sanitize_zip_rel_path(zf.name())?;
                count += 1;
            }
            count.max(1)
        };

        let target_id = match input.mode {
            InstanceRestoreMode::InPlace => instance_id.to_string(),
            InstanceRestoreMode::AsNewInstance => Ulid::new().to_string(),
        };
        let target_dir = self.paths.instance_dir(&target_id);
        let rollback_dir = if input.mode == InstanceRestoreMode::InPlace && target_dir.exists() {
            let tmp = self
                .paths
                .instances_dir()
                .join(format!(".onyx-restore-rollback-{}", Ulid::new()));
            std::fs::rename(&target_dir, &tmp)?;
            Some(tmp)
        } else {
            None
        };

        let restore_res: CoreResult<(InstanceManifest, u32)> = (|| {
            std::fs::create_dir_all(&target_dir)?;
            let f = File::open(&zip_path)?;
            let mut archive = ZipArchive::new(f).map_err(|err| {
                CoreError::storage(format!("failed opening snapshot zip: {err}"))
            })?;

            let mut restored = 0u32;
            let mut last_emit = Instant::now();
            for i in 0..archive.len() {
                if cancel.is_cancelled() {
                    return Err(CoreError::Cancelled);
                }
                let mut zf = archive.by_index(i).map_err(|err| {
                    CoreError::storage(format!("failed reading snapshot entry {i}: {err}"))
                })?;
                if zf.is_dir() {
                    continue;
                }
                let rel = sanitize_zip_rel_path(zf.name())?;
                let mut buf = Vec::new();
                zf.read_to_end(&mut buf)?;
                write_bytes_atomic(&target_dir.join(&rel), &buf)?;
                restored = restored.saturating_add(1);

                let current = restored as u64;
                if last_emit.elapsed() >= Duration::from_millis(60) || current == total_entries {
                    last_emit = Instant::now();
                    on_progress(TaskProgressEvent {
                        task_id: task_id.to_string(),
                        kind: "instance_restore".to_string(),
                        step: "extract".to_string(),
                        current,
                        total: total_entries,
                        bytes_per_sec: None,
                        message: format!("Restaurados {restored} arquivo(s)..."),
                        state: TaskState::Running,
                    });
                }
            }

            // If snapshot did not include saves/ and we restored in-place, preserve existing saves/ from rollback!
            if input.mode == InstanceRestoreMode::InPlace
                && !entry.includes_saves
                && let Some(ref rb) = rollback_dir
            {
                let old_saves = rb.join("minecraft").join("saves");
                let dst_saves = target_dir.join("minecraft").join("saves");
                if old_saves.is_dir() && !dst_saves.exists() {
                    if let Some(parent) = dst_saves.parent() {
                        std::fs::create_dir_all(parent)?;
                    }
                    let _ = std::fs::rename(&old_saves, &dst_saves);
                }
            }
            if input.mode == InstanceRestoreMode::InPlace
                && !entry.includes_screenshots
                && let Some(ref rb) = rollback_dir
            {
                let old_shots = rb.join("minecraft").join("screenshots");
                let dst_shots = target_dir.join("minecraft").join("screenshots");
                if old_shots.is_dir() && !dst_shots.exists() {
                    if let Some(parent) = dst_shots.parent() {
                        std::fs::create_dir_all(parent)?;
                    }
                    let _ = std::fs::rename(&old_shots, &dst_shots);
                }
            }

            let manifest_path = self.paths.instance_manifest_file(&target_id);
            let mut manifest: InstanceManifest = read_json_optional(&manifest_path)?
                .ok_or_else(|| {
                    CoreError::storage("restored snapshot is missing instance.json")
                })?;

            manifest.id = target_id.clone();
            if input.mode == InstanceRestoreMode::AsNewInstance {
                manifest.name = input
                    .new_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .unwrap_or_else(|| format!("{} (Restored)", manifest.name));
                if let Some(g) = input.group_id {
                    manifest.group_id = Some(g);
                }
                manifest.created_at_utc = Utc::now().to_rfc3339();
            }
            write_json_atomic(&manifest_path, &manifest)?;

            Ok((manifest, restored))
        })();

        match restore_res {
            Ok((manifest, files_restored)) => {
                if let Some(rb) = rollback_dir {
                    let _ = std::fs::remove_dir_all(&rb);
                }
                on_progress(TaskProgressEvent {
                    task_id: task_id.to_string(),
                    kind: "instance_restore".to_string(),
                    step: "done".to_string(),
                    current: total_entries,
                    total: total_entries,
                    bytes_per_sec: None,
                    message: format!("Instancia '{}' restaurada com sucesso.", manifest.name),
                    state: TaskState::Succeeded,
                });
                Ok(RestoreInstanceBackupResult {
                    manifest,
                    backup_id: entry.id,
                    mode: input.mode,
                    files_restored,
                })
            }
            Err(err) => {
                let _ = std::fs::remove_dir_all(&target_dir);
                if let Some(rb) = rollback_dir {
                    let _ = std::fs::rename(&rb, &target_dir);
                }
                Err(err)
            }
        }
    }

    pub fn prune_instance_backups(
        &self,
        instance_id: Option<&str>,
    ) -> CoreResult<PruneBackupsResult> {
        self.prune_instance_backups_internal(instance_id, None)
    }

    fn prune_instance_backups_internal(
        &self,
        instance_id: Option<&str>,
        preserve_id: Option<&str>,
    ) -> CoreResult<PruneBackupsResult> {
        let cfg = load_backup_settings(&self.paths);
        let mut removed = 0u32;
        let mut freed = 0u64;

        // 1. Per-instance count limit
        if cfg.max_snapshots_per_instance > 0 {
            let max_keep = cfg.max_snapshots_per_instance as usize;
            let all = self.list_instance_backups(instance_id)?;
            let mut by_instance: std::collections::HashMap<String, Vec<InstanceBackupEntry>> =
                std::collections::HashMap::new();
            for item in all {
                by_instance
                    .entry(item.instance_id.clone())
                    .or_default()
                    .push(item);
            }
            for (_inst, list) in by_instance {
                if list.len() <= max_keep {
                    continue;
                }
                let mut kept = 0usize;
                for entry in list {
                    if preserve_id == Some(entry.id.as_str()) {
                        kept += 1;
                        continue;
                    }
                    if kept < max_keep {
                        kept += 1;
                        continue;
                    }
                    if let Ok(bytes) = remove_snapshot_files(&entry, false) {
                        removed = removed.saturating_add(1);
                        freed = freed.saturating_add(bytes);
                    }
                }
            }
        }

        // 2. Global total size limit across <dataDir>/backups/
        if let Some(max_mb) = cfg.max_total_size_mb {
            let limit_bytes = u64::from(max_mb) * 1024 * 1024;
            let mut all = self.list_instance_backups(None)?;
            let mut total_bytes: u64 = all.iter().map(|e| e.size_bytes).sum();
            // Remove oldest first (end of newest-first list)
            while total_bytes > limit_bytes && !all.is_empty() {
                // Find oldest entry that is not `preserve_id`
                let Some(idx) = all
                    .iter()
                    .rposition(|e| preserve_id != Some(e.id.as_str()))
                else {
                    break;
                };
                let entry = all.remove(idx);
                if let Ok(bytes) = remove_snapshot_files(&entry, false) {
                    removed = removed.saturating_add(1);
                    freed = freed.saturating_add(bytes);
                    total_bytes = total_bytes.saturating_sub(entry.size_bytes);
                }
            }
        }

        Ok(PruneBackupsResult {
            removed_snapshots: removed,
            freed_bytes: freed,
        })
    }

    /// Creates an automatic pre-operation snapshot if enabled in `GlobalSettings.backups`.
    pub fn maybe_create_auto_backup(
        &self,
        instance_id: &str,
        reason: InstanceBackupReason,
        note: String,
    ) -> CoreResult<Option<InstanceBackupEntry>> {
        let cfg = load_backup_settings(&self.paths);
        let enabled = match reason {
            InstanceBackupReason::BeforeModpackUpdate => cfg.auto_backup_before_modpack_update,
            InstanceBackupReason::BeforeVersionChange => cfg.auto_backup_before_version_change,
            InstanceBackupReason::Manual => true,
        };
        if !enabled {
            return Ok(None);
        }
        let entry = self.create_instance_backup(
            instance_id,
            CreateInstanceBackupInput {
                note: Some(note),
                include_saves: cfg.include_saves_in_auto_backup,
                include_screenshots: false,
            },
            reason,
            &format!("auto-backup-{}", Ulid::new()),
            &CancellationToken::new(),
            |_| {},
        )?;
        Ok(Some(entry))
    }
}
