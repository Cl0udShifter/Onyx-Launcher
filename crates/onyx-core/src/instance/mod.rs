use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use specta::Type;
use ulid::Ulid;

use crate::error::{CoreError, CoreResult};
use crate::meta::{ComponentSpec, LoaderKind, UID_MINECRAFT};
use crate::storage::{
    DataPaths, Database, GlobalSettings, MemorySettings, WindowSettings, read_json_optional,
    write_json_atomic,
};

pub const INSTANCE_SCHEMA_VERSION: u32 = 1;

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
    pub overrides: Option<InstanceOverrides>,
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
                .unwrap_or_else(|| "default".to_string()),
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
        let mut manifest = self.get(id)?;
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
        if let Ok(mut guard) = self.run_states.lock() {
            guard.remove(id);
        }
        Ok(())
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
