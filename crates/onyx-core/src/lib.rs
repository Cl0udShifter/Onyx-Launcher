pub mod auth;
pub mod cli;
pub mod content;
pub mod error;
pub mod instance;
pub mod java;
pub mod launch;
pub mod meta;
pub mod net;
pub mod storage;
pub mod updater;

pub const PROXY_PASSWORD_SECRET_KEY: &str = "proxy:password";

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};

use tokio_util::sync::CancellationToken;

pub use error::{AuthErrorKind, CoreError, CoreResult, JavaErrorKind};

use auth::AuthService;
use content::{ContentInstallQueue, ContentService};
use instance::InstanceService;
use launch::LaunchService;
use meta::MetaService;
use net::NetClient;
use storage::{DataPaths, Database, GlobalSettings, SecretStore};
use updater::UpdaterService;

pub fn core_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[derive(Clone, Default)]
pub struct TaskRegistry {
    tokens: Arc<Mutex<HashMap<String, CancellationToken>>>,
}

impl TaskRegistry {
    pub fn register(&self, task_id: &str) -> CancellationToken {
        let token = CancellationToken::new();
        if let Ok(mut guard) = self.tokens.lock() {
            guard.insert(task_id.to_string(), token.clone());
        }
        token
    }

    pub fn cancel(&self, task_id: &str) -> CoreResult<()> {
        let guard = self
            .tokens
            .lock()
            .map_err(|_| CoreError::storage("task registry poisoned"))?;
        let token = guard
            .get(task_id)
            .ok_or_else(|| CoreError::not_found("task", task_id))?;
        token.cancel();
        Ok(())
    }

    pub fn finish(&self, task_id: &str) {
        if let Ok(mut guard) = self.tokens.lock() {
            guard.remove(task_id);
        }
    }
}

/// Top-level facade exposing all Onyx Core services without any UI/Tauri coupling.
#[derive(Clone)]
pub struct OnyxCore {
    pub paths: DataPaths,
    pub db: Database,
    pub secrets: SecretStore,
    settings: Arc<RwLock<GlobalSettings>>,
    pub net: NetClient,
    pub auth: AuthService,
    pub meta: MetaService,
    pub instances: InstanceService,
    pub launch: LaunchService,
    pub content: ContentService,
    pub content_queue: ContentInstallQueue,
    pub updater: UpdaterService,
    pub tasks: TaskRegistry,
}

impl OnyxCore {
    pub fn initialize(cli_data_dir: Option<PathBuf>) -> CoreResult<Self> {
        let paths = DataPaths::resolve(cli_data_dir)?;
        Self::from_paths(paths)
    }

    pub fn from_paths(paths: DataPaths) -> CoreResult<Self> {
        if let Ok(exe) = std::env::current_exe() {
            updater::cleanup_old_executable(&exe);
        }
        let db = Database::open(&paths.database_file())?;
        let secrets = SecretStore::new(paths.secrets_file());
        let settings = GlobalSettings::load_or_default(&paths.settings_file())?;
        let proxy_password = settings
            .proxy
            .password_secret_key
            .as_deref()
            .and_then(|k| secrets.get(k).ok().flatten());

        let net = NetClient::new(
            &settings.network,
            &settings.proxy,
            proxy_password.as_deref(),
            db.clone(),
        )?;
        let auth = AuthService::new(paths.clone(), secrets.clone(), net.clone());
        let meta = MetaService::new(paths.clone(), net.clone());
        let instances = InstanceService::new(paths.clone(), db.clone());
        let launch = LaunchService::new(
            paths.clone(),
            db.clone(),
            net.clone(),
            auth.clone(),
            meta.clone(),
            instances.clone(),
        );
        let content = ContentService::new(paths.clone(), db.clone(), net.clone(), instances.clone());
        let content_queue = ContentInstallQueue::new();
        let updater = UpdaterService::new(paths.clone(), net.clone(), instances.clone());

        Ok(Self {
            paths,
            db,
            secrets,
            settings: Arc::new(RwLock::new(settings)),
            net,
            auth,
            meta,
            instances,
            launch,
            content,
            content_queue,
            updater,
            tasks: TaskRegistry::default(),
        })
    }

    pub fn get_settings(&self) -> CoreResult<GlobalSettings> {
        self.settings
            .read()
            .map(|s| s.clone())
            .map_err(|_| CoreError::storage("settings lock poisoned"))
    }

    pub fn update_settings(&self, new_settings: GlobalSettings) -> CoreResult<GlobalSettings> {
        new_settings.validate()?;
        let (needs_net_reload, current_secret_key) = {
            let current = self
                .settings
                .read()
                .map_err(|_| CoreError::storage("settings lock poisoned"))?;
            let changed = current.network != new_settings.network || current.proxy != new_settings.proxy;
            (changed, current.proxy.password_secret_key.clone())
        };

        let mut merged = new_settings;
        if merged.proxy.password_secret_key.is_none() && current_secret_key.is_some() {
            // Keep existing DPAPI secret reference unless cleared explicitly via set_proxy_password(None).
            merged.proxy.password_secret_key = current_secret_key;
        }

        if needs_net_reload {
            let proxy_password = merged
                .proxy
                .password_secret_key
                .as_deref()
                .and_then(|k| self.secrets.get(k).ok().flatten());
            self.net
                .reload(&merged.network, &merged.proxy, proxy_password.as_deref())?;
        }

        merged.save(&self.paths.settings_file())?;
        let mut guard = self
            .settings
            .write()
            .map_err(|_| CoreError::storage("settings lock poisoned"))?;
        *guard = merged.clone();
        Ok(merged)
    }

    /// Stores or clears the proxy password in Windows DPAPI (`secrets.dat`) without writing
    /// any secret material into `settings.json`, then hot-reloads `NetClient`.
    pub fn set_proxy_password(&self, password: Option<String>) -> CoreResult<GlobalSettings> {
        let mut updated = self.get_settings()?;
        let effective_password = password.filter(|p| !p.is_empty());

        match effective_password.as_deref() {
            Some(secret) => {
                self.secrets.set(PROXY_PASSWORD_SECRET_KEY, secret)?;
                updated.proxy.password_secret_key = Some(PROXY_PASSWORD_SECRET_KEY.to_string());
            }
            None => {
                if let Some(existing_key) = updated.proxy.password_secret_key.as_deref() {
                    let _ = self.secrets.remove(existing_key);
                }
                let _ = self.secrets.remove(PROXY_PASSWORD_SECRET_KEY);
                updated.proxy.password_secret_key = None;
            }
        }

        self.net
            .reload(&updated.network, &updated.proxy, effective_password.as_deref())?;
        updated.save(&self.paths.settings_file())?;

        let mut guard = self
            .settings
            .write()
            .map_err(|_| CoreError::storage("settings lock poisoned"))?;
        *guard = updated.clone();
        Ok(updated)
    }
}
