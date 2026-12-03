pub mod atomic;
pub mod db;
pub mod dpapi;
pub mod maintenance;
pub mod nbt;
pub mod settings;

use std::path::{Path, PathBuf};

use crate::error::{CoreError, CoreResult};

pub use atomic::{read_json_optional, write_bytes_atomic, write_json_atomic};
pub use db::{ContentIndexRecord, Database, HttpCacheEntry, PlaytimeSessionRecord};
pub use dpapi::SecretStore;
pub use maintenance::{
    StorageCategoryKind, StorageCategoryUsage, StorageCleanupResult, StorageCleanupTarget,
    StorageUsageReport, UnusedJavaRuntime,
};
pub use settings::{
    AppTheme, BackupSettings, ConsoleSettings, GlobalSettings, JavaSettings, MemorySettings,
    NetworkSettings, ProxyKind, ProxySettings, SETTINGS_SCHEMA_VERSION, UpdateSettings,
    WindowSettings,
};

#[derive(Debug, Clone)]
pub struct DataPaths {
    root: PathBuf,
}

impl DataPaths {
    pub fn from_root(root: PathBuf) -> CoreResult<Self> {
        std::fs::create_dir_all(&root)?;
        Ok(Self { root })
    }

    /// Resolves data directory in contract priority order:
    /// 1. Explicit CLI override (`-d` / `--dir`)
    /// 2. `ONYX_DATA_DIR` environment variable
    /// 3. Portable mode (`<exeDir>/UserData` or `<exeDir>/portable.txt`)
    /// 4. Windows default (`%APPDATA%\OnyxLauncher`)
    pub fn resolve(cli_dir: Option<PathBuf>) -> CoreResult<Self> {
        if let Some(dir) = cli_dir {
            return Self::from_root(dir);
        }

        if let Ok(env_dir) = std::env::var("ONYX_DATA_DIR") {
            let trimmed = env_dir.trim();
            if !trimmed.is_empty() {
                return Self::from_root(PathBuf::from(trimmed));
            }
        }

        if let Ok(exe) = std::env::current_exe()
            && let Some(exe_dir) = exe.parent()
        {
            let user_data = exe_dir.join("UserData");
            if user_data.is_dir() {
                return Self::from_root(user_data);
            }
            if exe_dir.join("portable.txt").exists() {
                return Self::from_root(exe_dir.to_path_buf());
            }
        }

        let base = dirs::config_dir().ok_or_else(|| {
            CoreError::storage("unable to resolve system AppData config directory")
        })?;
        Self::from_root(base.join("OnyxLauncher"))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn settings_file(&self) -> PathBuf {
        self.root.join("settings.json")
    }

    pub fn accounts_file(&self) -> PathBuf {
        self.root.join("accounts.json")
    }

    pub fn groups_file(&self) -> PathBuf {
        self.root.join("groups.json")
    }

    pub fn secrets_file(&self) -> PathBuf {
        self.root.join("secrets").join("tokens.dpapi")
    }

    pub fn database_file(&self) -> PathBuf {
        self.root.join("onyx.db")
    }

    pub fn meta_dir(&self) -> PathBuf {
        self.root.join("meta")
    }

    pub fn libraries_dir(&self) -> PathBuf {
        self.root.join("libraries")
    }

    pub fn assets_dir(&self) -> PathBuf {
        self.root.join("assets")
    }

    pub fn java_dir(&self) -> PathBuf {
        self.root.join("java")
    }

    pub fn skins_dir(&self) -> PathBuf {
        self.root.join("skins")
    }

    pub fn updates_dir(&self) -> PathBuf {
        self.root.join("updates")
    }

    pub fn backups_dir(&self) -> PathBuf {
        self.root.join("backups")
    }

    pub fn instance_snapshots_dir(&self, instance_id: &str) -> PathBuf {
        self.backups_dir().join(instance_id)
    }

    pub fn instances_dir(&self) -> PathBuf {
        self.root.join("instances")
    }

    pub fn instance_dir(&self, instance_id: &str) -> PathBuf {
        self.instances_dir().join(instance_id)
    }

    pub fn instance_manifest_file(&self, instance_id: &str) -> PathBuf {
        self.instance_dir(instance_id).join("instance.json")
    }

    pub fn instance_game_root(&self, instance_id: &str) -> PathBuf {
        self.instance_dir(instance_id).join("minecraft")
    }

    pub fn instance_natives_dir(&self, instance_id: &str, pid: u32) -> PathBuf {
        self.instance_dir(instance_id)
            .join("natives")
            .join(pid.to_string())
    }

    pub fn instance_backups_dir(&self, instance_id: &str) -> PathBuf {
        self.instance_dir(instance_id).join("backups")
    }
}
