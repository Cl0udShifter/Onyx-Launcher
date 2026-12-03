pub mod assets;
pub mod backups;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{TimeZone, Utc};
use serde::{Deserialize, Serialize};
use specta::Type;
use tokio_util::sync::CancellationToken;
use ulid::Ulid;

use crate::error::{CoreError, CoreResult};
use crate::java::JavaInstallation;
use crate::launch::{TaskProgressEvent, TaskState};
use crate::meta::{ComponentSpec, LoaderKind, UID_MINECRAFT};
use crate::storage::{
    DataPaths, Database, GlobalSettings, MemorySettings, WindowSettings, read_json_optional,
    write_json_atomic,
};

pub use assets::{
    InstanceLogFile, LogFileKind, SavedServer, SavedServerInput, ScreenshotEntry,
    ServerResourcePackPolicy, WorldBackupResult, WorldExportResult, WorldGameMode,
    WorldImportResult, WorldSummary,
};
pub use backups::{
    CreateInstanceBackupInput, InstanceBackupEntry, InstanceBackupReason, InstanceRestoreMode,
    PruneBackupsResult, RestoreInstanceBackupInput, RestoreInstanceBackupResult, WorldBackupEntry,
    WorldRestoreInput, WorldRestoreMode, WorldRestoreResult,
};

