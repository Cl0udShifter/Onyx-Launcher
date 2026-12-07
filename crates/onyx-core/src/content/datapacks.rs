use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use base64::Engine;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use specta::Type;
use tokio_util::sync::CancellationToken;
use ulid::Ulid;

use crate::content::{
    ContentKind, ContentService, ReleaseChannel, disabled_path_for, pick_best_version,
    pick_primary_file, sanitize_filename,
};
use crate::error::{CoreError, CoreResult};
use crate::instance::assets::{dir_size_bytes, validate_single_segment};
use crate::launch::{TaskProgressEvent, TaskState};
use crate::net::{ExpectedChecksum, HashAlgorithm, compute_file_hash};
use crate::storage::ContentIndexRecord;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DataPackScope {
    Global,
    World {
        #[serde(rename = "worldFolder")]
        world_folder: String,
    },
}

impl DataPackScope {
    pub(crate) fn db_kind_key(&self) -> String {
        match self {
            Self::Global => "datapack:global".to_string(),
            Self::World { world_folder } => format!("datapack:world:{world_folder}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DataPackItem {
    pub instance_id: String,
    pub scope: DataPackScope,
    pub file_name: String,
    pub name: String,
    pub description: Option<String>,
    pub pack_format: Option<i32>,
    pub icon_base64: Option<String>,
    #[specta(type = f64)]
    pub size_bytes: u64,
    pub is_directory: bool,
    pub enabled: bool,
    pub has_data_dir: bool,
    #[serde(default)]
    pub provider: Option<String>,
    pub project_id: Option<String>,
    pub version_id: Option<String>,
    pub version: Option<String>,
    pub modified_at_utc: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DataPackCopyResult {
    pub world_folder: String,
    pub copied_count: u32,
    pub skipped_existing: u32,
}

impl ContentService {
    /// Resolves the filesystem directory for a `DataPackScope`.
    /// - `Global`: uses `manifest.overrides.global_data_packs_path` if configured (relative paths resolved
    ///   strictly inside `gameRoot`), defaulting to `<gameRoot>/datapacks/`.
    /// - `World`: validates `world_folder` and returns `<gameRoot>/saves/<world_folder>/datapacks/`.
    pub(crate) fn resolve_datapack_dir(
        &self,
        instance_id: &str,
        scope: &DataPackScope,
    ) -> CoreResult<PathBuf> {
        let manifest = self.instances.get(instance_id)?;
        let game_root = self.paths.instance_game_root(instance_id);
        match scope {
            DataPackScope::Global => {
                if let Some(custom) = manifest
                    .overrides
                    .global_data_packs_path
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let p = Path::new(custom);
                    if p.is_absolute() {
                        Ok(p.to_path_buf())
                    } else {
                        for comp in p.components() {
                            if matches!(comp, Component::ParentDir) {
                                return Err(CoreError::validation(
                                    Some("globalDataPacksPath".to_string()),
                                    "relative globalDataPacksPath cannot contain '..'",
                                ));
                            }
                        }
                        Ok(game_root.join(p))
                    }
                } else {
                    Ok(game_root.join("datapacks"))
                }
            }
            DataPackScope::World { world_folder } => {
                let seg = validate_single_segment(world_folder, "worldFolder")?;
                let world_dir = game_root.join("saves").join(&seg);
                if !world_dir.is_dir() {
                    return Err(CoreError::not_found("world", seg));
                }
                Ok(world_dir.join("datapacks"))
            }
        }
    }

    /// Lists all `.zip`, `.zip.disabled`, directory, and `dir.disabled` data packs in the target scope.
    pub fn list_datapacks(
        &self,
        instance_id: &str,
        scope: &DataPackScope,
    ) -> CoreResult<Vec<DataPackItem>> {
        let dir = self.resolve_datapack_dir(instance_id, scope)?;
        if !dir.is_dir() {
            return Ok(Vec::new());
        }

        let indexed = self.db.list_content(instance_id, &scope.db_kind_key())?;
        let mut by_file: HashMap<String, ContentIndexRecord> = HashMap::new();
        for rec in indexed {
            by_file.insert(rec.filename.to_ascii_lowercase(), rec);
        }

        let mut by_key: HashMap<String, DataPackItem> = HashMap::new();
        for entry in std::fs::read_dir(&dir)?.flatten() {
            let path = entry.path();
            let Some(raw_name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if raw_name.starts_with('.') || raw_name.ends_with(".onyx.tmp") {
                continue;
            }
            let is_dir = path.is_dir();
            let lower = raw_name.to_ascii_lowercase();
            let (base_name, enabled) = if lower.ends_with(".disabled") {
                (&raw_name[..raw_name.len() - ".disabled".len()], false)
            } else if is_dir || lower.ends_with(".zip") {
                (raw_name.as_str(), true)
            } else {
                continue;
            };

            if !is_dir && !base_name.to_ascii_lowercase().ends_with(".zip") {
                continue;
            }

            let key = base_name.to_ascii_lowercase();
            if let Some(prev) = by_key.get(&key)
                && prev.enabled
                && !enabled
            {
                continue;
            }

            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let size_bytes = if is_dir {
                dir_size_bytes(&path)
            } else {
                meta.len()
            };
            let modified_at_utc = meta
                .modified()
                .map(|t| {
                    let dt: DateTime<Utc> = t.into();
                    dt.to_rfc3339()
                })
                .unwrap_or_else(|_| Utc::now().to_rfc3339());

            let (description, pack_format, icon_base64, has_data_dir) =
                inspect_datapack_meta(&path, is_dir);

            let rec = by_file.get(&key);
            let display_name = rec
                .map(|r| r.name.clone())
                .unwrap_or_else(|| strip_zip_ext(base_name));

            by_key.insert(
                key,
                DataPackItem {
                    instance_id: instance_id.to_string(),
                    scope: scope.clone(),
                    file_name: base_name.to_string(),
                    name: display_name,
                    description,
                    pack_format,
                    icon_base64,
                    size_bytes,
                    is_directory: is_dir,
                    enabled,
                    has_data_dir,
                    provider: rec.map(|r| r.provider.clone()).filter(|p| !p.is_empty()),
                    project_id: rec.and_then(|r| r.project_id.clone()),
                    version_id: rec.and_then(|r| r.version_id.clone()),
                    version: rec.and_then(|r| r.version.clone()),
                    modified_at_utc,
                },
            );
        }

        let mut items: Vec<DataPackItem> = by_key.into_values().collect();
        items.sort_by_key(|a| a.name.to_lowercase());
        Ok(items)
    }

    /// Enables or disables a data pack by toggling the `.disabled` suffix.
    pub fn toggle_datapack(
        &self,
        instance_id: &str,
        scope: &DataPackScope,
        file_name: &str,
        enabled: bool,
    ) -> CoreResult<DataPackItem> {
        self.ensure_instance_not_running(instance_id, "toggle datapack")?;
        let base = validate_single_segment(file_name, "fileName")?;
        let dir = self.resolve_datapack_dir(instance_id, scope)?;
        let active_path = dir.join(&base);
        let disabled_path = disabled_path_for(&active_path);

        if enabled {
            if disabled_path.exists() && !active_path.exists() {
                std::fs::rename(&disabled_path, &active_path)?;
            } else if !active_path.exists() {
                return Err(CoreError::not_found("datapack", base));
            }
        } else if active_path.exists() && !disabled_path.exists() {
            std::fs::rename(&active_path, &disabled_path)?;
        } else if !disabled_path.exists() {
            return Err(CoreError::not_found("datapack", base));
        }

        if let Ok(indexed) = self.db.list_content(instance_id, &scope.db_kind_key()) {
            for mut rec in indexed {
                if rec.filename.eq_ignore_ascii_case(&base) {
                    rec.enabled = enabled;
                    let _ = self.db.upsert_content(&rec);
                }
            }
        }

        self.list_datapacks(instance_id, scope)?
            .into_iter()
            .find(|p| p.file_name.eq_ignore_ascii_case(&base))
            .ok_or_else(|| CoreError::not_found("datapack", base))
    }

    /// Removes a data pack (moving to OS Trash when `move_to_trash == true`).
    pub fn remove_datapack(
        &self,
        instance_id: &str,
        scope: &DataPackScope,
        file_name: &str,
        move_to_trash: bool,
    ) -> CoreResult<()> {
        self.ensure_instance_not_running(instance_id, "remove datapack")?;
        let base = validate_single_segment(file_name, "fileName")?;
        let dir = self.resolve_datapack_dir(instance_id, scope)?;
        let active_path = dir.join(&base);
        let disabled_path = disabled_path_for(&active_path);

        let target = if active_path.exists() {
            active_path
        } else if disabled_path.exists() {
            disabled_path
        } else {
            return Err(CoreError::not_found("datapack", base));
        };

        if move_to_trash {
            trash::delete(&target)
                .map_err(|err| CoreError::storage(format!("failed to move datapack to trash: {err}")))?;
        } else if target.is_dir() {
            std::fs::remove_dir_all(&target)?;
        } else {
            std::fs::remove_file(&target)?;
        }

        if let Ok(indexed) = self.db.list_content(instance_id, &scope.db_kind_key()) {
            for rec in indexed {
                if rec.filename.eq_ignore_ascii_case(&base) {
                    let _ = self.db.delete_content(instance_id, &rec.id);
                }
            }
        }

        Ok(())
    }

    /// Imports a local `.zip` file or unpacked directory as a data pack into the target scope.
    pub fn import_datapack(
        &self,
        instance_id: &str,
        scope: &DataPackScope,
        source_path: &Path,
    ) -> CoreResult<DataPackItem> {
        self.ensure_instance_not_running(instance_id, "import datapack")?;
        if !source_path.exists() {
            return Err(CoreError::not_found(
                "datapack_file",
                source_path.to_string_lossy().to_string(),
            ));
        }

        let is_dir = source_path.is_dir();
        let file_name = source_path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| {
                CoreError::validation(Some("sourcePath".to_string()), "invalid datapack filename")
            })?
            .to_string();

        if !is_dir && !file_name.to_ascii_lowercase().ends_with(".zip") {
            return Err(CoreError::validation(
                Some("sourcePath".to_string()),
                "datapack must be a .zip archive or folder",
            ));
        }

        let dir = self.resolve_datapack_dir(instance_id, scope)?;
        std::fs::create_dir_all(&dir)?;
        let dest = dir.join(&file_name);
        if dest.exists() || disabled_path_for(&dest).exists() {
            return Err(CoreError::Conflict {
                message: format!("datapack '{file_name}' already exists in target folder"),
            });
        }

        if is_dir {
            copy_dir_recursive(source_path, &dest)?;
        } else {
            std::fs::copy(source_path, &dest)?;
        }

        self.list_datapacks(instance_id, scope)?
            .into_iter()
            .find(|p| p.file_name.eq_ignore_ascii_case(&file_name))
            .ok_or_else(|| CoreError::storage("imported datapack not visible in folder"))
    }

    /// Opens the data pack folder for the target scope in Windows Explorer.
    pub fn open_datapack_folder(
        &self,
        instance_id: &str,
        scope: &DataPackScope,
    ) -> CoreResult<()> {
        let dir = self.resolve_datapack_dir(instance_id, scope)?;
        std::fs::create_dir_all(&dir)?;
        #[cfg(windows)]
        {
            std::process::Command::new("explorer")
                .arg(&dir)
                .spawn()
                .map_err(|err| CoreError::storage(format!("failed to open datapack folder: {err}")))?;
        }
        Ok(())
    }

    /// Downloads and installs a specific Modrinth data pack `version_id` into the target scope.
    pub async fn install_datapack_version<F>(
        &self,
        instance_id: &str,
        scope: &DataPackScope,
        version_id: &str,
        task_id: &str,
        mut on_progress: F,
        cancel: &CancellationToken,
    ) -> CoreResult<DataPackItem>
    where
        F: FnMut(TaskProgressEvent) + Send,
    {
        let target_dir = self.resolve_datapack_dir(instance_id, scope)?;
        std::fs::create_dir_all(&target_dir)?;

        on_progress(TaskProgressEvent {
            task_id: task_id.to_string(),
            kind: "datapack_install".to_string(),
            step: "dependencies".to_string(),
            current: 0,
            total: 100,
            bytes_per_sec: None,
            message: "Buscando versao do Data Pack no Modrinth...".to_string(),
            state: TaskState::Running,
        });

        let ver = self.fetch_api_version_cached(version_id, cancel).await?;
        self.download_and_index_datapack(
            instance_id,
            scope,
            &target_dir,
            ver,
            task_id,
            &mut on_progress,
            cancel,
        )
        .await
    }

    /// Picks the best compatible Modrinth data pack version for `(instance.minecraft_version, "datapack")`
    /// and installs it into the target scope.
    #[allow(clippy::too_many_arguments)]
    pub async fn install_latest_datapack<F>(
        &self,
        instance_id: &str,
        scope: &DataPackScope,
        project_id: &str,
        preferred_channel: Option<ReleaseChannel>,
        task_id: &str,
        mut on_progress: F,
        cancel: &CancellationToken,
    ) -> CoreResult<DataPackItem>
    where
        F: FnMut(TaskProgressEvent) + Send,
    {
        let instance = self.instances.get(instance_id)?;
        let target_dir = self.resolve_datapack_dir(instance_id, scope)?;
        std::fs::create_dir_all(&target_dir)?;

        on_progress(TaskProgressEvent {
            task_id: task_id.to_string(),
            kind: "datapack_install".to_string(),
            step: "dependencies".to_string(),
            current: 0,
            total: 100,
            bytes_per_sec: None,
            message: "Selecionando melhor versao compativel do Data Pack...".to_string(),
            state: TaskState::Running,
        });

        let versions = self
            .fetch_api_project_versions_for_kind(
                project_id,
                &instance.minecraft_version,
                instance.loader,
                ContentKind::Datapack,
                cancel,
            )
            .await?;
        let channel = preferred_channel.unwrap_or(ReleaseChannel::Release);
        let ver = pick_best_version(versions, channel).ok_or_else(|| {
            CoreError::not_found(
                "compatible_datapack_version",
                format!("{project_id} ({})", instance.minecraft_version),
            )
        })?;

        self.download_and_index_datapack(
            instance_id,
            scope,
            &target_dir,
            ver,
            task_id,
            &mut on_progress,
            cancel,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn download_and_index_datapack<F>(
        &self,
        instance_id: &str,
        scope: &DataPackScope,
        target_dir: &Path,
        ver: crate::content::ApiModVersion,
        task_id: &str,
        on_progress: &mut F,
        cancel: &CancellationToken,
    ) -> CoreResult<DataPackItem>
    where
        F: FnMut(TaskProgressEvent) + Send,
    {
        let file = pick_primary_file(&ver.files)
            .ok_or_else(|| CoreError::not_found("modrinth_datapack_file", &ver.id))?;
        let filename = sanitize_filename(&file.filename)?;
        let dest = target_dir.join(&filename);

        on_progress(TaskProgressEvent {
            task_id: task_id.to_string(),
            kind: "datapack_install".to_string(),
            step: "download".to_string(),
            current: 0,
            total: 1,
            bytes_per_sec: None,
            message: format!("Baixando {filename}..."),
            state: TaskState::Running,
        });

        let expected = file.hashes.get("sha512").map(|h| ExpectedChecksum {
            algorithm: HashAlgorithm::Sha512,
            hex_digest: h.clone(),
        });
        self.net
            .download_cached(
                &file.url,
                &dest,
                expected.as_ref(),
                false,
                false,
                cancel,
                None,
            )
            .await?;

        let sha512 = match file.hashes.get("sha512") {
            Some(h) if !h.is_empty() => h.clone(),
            _ => compute_file_hash(&dest, HashAlgorithm::Sha512)?,
        };

        let existing = self.db.list_content(instance_id, &scope.db_kind_key())?;
        let content_id = existing
            .into_iter()
            .find(|r| {
                r.filename.eq_ignore_ascii_case(&filename)
                    || r.project_id.as_deref() == Some(ver.project_id.as_str())
            })
            .map(|r| r.id)
            .unwrap_or_else(|| Ulid::new().to_string());

        let rec = ContentIndexRecord {
            id: content_id,
            instance_id: instance_id.to_string(),
            kind: scope.db_kind_key(),
            provider: "modrinth".to_string(),
            project_id: Some(ver.project_id.clone()),
            version_id: Some(ver.id.clone()),
            name: ver.name.clone(),
            version: Some(ver.version_number.clone()),
            filename: filename.clone(),
            sha512,
            enabled: true,
            installed_at: Utc::now().to_rfc3339(),
        };
        self.db.upsert_content(&rec)?;

        on_progress(TaskProgressEvent {
            task_id: task_id.to_string(),
            kind: "datapack_install".to_string(),
            step: "done".to_string(),
            current: 1,
            total: 1,
            bytes_per_sec: None,
            message: format!("Data Pack '{}' instalado.", ver.name),
            state: TaskState::Succeeded,
        });

        self.list_datapacks(instance_id, scope)?
            .into_iter()
            .find(|p| p.file_name.eq_ignore_ascii_case(&filename))
            .ok_or_else(|| CoreError::storage("installed datapack not visible in folder"))
    }

    /// Copies enabled global data packs (either the selected `file_names` or all enabled global packs)
    /// into `saves/<world_folder>/datapacks/`, skipping packs that already exist in the target world.
    pub fn copy_global_datapacks_to_world(
        &self,
        instance_id: &str,
        world_folder: &str,
        file_names: Option<&[String]>,
    ) -> CoreResult<DataPackCopyResult> {
        self.ensure_instance_not_running(instance_id, "copy global datapacks to world")?;
        let world_seg = validate_single_segment(world_folder, "worldFolder")?.to_string();
        let global_dir = self.resolve_datapack_dir(instance_id, &DataPackScope::Global)?;
        let world_scope = DataPackScope::World {
            world_folder: world_seg.clone(),
        };
        let world_dp_dir = self.resolve_datapack_dir(instance_id, &world_scope)?;
        std::fs::create_dir_all(&world_dp_dir)?;

        let global_packs = self.list_datapacks(instance_id, &DataPackScope::Global)?;
        let filter_set: Option<Vec<String>> = file_names.map(|list| {
            list.iter()
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .collect()
        });

        let mut copied_count = 0u32;
        let mut skipped_existing = 0u32;

        for pack in global_packs {
            if !pack.enabled {
                continue;
            }
            if let Some(ref wanted) = filter_set
                && !wanted.contains(&pack.file_name.to_ascii_lowercase())
            {
                continue;
            }
            let src = global_dir.join(&pack.file_name);
            let dst = world_dp_dir.join(&pack.file_name);
            if !src.exists() {
                continue;
            }
            if dst.exists() || disabled_path_for(&dst).exists() {
                skipped_existing += 1;
                continue;
            }
            if src.is_dir() {
                copy_dir_recursive(&src, &dst)?;
            } else {
                std::fs::copy(&src, &dst)?;
            }
            copied_count += 1;
        }

        Ok(DataPackCopyResult {
            world_folder: world_seg,
            copied_count,
            skipped_existing,
        })
    }
}

fn inspect_datapack_meta(path: &Path, is_dir: bool) -> (Option<String>, Option<i32>, Option<String>, bool) {
    if is_dir {
        let mcmeta = std::fs::read_to_string(path.join("pack.mcmeta")).ok();
        let (desc, fmt) = mcmeta
            .as_deref()
            .map(parse_pack_mcmeta)
            .unwrap_or((None, None));
        let icon = std::fs::read(path.join("pack.png"))
            .ok()
            .filter(|b| !b.is_empty() && b.len() <= 256 * 1024)
            .map(|b| base64::engine::general_purpose::STANDARD.encode(b));
        let has_data = path.join("data").is_dir();
        return (desc, fmt, icon, has_data);
    }

    let Ok(file) = File::open(path) else {
        return (None, None, None, false);
    };
    let Ok(mut archive) = zip::ZipArchive::new(file) else {
        return (None, None, None, false);
    };

    let mut has_data = false;
    for i in 0..archive.len() {
        if let Ok(entry) = archive.by_index(i) {
            let norm = entry.name().replace('\\', "/");
            if norm == "data/" || norm.starts_with("data/") {
                has_data = true;
                break;
            }
        }
    }

    let mcmeta = archive.by_name("pack.mcmeta").ok().and_then(|entry| {
        let mut s = String::new();
        entry.take(64 * 1024).read_to_string(&mut s).ok()?;
        Some(s)
    });
    let (desc, fmt) = mcmeta
        .as_deref()
        .map(parse_pack_mcmeta)
        .unwrap_or((None, None));

    const MAX_ICON_BYTES: u64 = 4 * 1024 * 1024;
    let icon = archive.by_name("pack.png").ok().and_then(|mut entry| {
        if entry.size() == 0 || entry.size() > MAX_ICON_BYTES {
            return None;
        }
        let mut buf = Vec::with_capacity(entry.size() as usize);
        entry.read_to_end(&mut buf).ok()?;
        if buf.is_empty() {
            return None;
        }
        Some(base64::engine::general_purpose::STANDARD.encode(buf))
    });

    (desc, fmt, icon, has_data)
}

fn parse_pack_mcmeta(raw: &str) -> (Option<String>, Option<i32>) {
    let cleaned = raw.trim_start_matches('\u{feff}');
    let Ok(val) = serde_json::from_str::<serde_json::Value>(cleaned) else {
        return (None, None);
    };
    let Some(pack) = val.get("pack") else {
        return (None, None);
    };
    let fmt = pack
        .get("pack_format")
        .and_then(|v| v.as_i64())
        .or_else(|| pack.get("min_format").and_then(|v| v.as_i64()))
        .or_else(|| {
            pack.get("min_format")
                .and_then(|v| v.as_array())
                .and_then(|a| a.first())
                .and_then(|v| v.as_i64())
        })
        .map(|n| n as i32);
    let desc = pack.get("description").and_then(flatten_mc_text);
    (desc, fmt)
}

fn flatten_mc_text(val: &serde_json::Value) -> Option<String> {
    match val {
        serde_json::Value::String(s) => {
            let t = s.trim();
            if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            }
        }
        serde_json::Value::Object(map) => {
            let mut out = String::new();
            if let Some(t) = map.get("text").and_then(|v| v.as_str()) {
                out.push_str(t);
            }
            if let Some(extra) = map.get("extra").and_then(|v| v.as_array()) {
                for item in extra {
                    if let Some(part) = flatten_mc_text(item) {
                        out.push_str(&part);
                    }
                }
            }
            let t = out.trim();
            if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            }
        }
        serde_json::Value::Array(arr) => {
            let joined: String = arr.iter().filter_map(flatten_mc_text).collect();
            let t = joined.trim();
            if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            }
        }
        _ => None,
    }
}

fn strip_zip_ext(name: &str) -> String {
    if name.to_ascii_lowercase().ends_with(".zip") && name.len() > 4 {
        name[..name.len() - 4].to_string()
    } else {
        name.to_string()
    }
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> CoreResult<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let target = dst.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}
