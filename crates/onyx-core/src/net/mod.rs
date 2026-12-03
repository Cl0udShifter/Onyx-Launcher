use std::io::Write;
use std::path::Path;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use chrono::Utc;
use futures_util::StreamExt;
use rand::Rng;
use reqwest::header::{CONTENT_TYPE, ETAG, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED, RETRY_AFTER};
use reqwest::{Client, Proxy, StatusCode};
use serde::Serialize;
use serde::de::DeserializeOwned;
use sha1::{Digest as Sha1Digest, Sha1};
use sha2::{Sha256, Sha512};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

use crate::error::{CoreError, CoreResult};
use crate::storage::atomic::{rename_with_retry, temp_path_for};
use crate::storage::{Database, HttpCacheEntry, NetworkSettings, ProxyKind, ProxySettings};

pub const USER_AGENT: &str = concat!(
    "OnyxLauncher/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/Cl0udShifter/Onyx-Launcher)"
);

const DEFAULT_CACHE_TTL_SECS: i64 = 7 * 24 * 60 * 60;
const MAX_REDIRECTS: usize = 10;
const MAX_429_RETRIES: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HashAlgorithm {
    Sha1,
    Sha256,
    Sha512,
}

#[derive(Debug, Clone)]
pub struct ExpectedChecksum {
    pub algorithm: HashAlgorithm,
    pub hex_digest: String,
}

#[derive(Clone)]
struct NetInner {
    client: Client,
    semaphore: Arc<Semaphore>,
    retry_limit: u8,
}

#[derive(Clone)]
pub struct NetClient {
    inner: Arc<RwLock<NetInner>>,
    db: Database,
}

impl NetClient {
    fn build_inner(
        network: &NetworkSettings,
        proxy: &ProxySettings,
        proxy_password: Option<&str>,
    ) -> CoreResult<NetInner> {
        let mut builder = Client::builder()
            .user_agent(USER_AGENT)
            .redirect(reqwest::redirect::Policy::limited(MAX_REDIRECTS))
            .connect_timeout(Duration::from_secs(network.request_timeout_secs))
            .timeout(Duration::from_secs(network.request_timeout_secs.max(30)));

        match proxy.kind {
            ProxyKind::None => {
                builder = builder.no_proxy();
            }
            ProxyKind::System => {}
            ProxyKind::Http | ProxyKind::Socks5 => {
                let scheme = if proxy.kind == ProxyKind::Http {
                    "http"
                } else {
                    "socks5h"
                };
                let host = proxy.host.as_deref().unwrap_or("127.0.0.1");
                let port = proxy.port.unwrap_or(8080);
                let mut p = Proxy::all(format!("{scheme}://{host}:{port}")).map_err(|err| {
                    CoreError::validation(Some("proxy".to_string()), format!("invalid proxy: {err}"))
                })?;
                if let Some(user) = proxy.username.as_deref()
                    && !user.is_empty()
                {
                    p = p.basic_auth(user, proxy_password.unwrap_or(""));
                }
                builder = builder.proxy(p);
            }
        }

        let client = builder
            .build()
            .map_err(|err| CoreError::network(None, format!("failed to build HTTP client: {err}")))?;

        Ok(NetInner {
            client,
            semaphore: Arc::new(Semaphore::new(network.max_concurrent_downloads.max(1) as usize)),
            retry_limit: network.retry_limit,
        })
    }

    pub fn new(
        network: &NetworkSettings,
        proxy: &ProxySettings,
        proxy_password: Option<&str>,
        db: Database,
    ) -> CoreResult<Self> {
        let inner = Self::build_inner(network, proxy, proxy_password)?;
        Ok(Self {
            inner: Arc::new(RwLock::new(inner)),
            db,
        })
    }

    /// Rebuilds the underlying `reqwest::Client`, concurrency semaphore, and retry limit in-place
    /// so all cloned handles (Auth, Meta, Launch, Content, Updater) immediately use the new settings.
    pub fn reload(
        &self,
        network: &NetworkSettings,
        proxy: &ProxySettings,
        proxy_password: Option<&str>,
    ) -> CoreResult<()> {
        let updated = Self::build_inner(network, proxy, proxy_password)?;
        let mut guard = self
            .inner
            .write()
            .map_err(|_| CoreError::storage("net client lock poisoned"))?;
        *guard = updated;
        Ok(())
    }

    fn snapshot(&self) -> NetInner {
        self.inner
            .read()
            .map(|g| g.clone())
            .unwrap_or_else(|e| e.into_inner().clone())
    }