pub const INSTANCE_SCHEMA_VERSION: u32 = 1;
pub const DEFAULT_INSTANCE_ICON_KEY: &str = "blocks";
pub const INSTANCE_ICON_KEYS: &[&str] = &[
    "blocks",
    "pickaxe",
    "sword",
    "compass",
    "map",
    "flame",
    "wand",
    "gear",
    "cpu",
    "trees",
    "castle",
    "tent",
    "skull",
    "crown",
    "flask",
    "book",
    "hammer",
    "rocket",
    "gamepad",
    "server",
    "leaf",
    "sparkles",
    "anchor",
    "mountain",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MemoryOverride {
    pub min_mb: u32,
    pub max_mb: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WindowOverride {
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InstanceOverrides {
    pub memory: Option<MemoryOverride>,
    pub window: Option<WindowOverride>,
    pub java_path: Option<String>,
    pub ignore_java_compatibility: Option<bool>,
    pub jvm_args: Option<Vec<String>>,
    pub env: Option<HashMap<String, String>>,
    pub pre_launch_command: Option<String>,
    pub post_exit_command: Option<String>,
    pub account_id: Option<String>,
    #[serde(default)]
    pub global_data_packs_enabled: Option<bool>,
    #[serde(default)]
    pub global_data_packs_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ManagedPackMetadata {
    pub provider: String,
    pub project_id: Option<String>,
    pub version_id: Option<String>,
    pub name: String,
    pub version_number: String,
    pub summary: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InstanceManifest {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub icon_key: String,
    pub notes: String,
    pub group_id: Option<String>,
    pub minecraft_version: String,
    pub loader: LoaderKind,
    pub loader_version: Option<String>,
    pub components: Vec<ComponentSpec>,
    pub overrides: InstanceOverrides,
    pub created_at_utc: String,
    pub last_launched_at_utc: Option<String>,
    #[specta(type = f64)]
    pub total_playtime_secs: u64,
    #[serde(default)]
    pub managed_pack: Option<ManagedPackMetadata>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum InstanceRunState {
    Idle,
    Preparing,
    Running,
    Stopping,
    Crashed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InstanceSummary {
    pub id: String,
    pub name: String,
    pub icon_key: String,
    pub group_id: Option<String>,
    pub minecraft_version: String,
    pub loader: LoaderKind,
    pub loader_version: Option<String>,
    pub last_launched_at_utc: Option<String>,
    #[specta(type = f64)]
    pub total_playtime_secs: u64,
    pub run_state: InstanceRunState,
    #[serde(default)]
    pub managed_pack: Option<ManagedPackMetadata>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InstanceGroup {
    pub id: String,
    pub name: String,
    pub collapsed: bool,
    pub order: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CreateInstanceInput {
    pub name: String,
    pub minecraft_version: String,
    pub loader: LoaderKind,
    pub loader_version: Option<String>,
    pub icon_key: Option<String>,
    pub group_id: Option<String>,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInstanceInput {
    pub name: Option<String>,
    pub icon_key: Option<String>,
    pub notes: Option<String>,
    pub group_id: Option<Option<String>>,
    pub minecraft_version: Option<String>,
    pub loader: Option<LoaderKind>,
    pub loader_version: Option<Option<String>>,
    pub overrides: Option<InstanceOverrides>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CloneInstanceInput {
    pub name: Option<String>,
    pub group_id: Option<Option<String>>,
    pub icon_key: Option<String>,
    #[serde(default = "default_true")]
    pub include_mods: bool,
    #[serde(default = "default_true")]
    pub include_config: bool,
    #[serde(default = "default_true")]
    pub include_saves: bool,
    #[serde(default = "default_true")]
    pub include_resourcepacks: bool,
    #[serde(default = "default_true")]
    pub include_shaderpacks: bool,
    #[serde(default = "default_true")]
    pub include_datapacks: bool,
    #[serde(default = "default_true")]
    pub include_options_txt: bool,
    #[serde(default = "default_true")]
    pub include_servers_dat: bool,
    #[serde(default = "default_true")]
    pub include_screenshots: bool,
}

impl Default for CloneInstanceInput {
    fn default() -> Self {
        Self {
            name: None,
            group_id: None,
            icon_key: None,
            include_mods: true,
            include_config: true,
            include_saves: true,
            include_resourcepacks: true,
            include_shaderpacks: true,
            include_datapacks: true,
            include_options_txt: true,
            include_servers_dat: true,
            include_screenshots: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CloneInstanceResult {
    pub manifest: InstanceManifest,
    pub files_copied: u32,
    #[specta(type = f64)]
    pub total_bytes_copied: u64,
    pub skipped_locked_files: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InstanceContentCounts {
    pub mods_enabled: u32,
    pub mods_total: u32,
    pub worlds_count: u32,
    pub servers_count: u32,
    pub resourcepacks_count: u32,
    pub shaderpacks_count: u32,
    pub screenshots_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlaytimeSessionDto {
    pub id: String,
    pub started_at_utc: String,
    pub ended_at_utc: String,
    #[specta(type = f64)]
    pub duration_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InstanceOverview {
    pub manifest: InstanceManifest,
    pub run_state: InstanceRunState,
    pub counts: InstanceContentCounts,
    #[specta(type = f64)]
    pub disk_usage_bytes: u64,
    pub recent_sessions: Vec<PlaytimeSessionDto>,
    pub effective_memory: MemoryOverride,
    pub memory_is_override: bool,
    pub effective_java: Option<JavaInstallation>,
    pub java_is_override: bool,
    pub supports_quick_play: bool,
}

/// Returns true if the Minecraft version supports native `--quickPlaySingleplayer` / `--quickPlayMultiplayer` (1.20+ / 23w14a+).
pub fn supports_quick_play(mc_version: &str) -> bool {
    let v = mc_version.trim();
    let parts: Vec<&str> = v.split('.').collect();
    if parts.len() >= 2
        && let (Ok(major), Ok(minor)) = (parts[0].parse::<u32>(), parts[1].parse::<u32>())
    {
        return major > 1 || (major == 1 && minor >= 20);
    }
    if let Some((yr_s, rest)) = v.split_once('w')
        && let Ok(yr) = yr_s.parse::<u32>()
    {
        let wk: u32 = rest
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .parse()
            .unwrap_or(0);
        return yr > 23 || (yr == 23 && wk >= 14);
    }
    false
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct GroupsFile {
    schema_version: u32,
    groups: Vec<InstanceGroup>,
}

impl InstanceManifest {
    pub fn effective_memory(&self, global: &GlobalSettings) -> MemorySettings {
        match &self.overrides.memory {
            Some(m) => MemorySettings {
                min_mb: m.min_mb,
                max_mb: m.max_mb,
                low_mem_warning: global.memory.low_mem_warning,
            },
            None => global.memory.clone(),
        }
    }

    pub fn effective_window(&self, global: &GlobalSettings) -> WindowSettings {
        match &self.overrides.window {
            Some(w) => WindowSettings {
                width: w.width,
                height: w.height,
                maximized: w.maximized,
            },
            None => global.window.clone(),
        }
    }

    pub fn effective_jvm_args(&self, global: &GlobalSettings) -> Vec<String> {
        self.overrides
            .jvm_args
            .clone()
            .unwrap_or_else(|| global.java.extra_jvm_args.clone())
    }

    pub fn to_summary(&self, run_state: InstanceRunState) -> InstanceSummary {
        InstanceSummary {
            id: self.id.clone(),
            name: self.name.clone(),
            icon_key: self.icon_key.clone(),
            group_id: self.group_id.clone(),
            minecraft_version: self.minecraft_version.clone(),
            loader: self.loader,
            loader_version: self.loader_version.clone(),
            last_launched_at_utc: self.last_launched_at_utc.clone(),
            total_playtime_secs: self.total_playtime_secs,
            run_state,
            managed_pack: self.managed_pack.clone(),
        }
    }
}

#[derive(Clone)]
pub struct InstanceService {
    paths: DataPaths,
    db: Database,
    run_states: Arc<Mutex<HashMap<String, InstanceRunState>>>,
    groups_lock: Arc<Mutex<()>>,
}

impl InstanceService {
    pub fn new(paths: DataPaths, db: Database) -> Self {
        Self {
            paths,
            db,
            run_states: Arc::new(Mutex::new(HashMap::new())),
            groups_lock: Arc::new(Mutex::new(())),
        }
    }

    pub fn get_run_state(&self, instance_id: &str) -> InstanceRunState {
        self.run_states
            .lock()
            .ok()
            .and_then(|m| m.get(instance_id).copied())
            .unwrap_or(InstanceRunState::Idle)
    }

    pub fn set_run_state(&self, instance_id: &str, state: InstanceRunState) {
        if let Ok(mut guard) = self.run_states.lock() {
            guard.insert(instance_id.to_string(), state);
        }
    }

    pub fn has_running_instance(&self) -> bool {
        self.run_states
            .lock()
            .map(|guard| {
                guard.values().any(|s| {
                    matches!(
                        s,
                        InstanceRunState::Preparing
                            | InstanceRunState::Running
                            | InstanceRunState::Stopping
                    )
                })
            })
            .unwrap_or(false)
    }

    pub fn list(&self) -> CoreResult<Vec<InstanceSummary>> {
        let dir = self.paths.instances_dir();
        if !dir.exists() {
            return Ok(Vec::new());
        }
        let mut summaries = Vec::new();
        for entry in std::fs::read_dir(&dir)?.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            if path
                .file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.starts_with('.'))
                .unwrap_or(false)
            {
                continue;
            }
            let manifest_path = path.join("instance.json");
            if let Ok(Some(mut manifest)) = read_json_optional::<InstanceManifest>(&manifest_path) {
                if let Ok(db_playtime) = self.db.total_playtime_secs(&manifest.id) {
                    manifest.total_playtime_secs = manifest.total_playtime_secs.max(db_playtime);
                }
                let state = self.get_run_state(&manifest.id);
                summaries.push(manifest.to_summary(state));
            }
        }
        summaries.sort_by_key(|a| a.name.to_lowercase());
        Ok(summaries)
    }

    pub fn get(&self, id: &str) -> CoreResult<InstanceManifest> {
        let path = self.paths.instance_manifest_file(id);
        let mut manifest = read_json_optional::<InstanceManifest>(&path)?
            .ok_or_else(|| CoreError::not_found("instance", id))?;
        if let Ok(db_playtime) = self.db.total_playtime_secs(&manifest.id) {
            manifest.total_playtime_secs = manifest.total_playtime_secs.max(db_playtime);
        }
        Ok(manifest)
    }

    pub async fn get_overview(
        &self,
        id: &str,
        global: &GlobalSettings,
    ) -> CoreResult<InstanceOverview> {
        let manifest = self.get(id)?;
        let run_state = self.get_run_state(id);
        let game_root = self.paths.instance_game_root(id);

        // Mods count (from DB index + untracked .jar/.jar.disabled in mods/)
        let db_mods = self.db.list_content(id, "mod").unwrap_or_default();
        let mods_dir = game_root.join("mods");
        let mut mods_total = 0u32;
        let mut mods_enabled = 0u32;
        if mods_dir.is_dir() {
            for entry in std::fs::read_dir(&mods_dir)?.flatten() {
                if !entry.path().is_file() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if name.ends_with(".jar") {
                    mods_total += 1;
                    mods_enabled += 1;
                } else if name.ends_with(".jar.disabled") {
                    mods_total += 1;
                }
            }
        } else {
            mods_total = db_mods.len() as u32;
            mods_enabled = db_mods.iter().filter(|m| m.enabled).count() as u32;
        }

        let worlds_count = self.list_worlds(id).map(|v| v.len() as u32).unwrap_or(0);
        let servers_count = self.list_servers(id).map(|v| v.len() as u32).unwrap_or(0);
        let resourcepacks_count = count_pack_entries(&game_root.join("resourcepacks"));
        let shaderpacks_count = count_pack_entries(&game_root.join("shaderpacks"));
        let screenshots_count = self
            .list_screenshots(id)
            .map(|v| v.len() as u32)
            .unwrap_or(0);

        let disk_usage_bytes = assets::dir_size_bytes(&self.paths.instance_dir(id));

        let recent_sessions = self
            .db
            .list_recent_playtime_sessions(id, 10)?
            .into_iter()
            .map(|r| PlaytimeSessionDto {
                id: r.id,
                started_at_utc: Utc
                    .timestamp_opt(r.started_at, 0)
                    .single()
                    .map(|d| d.to_rfc3339())
                    .unwrap_or_default(),
                ended_at_utc: Utc
                    .timestamp_opt(r.ended_at, 0)
                    .single()
                    .map(|d| d.to_rfc3339())
                    .unwrap_or_default(),
                duration_secs: r.duration_secs.max(0) as u64,
            })
            .collect();

        let eff_mem = manifest.effective_memory(global);
        let effective_memory = MemoryOverride {
            min_mb: eff_mem.min_mb,
            max_mb: eff_mem.max_mb,
        };
        let memory_is_override = manifest.overrides.memory.is_some();

        let java_is_override = manifest.overrides.java_path.is_some();
        let effective_java = if let Some(custom_path) = &manifest.overrides.java_path {
            crate::java::validate_java_path(
                std::path::Path::new(custom_path),
                crate::java::JavaSource::Custom,
            )
            .await
            .ok()
        } else if let Some(default_path) = &global.java.default_path {
            crate::java::validate_java_path(
                std::path::Path::new(default_path),
                crate::java::JavaSource::Custom,
            )
            .await
            .ok()
        } else {
            crate::java::detect_all_java(&self.paths)
                .await
                .into_iter()
                .find(|j| j.is_valid)
        };

        let quick_play = supports_quick_play(&manifest.minecraft_version);

        Ok(InstanceOverview {
            manifest,
            run_state,
            counts: InstanceContentCounts {
                mods_enabled,
                mods_total,
                worlds_count,
                servers_count,
                resourcepacks_count,
                shaderpacks_count,
                screenshots_count,
            },
            disk_usage_bytes,
            recent_sessions,
            effective_memory,
            memory_is_override,
            effective_java,
            java_is_override,
            supports_quick_play: quick_play,
        })
    }

    pub fn create(&self, input: CreateInstanceInput) -> CoreResult<InstanceManifest> {
        let name = input.name.trim();
        if name.is_empty() {
            return Err(CoreError::validation(
                Some("name".to_string()),
                "instance name cannot be empty",
            ));
        }
        if input.minecraft_version.trim().is_empty() {
            return Err(CoreError::validation(
                Some("minecraftVersion".to_string()),
                "minecraftVersion cannot be empty",
            ));
        }
        if input.loader != LoaderKind::Vanilla
            && input
                .loader_version
                .as_deref()
                .map(str::trim)
                .unwrap_or("")
                .is_empty()
        {
            return Err(CoreError::validation(
                Some("loaderVersion".to_string()),
                "loaderVersion is required for non-vanilla loaders",
            ));
        }

        let id = Ulid::new().to_string();
        let mut components = vec![ComponentSpec {
            uid: UID_MINECRAFT.to_string(),
            version: input.minecraft_version.trim().to_string(),
            dependency_only: false,
            disabled: false,
        }];
        if let (Some(uid), Some(ver)) = (input.loader.meta_uid(), &input.loader_version) {
            components.push(ComponentSpec {
                uid: uid.to_string(),
                version: ver.trim().to_string(),
                dependency_only: false,
                disabled: false,
            });
        }

        let manifest = InstanceManifest {
            schema_version: INSTANCE_SCHEMA_VERSION,
            id: id.clone(),
            name: name.to_string(),
            icon_key: input
                .icon_key
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| DEFAULT_INSTANCE_ICON_KEY.to_string()),
            notes: input.notes.unwrap_or_default(),
            group_id: input.group_id,
            minecraft_version: input.minecraft_version.trim().to_string(),
            loader: input.loader,
            loader_version: input.loader_version.map(|s| s.trim().to_string()),
            components,
            overrides: InstanceOverrides::default(),
            created_at_utc: Utc::now().to_rfc3339(),
            last_launched_at_utc: None,
            total_playtime_secs: 0,
            managed_pack: None,
        };

        // Stage under instances/.tmp/<id> then commit atomically.
        let staging_dir = self.paths.instances_dir().join(".tmp").join(&id);
        let final_dir = self.paths.instance_dir(&id);
        std::fs::create_dir_all(staging_dir.join("minecraft").join("mods"))?;
        write_json_atomic(&staging_dir.join("instance.json"), &manifest)?;

        if let Some(parent) = final_dir.parent() {
            std::fs::create_dir_all(parent)?;
        }
        crate::storage::atomic::rename_with_retry(&staging_dir, &final_dir).map_err(|err| {
            let _ = std::fs::remove_dir_all(&staging_dir);
            CoreError::storage(format!("failed to commit instance {id}: {err}"))
        })?;

        Ok(manifest)
    }

    pub fn update(&self, id: &str, patch: UpdateInstanceInput) -> CoreResult<InstanceManifest> {
        self.update_internal(id, patch, true)
    }

    pub(crate) fn update_without_auto_backup(
        &self,
        id: &str,
        patch: UpdateInstanceInput,
    ) -> CoreResult<InstanceManifest> {
        self.update_internal(id, patch, false)
    }

    fn update_internal(
        &self,
        id: &str,
        patch: UpdateInstanceInput,
        allow_auto_backup: bool,
    ) -> CoreResult<InstanceManifest> {
        let mut manifest = self.get(id)?;
        let prev_mc = manifest.minecraft_version.clone();
        let prev_loader = manifest.loader;
        let prev_loader_ver = manifest.loader_version.clone();
        if let Some(name) = patch.name {
            let trimmed = name.trim();
            if trimmed.is_empty() {
                return Err(CoreError::validation(
                    Some("name".to_string()),
                    "instance name cannot be empty",
                ));
            }
            manifest.name = trimmed.to_string();
        }
        if let Some(icon) = patch.icon_key {
            manifest.icon_key = icon;
        }
        if let Some(notes) = patch.notes {
            manifest.notes = notes;
        }
        if let Some(group_opt) = patch.group_id {
            manifest.group_id = group_opt;
        }
        let changing_runtime_spec = patch.minecraft_version.is_some()
            || patch.loader.is_some()
            || patch.loader_version.is_some();
        if changing_runtime_spec {
            if matches!(
                self.get_run_state(id),
                InstanceRunState::Preparing | InstanceRunState::Running | InstanceRunState::Stopping
            ) {
                return Err(CoreError::Conflict {
                    message: format!(
                        "cannot change Minecraft version or loader while instance {id} is running"
                    ),
                });
            }
            if let Some(mc_ver) = patch.minecraft_version {
                let trimmed = mc_ver.trim();
                if trimmed.is_empty() {
                    return Err(CoreError::validation(
                        Some("minecraftVersion".to_string()),
                        "minecraftVersion cannot be empty",
                    ));
                }
                manifest.minecraft_version = trimmed.to_string();
            }
            if let Some(loader) = patch.loader {
                manifest.loader = loader;
                if loader == LoaderKind::Vanilla {
                    manifest.loader_version = None;
                }
            }
            if let Some(lv_opt) = patch.loader_version {
                manifest.loader_version = lv_opt
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());
            }
            if manifest.loader != LoaderKind::Vanilla && manifest.loader_version.is_none() {
                return Err(CoreError::validation(
                    Some("loaderVersion".to_string()),
                    "loaderVersion is required for non-vanilla loaders",
                ));
            }
            let mut components = vec![ComponentSpec {
                uid: UID_MINECRAFT.to_string(),
                version: manifest.minecraft_version.clone(),
                dependency_only: false,
                disabled: false,
            }];
            if let (Some(uid), Some(ver)) = (manifest.loader.meta_uid(), &manifest.loader_version) {
                components.push(ComponentSpec {
                    uid: uid.to_string(),
                    version: ver.clone(),
                    dependency_only: false,
                    disabled: false,
                });
            }
            manifest.components = components;
            let version_or_loader_changed = manifest.minecraft_version != prev_mc
                || manifest.loader != prev_loader
                || manifest.loader_version != prev_loader_ver;
            if allow_auto_backup && version_or_loader_changed {
                let _ = self.maybe_create_auto_backup(
                    id,
                    InstanceBackupReason::BeforeVersionChange,
                    format!(
                        "Auto-backup antes de alterar {prev_mc}/{prev_loader:?} -> {}/{:?}",
                        manifest.minecraft_version, manifest.loader
                    ),
                );
            }
        }
        if let Some(overrides) = patch.overrides {
            if let Some(mem) = &overrides.memory
                && (mem.min_mb < 128 || mem.max_mb < 256)
            {
                return Err(CoreError::validation(
                    Some("overrides.memory".to_string()),
                    "memory override must be at least 128 MB min and 256 MB max",
                ));
            }
            manifest.overrides = overrides;
        }
        write_json_atomic(&self.paths.instance_manifest_file(id), &manifest)?;
        Ok(manifest)
    }

    pub fn set_managed_pack(
        &self,
        id: &str,
        managed_pack: Option<ManagedPackMetadata>,
    ) -> CoreResult<InstanceManifest> {
        let mut manifest = self.get(id)?;
        manifest.managed_pack = managed_pack;
        write_json_atomic(&self.paths.instance_manifest_file(id), &manifest)?;
        Ok(manifest)
    }

    pub fn mark_launched(&self, id: &str, added_playtime_secs: u64) -> CoreResult<InstanceManifest> {
        let mut manifest = self.get(id)?;
        manifest.last_launched_at_utc = Some(Utc::now().to_rfc3339());
        manifest.total_playtime_secs = manifest.total_playtime_secs.saturating_add(added_playtime_secs);
        write_json_atomic(&self.paths.instance_manifest_file(id), &manifest)?;
        Ok(manifest)
    }

    pub fn delete(&self, id: &str, move_to_trash: bool) -> CoreResult<()> {
        if matches!(
            self.get_run_state(id),
            InstanceRunState::Preparing | InstanceRunState::Running
        ) {
            return Err(CoreError::Conflict {
                message: format!("cannot delete running instance {id}"),
            });
        }
        let dir = self.paths.instance_dir(id);
        if !dir.exists() {
            return Err(CoreError::not_found("instance", id));
        }

        if move_to_trash {
            trash::delete(&dir).map_err(|err| {
                CoreError::storage(format!("failed to move instance to recycle bin: {err}"))
            })?;
        } else {
            std::fs::remove_dir_all(&dir)?;
        }
        self.db.delete_content_for_instance(id)?;
        let _ = self.db.delete_playtime_for_instance(id);
        if let Ok(mut guard) = self.run_states.lock() {
            guard.remove(id);
        }
        Ok(())
    }

    /// Clones an existing instance by copying selected folders/files, overrides,
    /// playtime history, managed pack tracking, and SQLite metadata.
    /// Allowed even while the source instance is running (locked files like `session.lock` are skipped).
    pub fn clone_instance<F>(
        &self,
        source_id: &str,
        input: CloneInstanceInput,
        task_id: &str,
        cancel: &CancellationToken,
        mut on_progress: F,
    ) -> CoreResult<CloneInstanceResult>
    where
        F: FnMut(TaskProgressEvent),
    {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }

        let source = self.get(source_id)?;
        let source_running = matches!(
            self.get_run_state(source_id),
            InstanceRunState::Preparing | InstanceRunState::Running
        );

        let name = input
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("{} (Copy)", source.name));

        let group_id = match &input.group_id {
            Some(g) => g.clone(),
            None => source.group_id.clone(),
        };
        let icon_key = input
            .icon_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| source.icon_key.clone());

        let new_id = Ulid::new().to_string();
        let target_dir = self.paths.instance_dir(&new_id);
        let target_game_root = self.paths.instance_game_root(&new_id);

        let manifest = InstanceManifest {
            schema_version: INSTANCE_SCHEMA_VERSION,
            id: new_id.clone(),
            name,
            icon_key,
            notes: source.notes.clone(),
            group_id,
            minecraft_version: source.minecraft_version.clone(),
            loader: source.loader,
            loader_version: source.loader_version.clone(),
            components: source.components.clone(),
            overrides: source.overrides.clone(),
            created_at_utc: Utc::now().to_rfc3339(),
            last_launched_at_utc: source.last_launched_at_utc.clone(),
            total_playtime_secs: source.total_playtime_secs,
            managed_pack: source.managed_pack.clone(),
        };

        let clone_res: CoreResult<CloneInstanceResult> = (|| {
            std::fs::create_dir_all(&target_game_root)?;
            std::fs::create_dir_all(target_game_root.join("mods"))?;
            write_json_atomic(&self.paths.instance_manifest_file(&new_id), &manifest)?;

            on_progress(TaskProgressEvent {
                task_id: task_id.to_string(),
                kind: "instance_clone".to_string(),
                step: "scan".to_string(),
                current: 0,
                total: 1,
                bytes_per_sec: None,
                message: "Analisando arquivos da instancia de origem...".to_string(),
                state: TaskState::Running,
            });

            let source_dir = self.paths.instance_dir(source_id);
            let source_game_root = self.paths.instance_game_root(source_id);
            let custom_dp_rel = source
                .overrides
                .global_data_packs_path
                .as_deref()
                .map(|p| p.trim().replace('\\', "/"))
                .filter(|p| !p.is_empty() && !Path::new(p).is_absolute());

            let mut files_to_copy: Vec<(PathBuf, PathBuf)> = Vec::new();
            if source_game_root.is_dir() {
                collect_clone_files(
                    &source_game_root,
                    &source_game_root,
                    &target_game_root,
                    &input,
                    custom_dp_rel.as_deref(),
                    &mut files_to_copy,
                )?;
            }

            // Copy managed pack tracking folders (`mrpack/`, `flame/`) if mods are included
            if input.include_mods {
                for meta_dir in ["mrpack", "flame"] {
                    let src_meta = source_dir.join(meta_dir);
                    if src_meta.is_dir() {
                        collect_dir_files_recursive(
                            &src_meta,
                            &target_dir.join(meta_dir),
                            &mut files_to_copy,
                        )?;
                    }
                }
            }

            let total_files = files_to_copy.len().max(1) as u64;
            let mut files_copied: u32 = 0;
            let mut total_bytes_copied: u64 = 0;
            let mut skipped_locked_files: u32 = 0;
            let mut last_emit = Instant::now();

            for (idx, (src, dst)) in files_to_copy.into_iter().enumerate() {
                if cancel.is_cancelled() {
                    return Err(CoreError::Cancelled);
                }
                if let Some(parent) = dst.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                match std::fs::copy(&src, &dst) {
                    Ok(bytes) => {
                        files_copied = files_copied.saturating_add(1);
                        total_bytes_copied = total_bytes_copied.saturating_add(bytes);
                    }
                    Err(err) if is_locked_file_error(&err, source_running) => {
                        skipped_locked_files = skipped_locked_files.saturating_add(1);
                    }
                    Err(err) => return Err(err.into()),
                }

                let current = (idx + 1) as u64;
                if last_emit.elapsed() >= Duration::from_millis(60) || current == total_files {
                    last_emit = Instant::now();
                    on_progress(TaskProgressEvent {
                        task_id: task_id.to_string(),
                        kind: "instance_clone".to_string(),
                        step: "copy".to_string(),
                        current,
                        total: total_files,
                        bytes_per_sec: None,
                        message: format!("Copiados {files_copied} arquivo(s)..."),
                        state: TaskState::Running,
                    });
                }
            }

            self.db.clone_instance_metadata(
                source_id,
                &new_id,
                crate::storage::db::CloneMetadataFilter {
                    mods: input.include_mods,
                    resourcepacks: input.include_resourcepacks,
                    shaderpacks: input.include_shaderpacks,
                    datapacks: input.include_datapacks,
                    saves: input.include_saves,
                },
            )?;

            on_progress(TaskProgressEvent {
                task_id: task_id.to_string(),
                kind: "instance_clone".to_string(),
                step: "done".to_string(),
                current: total_files,
                total: total_files,
                bytes_per_sec: None,
                message: format!("Instancia '{}' clonada com sucesso.", manifest.name),
                state: TaskState::Succeeded,
            });

            Ok(CloneInstanceResult {
                manifest,
                files_copied,
                total_bytes_copied,
                skipped_locked_files,
            })
        })();

        match clone_res {
            Ok(res) => Ok(res),
            Err(err) => {
                let _ = std::fs::remove_dir_all(&target_dir);
                let _ = self.db.delete_content_for_instance(&new_id);
                let _ = self.db.delete_playtime_for_instance(&new_id);
                Err(err)
            }
        }
    }

    pub fn open_folder(&self, id: &str) -> CoreResult<()> {
        let dir = self.paths.instance_dir(id);
        if !dir.exists() {
            return Err(CoreError::not_found("instance", id));
        }
        #[cfg(windows)]
        {
            std::process::Command::new("explorer")
                .arg(&dir)
                .spawn()
                .map_err(|err| CoreError::storage(format!("failed to open Explorer: {err}")))?;
        }
        Ok(())
    }

    pub fn list_groups(&self) -> CoreResult<Vec<InstanceGroup>> {
        let _guard = self
            .groups_lock
            .lock()
            .map_err(|_| CoreError::storage("groups lock poisoned"))?;
        let mut groups = read_json_optional::<GroupsFile>(&self.paths.groups_file())?
            .map(|f| f.groups)
            .unwrap_or_default();
        groups.sort_by_key(|g| g.order);
        Ok(groups)
    }

    pub fn upsert_group(&self, mut group: InstanceGroup) -> CoreResult<InstanceGroup> {
        if group.name.trim().is_empty() {
            return Err(CoreError::validation(
                Some("name".to_string()),
                "group name cannot be empty",
            ));
        }
        if group.id.trim().is_empty() {
            group.id = Ulid::new().to_string();
        }
        group.name = group.name.trim().to_string();

        let _guard = self
            .groups_lock
            .lock()
            .map_err(|_| CoreError::storage("groups lock poisoned"))?;
        let mut groups = read_json_optional::<GroupsFile>(&self.paths.groups_file())?
            .map(|f| f.groups)
            .unwrap_or_default();
        if let Some(existing) = groups.iter_mut().find(|g| g.id == group.id) {
            *existing = group.clone();
        } else {
            groups.push(group.clone());
        }
        write_json_atomic(
            &self.paths.groups_file(),
            &GroupsFile {
                schema_version: 1,
                groups,
            },
        )?;
        Ok(group)
    }

    pub fn delete_group(&self, id: &str) -> CoreResult<()> {
        let _guard = self
            .groups_lock
            .lock()
            .map_err(|_| CoreError::storage("groups lock poisoned"))?;
        let mut groups = read_json_optional::<GroupsFile>(&self.paths.groups_file())?
            .map(|f| f.groups)
            .unwrap_or_default();
        let before = groups.len();
        groups.retain(|g| g.id != id);
        if groups.len() == before {
            return Err(CoreError::not_found("group", id));
        }
        write_json_atomic(
            &self.paths.groups_file(),
            &GroupsFile {
                schema_version: 1,
                groups,
            },
        )?;

        // Unassign deleted group from any instances.
        for inst in self.list()? {
            if inst.group_id.as_deref() == Some(id) {
                let _ = self.update(
                    &inst.id,
                    UpdateInstanceInput {
                        group_id: Some(None),
                        ..Default::default()
                    },
                );
            }
        }
        Ok(())
    }
}

fn count_pack_entries(dir: &std::path::Path) -> u32 {
    if !dir.is_dir() {
        return 0;
    }
    std::fs::read_dir(dir)
        .ok()
        .map(|rd| {
            rd.flatten()
                .filter(|e| {
                    let name = e.file_name().to_string_lossy().to_ascii_lowercase();
                    !name.starts_with('.')
                        && (e.path().is_dir()
                            || name.ends_with(".zip")
                            || name.ends_with(".zip.disabled"))
                })
                .count() as u32
        })
        .unwrap_or(0)
}

pub(super) const CLONE_EXCLUDED_TOP_ENTRIES: &[&str] = &[
    "logs",
    "crash-reports",
    "natives",
    ".fabric",
    ".mixin.out",
    "usercache.json",
    "usernamecache.json",
    "command_history.txt",
];

fn should_include_clone_rel_path(
    rel_slash: &str,
    input: &CloneInstanceInput,
    custom_dp_rel: Option<&str>,
) -> bool {
    let lower = rel_slash.to_ascii_lowercase();
    let top = lower.split('/').next().unwrap_or("");
    if CLONE_EXCLUDED_TOP_ENTRIES.contains(&top) {
        return false;
    }

    // Never copy Minecraft world lock files (`saves/<world>/session.lock`)
    if top == "saves" && lower.ends_with("/session.lock") {
        return false;
    }

    // Custom global datapacks path takes precedence over its parent folder filter
    if let Some(dp_rel) = custom_dp_rel {
        let dp_lower = dp_rel.trim_matches('/').to_ascii_lowercase();
        if !dp_lower.is_empty()
            && (lower == dp_lower || lower.starts_with(&format!("{dp_lower}/")))
        {
            return input.include_datapacks;
        }
    }

    match top {
        "mods" => input.include_mods,
        "config" => input.include_config,
        "saves" => input.include_saves,
        "resourcepacks" => input.include_resourcepacks,
        "shaderpacks" => input.include_shaderpacks,
        "datapacks" => input.include_datapacks,
        "screenshots" => input.include_screenshots,
        "options.txt" => input.include_options_txt,
        "servers.dat" => input.include_servers_dat,
        _ => true,
    }
}

fn collect_clone_files(
    game_root: &Path,
    current_dir: &Path,
    target_game_root: &Path,
    input: &CloneInstanceInput,
    custom_dp_rel: Option<&str>,
    out: &mut Vec<(PathBuf, PathBuf)>,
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
            let lower = rel_slash.to_ascii_lowercase();
            let top = lower.split('/').next().unwrap_or("");
            if CLONE_EXCLUDED_TOP_ENTRIES.contains(&top) {
                continue;
            }
            // If this directory is excluded and does not contain custom_dp_rel, skip descending
            let contains_custom_dp = custom_dp_rel.is_some_and(|dp| {
                let dp_l = dp.trim_matches('/').to_ascii_lowercase();
                dp_l == lower || dp_l.starts_with(&format!("{lower}/"))
            });
            if !should_include_clone_rel_path(&rel_slash, input, custom_dp_rel)
                && !contains_custom_dp
            {
                continue;
            }
            collect_clone_files(
                game_root,
                &path,
                target_game_root,
                input,
                custom_dp_rel,
                out,
            )?;
        } else if path.is_file()
            && should_include_clone_rel_path(&rel_slash, input, custom_dp_rel)
        {
            let dst = target_game_root.join(rel);
            out.push((path, dst));
        }
    }
    Ok(())
}

fn collect_dir_files_recursive(
    src_dir: &Path,
    dst_dir: &Path,
    out: &mut Vec<(PathBuf, PathBuf)>,
) -> CoreResult<()> {
    let entries = match std::fs::read_dir(src_dir) {
        Ok(rd) => rd,
        Err(_) => return Ok(()),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let dst = dst_dir.join(entry.file_name());
        if path.is_dir() {
            collect_dir_files_recursive(&path, &dst, out)?;
        } else if path.is_file() {
            out.push((path, dst));
        }
    }
    Ok(())
}

fn is_locked_file_error(err: &std::io::Error, source_running: bool) -> bool {
    if matches!(err.raw_os_error(), Some(32 | 33)) {
        return true;
    }
    source_running && err.kind() == std::io::ErrorKind::PermissionDenied
}
