pub mod skins;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Utc};
use md5::{Digest as Md5Digest, Md5};
use rand::RngCore;
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use specta::Type;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use url::Url;
use uuid::Uuid;

use crate::error::{AuthErrorKind, CoreError, CoreResult};
use crate::net::NetClient;
use crate::storage::{DataPaths, SecretStore, read_json_optional, write_bytes_atomic, write_json_atomic};

pub use skins::{
    AccountCapeVisual, AccountProfileVisuals, LocalSkinEntry, NormalizedSkin,
    OnlineSkinApplyResult, OnlineSkinDetail, OnlineSkinSearchQuery, OnlineSkinSearchResponse,
    OnlineSkinSort, OnlineSkinSummary, PlayerSkinLookupResult, SkinPreview,
    build_skin_preview_from_bytes, normalize_skin_png, render_skin_avatar_png,
    render_skin_front_body_png, validate_online_skin_url,
};

pub const DEFAULT_MSA_CLIENT_ID: &str = "c36a9fb6-4f2a-41ff-90bd-ae7cc92031eb";
const MSA_SCOPE: &str = "XboxLive.SignIn XboxLive.offline_access";
pub const PROACTIVE_REFRESH_WINDOW_SECS: i64 = 12 * 60 * 60;
const LAUNCH_REFRESH_GRACE_SECS: i64 = 5 * 60;
const BACKGROUND_REFRESH_INTERVAL_SECS: u64 = 30 * 60;