    pub fn http(&self) -> Client {
        self.snapshot().client
    }

    pub fn current_retry_limit(&self) -> u8 {
        self.snapshot().retry_limit
    }

    pub fn current_concurrency_limit(&self) -> usize {
        self.snapshot().semaphore.available_permits()
    }

    pub async fn get_json<T: DeserializeOwned>(
        &self,
        url: &str,
        cancel: &CancellationToken,
    ) -> CoreResult<T> {
        let bytes = self.get_bytes(url, cancel).await?;
        serde_json::from_slice(&bytes).map_err(|err| {
            CoreError::network(
                None,
                format!("failed to decode JSON response from {url}: {err}"),
            )
        })
    }

    pub async fn get_bytes(&self, url: &str, cancel: &CancellationToken) -> CoreResult<Vec<u8>> {
        let resp = self.send_with_retry(url, None, None, None, cancel).await?;
        let status = resp.status();
        if !status.is_success() {
            return Err(CoreError::network(
                Some(status.as_u16()),
                format!("HTTP {} for {url}", status.as_u16()),
            ));
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|err| CoreError::network(None, format!("read body failed for {url}: {err}")))?;
        Ok(bytes.to_vec())
    }

    pub async fn post_json<B: Serialize, T: DeserializeOwned>(
        &self,
        url: &str,
        body: &B,
        cancel: &CancellationToken,
    ) -> CoreResult<T> {
        let payload = serde_json::to_vec(body)?;
        let resp = self
            .send_with_retry(url, None, None, Some(&payload), cancel)
            .await?;
        let status = resp.status();
        if !status.is_success() {
            return Err(CoreError::network(
                Some(status.as_u16()),
                format!("HTTP {} for POST {url}", status.as_u16()),
            ));
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|err| CoreError::network(None, format!("read body failed for {url}: {err}")))?;
        serde_json::from_slice(&bytes).map_err(|err| {
            CoreError::network(
                None,
                format!("failed to decode JSON response from {url}: {err}"),
            )
        })
    }

    /// Downloads a URL to `dest` with optional conditional HTTP cache (ETag / Last-Modified),
    /// streaming checksum verification BEFORE atomic commit, and offline fallback.
    #[allow(clippy::too_many_arguments)]
    pub async fn download_cached(
        &self,
        url: &str,
        dest: &Path,
        expected: Option<&ExpectedChecksum>,
        eternal: bool,
        allow_offline_fallback: bool,
        cancel: &CancellationToken,
        on_chunk: Option<&mut (dyn FnMut(u64, Option<u64>) + Send)>,
    ) -> CoreResult<()> {
        self.download_cached_inner(
            url,
            dest,
            expected,
            eternal,
            allow_offline_fallback,
            false,
            cancel,
            on_chunk,
        )
        .await
    }

