use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use base64::Engine;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use specta::Type;
use tokio_util::sync::CancellationToken;
use ulid::Ulid;

use crate::content::{
    ApiModVersion, ContentKind, ContentService, ModUpdateStatus, ModVersionSummary, ReleaseChannel,
    ShaderLoaderFilter, api_version_to_summary, disabled_path_for, is_version_type_allowed,
    pick_primary_file, sanitize_filename,
};
use crate::error::{CoreError, CoreResult};
use crate::instance::assets::{dir_size_bytes, validate_single_segment};
use crate::launch::{TaskProgressEvent, TaskState};
use crate::net::{ExpectedChecksum, HashAlgorithm, compute_file_hash};
use crate::storage::ContentIndexRecord;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LocalPackItem {
    pub instance_id: String,
    pub kind: ContentKind,
    pub file_name: String,
    pub name: String,
    pub description: Option<String>,
    pub pack_format: Option<i32>,
    pub icon_base64: Option<String>,
    #[specta(type = f64)]
    pub size_bytes: u64,
    pub is_directory: bool,
    pub enabled: bool,
    #[serde(default)]
    pub provider: Option<String>,
    pub project_id: Option<String>,
    pub version_id: Option<String>,
    pub version: Option<String>,
    pub modified_at_utc: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LocalPackVersionsResponse {
    pub recognized: bool,
    pub pack_item: LocalPackItem,
    pub versions: Vec<ModVersionSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PackUpdateItem {
    pub file_name: String,
    pub name: String,
    pub enabled: bool,
    pub project_id: Option<String>,
    pub current_version_id: Option<String>,
    pub current_version: Option<String>,
    pub status: ModUpdateStatus,
    pub latest_version: Option<ModVersionSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PackUpdateCheckResponse {
    pub instance_id: String,
    pub kind: ContentKind,
    pub channel: ReleaseChannel,
    pub checked_count: u32,
    pub updates_available_count: u32,
    pub unrecognized_count: u32,
    pub items: Vec<PackUpdateItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PackUpdateApplyInput {
    pub file_name: String,
    pub title: String,
    pub project_id: String,
    pub target_version_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SwitchPackVersionResult {
    pub pack_item: LocalPackItem,
    pub previous_file_name: String,
    pub shader_config_preserved: bool,
}

fn ensure_pack_kind(kind: ContentKind) -> CoreResult<()> {
    if !matches!(kind, ContentKind::Resourcepack | ContentKind::Shader) {
        return Err(CoreError::validation(
            Some("kind".to_string()),
            "pack updates and version switching only apply to resourcepack or shader",
        ));
    }
    Ok(())
}

/// Preserves `<shader>.txt` settings when a shader pack changes filename during an update or version switch.
/// Always migrates `<old_base>.txt` -> `<new_base>.txt` (overwriting any stale `<new_base>.txt` to keep
/// the user's latest settings). Returns `true` if a `.txt` config existed and was preserved.
pub(crate) fn preserve_shader_config(
    dir: &Path,
    old_base_file: &str,
    new_base_file: &str,
) -> CoreResult<bool> {
    let old_cfg = dir.join(format!("{old_base_file}.txt"));
    if !old_cfg.is_file() {
        return Ok(false);
    }
    if old_base_file.eq_ignore_ascii_case(new_base_file) {
        return Ok(true);
    }
    let new_cfg = dir.join(format!("{new_base_file}.txt"));
    let bytes = std::fs::read(&old_cfg)?;
    crate::storage::write_bytes_atomic(&new_cfg, &bytes)?;
    let _ = std::fs::remove_file(&old_cfg);
    Ok(true)
}

impl ContentService {
    pub fn list_local_packs(
        &self,
        instance_id: &str,
        kind: ContentKind,
    ) -> CoreResult<Vec<LocalPackItem>> {
        if kind == ContentKind::Mod {
            return Err(CoreError::validation(
                Some("kind".to_string()),
                "use content_list_installed_mods for mods",
            ));
        }
        let _ = self.instances.get(instance_id)?;
        let dir = self.paths.instance_game_root(instance_id).join(kind.subdir());
        if !dir.is_dir() {
            return Ok(Vec::new());
        }

        let indexed = self.db.list_content(instance_id, kind.as_db_str())?;
        let mut by_file: HashMap<String, crate::storage::ContentIndexRecord> = HashMap::new();
        for rec in indexed {
            by_file.insert(rec.filename.to_ascii_lowercase(), rec);
        }

        let mut by_key: HashMap<String, LocalPackItem> = HashMap::new();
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

            let (description, pack_format, icon_base64) = if kind == ContentKind::Resourcepack {
                inspect_resourcepack_meta(&path, is_dir)
            } else {
                (None, None, None)
            };

            let rec = by_file.get(&key);
            let display_name = rec
                .map(|r| r.name.clone())
                .unwrap_or_else(|| strip_zip_ext(base_name));

            by_key.insert(
                key,
                LocalPackItem {
                    instance_id: instance_id.to_string(),
                    kind,
                    file_name: base_name.to_string(),
                    name: display_name,
                    description,
                    pack_format,
                    icon_base64,
                    size_bytes,
                    is_directory: is_dir,
                    enabled,
                    provider: rec.map(|r| r.provider.clone()).filter(|p| !p.is_empty()),
                    project_id: rec.and_then(|r| r.project_id.clone()),
                    version_id: rec.and_then(|r| r.version_id.clone()),
                    version: rec.and_then(|r| r.version.clone()),
                    modified_at_utc,
                },
            );
        }

        let mut items: Vec<LocalPackItem> = by_key.into_values().collect();
        items.sort_by_key(|a| a.name.to_lowercase());
        Ok(items)
    }

    pub fn toggle_local_pack(
        &self,
        instance_id: &str,
        kind: ContentKind,
        file_name: &str,
        enabled: bool,
    ) -> CoreResult<LocalPackItem> {
        if kind == ContentKind::Mod {
            return Err(CoreError::validation(
                Some("kind".to_string()),
                "use content_toggle_mod for mods",
            ));
        }
        let _ = self.instances.get(instance_id)?;
        let safe = validate_single_segment(file_name, "fileName")?;
        let base = safe
            .strip_suffix(".disabled")
            .unwrap_or(&safe)
            .to_string();
        let dir = self.paths.instance_game_root(instance_id).join(kind.subdir());
        let enabled_path = dir.join(&base);
        let disabled_path = dir.join(format!("{base}.disabled"));

        if enabled {
            if disabled_path.exists() {
                crate::storage::atomic::rename_with_retry(&disabled_path, &enabled_path)?;
            } else if !enabled_path.exists() {
                return Err(CoreError::not_found(kind.as_db_str(), base));
            }
        } else if enabled_path.exists() {
            crate::storage::atomic::rename_with_retry(&enabled_path, &disabled_path)?;
        } else if !disabled_path.exists() {
            return Err(CoreError::not_found(kind.as_db_str(), base));
        }

        // Keep SQLite content_index in sync if this pack came from Modrinth.
        if let Ok(records) = self.db.list_content(instance_id, kind.as_db_str())
            && let Some(mut rec) = records
                .into_iter()
                .find(|r| r.filename.eq_ignore_ascii_case(&base))
        {
            rec.enabled = enabled;
            let _ = self.db.upsert_content(&rec);
        }

        self.list_local_packs(instance_id, kind)?
            .into_iter()
            .find(|p| p.file_name.eq_ignore_ascii_case(&base))
            .ok_or_else(|| CoreError::not_found(kind.as_db_str(), base))
    }

    pub fn remove_local_pack(
        &self,
        instance_id: &str,
        kind: ContentKind,
        file_name: &str,
        move_to_trash: bool,
    ) -> CoreResult<()> {
        if kind == ContentKind::Mod {
            return Err(CoreError::validation(
                Some("kind".to_string()),
                "use content_remove_mod for mods",
            ));
        }
        let _ = self.instances.get(instance_id)?;
        let safe = validate_single_segment(file_name, "fileName")?;
        let base = safe.strip_suffix(".disabled").unwrap_or(&safe);
        let dir = self.paths.instance_game_root(instance_id).join(kind.subdir());
        let enabled_path = dir.join(base);
        let disabled_path = dir.join(format!("{base}.disabled"));

        let target = if enabled_path.exists() {
            enabled_path
        } else if disabled_path.exists() {
            disabled_path
        } else {
            return Err(CoreError::not_found(kind.as_db_str(), base));
        };

        if move_to_trash {
            trash::delete(&target).map_err(|err| {
                CoreError::storage(format!("failed to move pack to recycle bin: {err}"))
            })?;
        } else if target.is_dir() {
            std::fs::remove_dir_all(&target)?;
        } else {
            std::fs::remove_file(&target)?;
        }

        if let Ok(records) = self.db.list_content(instance_id, kind.as_db_str()) {
            for rec in records {
                if rec.filename.eq_ignore_ascii_case(base) {
                    let _ = self.db.delete_content(instance_id, &rec.id);
                }
            }
        }

        Ok(())
    }

    pub fn import_local_pack(
        &self,
        instance_id: &str,
        kind: ContentKind,
        source_path: &Path,
    ) -> CoreResult<LocalPackItem> {
        if kind == ContentKind::Mod {
            return Err(CoreError::validation(
                Some("kind".to_string()),
                "import_local_pack supports resourcepack and shader",
            ));
        }
        let _ = self.instances.get(instance_id)?;
        if !source_path.is_file() {
            return Err(CoreError::not_found(
                "file",
                source_path.to_string_lossy().into_owned(),
            ));
        }
        let raw_name = source_path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| CoreError::validation(Some("sourcePath".to_string()), "invalid filename"))?;
        let safe = validate_single_segment(raw_name, "sourcePath")?;
        if !safe.to_ascii_lowercase().ends_with(".zip") {
            return Err(CoreError::validation(
                Some("sourcePath".to_string()),
                "pack file must be a .zip archive",
            ));
        }
        let dir = self.paths.instance_game_root(instance_id).join(kind.subdir());
        std::fs::create_dir_all(&dir)?;
        let dst = dir.join(&safe);
        std::fs::copy(source_path, &dst)?;

        self.list_local_packs(instance_id, kind)?
            .into_iter()
            .find(|p| p.file_name.eq_ignore_ascii_case(&safe))
            .ok_or_else(|| CoreError::not_found(kind.as_db_str(), safe))
    }

    pub fn open_content_folder(&self, instance_id: &str, kind: ContentKind) -> CoreResult<()> {
        let _ = self.instances.get(instance_id)?;
        let dir = self.paths.instance_game_root(instance_id).join(kind.subdir());
        std::fs::create_dir_all(&dir)?;
        #[cfg(windows)]
        {
            std::process::Command::new("explorer")
                .arg(&dir)
                .spawn()
                .map_err(|err| CoreError::storage(format!("failed to open Explorer: {err}")))?;
        }
        Ok(())
    }

    /// Lists compatible Modrinth versions (with changelog) for an installed resource pack or shader pack.
    /// For manually-added `.zip` packs without a stored `projectId`, resolves identity via `POST /v2/version_files` (SHA-512)
    /// and persists the link in SQLite.
    pub async fn list_local_pack_versions(
        &self,
        instance_id: &str,
        kind: ContentKind,
        file_name: &str,
        cancel: &CancellationToken,
    ) -> CoreResult<LocalPackVersionsResponse> {
        ensure_pack_kind(kind)?;
        let instance = self.instances.get(instance_id)?;
        let base = validate_single_segment(file_name, "fileName")?;
        let dir = self.paths.instance_game_root(instance_id).join(kind.subdir());
        let active_path = dir.join(&base);
        let disabled_path = disabled_path_for(&active_path);
        let disk_path = if active_path.is_file() {
            active_path
        } else if disabled_path.is_file() {
            disabled_path
        } else {
            return Err(CoreError::not_found(kind.as_db_str(), base));
        };

        let mut pack_item = self
            .list_local_packs(instance_id, kind)?
            .into_iter()
            .find(|p| p.file_name.eq_ignore_ascii_case(&base))
            .ok_or_else(|| CoreError::not_found(kind.as_db_str(), &base))?;

        let mut project_id = pack_item.project_id.clone();
        if project_id.is_none() {
            let sha512 = compute_file_hash(&disk_path, HashAlgorithm::Sha512)?;
            let url = format!("{}/version_files", self.modrinth_base_url);
            let payload = serde_json::json!({
                "hashes": [sha512],
                "algorithm": "sha512",
            });
            if let Ok(resolved) = self
                .net
                .post_json::<_, HashMap<String, ApiModVersion>>(&url, &payload, cancel)
                .await
                && let Some(ver) = resolved.get(&sha512)
            {
                project_id = Some(ver.project_id.clone());
                let existing = self.db.list_content(instance_id, kind.as_db_str())?;
                let id = existing
                    .into_iter()
                    .find(|r| r.filename.eq_ignore_ascii_case(&base))
                    .map(|r| r.id)
                    .unwrap_or_else(|| Ulid::new().to_string());
                let rec = ContentIndexRecord {
                    id,
                    instance_id: instance_id.to_string(),
                    kind: kind.as_db_str().to_string(),
                    provider: "modrinth".to_string(),
                    project_id: Some(ver.project_id.clone()),
                    version_id: Some(ver.id.clone()),
                    name: ver.name.clone(),
                    version: Some(ver.version_number.clone()),
                    filename: base.clone(),
                    sha512,
                    enabled: pack_item.enabled,
                    installed_at: Utc::now().to_rfc3339(),
                };
                self.db.upsert_content(&rec)?;
                pack_item.project_id = Some(ver.project_id.clone());
                pack_item.version_id = Some(ver.id.clone());
                pack_item.version = Some(ver.version_number.clone());
            }
        }

        let Some(pid) = project_id else {
            return Ok(LocalPackVersionsResponse {
                recognized: false,
                pack_item,
                versions: Vec::new(),
            });
        };

        let raw_versions = self
            .fetch_api_project_versions_with_options(
                &pid,
                &instance.minecraft_version,
                instance.loader,
                kind,
                true,
                cancel,
            )
            .await?;
        let versions = raw_versions
            .into_iter()
            .filter_map(api_version_to_summary)
            .collect();

        Ok(LocalPackVersionsResponse {
            recognized: true,
            pack_item,
            versions,
        })
    }

    /// Checks Modrinth for updates to installed `.zip` resource packs or shader packs (including `.disabled`),
    /// resolving manual packs via SHA-512, respecting `channel` (default `Release`), and optionally filtering
    /// shader updates by `shader_loader` (`iris` | `optifine`).
    pub async fn check_pack_updates(
        &self,
        instance_id: &str,
        kind: ContentKind,
        file_names: Option<&[String]>,
        channel: Option<ReleaseChannel>,
        shader_loader: Option<ShaderLoaderFilter>,
        cancel: &CancellationToken,
    ) -> CoreResult<PackUpdateCheckResponse> {
        ensure_pack_kind(kind)?;
        let instance = self.instances.get(instance_id)?;
        let channel = channel.unwrap_or(ReleaseChannel::Release);
        let dir = self.paths.instance_game_root(instance_id).join(kind.subdir());
        let all_packs = self.list_local_packs(instance_id, kind)?;

        let filter_set: Option<Vec<String>> = file_names.map(|list| {
            list.iter()
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .collect()
        });

        let selected: Vec<LocalPackItem> = all_packs
            .into_iter()
            .filter(|p| {
                if let Some(ref wanted) = filter_set {
                    wanted.contains(&p.file_name.to_ascii_lowercase())
                } else {
                    true
                }
            })
            .collect();

        let mut sha_by_file: HashMap<String, String> = HashMap::new();
        let mut hashes: Vec<String> = Vec::new();
        for pack in &selected {
            if pack.is_directory {
                continue;
            }
            let active_path = dir.join(&pack.file_name);
            let disk_path = if pack.enabled && active_path.is_file() {
                active_path
            } else {
                disabled_path_for(&active_path)
            };
            if let Ok(h) = compute_file_hash(&disk_path, HashAlgorithm::Sha512) {
                sha_by_file.insert(pack.file_name.to_ascii_lowercase(), h.clone());
                hashes.push(h);
            }
        }
        hashes.sort();
        hashes.dedup();

        // 1. Identify current versions by SHA-512 via POST /v2/version_files
        let mut current_by_hash: HashMap<String, ApiModVersion> = HashMap::new();
        for chunk in hashes.chunks(100) {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            let url = format!("{}/version_files", self.modrinth_base_url);
            let payload = serde_json::json!({
                "hashes": chunk,
                "algorithm": "sha512",
            });
            if let Ok(map) = self
                .net
                .post_json::<_, HashMap<String, ApiModVersion>>(&url, &payload, cancel)
                .await
            {
                for (h, v) in map {
                    current_by_hash.insert(h.to_ascii_lowercase(), v);
                }
            }
        }

        // 2. Query batch updates via POST /v2/version_files/update
        let loaders: Vec<&str> = match kind {
            ContentKind::Resourcepack => vec!["minecraft"],
            ContentKind::Shader => match shader_loader {
                Some(sl) => vec![sl.as_api_str()],
                None => vec!["iris", "optifine"],
            },
            _ => Vec::new(),
        };
        let version_types: Vec<&str> = match channel {
            ReleaseChannel::Release => vec!["release"],
            ReleaseChannel::Beta => vec!["release", "beta"],
            ReleaseChannel::Alpha => vec!["release", "beta", "alpha"],
        };

        let mut latest_by_hash: HashMap<String, ApiModVersion> = HashMap::new();
        for chunk in hashes.chunks(100) {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            let url = format!("{}/version_files/update", self.modrinth_base_url);
            let payload = serde_json::json!({
                "hashes": chunk,
                "algorithm": "sha512",
                "loaders": loaders,
                "game_versions": [instance.minecraft_version.as_str()],
                "version_types": version_types,
            });
            if let Ok(map) = self
                .net
                .post_json::<_, HashMap<String, ApiModVersion>>(&url, &payload, cancel)
                .await
            {
                for (h, v) in map {
                    latest_by_hash.insert(h.to_ascii_lowercase(), v);
                }
            }
        }

        let mut items = Vec::with_capacity(selected.len());
        let mut updates_available_count = 0u32;
        let mut unrecognized_count = 0u32;

        for pack in selected {
            let hash_opt = sha_by_file.get(&pack.file_name.to_ascii_lowercase());
            let cur_ver = hash_opt.and_then(|h| current_by_hash.get(h));
            let latest_ver = hash_opt.and_then(|h| latest_by_hash.get(h));

            let project_id = pack
                .project_id
                .clone()
                .or_else(|| cur_ver.map(|v| v.project_id.clone()));
            let current_version_id = pack
                .version_id
                .clone()
                .or_else(|| cur_ver.map(|v| v.id.clone()));
            let current_version = pack
                .version
                .clone()
                .or_else(|| cur_ver.map(|v| v.version_number.clone()));

            if project_id.is_none() && cur_ver.is_none() {
                unrecognized_count += 1;
                items.push(PackUpdateItem {
                    file_name: pack.file_name,
                    name: pack.name,
                    enabled: pack.enabled,
                    project_id: None,
                    current_version_id: None,
                    current_version: None,
                    status: ModUpdateStatus::Unrecognized,
                    latest_version: None,
                });
                continue;
            }

            let candidate = latest_ver
                .filter(|lv| is_version_type_allowed(&lv.version_type, channel))
                .filter(|lv| current_version_id.as_deref() != Some(lv.id.as_str()))
                .filter(|lv| {
                    let cur_hash = hash_opt.map(String::as_str);
                    let new_hash = pick_primary_file(&lv.files)
                        .and_then(|f| f.hashes.get("sha512"))
                        .map(String::as_str);
                    cur_hash != new_hash
                });

            if let Some(lv) = candidate {
                updates_available_count += 1;
                items.push(PackUpdateItem {
                    file_name: pack.file_name,
                    name: pack.name,
                    enabled: pack.enabled,
                    project_id,
                    current_version_id,
                    current_version,
                    status: ModUpdateStatus::UpdateAvailable,
                    latest_version: api_version_to_summary(lv.clone()),
                });
            } else {
                items.push(PackUpdateItem {
                    file_name: pack.file_name,
                    name: pack.name,
                    enabled: pack.enabled,
                    project_id,
                    current_version_id,
                    current_version,
                    status: ModUpdateStatus::UpToDate,
                    latest_version: None,
                });
            }
        }

        Ok(PackUpdateCheckResponse {
            instance_id: instance_id.to_string(),
            kind,
            channel,
            checked_count: items.len() as u32,
            updates_available_count,
            unrecognized_count,
            items,
        })
    }

    /// Switches an installed resource pack or shader pack to `target_version_id` (upgrade or downgrade),
    /// validating SHA-512 before removing the previous `.zip`, preserving `.disabled` state, and
    /// migrating `<oldShader>.txt` -> `<newShader>.txt` automatically for shader packs.
    #[allow(clippy::too_many_arguments)]
    pub async fn switch_pack_version<F>(
        &self,
        instance_id: &str,
        kind: ContentKind,
        file_name: &str,
        target_version_id: &str,
        task_id: &str,
        mut on_progress: F,
        cancel: &CancellationToken,
    ) -> CoreResult<SwitchPackVersionResult>
    where
        F: FnMut(TaskProgressEvent) + Send,
    {
        ensure_pack_kind(kind)?;
        self.ensure_instance_not_running(instance_id, "switch pack version")?;
        let _ = self.instances.get(instance_id)?;
        let old_base = validate_single_segment(file_name, "fileName")?;
        let dir = self.paths.instance_game_root(instance_id).join(kind.subdir());
        std::fs::create_dir_all(&dir)?;

        let old_active = dir.join(&old_base);
        let old_disabled = disabled_path_for(&old_active);
        let (was_enabled, old_disk_path) = if old_active.is_file() {
            (true, old_active)
        } else if old_disabled.is_file() {
            (false, old_disabled)
        } else {
            return Err(CoreError::not_found(kind.as_db_str(), old_base));
        };

        on_progress(TaskProgressEvent {
            task_id: task_id.to_string(),
            kind: "pack_switch".to_string(),
            step: "dependencies".to_string(),
            current: 0,
            total: 100,
            bytes_per_sec: None,
            message: format!("Buscando versao {target_version_id} no Modrinth..."),
            state: TaskState::Running,
        });

        let target_ver = self.fetch_api_version_cached(target_version_id, cancel).await?;
        let file = pick_primary_file(&target_ver.files)
            .ok_or_else(|| CoreError::not_found("modrinth_pack_file", &target_ver.id))?;
        let new_base = sanitize_filename(&file.filename)?;

        let final_disk_path = if was_enabled {
            dir.join(&new_base)
        } else {
            disabled_path_for(&dir.join(&new_base))
        };

        on_progress(TaskProgressEvent {
            task_id: task_id.to_string(),
            kind: "pack_switch".to_string(),
            step: "download".to_string(),
            current: 0,
            total: 1,
            bytes_per_sec: None,
            message: format!("Baixando {new_base}..."),
            state: TaskState::Running,
        });

        let expected = file.hashes.get("sha512").map(|h| ExpectedChecksum {
            algorithm: HashAlgorithm::Sha512,
            hex_digest: h.clone(),
        });

        // Download to a temporary staging file first so old pack stays untouched on failure.
        let staging_path = crate::storage::atomic::temp_path_for(&final_disk_path);
        let dl_res = self
            .net
            .download_cached(
                &file.url,
                &staging_path,
                expected.as_ref(),
                false,
                false,
                cancel,
                None,
            )
            .await;
        if let Err(err) = dl_res {
            let _ = std::fs::remove_file(&staging_path);
            return Err(err);
        }

        let sha512 = match file.hashes.get("sha512") {
            Some(h) if !h.is_empty() => h.clone(),
            _ => compute_file_hash(&staging_path, HashAlgorithm::Sha512)?,
        };

        // Commit new file atomically, then remove old file if filename changed.
        crate::storage::atomic::rename_with_retry(&staging_path, &final_disk_path).map_err(
            |err| {
                let _ = std::fs::remove_file(&staging_path);
                CoreError::storage(format!("failed to commit updated pack '{new_base}': {err}"))
            },
        )?;
        if !old_disk_path.eq(&final_disk_path) && old_disk_path.exists() {
            let _ = std::fs::remove_file(&old_disk_path);
        }

        // Preserve `<shader>.txt` settings when updating/switching shader packs.
        let shader_config_preserved = if kind == ContentKind::Shader {
            preserve_shader_config(&dir, &old_base, &new_base)?
        } else {
            false
        };

        // Update SQLite record preserving id and enabled state.
        let existing = self.db.list_content(instance_id, kind.as_db_str())?;
        let record_id = existing
            .into_iter()
            .find(|r| {
                r.filename.eq_ignore_ascii_case(&old_base)
                    || r.project_id.as_deref() == Some(target_ver.project_id.as_str())
            })
            .map(|r| r.id)
            .unwrap_or_else(|| Ulid::new().to_string());

        let rec = ContentIndexRecord {
            id: record_id,
            instance_id: instance_id.to_string(),
            kind: kind.as_db_str().to_string(),
            provider: "modrinth".to_string(),
            project_id: Some(target_ver.project_id.clone()),
            version_id: Some(target_ver.id.clone()),
            name: target_ver.name.clone(),
            version: Some(target_ver.version_number.clone()),
            filename: new_base.clone(),
            sha512,
            enabled: was_enabled,
            installed_at: Utc::now().to_rfc3339(),
        };
        self.db.upsert_content(&rec)?;

        on_progress(TaskProgressEvent {
            task_id: task_id.to_string(),
            kind: "pack_switch".to_string(),
            step: "done".to_string(),
            current: 1,
            total: 1,
            bytes_per_sec: None,
            message: format!("Versao atualizada para {new_base}."),
            state: TaskState::Succeeded,
        });

        let pack_item = self
            .list_local_packs(instance_id, kind)?
            .into_iter()
            .find(|p| p.file_name.eq_ignore_ascii_case(&new_base))
            .ok_or_else(|| CoreError::storage("updated pack not visible in folder"))?;

        Ok(SwitchPackVersionResult {
            pack_item,
            previous_file_name: old_base,
            shader_config_preserved,
        })
    }
}

fn strip_zip_ext(name: &str) -> String {
    if name.to_ascii_lowercase().ends_with(".zip") {
        name[..name.len() - 4].to_string()
    } else {
        name.to_string()
    }
}

fn inspect_resourcepack_meta(path: &Path, is_dir: bool) -> (Option<String>, Option<i32>, Option<String>) {
    let (mcmeta_bytes, icon_bytes) = if is_dir {
        (
            std::fs::read(path.join("pack.mcmeta")).ok(),
            std::fs::read(path.join("pack.png")).ok(),
        )
    } else {
        let Ok(file) = File::open(path) else {
            return (None, None, None);
        };
        let Ok(mut archive) = zip::ZipArchive::new(file) else {
            return (None, None, None);
        };
        let mcmeta = archive.by_name("pack.mcmeta").ok().and_then(|f| {
            let mut buf = Vec::new();
            f.take(64 * 1024).read_to_end(&mut buf).ok()?;
            Some(buf)
        });
        const MAX_ICON_BYTES: u64 = 4 * 1024 * 1024;
        let icon = archive.by_name("pack.png").ok().and_then(|mut f| {
            if f.size() == 0 || f.size() > MAX_ICON_BYTES {
                return None;
            }
            let mut buf = Vec::with_capacity(f.size() as usize);
            f.read_to_end(&mut buf).ok()?;
            Some(buf)
        });
        (mcmeta, icon)
    };

    let (description, pack_format) = mcmeta_bytes
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .map(|val| {
            let pack = val.get("pack");
            let fmt = pack
                .and_then(|p| p.get("pack_format"))
                .and_then(|v| v.as_i64())
                .map(|n| n as i32);
            let desc = pack.and_then(|p| p.get("description")).and_then(extract_mc_text);
            (desc, fmt)
        })
        .unwrap_or((None, None));

    let icon_base64 = icon_bytes
        .filter(|b| !b.is_empty())
        .map(|b| base64::engine::general_purpose::STANDARD.encode(b));

    (description, pack_format, icon_base64)
}

fn extract_mc_text(v: &serde_json::Value) -> Option<String> {
    if let Some(s) = v.as_str() {
        return Some(strip_mc_formatting(s));
    }
    if let Some(obj) = v.as_object() {
        let mut out = String::new();
        if let Some(t) = obj.get("text").and_then(|x| x.as_str()) {
            out.push_str(t);
        }
        if let Some(extra) = obj.get("extra").and_then(|x| x.as_array()) {
            for item in extra {
                if let Some(part) = extract_mc_text(item) {
                    out.push_str(&part);
                }
            }
        }
        let cleaned = strip_mc_formatting(&out);
        if !cleaned.is_empty() {
            return Some(cleaned);
        }
    }
    None
}

fn strip_mc_formatting(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            let _ = chars.next();
            continue;
        }
        out.push(c);
    }
    out.trim().to_string()
}
