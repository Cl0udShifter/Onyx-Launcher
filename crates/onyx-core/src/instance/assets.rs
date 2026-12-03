use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use base64::Engine;
use chrono::{DateTime, TimeZone, Utc};
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use specta::Type;
use zip::write::SimpleFileOptions;

use crate::error::{CoreError, CoreResult};
use crate::instance::{InstanceRunState, InstanceService, supports_quick_play};
use crate::launch::anonymize_log_text;
use crate::storage::nbt::{NbtValue, read_nbt_auto, read_nbt_raw, write_nbt_gzip, write_nbt_raw};
use crate::storage::write_bytes_atomic;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum WorldGameMode {
    Survival,
    Creative,
    Adventure,
    Spectator,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorldSummary {
    pub folder_name: String,
    pub name: String,
    pub game_mode: WorldGameMode,
    pub hardcore: bool,
    pub allow_commands: bool,
    pub last_played_at_utc: Option<String>,
    pub minecraft_version: Option<String>,
    pub seed: Option<String>,
    #[specta(type = f64)]
    pub size_bytes: u64,
    pub icon_base64: Option<String>,
    pub corrupted: bool,
    pub supports_quick_play: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorldBackupResult {
    pub folder_name: String,
    pub backup_path: String,
    #[specta(type = f64)]
    pub size_bytes: u64,
    pub created_at_utc: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorldImportResult {
    pub world: WorldSummary,
    pub files_extracted: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorldExportResult {
    pub folder_name: String,
    pub output_path: String,
    pub files_packed: u32,
    #[specta(type = f64)]
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ServerResourcePackPolicy {
    Prompt,
    Enabled,
    Disabled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SavedServer {
    pub index: u32,
    pub name: String,
    pub ip: String,
    pub icon_base64: Option<String>,
    pub resource_pack_policy: ServerResourcePackPolicy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SavedServerInput {
    pub name: String,
    pub ip: String,
    pub resource_pack_policy: ServerResourcePackPolicy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ScreenshotEntry {
    pub file_name: String,
    pub path: String,
    #[specta(type = f64)]
    pub size_bytes: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub modified_at_utc: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum LogFileKind {
    Log,
    CrashReport,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InstanceLogFile {
    pub kind: LogFileKind,
    pub file_name: String,
    #[specta(type = f64)]
    pub size_bytes: u64,
    pub modified_at_utc: String,
    pub compressed: bool,
}

pub(crate) fn validate_single_segment(value: &str, field: &str) -> CoreResult<String> {
    let trimmed = value.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
        || trimmed.contains(':')
    {
        return Err(CoreError::validation(
            Some(field.to_string()),
            format!("invalid {field}: must be a single path segment"),
        ));
    }
    Ok(trimmed.to_string())
}

pub(crate) fn dir_size_bytes(path: &Path) -> u64 {
    let Ok(meta) = std::fs::metadata(path) else {
        return 0;
    };
    if meta.is_file() {
        return meta.len();
    }
    let mut total = 0u64;
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if let Ok(m) = entry.metadata() {
            if m.is_file() {
                total = total.saturating_add(m.len());
            } else if m.is_dir() {
                total = total.saturating_add(dir_size_bytes(&p));
            }
        }
    }
    total
}

fn system_time_to_rfc3339(time: std::time::SystemTime) -> String {
    let dt: DateTime<Utc> = time.into();
    dt.to_rfc3339()
}

fn read_png_dimensions(path: &Path) -> Option<(u32, u32)> {
    let mut file = File::open(path).ok()?;
    let mut header = [0u8; 24];
    file.read_exact(&mut header).ok()?;
    // PNG signature + IHDR chunk
    if &header[0..8] != b"\x89PNG\r\n\x1a\n" || &header[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes([header[16], header[17], header[18], header[19]]);
    let height = u32::from_be_bytes([header[20], header[21], header[22], header[23]]);
    Some((width, height))
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> CoreResult<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let name = entry.file_name();
        if name == "session.lock" {
            continue;
        }
        let src_path = entry.path();
        let dst_path = dst.join(name);
        if src_path.is_dir() {
            copy_dir_recursive(&src_path, &dst_path)?;
        } else if src_path.is_file() {
            std::fs::copy(&src_path, &dst_path)?;
        }
    }
    Ok(())
}

fn zip_dir_recursive(
    root: &Path,
    current: &Path,
    writer: &mut zip::ZipWriter<File>,
) -> CoreResult<()> {
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for entry in std::fs::read_dir(current)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_name() == "session.lock" {
            continue;
        }
        let rel = path
            .strip_prefix(root)
            .map_err(|e| CoreError::storage(format!("failed to compute relative zip path: {e}")))?;
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if path.is_dir() {
            writer
                .add_directory(format!("{rel_str}/"), options)
                .map_err(|e| CoreError::storage(format!("zip error: {e}")))?;
            zip_dir_recursive(root, &path, writer)?;
        } else if path.is_file() {
            writer
                .start_file(rel_str, options)
                .map_err(|e| CoreError::storage(format!("zip error: {e}")))?;
            let mut f = File::open(&path)?;
            std::io::copy(&mut f, writer)?;
        }
    }
    Ok(())
}

impl InstanceService {
    pub(super) fn ensure_not_running(&self, instance_id: &str, action: &str) -> CoreResult<()> {
        if matches!(
            self.get_run_state(instance_id),
            InstanceRunState::Preparing | InstanceRunState::Running | InstanceRunState::Stopping
        ) {
            return Err(CoreError::Conflict {
                message: format!("cannot {action} while instance {instance_id} is running"),
            });
        }
        Ok(())
    }

    /* ---------------- Worlds (saves/) ---------------- */

    pub fn list_worlds(&self, instance_id: &str) -> CoreResult<Vec<WorldSummary>> {
        let manifest = self.get(instance_id)?;
        let quick_play = supports_quick_play(&manifest.minecraft_version);
        let saves_dir = self.paths.instance_game_root(instance_id).join("saves");
        if !saves_dir.is_dir() {
            return Ok(Vec::new());
        }

        let mut worlds = Vec::new();
        for entry in std::fs::read_dir(&saves_dir)?.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(folder_name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if folder_name.starts_with('.') {
                continue;
            }
            worlds.push(parse_world_dir(&path, folder_name, quick_play));
        }

        worlds.sort_by(|a, b| b.last_played_at_utc.cmp(&a.last_played_at_utc));
        Ok(worlds)
    }

    pub fn open_world_folder(&self, instance_id: &str, folder_name: &str) -> CoreResult<()> {
        let _ = self.get(instance_id)?;
        let safe = validate_single_segment(folder_name, "folderName")?;
        let dir = self
            .paths
            .instance_game_root(instance_id)
            .join("saves")
            .join(&safe);
        if !dir.is_dir() {
            return Err(CoreError::not_found("world", safe));
        }
        open_in_shell(&dir)
    }

    pub fn backup_world(
        &self,
        instance_id: &str,
        folder_name: &str,
    ) -> CoreResult<WorldBackupResult> {
        let _ = self.get(instance_id)?;
        let safe = validate_single_segment(folder_name, "folderName")?;
        let world_dir = self
            .paths
            .instance_game_root(instance_id)
            .join("saves")
            .join(&safe);
        if !world_dir.is_dir() {
            return Err(CoreError::not_found("world", safe));
        }

        let backups_dir = self.paths.instance_backups_dir(instance_id);
        std::fs::create_dir_all(&backups_dir)?;
        let now = Utc::now();
        let stamp = now.format("%Y%m%d-%H%M%S");
        let mut file_name = format!("{safe}-{stamp}.zip");
        let mut zip_path = backups_dir.join(&file_name);
        if zip_path.exists() {
            let mut idx = 2u32;
            loop {
                let candidate = format!("{safe}-{stamp}-{idx}.zip");
                let candidate_path = backups_dir.join(&candidate);
                if !candidate_path.exists() {
                    file_name = candidate;
                    zip_path = candidate_path;
                    break;
                }
                idx += 1;
            }
        }
        let tmp_path = backups_dir.join(format!("{file_name}.onyx.tmp"));

        {
            let file = File::create(&tmp_path)?;
            let mut zip = zip::ZipWriter::new(file);
            zip_dir_recursive(&world_dir, &world_dir, &mut zip)?;
            let mut finished = zip
                .finish()
                .map_err(|e| CoreError::storage(format!("failed to finalize world backup zip: {e}")))?;
            finished.flush()?;
        }

        crate::storage::atomic::rename_with_retry(&tmp_path, &zip_path)?;
        let size_bytes = std::fs::metadata(&zip_path).map(|m| m.len()).unwrap_or(0);
        self.prune_world_backups_for_folder(instance_id, &safe, &file_name);

        Ok(WorldBackupResult {
            folder_name: safe,
            backup_path: zip_path.to_string_lossy().into_owned(),
            size_bytes,
            created_at_utc: now.to_rfc3339(),
        })
    }

    pub fn duplicate_world(
        &self,
        instance_id: &str,
        folder_name: &str,
        new_folder_name: &str,
    ) -> CoreResult<WorldSummary> {
        let manifest = self.get(instance_id)?;
        self.ensure_not_running(instance_id, "duplicate world")?;
        let src_name = validate_single_segment(folder_name, "folderName")?;
        let dst_name = validate_single_segment(new_folder_name, "newFolderName")?;
        let saves_dir = self.paths.instance_game_root(instance_id).join("saves");
        let src_dir = saves_dir.join(&src_name);
        if !src_dir.is_dir() {
            return Err(CoreError::not_found("world", src_name));
        }
        let dst_dir = saves_dir.join(&dst_name);
        if dst_dir.exists() {
            return Err(CoreError::Conflict {
                message: format!("world folder '{dst_name}' already exists"),
            });
        }
        copy_dir_recursive(&src_dir, &dst_dir)?;
        Ok(parse_world_dir(
            &dst_dir,
            dst_name,
            supports_quick_play(&manifest.minecraft_version),
        ))
    }

    pub fn delete_world(
        &self,
        instance_id: &str,
        folder_name: &str,
        move_to_trash: bool,
    ) -> CoreResult<()> {
        let _ = self.get(instance_id)?;
        self.ensure_not_running(instance_id, "delete world")?;
        let safe = validate_single_segment(folder_name, "folderName")?;
        let world_dir = self
            .paths
            .instance_game_root(instance_id)
            .join("saves")
            .join(&safe);
        if !world_dir.is_dir() {
            return Err(CoreError::not_found("world", safe));
        }
        if move_to_trash {
            trash::delete(&world_dir).map_err(|err| {
                CoreError::storage(format!("failed to move world to recycle bin: {err}"))
            })?;
        } else {
            std::fs::remove_dir_all(&world_dir)?;
        }
        Ok(())
    }

    /// Imports a Minecraft world from a `.zip` file (detecting `level.dat` at root or in a subfolder).
    pub fn import_world_zip(
        &self,
        instance_id: &str,
        zip_path: &str,
        target_folder_name: Option<&str>,
    ) -> CoreResult<WorldImportResult> {
        let manifest = self.get(instance_id)?;
        self.ensure_not_running(instance_id, "import world")?;

        let src_zip = PathBuf::from(zip_path.trim());
        if !src_zip.is_file() {
            return Err(CoreError::not_found("world_zip", zip_path));
        }

        // Pass 1: validate all entries against path traversal and locate `level.dat`
        let world_prefix: String = {
            let f = File::open(&src_zip)?;
            let mut archive = zip::ZipArchive::new(f).map_err(|err| {
                CoreError::validation(
                    Some("zipPath".to_string()),
                    format!("invalid world zip archive: {err}"),
                )
            })?;

            let mut best_prefix: Option<(usize, String)> = None;
            for i in 0..archive.len() {
                let entry = archive.by_index(i).map_err(|err| {
                    CoreError::storage(format!("failed reading zip entry {i}: {err}"))
                })?;
                if entry.is_dir() {
                    continue;
                }
                let raw_name = entry.name().replace('\\', "/");
                if raw_name.starts_with("__MACOSX/")
                    || raw_name.contains("/__MACOSX/")
                    || raw_name.ends_with("/.DS_Store")
                    || raw_name == ".DS_Store"
                {
                    continue;
                }
                let clean = super::backups::sanitize_zip_rel_path(&raw_name)?;
                let clean_slash = clean.to_string_lossy().replace('\\', "/");
                if clean_slash.eq_ignore_ascii_case("level.dat") {
                    best_prefix = Some((0, String::new()));
                } else if clean_slash.to_ascii_lowercase().ends_with("/level.dat") {
                    let prefix = clean_slash[..clean_slash.len() - "level.dat".len()].to_string();
                    let depth = prefix.matches('/').count();
                    if best_prefix.as_ref().is_none_or(|(d, _)| depth < *d) {
                        best_prefix = Some((depth, prefix));
                    }
                }
            }

            best_prefix
                .map(|(_, p)| p)
                .ok_or_else(|| {
                    CoreError::validation(
                        Some("zipPath".to_string()),
                        "zip archive does not contain a valid Minecraft world (missing level.dat)",
                    )
                })?
        };

        let saves_dir = self.paths.instance_game_root(instance_id).join("saves");
        std::fs::create_dir_all(&saves_dir)?;

        let final_folder = if let Some(explicit) = target_folder_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let safe = validate_single_segment(explicit, "targetFolderName")?;
            if saves_dir.join(&safe).exists() {
                return Err(CoreError::Conflict {
                    message: format!("world folder '{safe}' already exists"),
                });
            }
            safe
        } else {
            let inferred_raw = if !world_prefix.is_empty() {
                world_prefix
                    .trim_end_matches('/')
                    .rsplit('/')
                    .next()
                    .unwrap_or("ImportedWorld")
                    .to_string()
            } else {
                src_zip
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("ImportedWorld")
                    .to_string()
            };
            let base = sanitize_world_folder_fallback(&inferred_raw);
            let mut candidate = base.clone();
            let mut idx = 2u32;
            while saves_dir.join(&candidate).exists() {
                candidate = format!("{base} ({idx})");
                idx += 1;
            }
            candidate
        };

        let target_dir = saves_dir.join(&final_folder);
        let extract_res: CoreResult<u32> = (|| {
            std::fs::create_dir_all(&target_dir)?;
            let f = File::open(&src_zip)?;
            let mut archive = zip::ZipArchive::new(f).map_err(|err| {
                CoreError::storage(format!("failed opening world zip archive: {err}"))
            })?;

            let mut extracted = 0u32;
            for i in 0..archive.len() {
                let mut entry = archive.by_index(i).map_err(|err| {
                    CoreError::storage(format!("failed reading zip entry {i}: {err}"))
                })?;
                if entry.is_dir() {
                    continue;
                }
                let raw_name = entry.name().replace('\\', "/");
                if raw_name.starts_with("__MACOSX/")
                    || raw_name.contains("/__MACOSX/")
                    || raw_name.ends_with("/.DS_Store")
                    || raw_name == ".DS_Store"
                {
                    continue;
                }
                let clean = super::backups::sanitize_zip_rel_path(&raw_name)?;
                let clean_slash = clean.to_string_lossy().replace('\\', "/");
                let rel_str = if world_prefix.is_empty() {
                    clean_slash.as_str()
                } else {
                    match clean_slash.strip_prefix(&world_prefix) {
                        Some(rest) if !rest.is_empty() => rest,
                        _ => continue,
                    }
                };
                if rel_str.eq_ignore_ascii_case("session.lock")
                    || rel_str.to_ascii_lowercase().ends_with("/session.lock")
                {
                    continue;
                }
                let clean_rel = super::backups::sanitize_zip_rel_path(rel_str)?;
                let mut buf = Vec::new();
                entry.read_to_end(&mut buf)?;
                write_bytes_atomic(&target_dir.join(&clean_rel), &buf)?;
                extracted = extracted.saturating_add(1);
            }
            Ok(extracted)
        })();

        match extract_res {
            Ok(files_extracted) => Ok(WorldImportResult {
                world: parse_world_dir(
                    &target_dir,
                    final_folder,
                    supports_quick_play(&manifest.minecraft_version),
                ),
                files_extracted,
            }),
            Err(err) => {
                let _ = std::fs::remove_dir_all(&target_dir);
                Err(err)
            }
        }
    }

    /// Exports an existing world to a `.zip` file with `<folderName>/...` as root, excluding `session.lock`.
    pub fn export_world_zip(
        &self,
        instance_id: &str,
        folder_name: &str,
        output_path: &str,
    ) -> CoreResult<WorldExportResult> {
        let _ = self.get(instance_id)?;
        self.ensure_not_running(instance_id, "export world")?;

        let safe = validate_single_segment(folder_name, "folderName")?;
        let trimmed_out = output_path.trim();
        if trimmed_out.is_empty() {
            return Err(CoreError::validation(
                Some("outputPath".to_string()),
                "outputPath cannot be empty",
            ));
        }

        let world_dir = self
            .paths
            .instance_game_root(instance_id)
            .join("saves")
            .join(&safe);
        if !world_dir.is_dir() {
            return Err(CoreError::not_found("world", safe));
        }

        let out_path = PathBuf::from(trimmed_out);
        if let Some(parent) = out_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let tmp_path = out_path.with_extension("zip.onyx.tmp");

        let pack_res: CoreResult<u32> = (|| {
            let file = File::create(&tmp_path)?;
            let mut zip = zip::ZipWriter::new(file);
            let files_packed = zip_world_with_root(&world_dir, &world_dir, &safe, &mut zip)?;
            let mut finished = zip
                .finish()
                .map_err(|e| CoreError::storage(format!("failed to finalize world export zip: {e}")))?;
            finished.flush()?;
            Ok(files_packed)
        })();

        let files_packed = match pack_res {
            Ok(n) => n,
            Err(err) => {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(err);
            }
        };

        crate::storage::atomic::rename_with_retry(&tmp_path, &out_path)?;
        let size_bytes = std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);

        Ok(WorldExportResult {
            folder_name: safe,
            output_path: out_path.to_string_lossy().into_owned(),
            files_packed,
            size_bytes,
        })
    }

    /// Renames a world by atomically updating `Data.LevelName` in `level.dat` (preserving all other
    /// NBT tags) and optionally renaming its physical directory under `saves/`.
    pub fn rename_world(
        &self,
        instance_id: &str,
        folder_name: &str,
        new_name: &str,
        rename_folder: bool,
    ) -> CoreResult<WorldSummary> {
        let manifest = self.get(instance_id)?;
        self.ensure_not_running(instance_id, "rename world")?;

        let safe_folder = validate_single_segment(folder_name, "folderName")?;
        let trimmed_name = new_name.trim();
        if trimmed_name.is_empty() {
            return Err(CoreError::validation(
                Some("newName".to_string()),
                "world name cannot be empty",
            ));
        }

        let saves_dir = self.paths.instance_game_root(instance_id).join("saves");
        let current_dir = saves_dir.join(&safe_folder);
        if !current_dir.is_dir() {
            return Err(CoreError::not_found("world", safe_folder));
        }

        let level_dat = current_dir.join("level.dat");
        if !level_dat.is_file() {
            return Err(CoreError::not_found("level.dat", safe_folder));
        }

        let bytes = std::fs::read(&level_dat)?;
        let mut root = read_nbt_auto(&bytes)?;
        let data_map = root
            .get_mut("Data")
            .and_then(NbtValue::as_compound_mut)
            .ok_or_else(|| CoreError::storage("level.dat is missing Data compound"))?;
        data_map.insert(
            "LevelName".to_string(),
            NbtValue::String(trimmed_name.to_string()),
        );
        let updated_bytes = write_nbt_gzip(&root)?;
        write_bytes_atomic(&level_dat, &updated_bytes)?;

        let mut final_folder = safe_folder;
        let mut final_dir = current_dir;
        if rename_folder {
            let candidate = sanitize_world_folder_fallback(trimmed_name);
            let candidate = validate_single_segment(&candidate, "newName")?;
            if candidate != final_folder {
                let target_dir = saves_dir.join(&candidate);
                if target_dir.exists() {
                    return Err(CoreError::Conflict {
                        message: format!("world folder '{candidate}' already exists"),
                    });
                }
                crate::storage::atomic::rename_with_retry(&final_dir, &target_dir)?;
                final_folder = candidate;
                final_dir = target_dir;
            }
        }

        Ok(parse_world_dir(
            &final_dir,
            final_folder,
            supports_quick_play(&manifest.minecraft_version),
        ))
    }

    /* ---------------- Servers (servers.dat) ---------------- */

    pub fn list_servers(&self, instance_id: &str) -> CoreResult<Vec<SavedServer>> {
        let _ = self.get(instance_id)?;
        let path = self.paths.instance_game_root(instance_id).join("servers.dat");
        if !path.is_file() {
            return Ok(Vec::new());
        }
        let bytes = std::fs::read(&path)?;
        let root = read_nbt_raw(&bytes)?;
        let Some(list) = root.get("servers").and_then(NbtValue::as_list) else {
            return Ok(Vec::new());
        };
        let mut servers = Vec::with_capacity(list.len());
        for (idx, item) in list.iter().enumerate() {
            let Some(map) = item.as_compound() else {
                continue;
            };
            let name = map
                .get("name")
                .and_then(NbtValue::as_str)
                .unwrap_or("Minecraft Server")
                .to_string();
            let ip = map
                .get("ip")
                .and_then(NbtValue::as_str)
                .unwrap_or("")
                .to_string();
            let icon_base64 = map
                .get("icon")
                .and_then(NbtValue::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let resource_pack_policy = match map.get("acceptTextures").and_then(NbtValue::as_i8) {
                Some(1) => ServerResourcePackPolicy::Enabled,
                Some(0) => ServerResourcePackPolicy::Disabled,
                _ => ServerResourcePackPolicy::Prompt,
            };
            servers.push(SavedServer {
                index: idx as u32,
                name,
                ip,
                icon_base64,
                resource_pack_policy,
            });
        }
        Ok(servers)
    }

    pub fn upsert_server(
        &self,
        instance_id: &str,
        index: Option<u32>,
        input: SavedServerInput,
    ) -> CoreResult<Vec<SavedServer>> {
        let _ = self.get(instance_id)?;
        self.ensure_not_running(instance_id, "modify servers.dat")?;
        let name = input.name.trim();
        let ip = input.ip.trim();
        if name.is_empty() {
            return Err(CoreError::validation(
                Some("name".to_string()),
                "server name cannot be empty",
            ));
        }
        if ip.is_empty() {
            return Err(CoreError::validation(
                Some("ip".to_string()),
                "server address cannot be empty",
            ));
        }

        let (mut root, mut list) = self.read_servers_nbt(instance_id)?;
        match index {
            Some(idx) => {
                let target = list
                    .get_mut(idx as usize)
                    .and_then(NbtValue::as_compound_mut)
                    .ok_or_else(|| CoreError::not_found("server", idx.to_string()))?;
                apply_server_input_to_compound(target, name, ip, input.resource_pack_policy);
            }
            None => {
                let mut entry = BTreeMap::new();
                apply_server_input_to_compound(&mut entry, name, ip, input.resource_pack_policy);
                list.push(NbtValue::Compound(entry));
            }
        }
        self.write_servers_nbt(instance_id, &mut root, list)?;
        self.list_servers(instance_id)
    }

    pub fn delete_server(&self, instance_id: &str, index: u32) -> CoreResult<Vec<SavedServer>> {
        let _ = self.get(instance_id)?;
        self.ensure_not_running(instance_id, "delete server")?;
        let (mut root, mut list) = self.read_servers_nbt(instance_id)?;
        if (index as usize) >= list.len() {
            return Err(CoreError::not_found("server", index.to_string()));
        }
        list.remove(index as usize);
        self.write_servers_nbt(instance_id, &mut root, list)?;
        self.list_servers(instance_id)
    }

    pub fn reorder_server(
        &self,
        instance_id: &str,
        from_index: u32,
        to_index: u32,
    ) -> CoreResult<Vec<SavedServer>> {
        let _ = self.get(instance_id)?;
        self.ensure_not_running(instance_id, "reorder servers")?;
        let (mut root, mut list) = self.read_servers_nbt(instance_id)?;
        let from = from_index as usize;
        let to = to_index as usize;
        if from >= list.len() || to >= list.len() {
            return Err(CoreError::validation(
                Some("index".to_string()),
                "server reorder index out of bounds",
            ));
        }
        let item = list.remove(from);
        list.insert(to, item);
        self.write_servers_nbt(instance_id, &mut root, list)?;
        self.list_servers(instance_id)
    }

    /// Reads the raw NBT root and `servers` compound list so unknown root/entry tags
    /// (e.g. `preventsChatReports`, `hidden`) are preserved across mutations.
    fn read_servers_nbt(
        &self,
        instance_id: &str,
    ) -> CoreResult<(BTreeMap<String, NbtValue>, Vec<NbtValue>)> {
        let path = self.paths.instance_game_root(instance_id).join("servers.dat");
        if !path.is_file() {
            return Ok((BTreeMap::new(), Vec::new()));
        }
        let bytes = std::fs::read(&path)?;
        let mut root = read_nbt_raw(&bytes)?;
        let list = match root.remove("servers") {
            Some(NbtValue::List(_, items)) => items,
            _ => Vec::new(),
        };
        Ok((root, list))
    }

    fn write_servers_nbt(
        &self,
        instance_id: &str,
        root: &mut BTreeMap<String, NbtValue>,
        list: Vec<NbtValue>,
    ) -> CoreResult<()> {
        root.insert("servers".to_string(), NbtValue::List(10, list));
        let bytes = write_nbt_raw(root)?;
        let path = self.paths.instance_game_root(instance_id).join("servers.dat");
        write_bytes_atomic(&path, &bytes)
    }

    /* ---------------- Screenshots (screenshots/) ---------------- */

    pub fn list_screenshots(&self, instance_id: &str) -> CoreResult<Vec<ScreenshotEntry>> {
        let _ = self.get(instance_id)?;
        let dir = self.paths.instance_game_root(instance_id).join("screenshots");
        if !dir.is_dir() {
            return Ok(Vec::new());
        }
        let mut items = Vec::new();
        for entry in std::fs::read_dir(&dir)?.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(file_name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .unwrap_or_default();
            if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
                continue;
            }
            let meta = entry.metadata()?;
            let dims = if ext == "png" {
                read_png_dimensions(&path)
            } else {
                None
            };
            let modified_at_utc = meta
                .modified()
                .map(system_time_to_rfc3339)
                .unwrap_or_else(|_| Utc::now().to_rfc3339());
            items.push(ScreenshotEntry {
                file_name,
                path: path.to_string_lossy().into_owned(),
                size_bytes: meta.len(),
                width: dims.map(|d| d.0),
                height: dims.map(|d| d.1),
                modified_at_utc,
            });
        }
        items.sort_by(|a, b| b.modified_at_utc.cmp(&a.modified_at_utc));
        Ok(items)
    }

    pub fn rename_screenshot(
        &self,
        instance_id: &str,
        file_name: &str,
        new_name: &str,
    ) -> CoreResult<ScreenshotEntry> {
        let _ = self.get(instance_id)?;
        let src_name = validate_single_segment(file_name, "fileName")?;
        let mut dst_name = validate_single_segment(new_name, "newName")?;
        let dir = self.paths.instance_game_root(instance_id).join("screenshots");
        let src_path = dir.join(&src_name);
        if !src_path.is_file() {
            return Err(CoreError::not_found("screenshot", src_name));
        }
        // Preserve original extension if user omitted it.
        if let Some(orig_ext) = src_path.extension().and_then(|e| e.to_str())
            && !dst_name.to_ascii_lowercase().ends_with(&format!(".{}", orig_ext.to_ascii_lowercase()))
        {
            dst_name = format!("{dst_name}.{orig_ext}");
        }
        let dst_path = dir.join(&dst_name);
        if dst_path.exists() {
            return Err(CoreError::Conflict {
                message: format!("screenshot '{dst_name}' already exists"),
            });
        }
        crate::storage::atomic::rename_with_retry(&src_path, &dst_path)?;
        let meta = std::fs::metadata(&dst_path)?;
        let dims = read_png_dimensions(&dst_path);
        let modified_at_utc = meta
            .modified()
            .map(system_time_to_rfc3339)
            .unwrap_or_else(|_| Utc::now().to_rfc3339());
        Ok(ScreenshotEntry {
            file_name: dst_name,
            path: dst_path.to_string_lossy().into_owned(),
            size_bytes: meta.len(),
            width: dims.map(|d| d.0),
            height: dims.map(|d| d.1),
            modified_at_utc,
        })
    }

    pub fn delete_screenshot(
        &self,
        instance_id: &str,
        file_name: &str,
        move_to_trash: bool,
    ) -> CoreResult<()> {
        let _ = self.get(instance_id)?;
        let safe = validate_single_segment(file_name, "fileName")?;
        let path = self
            .paths
            .instance_game_root(instance_id)
            .join("screenshots")
            .join(&safe);
        if !path.is_file() {
            return Err(CoreError::not_found("screenshot", safe));
        }
        if move_to_trash {
            trash::delete(&path).map_err(|err| {
                CoreError::storage(format!("failed to move screenshot to recycle bin: {err}"))
            })?;
        } else {
            std::fs::remove_file(&path)?;
        }
        Ok(())
    }

    pub fn open_screenshots_folder(&self, instance_id: &str) -> CoreResult<()> {
        let _ = self.get(instance_id)?;
        let dir = self.paths.instance_game_root(instance_id).join("screenshots");
        std::fs::create_dir_all(&dir)?;
        open_in_shell(&dir)
    }

    pub fn open_screenshot_file(&self, instance_id: &str, file_name: &str) -> CoreResult<()> {
        let _ = self.get(instance_id)?;
        let safe = validate_single_segment(file_name, "fileName")?;
        let path = self
            .paths
            .instance_game_root(instance_id)
            .join("screenshots")
            .join(&safe);
        if !path.is_file() {
            return Err(CoreError::not_found("screenshot", safe));
        }
        open_in_shell(&path)
    }

    pub fn copy_screenshot_to_clipboard(
        &self,
        instance_id: &str,
        file_name: &str,
    ) -> CoreResult<()> {
        let _ = self.get(instance_id)?;
        let safe = validate_single_segment(file_name, "fileName")?;
        let path = self
            .paths
            .instance_game_root(instance_id)
            .join("screenshots")
            .join(&safe);
        if !path.is_file() {
            return Err(CoreError::not_found("screenshot", safe));
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let escaped = path.to_string_lossy().replace('\'', "''");
            let script = format!(
                "Add-Type -AssemblyName System.Windows.Forms; Add-Type -AssemblyName System.Drawing; $img = [System.Drawing.Image]::FromFile('{escaped}'); [System.Windows.Forms.Clipboard]::SetImage($img); $img.Dispose()"
            );
            let status = std::process::Command::new("powershell")
                .args(["-NoProfile", "-STA", "-Command", &script])
                .creation_flags(CREATE_NO_WINDOW)
                .status()
                .map_err(|e| CoreError::storage(format!("failed to invoke clipboard helper: {e}")))?;
            if !status.success() {
                return Err(CoreError::storage("failed to copy screenshot to clipboard"));
            }
        }
        Ok(())
    }

    /* ---------------- Historical Logs (logs/ & crash-reports/) ---------------- */

    pub fn list_log_files(&self, instance_id: &str) -> CoreResult<Vec<InstanceLogFile>> {
        let _ = self.get(instance_id)?;
        let game_root = self.paths.instance_game_root(instance_id);
        let mut files = Vec::new();

        for (sub, kind) in [
            ("logs", LogFileKind::Log),
            ("crash-reports", LogFileKind::CrashReport),
        ] {
            let dir = game_root.join(sub);
            if !dir.is_dir() {
                continue;
            }
            for entry in std::fs::read_dir(&dir)?.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let Some(file_name) = entry.file_name().to_str().map(str::to_string) else {
                    continue;
                };
                let lower = file_name.to_ascii_lowercase();
                let compressed = lower.ends_with(".log.gz") || lower.ends_with(".gz");
                if !(lower.ends_with(".log") || lower.ends_with(".txt") || compressed) {
                    continue;
                }
                let meta = entry.metadata()?;
                let modified_at_utc = meta
                    .modified()
                    .map(system_time_to_rfc3339)
                    .unwrap_or_else(|_| Utc::now().to_rfc3339());
                files.push(InstanceLogFile {
                    kind,
                    file_name,
                    size_bytes: meta.len(),
                    modified_at_utc,
                    compressed,
                });
            }
        }

        files.sort_by(|a, b| b.modified_at_utc.cmp(&a.modified_at_utc));
        Ok(files)
    }

    pub fn read_log_file(
        &self,
        instance_id: &str,
        kind: LogFileKind,
        file_name: &str,
        max_bytes: Option<u32>,
    ) -> CoreResult<String> {
        let _ = self.get(instance_id)?;
        let safe = validate_single_segment(file_name, "fileName")?;
        let sub = match kind {
            LogFileKind::Log => "logs",
            LogFileKind::CrashReport => "crash-reports",
        };
        let path: PathBuf = self
            .paths
            .instance_game_root(instance_id)
            .join(sub)
            .join(&safe);
        if !path.is_file() {
            return Err(CoreError::not_found("logFile", safe));
        }

        let cap = max_bytes.unwrap_or(512 * 1024).clamp(4096, 4 * 1024 * 1024) as usize;
        let raw_bytes = std::fs::read(&path)?;
        let text = if safe.to_ascii_lowercase().ends_with(".gz") {
            let decoder = GzDecoder::new(&raw_bytes[..]);
            let mut buf = Vec::new();
            decoder
                .take(cap as u64)
                .read_to_end(&mut buf)
                .map_err(|e| CoreError::storage(format!("failed to decompress log file: {e}")))?;
            String::from_utf8_lossy(&buf).into_owned()
        } else {
            let slice = if raw_bytes.len() > cap {
                &raw_bytes[raw_bytes.len() - cap..]
            } else {
                &raw_bytes[..]
            };
            String::from_utf8_lossy(slice).into_owned()
        };

        Ok(anonymize_log_text(&text))
    }
}

pub(super) fn parse_world_dir(dir: &Path, folder_name: String, supports_quick_play: bool) -> WorldSummary {
    let size_bytes = dir_size_bytes(dir);
    let icon_base64 = std::fs::read(dir.join("icon.png"))
        .ok()
        .filter(|b| !b.is_empty())
        .map(|b| base64::engine::general_purpose::STANDARD.encode(b));

    let level_dat = dir.join("level.dat");
    let parsed = std::fs::read(&level_dat)
        .ok()
        .and_then(|bytes| read_nbt_auto(&bytes).ok())
        .and_then(|root| root.get("Data").and_then(NbtValue::as_compound).cloned());

    let Some(data) = parsed else {
        let fallback_time = std::fs::metadata(dir)
            .and_then(|m| m.modified())
            .ok()
            .map(system_time_to_rfc3339);
        return WorldSummary {
            name: folder_name.clone(),
            folder_name,
            game_mode: WorldGameMode::Unknown,
            hardcore: false,
            allow_commands: false,
            last_played_at_utc: fallback_time,
            minecraft_version: None,
            seed: None,
            size_bytes,
            icon_base64,
            corrupted: true,
            supports_quick_play,
        };
    };

    let name = data
        .get("LevelName")
        .and_then(NbtValue::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| folder_name.clone());

    let game_mode = match data.get("GameType").and_then(NbtValue::as_i32) {
        Some(0) => WorldGameMode::Survival,
        Some(1) => WorldGameMode::Creative,
        Some(2) => WorldGameMode::Adventure,
        Some(3) => WorldGameMode::Spectator,
        _ => WorldGameMode::Unknown,
    };

    let hardcore = data.get("hardcore").and_then(NbtValue::as_i8).unwrap_or(0) != 0;
    let allow_commands = data
        .get("allowCommands")
        .and_then(NbtValue::as_i8)
        .unwrap_or(0)
        != 0;
    let last_played_at_utc = data
        .get("LastPlayed")
        .and_then(NbtValue::as_i64)
        .filter(|&ms| ms > 0)
        .and_then(|ms| Utc.timestamp_millis_opt(ms).single())
        .map(|dt| dt.to_rfc3339());
    let minecraft_version = data
        .get("Version")
        .and_then(NbtValue::as_compound)
        .and_then(|v| v.get("Name"))
        .and_then(NbtValue::as_str)
        .map(str::to_string);
    let seed = data
        .get("WorldGenSettings")
        .and_then(NbtValue::as_compound)
        .and_then(|w| w.get("seed"))
        .and_then(NbtValue::as_i64)
        .or_else(|| data.get("RandomSeed").and_then(NbtValue::as_i64))
        .map(|s| s.to_string());

    WorldSummary {
        folder_name,
        name,
        game_mode,
        hardcore,
        allow_commands,
        last_played_at_utc,
        minecraft_version,
        seed,
        size_bytes,
        icon_base64,
        corrupted: false,
        supports_quick_play,
    }
}

fn open_in_shell(path: &Path) -> CoreResult<()> {
    #[cfg(windows)]
    {
        std::process::Command::new("explorer")
            .arg(path)
            .spawn()
            .map_err(|err| CoreError::storage(format!("failed to open Explorer: {err}")))?;
    }
    #[cfg(not(windows))]
    {
        let _ = path;
    }
    Ok(())
}

fn sanitize_world_folder_fallback(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "ImportedWorld".to_string()
    } else {
        trimmed.to_string()
    }
}

fn zip_world_with_root<W: Write + std::io::Seek>(
    base: &Path,
    current: &Path,
    root_folder: &str,
    zip: &mut zip::ZipWriter<W>,
) -> CoreResult<u32> {
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut count = 0u32;
    for entry in std::fs::read_dir(current)?.flatten() {
        let path = entry.path();
        let Ok(rel) = path.strip_prefix(base) else {
            continue;
        };
        let rel_slash = rel.to_string_lossy().replace('\\', "/");
        if path.is_dir() {
            count = count.saturating_add(zip_world_with_root(base, &path, root_folder, zip)?);
        } else if path.is_file() {
            if rel_slash.eq_ignore_ascii_case("session.lock")
                || rel_slash.to_ascii_lowercase().ends_with("/session.lock")
            {
                continue;
            }
            let zip_name = format!("{root_folder}/{rel_slash}");
            zip.start_file(&zip_name, opts).map_err(|e| {
                CoreError::storage(format!("failed adding '{zip_name}' to world export zip: {e}"))
            })?;
            let mut f = File::open(&path)?;
            std::io::copy(&mut f, zip)?;
            count = count.saturating_add(1);
        }
    }
    Ok(count)
}

fn apply_server_input_to_compound(
    map: &mut BTreeMap<String, NbtValue>,
    name: &str,
    ip: &str,
    policy: ServerResourcePackPolicy,
) {
    map.insert("name".to_string(), NbtValue::String(name.to_string()));
    map.insert("ip".to_string(), NbtValue::String(ip.to_string()));
    match policy {
        ServerResourcePackPolicy::Enabled => {
            map.insert("acceptTextures".to_string(), NbtValue::Byte(1));
        }
        ServerResourcePackPolicy::Disabled => {
            map.insert("acceptTextures".to_string(), NbtValue::Byte(0));
        }
        ServerResourcePackPolicy::Prompt => {
            map.remove("acceptTextures");
        }
    }
}