    /// Always sends conditional `If-None-Match` / `If-Modified-Since` headers to revalidate
    /// against the remote server (e.g. GitHub Releases API) instead of serving a local TTL hit.
    pub async fn download_revalidated(
        &self,
        url: &str,
        dest: &Path,
        allow_offline_fallback: bool,
        cancel: &CancellationToken,
    ) -> CoreResult<()> {
        self.download_cached_inner(
            url,
            dest,
            None,
            false,
            allow_offline_fallback,
            true,
            cancel,
            None,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn download_cached_inner(
        &self,
        url: &str,
        dest: &Path,
        expected: Option<&ExpectedChecksum>,
        eternal: bool,
        allow_offline_fallback: bool,
        always_revalidate: bool,
        cancel: &CancellationToken,
        mut on_chunk: Option<&mut (dyn FnMut(u64, Option<u64>) + Send)>,
    ) -> CoreResult<()> {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }

        let cached = self.db.get_http_cache(url)?;
        let now = Utc::now().timestamp();

        // Fast-path: valid local file with matching expected checksum or fresh cache entry.
        if dest.exists() && !always_revalidate {
            if let Some(check) = expected
                && verify_file_checksum(dest, check)?
            {
                return Ok(());
            }
            if let Some(ref entry) = cached
                && (entry.eternal || entry.expires_at.map(|exp| exp > now).unwrap_or(false))
                && expected.is_none()
            {
                return Ok(());
            }
        }

        let etag = cached.as_ref().and_then(|e| e.etag.as_deref());
        let last_modified = cached.as_ref().and_then(|e| e.last_modified.as_deref());

        let resp = match self
            .send_with_retry(
                url,
                if dest.exists() { etag } else { None },
                if dest.exists() { last_modified } else { None },
                None,
                cancel,
            )
            .await
        {
            Ok(r) => r,
            Err(err) => {
                if allow_offline_fallback && dest.exists() && file_is_non_empty(dest) {
                    return Ok(());
                }
                return Err(err);
            }
        };

        let status = resp.status();
        if status == StatusCode::NOT_MODIFIED && dest.exists() {
            let new_exp = now + DEFAULT_CACHE_TTL_SECS;
            let entry = HttpCacheEntry {
                url: url.to_string(),
                etag: resp
                    .headers()
                    .get(ETAG)
                    .and_then(|v| v.to_str().ok())
                    .map(ToString::to_string)
                    .or_else(|| cached.as_ref().and_then(|c| c.etag.clone())),
                last_modified: resp
                    .headers()
                    .get(LAST_MODIFIED)
                    .and_then(|v| v.to_str().ok())
                    .map(ToString::to_string)
                    .or_else(|| cached.as_ref().and_then(|c| c.last_modified.clone())),
                sha256: cached.as_ref().and_then(|c| c.sha256.clone()),
                path: dest.to_string_lossy().to_string(),
                expires_at: Some(new_exp),
                eternal,
            };
            self.db.upsert_http_cache(&entry)?;
            return Ok(());
        }

        if !status.is_success() {
            if allow_offline_fallback
                && (status.is_server_error() || status == StatusCode::FORBIDDEN)
                && dest.exists()
                && file_is_non_empty(dest)
            {
                return Ok(());
            }
            return Err(CoreError::network(
                Some(status.as_u16()),
                format!("HTTP {} downloading {url}", status.as_u16()),
            ));
        }

        let resp_etag = resp
            .headers()
            .get(ETAG)
            .and_then(|v| v.to_str().ok())
            .map(ToString::to_string);
        let resp_last_mod = resp
            .headers()
            .get(LAST_MODIFIED)
            .and_then(|v| v.to_str().ok())
            .map(ToString::to_string);
        let total_len = resp.content_length();

        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = temp_path_for(dest);
        let mut file = std::fs::File::create(&tmp)?;

        let mut sha1_hasher = Sha1::new();
        let mut sha256_hasher = Sha256::new();
        let mut sha512_hasher = Sha512::new();
        let mut downloaded = 0u64;

        let mut stream = resp.bytes_stream();
        let stream_result: CoreResult<()> = async {
            while let Some(chunk_res) = stream.next().await {
                if cancel.is_cancelled() {
                    return Err(CoreError::Cancelled);
                }
                let chunk = chunk_res.map_err(|err| {
                    CoreError::network(None, format!("stream error downloading {url}: {err}"))
                })?;
                file.write_all(&chunk)?;
                sha256_hasher.update(&chunk);
                if let Some(check) = expected {
                    match check.algorithm {
                        HashAlgorithm::Sha1 => sha1_hasher.update(&chunk),
                        HashAlgorithm::Sha256 => {}
                        HashAlgorithm::Sha512 => sha512_hasher.update(&chunk),
                    }
                }
                downloaded += chunk.len() as u64;
                if let Some(cb) = on_chunk.as_deref_mut() {
                    cb(downloaded, total_len);
                }
            }
            file.sync_all()?;
            Ok(())
        }
        .await;

        drop(file);
        if let Err(err) = stream_result {
            let _ = std::fs::remove_file(&tmp);
            return Err(err);
        }

        let sha256_hex = hex::encode(sha256_hasher.finalize());

        if let Some(check) = expected {
            let actual = match check.algorithm {
                HashAlgorithm::Sha1 => hex::encode(sha1_hasher.finalize()),
                HashAlgorithm::Sha256 => sha256_hex.clone(),
                HashAlgorithm::Sha512 => hex::encode(sha512_hasher.finalize()),
            };
            if !actual.eq_ignore_ascii_case(&check.hex_digest) {
                let _ = std::fs::remove_file(&tmp);
                return Err(CoreError::ChecksumMismatch {
                    path: dest.to_string_lossy().to_string(),
                    expected: check.hex_digest.to_lowercase(),
                    actual,
                });
            }
        }

        rename_with_retry(&tmp, dest).map_err(|err| {
            let _ = std::fs::remove_file(&tmp);
            CoreError::storage(format!("failed to commit {}: {err}", dest.display()))
        })?;

        let entry = HttpCacheEntry {
            url: url.to_string(),
            etag: resp_etag,
            last_modified: resp_last_mod,
            sha256: Some(sha256_hex),
            path: dest.to_string_lossy().to_string(),
            expires_at: Some(now + DEFAULT_CACHE_TTL_SECS),
            eternal,
        };
        self.db.upsert_http_cache(&entry)?;
        Ok(())
    }

    async fn send_with_retry(
        &self,
        url: &str,
        etag: Option<&str>,
        last_modified: Option<&str>,
        post_json_body: Option<&[u8]>,
        cancel: &CancellationToken,
    ) -> CoreResult<reqwest::Response> {
        let snap = self.snapshot();
        let _permit = tokio::select! {
            _ = cancel.cancelled() => return Err(CoreError::Cancelled),
            p = snap.semaphore.acquire() => p.map_err(|_| CoreError::Cancelled)?,
        };

        let mut transient_attempts = 0u8;
        let mut rate_limit_attempts = 0u8;

        loop {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }

            let mut req = if let Some(body) = post_json_body {
                snap.client
                    .post(url)
                    .header(CONTENT_TYPE, "application/json")
                    .body(body.to_vec())
            } else {
                snap.client.get(url)
            };
            if let Some(tag) = etag {
                req = req.header(IF_NONE_MATCH, tag);
            }
            if let Some(lm) = last_modified {
                req = req.header(IF_MODIFIED_SINCE, lm);
            }

            let resp_res = tokio::select! {
                _ = cancel.cancelled() => return Err(CoreError::Cancelled),
                r = req.send() => r,
            };

            match resp_res {
                Ok(resp) if resp.status() == StatusCode::TOO_MANY_REQUESTS => {
                    let retry_after = resp
                        .headers()
                        .get(RETRY_AFTER)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|s| s.trim().parse::<u64>().ok());

                    let delay = retry_after
                        .unwrap_or_else(|| 2u64.saturating_mul(1u64 << rate_limit_attempts));
                    if rate_limit_attempts >= MAX_429_RETRIES || delay > 60 {
                        return Err(CoreError::Network {
                            status: Some(429),
                            retry_after_secs: Some(delay),
                            message: format!("rate limited (HTTP 429) on {url}"),
                        });
                    }
                    rate_limit_attempts += 1;
                    let jitter_ms = rand::thread_rng().gen_range(50..350);
                    sleep_cancellable(Duration::from_secs(delay) + Duration::from_millis(jitter_ms), cancel)
                        .await?;
                }
                Ok(resp) if resp.status().is_server_error() && transient_attempts < snap.retry_limit => {
                    transient_attempts += 1;
                    let delay_ms = 300u64 * (1u64 << transient_attempts);
                    sleep_cancellable(Duration::from_millis(delay_ms), cancel).await?;
                }
                Ok(resp) => return Ok(resp),
                Err(err) if transient_attempts < snap.retry_limit => {
                    let _ = err;
                    transient_attempts += 1;
                    let delay_ms = 300u64 * (1u64 << transient_attempts);
                    sleep_cancellable(Duration::from_millis(delay_ms), cancel).await?;
                }
                Err(err) => {
                    return Err(CoreError::network(
                        None,
                        format!("request failed for {url}: {err}"),
                    ));
                }
            }
        }
    }
}

