use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::error::{CoreError, CoreResult};
use crate::storage::atomic::{read_json_optional, write_json_atomic};

pub const SETTINGS_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MemorySettings {
    pub min_mb: u32,
    pub max_mb: u32,
    pub low_mem_warning: bool,
}

impl Default for MemorySettings {
    fn default() -> Self {
        Self {
            min_mb: 512,
            max_mb: 4096,
            low_mem_warning: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WindowSettings {
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

impl Default for WindowSettings {
    fn default() -> Self {
        Self {
            width: 854,
            height: 480,
            maximized: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct JavaSettings {
    pub default_path: Option<String>,
    pub auto_switch: bool,
    pub auto_download: bool,
    pub pinned_by_major: HashMap<u32, String>,
    pub extra_jvm_args: Vec<String>,
}

impl Default for JavaSettings {
    fn default() -> Self {
        Self {
            default_path: None,
            auto_switch: true,
            auto_download: true,
            pinned_by_major: HashMap::new(),
            extra_jvm_args: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleSettings {
    pub show_on_launch: bool,
    pub show_on_error: bool,
    pub auto_close: bool,
    pub max_lines: u32,
}

impl Default for ConsoleSettings {
    fn default() -> Self {
        Self {
            show_on_launch: false,
            show_on_error: true,
            auto_close: false,
            max_lines: 5000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct NetworkSettings {
    pub max_concurrent_downloads: u8,
    #[specta(type = f64)]
    pub request_timeout_secs: u64,
    pub retry_limit: u8,
}

impl Default for NetworkSettings {
    fn default() -> Self {
        Self {
            max_concurrent_downloads: 6,
            request_timeout_secs: 15,
            retry_limit: 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ProxyKind {
    None,
    System,
    Http,
    Socks5,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProxySettings {
    pub kind: ProxyKind,
    pub host: Option<String>,
    pub port: Option<u16>,
    pub username: Option<String>,
    pub password_secret_key: Option<String>,
    pub pass_to_jvm: bool,
}

impl Default for ProxySettings {
    fn default() -> Self {
        Self {
            kind: ProxyKind::System,
            host: None,
            port: None,
            username: None,
            password_secret_key: None,
            pass_to_jvm: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSettings {
    pub auto_check: bool,
    pub check_interval_hours: u32,
    pub include_prerelease: bool,
    pub skipped_version: Option<String>,
    pub last_checked_at_utc: Option<String>,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        Self {
            auto_check: true,
            check_interval_hours: 24,
            include_prerelease: false,
            skipped_version: None,
            last_checked_at_utc: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BackupSettings {
    pub auto_backup_before_modpack_update: bool,
    pub auto_backup_before_version_change: bool,
    pub max_snapshots_per_instance: u32,
    pub max_world_backups_per_world: u32,
    pub max_total_size_mb: Option<u32>,
    pub include_saves_in_auto_backup: bool,
}

impl Default for BackupSettings {
    fn default() -> Self {
        Self {
            auto_backup_before_modpack_update: true,
            auto_backup_before_version_change: true,
            max_snapshots_per_instance: 5,
            max_world_backups_per_world: 10,
            max_total_size_mb: None,
            include_saves_in_auto_backup: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AppTheme {
    #[default]
    Onyx,
    Amethyst,
    Emerald,
    Sapphire,
    Ruby,
    Aquamarine,
    Quartz,
    Topaz,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GlobalSettings {
    pub schema_version: u32,
    #[serde(default)]
    pub theme: AppTheme,
    pub memory: MemorySettings,
    pub window: WindowSettings,
    pub java: JavaSettings,
    pub console: ConsoleSettings,
    pub network: NetworkSettings,
    pub proxy: ProxySettings,
    #[serde(default)]
    pub updates: UpdateSettings,
    #[serde(default)]
    pub backups: BackupSettings,
}

impl Default for GlobalSettings {
    fn default() -> Self {
        Self {
            schema_version: SETTINGS_SCHEMA_VERSION,
            theme: AppTheme::default(),
            memory: MemorySettings::default(),
            window: WindowSettings::default(),
            java: JavaSettings::default(),
            console: ConsoleSettings::default(),
            network: NetworkSettings::default(),
            proxy: ProxySettings::default(),
            updates: UpdateSettings::default(),
            backups: BackupSettings::default(),
        }
    }
}

impl GlobalSettings {
    pub fn validate(&self) -> CoreResult<()> {
        if self.memory.min_mb < 128 || self.memory.max_mb < 256 {
            return Err(CoreError::validation(
                Some("memory".to_string()),
                "memory allocation must be at least 128 MB min and 256 MB max",
            ));
        }
        if self.window.width == 0 || self.window.height == 0 {
            return Err(CoreError::validation(
                Some("window".to_string()),
                "window width and height must be greater than zero",
            ));
        }
        if self.network.max_concurrent_downloads == 0 || self.network.max_concurrent_downloads > 32
        {
            return Err(CoreError::validation(
                Some("network.maxConcurrentDownloads".to_string()),
                "maxConcurrentDownloads must be between 1 and 32",
            ));
        }
        if self.network.request_timeout_secs == 0 {
            return Err(CoreError::validation(
                Some("network.requestTimeoutSecs".to_string()),
                "requestTimeoutSecs must be greater than zero",
            ));
        }
        if self.console.max_lines == 0 {
            return Err(CoreError::validation(
                Some("console.maxLines".to_string()),
                "maxLines must be greater than zero",
            ));
        }
        if self.updates.check_interval_hours == 0 {
            return Err(CoreError::validation(
                Some("updates.checkIntervalHours".to_string()),
                "checkIntervalHours must be greater than zero",
            ));
        }
        if self.backups.max_total_size_mb == Some(0) {
            return Err(CoreError::validation(
                Some("backups.maxTotalSizeMb".to_string()),
                "maxTotalSizeMb must be greater than zero when set",
            ));
        }
        if matches!(self.proxy.kind, ProxyKind::Http | ProxyKind::Socks5)
            && (self
                .proxy
                .host
                .as_deref()
                .map(str::trim)
                .unwrap_or("")
                .is_empty()
                || self.proxy.port.unwrap_or(0) == 0)
        {
            return Err(CoreError::validation(
                Some("proxy".to_string()),
                "HTTP and SOCKS5 proxies require host and non-zero port",
            ));
        }
        Ok(())
    }

    pub fn load_or_default(path: &Path) -> CoreResult<Self> {
        match read_json_optional::<Self>(path)? {
            Some(settings) => Ok(settings),
            None => {
                let default = Self::default();
                write_json_atomic(path, &default)?;
                Ok(default)
            }
        }
    }

    pub fn save(&self, path: &Path) -> CoreResult<()> {
        self.validate()?;
        write_json_atomic(path, self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn theme_defaults_to_onyx_and_roundtrips_all_crystal_themes() {
        let tmp = TempDir::new().expect("tempdir");
        let path = tmp.path().join("settings.json");

        // Legacy settings.json without "theme" field must deserialize to AppTheme::Onyx
        let mut legacy = serde_json::to_value(GlobalSettings::default()).unwrap();
        legacy.as_object_mut().unwrap().remove("theme");
        std::fs::write(&path, serde_json::to_vec_pretty(&legacy).unwrap()).unwrap();

        let loaded = GlobalSettings::load_or_default(&path).expect("load legacy");
        assert_eq!(loaded.theme, AppTheme::Onyx);

        let all = [
            AppTheme::Onyx,
            AppTheme::Amethyst,
            AppTheme::Emerald,
            AppTheme::Sapphire,
            AppTheme::Ruby,
            AppTheme::Aquamarine,
            AppTheme::Quartz,
            AppTheme::Topaz,
        ];
        for theme in all {
            let s = GlobalSettings {
                theme,
                ..Default::default()
            };
            s.save(&path).expect("save theme");
            let reloaded = GlobalSettings::load_or_default(&path).expect("reload theme");
            assert_eq!(reloaded.theme, theme);
        }
    }
}