pub type UrlOpener = Box<dyn FnOnce(&str) + Send>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AccountKind {
    Msa,
    Offline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AccountState {
    Online,
    Offline,
    Working,
    Disabled,
    Errored,
    Expired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SkinVariant {
    Classic,
    Slim,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AccountCape {
    pub id: String,
    pub alias: String,
    pub url: String,
    pub active: bool,
    pub texture_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: String,
    pub kind: AccountKind,
    pub username: String,
    pub active: bool,
    pub state: AccountState,
    pub owns_minecraft: bool,
    pub can_play_minecraft: bool,
    pub skin_path: Option<String>,
    pub skin_variant: SkinVariant,
    #[serde(default)]
    pub capes: Vec<AccountCape>,
    #[serde(default)]
    pub active_cape_id: Option<String>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DeviceCodeChallenge {
    pub user_code: String,
    pub verification_uri: String,
    pub expires_at_utc: String,
    #[specta(type = f64)]
    pub interval_secs: u64,
}

#[derive(Debug, Clone)]
pub struct AuthSession {
    pub player_name: String,
    pub uuid: String,
    pub access_token: String,
    pub user_type: String,
    pub session: String,
}

#[derive(Debug, Clone)]
pub struct ResolvedLaunchSession {
    pub session: AuthSession,
    /// Present when a Normal MSA launch gracefully fell back to offline mode due to
    /// transient network or Xbox Live 5xx/403 errors.
    pub offline_fallback_reason: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AuthEndpoints {
    pub msa_authorize_url: String,
    pub msa_token_url: String,
    pub msa_device_code_url: String,
    pub xbox_user_auth_url: String,
    pub xbox_xsts_auth_url: String,
    pub mc_launcher_login_url: String,
    pub mc_entitlements_url: String,
    pub mc_profile_url: String,
    pub mineskin_base_url: String,
    pub mojang_api_base_url: String,
    pub mojang_session_base_url: String,
    pub allow_http_skin_urls_for_tests: bool,
}

impl Default for AuthEndpoints {
    fn default() -> Self {
        Self {
            msa_authorize_url: "https://login.microsoftonline.com/consumers/oauth2/v2.0/authorize"
                .to_string(),
            msa_token_url: "https://login.microsoftonline.com/consumers/oauth2/v2.0/token"
                .to_string(),
            msa_device_code_url:
                "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode".to_string(),
            xbox_user_auth_url: "https://user.auth.xboxlive.com/user/authenticate".to_string(),
            xbox_xsts_auth_url: "https://xsts.auth.xboxlive.com/xsts/authorize".to_string(),
            mc_launcher_login_url: "https://api.minecraftservices.com/launcher/login".to_string(),
            mc_entitlements_url: "https://api.minecraftservices.com/entitlements/license"
                .to_string(),
            mc_profile_url: "https://api.minecraftservices.com/minecraft/profile".to_string(),
            mineskin_base_url: "https://api.mineskin.org/v2".to_string(),
            mojang_api_base_url: "https://api.mojang.com".to_string(),
            mojang_session_base_url: "https://sessionserver.mojang.com".to_string(),
            allow_http_skin_urls_for_tests: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AccountsFile {
    schema_version: u32,
    accounts: Vec<Account>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredMsaTokens {
    client_id: String,
    msa_access_token: String,
    msa_refresh_token: String,
    mc_access_token: String,
    mc_expires_at_utc: DateTime<Utc>,
}

/// Computes Java-compatible UUID v3 (MD5) for `"OfflinePlayer:<username>"` as 32 lowercase hex chars.
pub fn offline_uuid_v3(username: &str) -> String {
    let mut hasher = Md5::new();
    hasher.update(format!("OfflinePlayer:{username}").as_bytes());
    let mut digest: [u8; 16] = hasher.finalize().into();
    digest[6] = (digest[6] & 0x0f) | 0x30;
    digest[8] = (digest[8] & 0x3f) | 0x80;
    hex::encode(digest)
}

pub fn map_xerr_message(code: i64) -> &'static str {
    match code {
        2148916233 => "Microsoft account does not have an Xbox Live profile.",
        2148916235 => "Xbox Live is not available in your country or region.",
        2148916238 => "Child account must be added to a Microsoft family.",
        2148916236 => "Account requires adult age verification on Xbox.",
        2148916237 => "Account has reached its Xbox screen-time limit.",
        2148916227 => "Account is banned from Xbox Live.",
        2148916229 => "Account is restricted from online play by parental controls.",
        2148916234 => "Account has not accepted the Xbox Terms of Service.",
        _ => "Xbox Live XSTS authorization failed.",
    }
}

fn secret_key_for_account(account_id: &str) -> String {
    format!("account:{account_id}:tokens")
}

#[derive(Clone)]
pub struct AuthService {
    paths: DataPaths,
    secrets: SecretStore,
    net: NetClient,
    client_id: String,
    endpoints: AuthEndpoints,
    accounts_lock: Arc<Mutex<()>>,
    in_use: Arc<Mutex<HashMap<String, usize>>>,
}

impl AuthService {
    pub fn new(paths: DataPaths, secrets: SecretStore, net: NetClient) -> Self {
        let client_id = std::env::var("ONYX_MSA_CLIENT_ID")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_MSA_CLIENT_ID.to_string());
        Self::with_endpoints(paths, secrets, net, client_id, AuthEndpoints::default())
    }

    pub fn with_endpoints(
        paths: DataPaths,
        secrets: SecretStore,
        net: NetClient,
        client_id: String,
        endpoints: AuthEndpoints,
    ) -> Self {
        Self {
            paths,
            secrets,
            net,
            client_id,
            endpoints,
            accounts_lock: Arc::new(Mutex::new(())),
            in_use: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn acquire_account_lock(&self, account_id: &str) -> CoreResult<()> {
        let mut guard = self
            .in_use
            .lock()
            .map_err(|_| CoreError::storage("account lock poisoned"))?;
        *guard.entry(account_id.to_string()).or_insert(0) += 1;
        Ok(())
    }

    pub fn release_account_lock(&self, account_id: &str) {
        if let Ok(mut guard) = self.in_use.lock()
            && let Some(count) = guard.get_mut(account_id)
        {
            if *count <= 1 {
                guard.remove(account_id);
            } else {
                *count -= 1;
            }
        }
    }

    /// Returns `true` when an MSA account has stored tokens expiring within `within_secs`.
    pub fn needs_proactive_refresh(&self, account_id: &str, within_secs: i64) -> CoreResult<bool> {
        let Some(tokens) = self.load_tokens(account_id)? else {
            return Ok(false);
        };
        let threshold = Utc::now() + chrono::Duration::seconds(within_secs);
        Ok(tokens.mc_expires_at_utc <= threshold)
    }

    /// Silently refreshes all MSA accounts whose Minecraft token expires within `within_secs`,
    /// skipping any account currently locked by an active game session.
    pub async fn refresh_expiring_accounts(
        &self,
        within_secs: i64,
        cancel: &CancellationToken,
    ) -> Vec<(String, CoreResult<Account>)> {
        let Ok(accounts) = self.list_accounts() else {
            return Vec::new();
        };
        let mut results = Vec::new();
        for account in accounts {
            if cancel.is_cancelled() {
                break;
            }
            if account.kind != AccountKind::Msa {
                continue;
            }
            if matches!(account.state, AccountState::Disabled | AccountState::Expired) {
                continue;
            }
            if self.is_account_in_use(&account.id) {
                continue;
            }
            if matches!(self.needs_proactive_refresh(&account.id, within_secs), Ok(true)) {
                let res = self.refresh_account(&account.id, cancel).await;
                results.push((account.id, res));
            }
        }
        results
    }

    /// Spawns a lightweight background scheduler that refreshes MSA accounts nearing expiration
    /// (< 12h) when they are not in use.
    pub fn spawn_background_refresh_loop(
        &self,
        cancel: CancellationToken,
    ) -> tokio::task::JoinHandle<()> {
        let auth = self.clone();
        tokio::spawn(async move {
            tokio::select! {
                _ = cancel.cancelled() => return,
                _ = tokio::time::sleep(Duration::from_secs(15)) => {}
            }
            let _ = auth
                .refresh_expiring_accounts(PROACTIVE_REFRESH_WINDOW_SECS, &cancel)
                .await;

            let mut ticker = tokio::time::interval(Duration::from_secs(BACKGROUND_REFRESH_INTERVAL_SECS));
            ticker.tick().await;
            loop {
                tokio::select! {
                    _ = cancel.cancelled() => break,
                    _ = ticker.tick() => {
                        let _ = auth
                            .refresh_expiring_accounts(PROACTIVE_REFRESH_WINDOW_SECS, &cancel)
                            .await;
                    }
                }
            }
        })
    }

    pub fn is_account_in_use(&self, account_id: &str) -> bool {
        self.in_use
            .lock()
            .map(|g| g.get(account_id).copied().unwrap_or(0) > 0)
            .unwrap_or(false)
    }

    pub fn list_accounts(&self) -> CoreResult<Vec<Account>> {
        let _guard = self
            .accounts_lock
            .lock()
            .map_err(|_| CoreError::storage("accounts lock poisoned"))?;
        self.load_accounts_unlocked()
    }

    pub fn get_account(&self, account_id: &str) -> CoreResult<Account> {
        self.list_accounts()?
            .into_iter()
            .find(|a| a.id == account_id)
            .ok_or_else(|| CoreError::not_found("account", account_id))
    }

    pub fn get_active_account(&self) -> CoreResult<Option<Account>> {
        let accounts = self.list_accounts()?;
        Ok(accounts
            .iter()
            .find(|a| a.active)
            .cloned()
            .or_else(|| accounts.into_iter().next()))
    }

    pub fn set_active_account(&self, account_id: &str) -> CoreResult<Account> {
        let _guard = self
            .accounts_lock
            .lock()
            .map_err(|_| CoreError::storage("accounts lock poisoned"))?;
        let mut accounts = self.load_accounts_unlocked()?;
        let mut selected = None;
        for acc in &mut accounts {
            if acc.id == account_id {
                acc.active = true;
                selected = Some(acc.clone());
            } else {
                acc.active = false;
            }
        }
        let account = selected.ok_or_else(|| CoreError::not_found("account", account_id))?;
        self.save_accounts_unlocked(&accounts)?;
        Ok(account)
    }

    pub fn remove_account(&self, account_id: &str) -> CoreResult<()> {
        let _guard = self
            .accounts_lock
            .lock()
            .map_err(|_| CoreError::storage("accounts lock poisoned"))?;
        let mut accounts = self.load_accounts_unlocked()?;
        let before = accounts.len();
        accounts.retain(|a| a.id != account_id);
        if accounts.len() == before {
            return Err(CoreError::not_found("account", account_id));
        }
        if !accounts.iter().any(|a| a.active)
            && let Some(first) = accounts.first_mut()
        {
            first.active = true;
        }
        self.save_accounts_unlocked(&accounts)?;
        let _ = self.secrets.remove(&secret_key_for_account(account_id));
        Ok(())
    }

    pub fn add_offline_account(&self, username: &str) -> CoreResult<Account> {
        let trimmed = username.trim();
        if trimmed.is_empty() || trimmed.len() > 16 {
            return Err(CoreError::validation(
                Some("username".to_string()),
                "offline username must be between 1 and 16 characters",
            ));
        }
        if !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return Err(CoreError::validation(
                Some("username".to_string()),
                "offline username may only contain ASCII letters, digits, and underscores",
            ));
        }

        let id = offline_uuid_v3(trimmed);
        let account = Account {
            id,
            kind: AccountKind::Offline,
            username: trimmed.to_string(),
            active: false,
            state: AccountState::Offline,
            owns_minecraft: false,
            can_play_minecraft: true,
            skin_path: None,
            skin_variant: SkinVariant::Classic,
            capes: Vec::new(),
            active_cape_id: None,
            last_error: None,
        };
        self.upsert_account(account)
    }

    pub async fn login_msa_loopback(
        &self,
        open_url: Option<UrlOpener>,
        cancel: &CancellationToken,
    ) -> CoreResult<Account> {
        let listener = TcpListener::bind("127.0.0.1:0").await.map_err(|err| {
            CoreError::network(None, format!("failed to bind loopback OAuth port: {err}"))
        })?;
        let port = listener.local_addr()?.port();
        let redirect_uri = format!("http://127.0.0.1:{port}/");

        let (verifier, challenge) = generate_pkce_pair();
        let state = generate_random_urlsafe(16);

        let mut auth_url = Url::parse(&self.endpoints.msa_authorize_url).map_err(|err| {
            CoreError::validation(None, format!("invalid MSA authorize URL: {err}"))
        })?;
        auth_url
            .query_pairs_mut()
            .append_pair("client_id", &self.client_id)
            .append_pair("response_type", "code")
            .append_pair("redirect_uri", &redirect_uri)
            .append_pair("scope", MSA_SCOPE)
            .append_pair("prompt", "select_account")
            .append_pair("state", &state)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256");

        if let Some(opener) = open_url {
            opener(auth_url.as_str());
        } else {
            open_system_browser(auth_url.as_str());
        }

        let (code, received_state) = wait_for_loopback_callback(listener, cancel).await?;
        if received_state != state {
            return Err(CoreError::Auth {
                kind: AuthErrorKind::MsaCancelled,
                message: "OAuth2 state mismatch on loopback callback".to_string(),
            });
        }

        let token_resp = self
            .exchange_authorization_code(&code, &redirect_uri, &verifier, cancel)
            .await?;

        self.complete_msa_chain(
            token_resp.access_token,
            token_resp.refresh_token.unwrap_or_default(),
            cancel,
        )
        .await
    }

    pub async fn login_msa_device_code<F>(
        &self,
        mut on_code: F,
        cancel: &CancellationToken,
    ) -> CoreResult<Account>
    where
        F: FnMut(DeviceCodeChallenge) + Send,
    {
        #[derive(Deserialize)]
        struct DeviceCodeResp {
            device_code: Option<String>,
            user_code: Option<String>,
            verification_uri: Option<String>,
            expires_in: Option<u64>,
            interval: Option<u64>,
            error: Option<String>,
            error_description: Option<String>,
        }

        let resp = self
            .net
            .http()
            .post(&self.endpoints.msa_device_code_url)
            .form(&[("client_id", self.client_id.as_str()), ("scope", MSA_SCOPE)])
            .send()
            .await
            .map_err(|err| CoreError::network(None, format!("device code request failed: {err}")))?;

        let parsed: DeviceCodeResp = resp.json().await.map_err(|err| {
            CoreError::network(None, format!("invalid device code JSON: {err}"))
        })?;

        if let Some(err_code) = parsed.error {
            return Err(CoreError::Auth {
                kind: AuthErrorKind::InvalidGrant,
                message: parsed.error_description.unwrap_or(err_code),
            });
        }

        let device_code = parsed.device_code.filter(|s| !s.is_empty()).ok_or_else(|| {
            CoreError::network(None, "device_code missing in Microsoft response")
        })?;
        let user_code = parsed.user_code.filter(|s| !s.is_empty()).ok_or_else(|| {
            CoreError::network(None, "user_code missing in Microsoft response")
        })?;
        let verification_uri = parsed
            .verification_uri
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                CoreError::network(None, "verification_uri missing in Microsoft response")
            })?;
        let expires_in = parsed.expires_in.filter(|&e| e > 0).ok_or_else(|| {
            CoreError::network(None, "expires_in missing in Microsoft response")
        })?;
        let mut interval_secs = parsed.interval.unwrap_or(5).max(1);

        let expires_at = Utc::now() + chrono::Duration::seconds(expires_in as i64);
        on_code(DeviceCodeChallenge {
            user_code,
            verification_uri,
            expires_at_utc: expires_at.to_rfc3339(),
            interval_secs,
        });

        #[derive(Deserialize)]
        struct PollResp {
            access_token: Option<String>,
            refresh_token: Option<String>,
            error: Option<String>,
            error_description: Option<String>,
        }

        loop {
            if Utc::now() >= expires_at {
                return Err(CoreError::Auth {
                    kind: AuthErrorKind::DeviceCodeExpired,
                    message: "Microsoft device code expired before authorization completed"
                        .to_string(),
                });
            }

            tokio::select! {
                _ = cancel.cancelled() => return Err(CoreError::Cancelled),
                _ = tokio::time::sleep(Duration::from_secs(interval_secs)) => {}
            }

            if Utc::now() >= expires_at {
                return Err(CoreError::Auth {
                    kind: AuthErrorKind::DeviceCodeExpired,
                    message: "Microsoft device code expired".to_string(),
                });
            }

            let poll_res = self
                .net
                .http()
                .post(&self.endpoints.msa_token_url)
                .form(&[
                    ("client_id", self.client_id.as_str()),
                    (
                        "grant_type",
                        "urn:ietf:params:oauth:grant-type:device_code",
                    ),
                    ("device_code", device_code.as_str()),
                ])
                .send()
                .await;

            let resp = match poll_res {
                Ok(r) => r,
                Err(err) if err.is_timeout() => {
                    interval_secs = (interval_secs * 2).min(60);
                    continue;
                }
                Err(_) => continue,
            };

            let body: PollResp = match resp.json().await {
                Ok(b) => b,
                Err(_) => continue,
            };

            if let Some(access_token) = body.access_token {
                return self
                    .complete_msa_chain(access_token, body.refresh_token.unwrap_or_default(), cancel)
                    .await;
            }

            match body.error.as_deref() {
                Some("authorization_pending") => continue,
                Some("slow_down") => {
                    interval_secs = (interval_secs + 5).min(60);
                    continue;
                }
                Some("expired_token") => {
                    return Err(CoreError::Auth {
                        kind: AuthErrorKind::DeviceCodeExpired,
                        message: "Microsoft device code expired".to_string(),
                    });
                }
                Some("authorization_declined") => {
                    return Err(CoreError::Auth {
                        kind: AuthErrorKind::MsaCancelled,
                        message: "Microsoft login was declined by the user".to_string(),
                    });
                }
                Some(other) => {
                    return Err(CoreError::Auth {
                        kind: AuthErrorKind::InvalidGrant,
                        message: body.error_description.unwrap_or_else(|| other.to_string()),
                    });
                }
                None => continue,
            }
        }
    }

    pub async fn refresh_account(
        &self,
        account_id: &str,
        cancel: &CancellationToken,
    ) -> CoreResult<Account> {
        let mut account = self.get_account(account_id)?;
        if account.kind == AccountKind::Offline {
            return Ok(account);
        }
        if self.is_account_in_use(account_id) {
            return Ok(account);
        }

        let stored = self.load_tokens(account_id)?;
        let Some(tokens) = stored else {
            account.state = AccountState::Disabled;
            account.last_error = Some("Missing stored refresh token; login again.".to_string());
            return self.upsert_account(account);
        };

        if tokens.client_id != self.client_id || tokens.msa_refresh_token.is_empty() {
            account.state = AccountState::Disabled;
            account.last_error = Some("MSA client ID changed or refresh token missing.".to_string());
            return self.upsert_account(account);
        }

        let resp_res = self
            .net
            .http()
            .post(&self.endpoints.msa_token_url)
            .form(&[
                ("client_id", self.client_id.as_str()),
                ("grant_type", "refresh_token"),
                ("refresh_token", tokens.msa_refresh_token.as_str()),
                ("scope", MSA_SCOPE),
            ])
            .send()
            .await;

        let resp = match resp_res {
            Ok(r) => r,
            Err(err) => {
                account.state = AccountState::Offline;
                account.last_error = Some(format!("Network error refreshing token: {err}"));
                return self.upsert_account(account);
            }
        };

        let status = resp.status();
        let body: MsaTokenResponse = resp.json().await.map_err(|err| {
            CoreError::network(Some(status.as_u16()), format!("invalid refresh JSON: {err}"))
        })?;

        if !status.is_success() || body.error.is_some() {
            let err_code = body.error.as_deref().unwrap_or("unknown_error");
            if err_code == "invalid_grant" {
                let _ = self.secrets.remove(&secret_key_for_account(account_id));
                account.state = AccountState::Expired;
                account.last_error = Some("Microsoft session expired; login again.".to_string());
                self.upsert_account(account)?;
                return Err(CoreError::Auth {
                    kind: AuthErrorKind::InvalidGrant,
                    message: "Microsoft refresh token is invalid or expired".to_string(),
                });
            }
            if status.is_server_error() || status == StatusCode::FORBIDDEN {
                account.state = AccountState::Offline;
                account.last_error = Some(format!("HTTP {} during refresh", status.as_u16()));
                return self.upsert_account(account);
            }
            account.state = AccountState::Errored;
            account.last_error = body.error_description.clone().or(body.error.clone());
            self.upsert_account(account)?;
            return Err(CoreError::Auth {
                kind: AuthErrorKind::InvalidGrant,
                message: body
                    .error_description
                    .unwrap_or_else(|| format!("refresh failed: {err_code}")),
            });
        }

        let access = body.access_token.ok_or_else(|| {
            CoreError::network(None, "access_token missing in refresh response")
        })?;
        let refresh = body.refresh_token.unwrap_or(tokens.msa_refresh_token);

        match self.complete_msa_chain(access, refresh, cancel).await {
            Ok(updated) => Ok(updated),
            Err(err) if is_transient_offline_error(&err) => {
                account.state = AccountState::Offline;
                account.last_error = Some(err.to_string());
                self.upsert_account(account)
            }
            Err(err) => Err(err),
        }
    }

    /// Resolves a launch session, automatically refreshing expiring MSA tokens and gracefully
    /// falling back to offline mode when Microsoft/Xbox Live is temporarily unreachable (network
    /// errors or HTTP 5xx/403). Hard auth errors (e.g. `InvalidGrant`, `NoProfile`) still fail.
    pub async fn resolve_session_for_launch(
        &self,
        account_id: Option<&str>,
        force_offline: bool,
        demo: bool,
        cancel: &CancellationToken,
    ) -> CoreResult<ResolvedLaunchSession> {
        let account = match account_id {
            Some(id) => self.get_account(id)?,
            None => self
                .get_active_account()?
                .ok_or_else(|| CoreError::not_found("account", "active"))?,
        };

        if demo || force_offline || account.kind == AccountKind::Offline {
            let session = self.resolve_session(Some(&account.id), force_offline, demo)?;
            return Ok(ResolvedLaunchSession {
                session,
                offline_fallback_reason: None,
            });
        }

        let tokens = self.load_tokens(&account.id)?.ok_or_else(|| CoreError::Auth {
            kind: AuthErrorKind::InvalidGrant,
            message: "No stored Minecraft access token; please sign in again.".to_string(),
        })?;

        let needs_refresh = tokens.mc_expires_at_utc
            <= Utc::now() + chrono::Duration::seconds(LAUNCH_REFRESH_GRACE_SECS);
        if needs_refresh {
            match self.refresh_account(&account.id, cancel).await {
                Ok(updated) if updated.state == AccountState::Offline => {
                    let reason = updated.last_error.unwrap_or_else(|| {
                        "Microsoft/Xbox Live unavailable; falling back to offline mode.".to_string()
                    });
                    let session = self.resolve_session(Some(&updated.id), true, false)?;
                    return Ok(ResolvedLaunchSession {
                        session,
                        offline_fallback_reason: Some(reason),
                    });
                }
                Ok(updated) => {
                    let session = self.resolve_session(Some(&updated.id), false, false)?;
                    return Ok(ResolvedLaunchSession {
                        session,
                        offline_fallback_reason: None,
                    });
                }
                Err(err) if is_transient_offline_error(&err) => {
                    let mut offline_acc = account.clone();
                    offline_acc.state = AccountState::Offline;
                    offline_acc.last_error = Some(err.to_string());
                    let _ = self.upsert_account(offline_acc);
                    let session = self.resolve_session(Some(&account.id), true, false)?;
                    return Ok(ResolvedLaunchSession {
                        session,
                        offline_fallback_reason: Some(err.to_string()),
                    });
                }
                Err(err) => return Err(err),
            }
        }

        Ok(ResolvedLaunchSession {
            session: AuthSession {
                player_name: account.username,
                uuid: account.id.clone(),
                access_token: tokens.mc_access_token.clone(),
                user_type: "msa".to_string(),
                session: format!("token:{}:{}", tokens.mc_access_token, account.id),
            },
            offline_fallback_reason: None,
        })
    }

    pub fn resolve_session(
        &self,
        account_id: Option<&str>,
        force_offline: bool,
        demo: bool,
    ) -> CoreResult<AuthSession> {
        let account = match account_id {
            Some(id) => self.get_account(id)?,
            None => self.get_active_account()?.ok_or_else(|| {
                CoreError::not_found("account", "active")
            })?,
        };

        if demo {
            return Ok(AuthSession {
                player_name: account.username,
                uuid: account.id,
                access_token: "0".to_string(),
                user_type: "msa".to_string(),
                session: "-".to_string(),
            });
        }

        if account.kind == AccountKind::Offline || force_offline {
            return Ok(AuthSession {
                player_name: account.username,
                uuid: account.id,
                access_token: "0".to_string(),
                user_type: if account.kind == AccountKind::Offline {
                    "offline".to_string()
                } else {
                    "msa".to_string()
                },
                session: "-".to_string(),
            });
        }

        let tokens = self.load_tokens(&account.id)?.ok_or_else(|| CoreError::Auth {
            kind: AuthErrorKind::InvalidGrant,
            message: "No stored Minecraft access token; please sign in again.".to_string(),
        })?;

        Ok(AuthSession {
            player_name: account.username,
            uuid: account.id.clone(),
            access_token: tokens.mc_access_token.clone(),
            user_type: "msa".to_string(),
            session: format!("token:{}:{}", tokens.mc_access_token, account.id),
        })
    }

    async fn exchange_authorization_code(
        &self,
        code: &str,
        redirect_uri: &str,
        verifier: &str,
        cancel: &CancellationToken,
    ) -> CoreResult<MsaTokenSuccess> {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        let resp = self
            .net
            .http()
            .post(&self.endpoints.msa_token_url)
            .form(&[
                ("client_id", self.client_id.as_str()),
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", redirect_uri),
                ("code_verifier", verifier),
                ("scope", MSA_SCOPE),
            ])
            .send()
            .await
            .map_err(|err| CoreError::network(None, format!("token exchange failed: {err}")))?;

        let status = resp.status();
        let body: MsaTokenResponse = resp.json().await.map_err(|err| {
            CoreError::network(Some(status.as_u16()), format!("invalid token JSON: {err}"))
        })?;

        if !status.is_success() || body.error.is_some() {
            return Err(CoreError::Auth {
                kind: AuthErrorKind::InvalidGrant,
                message: body
                    .error_description
                    .or(body.error)
                    .unwrap_or_else(|| format!("HTTP {}", status.as_u16())),
            });
        }

        Ok(MsaTokenSuccess {
            access_token: body.access_token.ok_or_else(|| {
                CoreError::network(None, "access_token missing in Microsoft token response")
            })?,
            refresh_token: body.refresh_token,
        })
    }

    async fn complete_msa_chain(
        &self,
        msa_access_token: String,
        msa_refresh_token: String,
        cancel: &CancellationToken,
    ) -> CoreResult<Account> {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }

        // Step 2: Xbox Live User Token
        let (xbl_token, uhs) = self.exchange_xbox_user_token(&msa_access_token).await?;

        // Step 3: XSTS Token
        let xsts_token = self.exchange_xsts_token(&xbl_token, &uhs).await?;

        // Step 4: Minecraft Launcher Login
        let (mc_access_token, mc_expires_in) =
            self.exchange_minecraft_token(&uhs, &xsts_token).await?;

        // Step 5: Entitlements
        let (owns_minecraft, can_play_minecraft) = self.fetch_entitlements(&mc_access_token).await?;

        // Step 6: Minecraft Profile
        let profile = self.fetch_minecraft_profile(&mc_access_token).await?;

        // Step 7: Skin & cape download (non-fatal)
        let skin_path = match profile.skin_url.as_deref() {
            Some(url) => self.download_skin_cached(url, cancel).await.ok(),
            None => None,
        };
        let mut capes = Vec::with_capacity(profile.capes.len());
        for cape in profile.capes {
            let texture_path = self
                .download_cape_cached(&cape.url, cancel)
                .await
                .ok()
                .map(|p| p.to_string_lossy().to_string());
            capes.push(AccountCape {
                id: cape.id,
                alias: cape.alias,
                url: cape.url,
                active: cape.active,
                texture_path,
            });
        }
        let active_cape_id = capes.iter().find(|c| c.active).map(|c| c.id.clone());

        let tokens = StoredMsaTokens {
            client_id: self.client_id.clone(),
            msa_access_token,
            msa_refresh_token,
            mc_access_token,
            mc_expires_at_utc: Utc::now() + chrono::Duration::seconds(mc_expires_in as i64),
        };
        let encoded_tokens = serde_json::to_string(&tokens)?;
        self.secrets
            .set(&secret_key_for_account(&profile.id), &encoded_tokens)?;

        let account = Account {
            id: profile.id,
            kind: AccountKind::Msa,
            username: profile.name,
            active: false,
            state: AccountState::Online,
            owns_minecraft,
            can_play_minecraft: can_play_minecraft || owns_minecraft,
            skin_path: skin_path.map(|p| p.to_string_lossy().to_string()),
            skin_variant: profile.skin_variant,
            capes,
            active_cape_id,
            last_error: None,
        };

        self.upsert_account(account)
    }

    async fn exchange_xbox_user_token(&self, msa_token: &str) -> CoreResult<(String, String)> {
        #[derive(Deserialize)]
        struct XblResp {
            #[serde(rename = "Token")]
            token: String,
            #[serde(rename = "DisplayClaims")]
            display_claims: XblDisplayClaims,
        }
        #[derive(Deserialize)]
        struct XblDisplayClaims {
            xui: Vec<HashMap<String, String>>,
        }

        let payload = serde_json::json!({
            "Properties": {
                "AuthMethod": "RPS",
                "SiteName": "user.auth.xboxlive.com",
                "RpsTicket": format!("d={msa_token}"),
            },
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT"
        });

        let resp = self
            .net
            .http()
            .post(&self.endpoints.xbox_user_auth_url)
            .header("x-xbl-contract-version", "1")
            .json(&payload)
            .send()
            .await
            .map_err(|err| CoreError::network(None, format!("Xbox user auth failed: {err}")))?;

        let status = resp.status();
        if !status.is_success() {
            return Err(classify_xbox_http_error(status, "Xbox Live user authentication"));
        }

        let parsed: XblResp = resp.json().await.map_err(|err| {
            CoreError::network(Some(status.as_u16()), format!("invalid XBL JSON: {err}"))
        })?;
        let uhs = parsed
            .display_claims
            .xui
            .into_iter()
            .find_map(|mut m| m.remove("uhs"))
            .ok_or_else(|| CoreError::network(None, "uhs claim missing in Xbox response"))?;

        Ok((parsed.token, uhs))
    }

    async fn exchange_xsts_token(&self, xbl_token: &str, expected_uhs: &str) -> CoreResult<String> {
        #[derive(Deserialize)]
        struct XstsResp {
            #[serde(rename = "Token")]
            token: String,
            #[serde(rename = "DisplayClaims")]
            display_claims: XstsDisplayClaims,
        }
        #[derive(Deserialize)]
        struct XstsDisplayClaims {
            xui: Vec<HashMap<String, String>>,
        }
        #[derive(Deserialize)]
        struct XstsErrResp {
            #[serde(rename = "XErr")]
            xerr: Option<i64>,
            #[serde(rename = "Message")]
            message: Option<String>,
        }

        let payload = serde_json::json!({
            "Properties": {
                "SandboxId": "RETAIL",
                "UserTokens": [xbl_token],
            },
            "RelyingParty": "rp://api.minecraftservices.com/",
            "TokenType": "JWT"
        });

        let resp = self
            .net
            .http()
            .post(&self.endpoints.xbox_xsts_auth_url)
            .header("x-xbl-contract-version", "1")
            .json(&payload)
            .send()
            .await
            .map_err(|err| CoreError::network(None, format!("XSTS auth failed: {err}")))?;

        let status = resp.status();
        if status == StatusCode::UNAUTHORIZED {
            if let Ok(err_body) = resp.json::<XstsErrResp>().await
                && let Some(code) = err_body.xerr
            {
                return Err(CoreError::Auth {
                    kind: AuthErrorKind::XErr { code },
                    message: err_body
                        .message
                        .filter(|m| !m.is_empty())
                        .unwrap_or_else(|| map_xerr_message(code).to_string()),
                });
            }
            return Err(CoreError::Auth {
                kind: AuthErrorKind::InvalidGrant,
                message: "XSTS returned HTTP 401".to_string(),
            });
        }

        if !status.is_success() {
            return Err(classify_xbox_http_error(status, "XSTS authorization"));
        }

        let parsed: XstsResp = resp.json().await.map_err(|err| {
            CoreError::network(Some(status.as_u16()), format!("invalid XSTS JSON: {err}"))
        })?;
        let uhs = parsed
            .display_claims
            .xui
            .into_iter()
            .find_map(|mut m| m.remove("uhs"))
            .unwrap_or_default();
        if uhs != expected_uhs {
            return Err(CoreError::Auth {
                kind: AuthErrorKind::InvalidGrant,
                message: "XSTS user hash (uhs) did not match Xbox user token".to_string(),
            });
        }
        Ok(parsed.token)
    }

    async fn exchange_minecraft_token(
        &self,
        uhs: &str,
        xsts_token: &str,
    ) -> CoreResult<(String, u64)> {
        #[derive(Deserialize)]
        struct McLoginResp {
            access_token: String,
            expires_in: Option<u64>,
        }

        let payload = serde_json::json!({
            "xtoken": format!("XBL3.0 x={uhs};{xsts_token}"),
            "platform": "PC_LAUNCHER"
        });

        let resp = self
            .net
            .http()
            .post(&self.endpoints.mc_launcher_login_url)
            .json(&payload)
            .send()
            .await
            .map_err(|err| CoreError::network(None, format!("Minecraft login failed: {err}")))?;

        let status = resp.status();
        if !status.is_success() {
            return Err(classify_xbox_http_error(status, "Minecraft launcher login"));
        }

        let parsed: McLoginResp = resp.json().await.map_err(|err| {
            CoreError::network(
                Some(status.as_u16()),
                format!("invalid Minecraft login JSON: {err}"),
            )
        })?;
        Ok((parsed.access_token, parsed.expires_in.unwrap_or(86_400)))
    }

    async fn fetch_entitlements(&self, mc_token: &str) -> CoreResult<(bool, bool)> {
        #[derive(Deserialize)]
        struct EntitlementsResp {
            #[serde(default)]
            items: Vec<EntitlementItem>,
        }
        #[derive(Deserialize)]
        struct EntitlementItem {
            name: String,
        }

        let req_id = Uuid::new_v4().simple().to_string();
        let url = format!("{}?requestId={req_id}", self.endpoints.mc_entitlements_url);
        let resp = self
            .net
            .http()
            .get(&url)
            .bearer_auth(mc_token)
            .send()
            .await
            .map_err(|err| CoreError::network(None, format!("entitlements check failed: {err}")))?;

        let status = resp.status();
        if !status.is_success() {
            return Err(CoreError::network(
                Some(status.as_u16()),
                format!("HTTP {} fetching Minecraft entitlements", status.as_u16()),
            ));
        }

        let parsed: EntitlementsResp = resp.json().await.map_err(|err| {
            CoreError::network(
                Some(status.as_u16()),
                format!("invalid entitlements JSON: {err}"),
            )
        })?;

        let owns = parsed.items.iter().any(|i| i.name == "product_minecraft");
        let can_play = parsed.items.iter().any(|i| i.name == "game_minecraft");
        Ok((owns, can_play))
    }

    pub(super) fn parse_profile_json(bytes: &[u8]) -> CoreResult<FetchedProfile> {
        #[derive(Deserialize)]
        struct ProfileResp {
            id: String,
            name: String,
            #[serde(default)]
            skins: Vec<ProfileSkin>,
            #[serde(default)]
            capes: Vec<ProfileCape>,
        }
        #[derive(Deserialize)]
        struct ProfileSkin {
            state: String,
            url: String,
            variant: Option<String>,
        }
        #[derive(Deserialize)]
        struct ProfileCape {
            id: String,
            #[serde(default)]
            state: String,
            url: String,
            #[serde(default)]
            alias: String,
        }

        let parsed: ProfileResp = serde_json::from_slice(bytes)
            .map_err(|err| CoreError::network(None, format!("invalid profile JSON: {err}")))?;

        let active_skin = parsed
            .skins
            .into_iter()
            .find(|s| s.state.eq_ignore_ascii_case("ACTIVE"));
        let skin_url = active_skin
            .as_ref()
            .map(|s| s.url.replace("http://textures.minecraft.net", "https://textures.minecraft.net"));
        let skin_variant = match active_skin
            .and_then(|s| s.variant)
            .as_deref()
            .map(str::to_ascii_uppercase)
            .as_deref()
        {
            Some("SLIM") => SkinVariant::Slim,
            _ => SkinVariant::Classic,
        };

        let capes = parsed
            .capes
            .into_iter()
            .map(|c| FetchedCape {
                id: c.id,
                alias: c.alias,
                url: c
                    .url
                    .replace("http://textures.minecraft.net", "https://textures.minecraft.net"),
                active: c.state.eq_ignore_ascii_case("ACTIVE"),
            })
            .collect();

        Ok(FetchedProfile {
            id: parsed.id,
            name: parsed.name,
            skin_url,
            skin_variant,
            capes,
        })
    }

    async fn fetch_minecraft_profile(&self, mc_token: &str) -> CoreResult<FetchedProfile> {
        let resp = self
            .net
            .http()
            .get(&self.endpoints.mc_profile_url)
            .bearer_auth(mc_token)
            .send()
            .await
            .map_err(|err| CoreError::network(None, format!("profile fetch failed: {err}")))?;

        let status = resp.status();
        if status == StatusCode::NOT_FOUND {
            return Err(CoreError::Auth {
                kind: AuthErrorKind::ProfileNotFound,
                message: "This Microsoft account does not have a Minecraft Java profile."
                    .to_string(),
            });
        }
        if !status.is_success() {
            return Err(classify_xbox_http_error(status, "Minecraft profile fetch"));
        }

        let bytes = resp.bytes().await.map_err(|err| {
            CoreError::network(Some(status.as_u16()), format!("failed reading profile JSON: {err}"))
        })?;
        Self::parse_profile_json(&bytes)
    }

    async fn download_skin_cached(
        &self,
        url: &str,
        cancel: &CancellationToken,
    ) -> CoreResult<PathBuf> {
        let bytes = self.net.get_bytes(url, cancel).await?;
        let digest = hex::encode(Sha256::digest(&bytes));
        let path = self.paths.skins_dir().join(format!("{digest}.png"));
        if !path.exists() {
            write_bytes_atomic(&path, &bytes)?;
        }
        Ok(path)
    }

    async fn download_cape_cached(
        &self,
        url: &str,
        cancel: &CancellationToken,
    ) -> CoreResult<PathBuf> {
        let bytes = self.net.get_bytes(url, cancel).await?;
        let digest = hex::encode(Sha256::digest(&bytes));
        let path = self
            .paths
            .skins_dir()
            .join("capes")
            .join(format!("{digest}.png"));
        if !path.exists() {
            write_bytes_atomic(&path, &bytes)?;
        }
        Ok(path)
    }

    fn load_tokens(&self, account_id: &str) -> CoreResult<Option<StoredMsaTokens>> {
        let Some(raw) = self.secrets.get(&secret_key_for_account(account_id))? else {
            return Ok(None);
        };
        let parsed: StoredMsaTokens = serde_json::from_str(&raw)?;
        Ok(Some(parsed))
    }

    fn upsert_account(&self, mut account: Account) -> CoreResult<Account> {
        let _guard = self
            .accounts_lock
            .lock()
            .map_err(|_| CoreError::storage("accounts lock poisoned"))?;
        let mut accounts = self.load_accounts_unlocked()?;
        if let Some(existing) = accounts.iter_mut().find(|a| a.id == account.id) {
            account.active = existing.active;
            *existing = account.clone();
        } else {
            if accounts.is_empty() {
                account.active = true;
            }
            accounts.push(account.clone());
        }
        self.save_accounts_unlocked(&accounts)?;
        Ok(account)
    }

    fn load_accounts_unlocked(&self) -> CoreResult<Vec<Account>> {
        let path = self.paths.accounts_file();
        Ok(read_json_optional::<AccountsFile>(&path)?
            .map(|f| f.accounts)
            .unwrap_or_default())
    }

    fn save_accounts_unlocked(&self, accounts: &[Account]) -> CoreResult<()> {
        let file = AccountsFile {
            schema_version: 1,
            accounts: accounts.to_vec(),
        };
        write_json_atomic(&self.paths.accounts_file(), &file)
    }
}

#[derive(Deserialize)]
struct MsaTokenResponse {
    access_token: Option<String>,
    refresh_token: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

struct MsaTokenSuccess {
    access_token: String,
    refresh_token: Option<String>,
}

pub(super) struct FetchedCape {
    pub id: String,
    pub alias: String,
    pub url: String,
    pub active: bool,
}

pub(super) struct FetchedProfile {
    pub id: String,
    pub name: String,
    pub skin_url: Option<String>,
    pub skin_variant: SkinVariant,
    pub capes: Vec<FetchedCape>,
}

fn classify_xbox_http_error(status: StatusCode, context: &str) -> CoreError {
    if status.is_server_error() || status == StatusCode::FORBIDDEN {
        return CoreError::Auth {
            kind: AuthErrorKind::OfflineFallback,
            message: format!("{context} returned HTTP {}; offline fallback available", status.as_u16()),
        };
    }
    CoreError::network(
        Some(status.as_u16()),
        format!("{context} failed with HTTP {}", status.as_u16()),
    )
}

fn generate_random_urlsafe(len_bytes: usize) -> String {
    let mut buf = vec![0u8; len_bytes];
    rand::thread_rng().fill_bytes(&mut buf);
    URL_SAFE_NO_PAD.encode(&buf)
}

fn generate_pkce_pair() -> (String, String) {
    let verifier = generate_random_urlsafe(32);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

async fn wait_for_loopback_callback(
    listener: TcpListener,
    cancel: &CancellationToken,
) -> CoreResult<(String, String)> {
    loop {
        let (mut stream, _) = tokio::select! {
            _ = cancel.cancelled() => return Err(CoreError::Cancelled),
            res = listener.accept() => res.map_err(|err| CoreError::network(None, format!("loopback accept failed: {err}")))?,
        };

        let mut buf = [0u8; 4096];
        let n = stream.read(&mut buf).await.unwrap_or(0);
        let request = String::from_utf8_lossy(&buf[..n]);
        let first_line = request.lines().next().unwrap_or("");
        let target = first_line.split_whitespace().nth(1).unwrap_or("/");
        let parsed = Url::parse(&format!("http://127.0.0.1{target}")).map_err(|err| {
            CoreError::Auth {
                kind: AuthErrorKind::MsaCancelled,
                message: format!("malformed OAuth callback: {err}"),
            }
        })?;

        if parsed.path().eq_ignore_ascii_case("/favicon.ico") {
            let _ = stream
                .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await;
            let _ = stream.shutdown().await;
            continue;
        }

        let mut code = None;
        let mut state = None;
        let mut error = None;
        for (k, v) in parsed.query_pairs() {
            match k.as_ref() {
                "code" => code = Some(v.into_owned()),
                "state" => state = Some(v.into_owned()),
                "error" => error = Some(v.into_owned()),
                _ => {}
            }
        }

        let html = if error.is_none() && code.is_some() {
            "<html><body><h2>Onyx Launcher</h2><p>Authentication complete. You can close this tab.</p></body></html>"
        } else {
            "<html><body><h2>Onyx Launcher</h2><p>Authentication was cancelled or failed. You can close this tab.</p></body></html>"
        };
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            html.len(),
            html
        );
        let _ = stream.write_all(response.as_bytes()).await;
        let _ = stream.shutdown().await;

        if let Some(err_code) = error {
            return Err(CoreError::Auth {
                kind: AuthErrorKind::MsaCancelled,
                message: format!("Microsoft OAuth error: {err_code}"),
            });
        }

        match (code, state) {
            (Some(c), Some(s)) => return Ok((c, s)),
            _ => {
                return Err(CoreError::Auth {
                    kind: AuthErrorKind::MsaCancelled,
                    message: "OAuth callback missing code or state".to_string(),
                });
            }
        }
    }
}

fn open_system_browser(url: &str) {
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use std::ptr::null;
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let verb: Vec<u16> = OsStr::new("open").encode_wide().chain(Some(0)).collect();
        let target: Vec<u16> = OsStr::new(url).encode_wide().chain(Some(0)).collect();

        // SAFETY: `verb` and `target` are NUL-terminated UTF-16 buffers valid for the call.
        // Using ShellExecuteW avoids cmd.exe shell parsing that truncates URLs at `&`.
        unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                target.as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            );
        }
    }
    #[cfg(not(windows))]
    {
        let _ = url;
    }
}

fn is_transient_offline_error(err: &CoreError) -> bool {
    matches!(
        err,
        CoreError::Network {
            status: None | Some(403) | Some(500..=599),
            ..
        }
    )
}