async fn sleep_cancellable(dur: Duration, cancel: &CancellationToken) -> CoreResult<()> {
    tokio::select! {
        _ = cancel.cancelled() => Err(CoreError::Cancelled),
        _ = tokio::time::sleep(dur) => Ok(()),
    }
}

fn file_is_non_empty(path: &Path) -> bool {
    std::fs::metadata(path).map(|m| m.len() > 0).unwrap_or(false)
}

pub fn compute_file_hash(path: &Path, algorithm: HashAlgorithm) -> CoreResult<String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut buf = [0u8; 64 * 1024];
    match algorithm {
        HashAlgorithm::Sha1 => {
            let mut h = Sha1::new();
            loop {
                let n = file.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                h.update(&buf[..n]);
            }
            Ok(hex::encode(h.finalize()))
        }
        HashAlgorithm::Sha256 => {
            let mut h = Sha256::new();
            loop {
                let n = file.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                h.update(&buf[..n]);
            }
            Ok(hex::encode(h.finalize()))
        }
        HashAlgorithm::Sha512 => {
            let mut h = Sha512::new();
            loop {
                let n = file.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                h.update(&buf[..n]);
            }
            Ok(hex::encode(h.finalize()))
        }
    }
}

pub fn verify_file_checksum(path: &Path, expected: &ExpectedChecksum) -> CoreResult<bool> {
    if !path.exists() {
        return Ok(false);
    }
    let actual = compute_file_hash(path, expected.algorithm)?;
    Ok(actual.eq_ignore_ascii_case(&expected.hex_digest))
}
