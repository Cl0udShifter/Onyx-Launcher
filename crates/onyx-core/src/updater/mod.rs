use std::path::{Path, PathBuf};

use chrono::{DateTime, Duration, Utc};
use semver::Version;
use serde::{Deserialize, Serialize};
use specta::Type;
use tokio_util::sync::CancellationToken;

use crate::error::{CoreError, CoreResult};
use crate::instance::InstanceService;
use crate::launch::{TaskProgressEvent, TaskState};
use crate::net::{ExpectedChecksum, HashAlgorithm, NetClient};
use crate::storage::{DataPaths, UpdateSettings};

pub const DEFAULT_GITHUB_API_URL: &str = "https://api.github.com";
pub const DEFAULT_GITHUB_REPO: &str = "Cl0udShifter/Onyx-Launcher";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum UpdateMode {
    #[default]
    InPlace,
    Installer,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UpdateReleaseInfo {
    pub version: String,
    pub tag_name: String,
    pub name: String,
    pub notes: String,
    pub published_at_utc: String,
    pub html_url: String,
    pub is_prerelease: bool,
    pub asset_name: String,
    pub download_url: String,
    #[specta(type = f64)]
    pub asset_size: u64,
    pub sha256: Option<String>,
    #[serde(default)]
    pub update_mode: UpdateMode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub update_available: bool,
    pub skipped: bool,
    pub release: Option<UpdateReleaseInfo>,
    pub checked_at_utc: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DownloadedUpdate {
    pub version: String,
    pub installer_path: String,
    pub sha256_verified: bool,
    #[serde(default)]
    pub update_mode: UpdateMode,
}

#[derive(Debug, Clone, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, Clone, Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

/// Parses a GitHub release tag (e.g. `"v0.2.0"`, `"0.2.0-beta.1"`) as SemVer.
pub fn parse_release_version(tag: &str) -> Option<Version> {
    let trimmed = tag.trim().trim_start_matches(['v', 'V']);
    Version::parse(trimmed).ok()
}

/// Parses a standard `SHA256SUMS.txt` file (`<hex>  <filename>` or `<hex> *<filename>`),
/// tolerating GitHub's space-to-dot normalization on uploaded release assets.
pub fn parse_sha256sums(contents: &str, target_filename: &str) -> Option<String> {
    let norm_target = target_filename.replace(' ', ".");
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let hash = parts.next()?;
        let rest = parts.collect::<Vec<_>>().join(" ");
        let fname = rest.trim_start_matches('*');
        if (fname.eq_ignore_ascii_case(target_filename)
            || fname.replace(' ', ".").eq_ignore_ascii_case(&norm_target))
            && hash.len() == 64
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

/// Returns true if an automatic update check is due based on `UpdateSettings`.
pub fn should_auto_check(settings: &UpdateSettings, now: DateTime<Utc>) -> bool {
    if !settings.auto_check {
        return false;
    }
    let Some(last) = settings.last_checked_at_utc.as_deref() else {
        return true;
    };
    let Ok(parsed) = DateTime::parse_from_rfc3339(last) else {
        return true;
    };
    let elapsed = now.signed_duration_since(parsed.with_timezone(&Utc));
    elapsed >= Duration::hours(settings.check_interval_hours.max(1) as i64)
}

#[derive(Clone)]
pub struct UpdaterService {
    paths: DataPaths,
    net: NetClient,
    instances: InstanceService,
    api_base_url: String,
    repo: String,
    current_version: String,
}

impl UpdaterService {
    pub fn new(paths: DataPaths, net: NetClient, instances: InstanceService) -> Self {
        Self::with_config(
            paths,
            net,
            instances,
            DEFAULT_GITHUB_API_URL.to_string(),
            DEFAULT_GITHUB_REPO.to_string(),
            env!("CARGO_PKG_VERSION").to_string(),
        )
    }

    pub fn with_config(
        paths: DataPaths,
        net: NetClient,
        instances: InstanceService,
        api_base_url: String,
        repo: String,
        current_version: String,
    ) -> Self {
        Self {
            paths,
            net,
            instances,
            api_base_url: api_base_url.trim_end_matches('/').to_string(),
            repo,
            current_version,
        }
    }

    pub async fn check_for_updates(
        &self,
        include_prerelease: bool,
        skipped_version: Option<&str>,
        cancel: &CancellationToken,
    ) -> CoreResult<UpdateCheckResult> {
        let current = Version::parse(&self.current_version).map_err(|err| {
            CoreError::validation(
                Some("currentVersion".to_string()),
                format!("invalid current version '{}': {err}", self.current_version),
            )
        })?;

        let url = format!("{}/repos/{}/releases?per_page=20", self.api_base_url, self.repo);
        let cache_file = self.paths.updates_dir().join("releases.json");
        self.net
            .download_revalidated(&url, &cache_file, true, cancel)
            .await?;

        let raw = std::fs::read(&cache_file)?;
        let releases: Vec<GitHubRelease> = serde_json::from_slice(&raw)?;
        let can_in_place = std::env::current_exe()
            .map(|p| is_exe_dir_writable(&p))
            .unwrap_or(false);

        let mut best: Option<(Version, GitHubRelease, GitHubAsset, UpdateMode)> = None;
        for rel in releases {
            if rel.draft {
                continue;
            }
            if rel.prerelease && !include_prerelease {
                continue;
            }
            let Some(ver) = parse_release_version(&rel.tag_name) else {
                continue;
            };
            if ver <= current {
                continue;
            }
            let Some((asset, mode)) = select_windows_update_asset(&rel.assets, can_in_place) else {
                continue;
            };
            let asset = asset.clone();

            let is_newer = best.as_ref().map(|(v, _, _, _)| ver > *v).unwrap_or(true);
            if is_newer {
                best = Some((ver, rel, asset, mode));
            }
        }

        let checked_at_utc = Utc::now().to_rfc3339();
        let Some((ver, rel, asset, update_mode)) = best else {
            return Ok(UpdateCheckResult {
                current_version: self.current_version.clone(),
                update_available: false,
                skipped: false,
                release: None,
                checked_at_utc,
            });
        };

        let sha256 = self.resolve_asset_sha256(&rel.assets, &asset.name, cancel).await;
        let version_str = ver.to_string();
        let skipped = skipped_version
            .map(|s| s.trim_start_matches(['v', 'V']) == version_str)
            .unwrap_or(false);

        Ok(UpdateCheckResult {
            current_version: self.current_version.clone(),
            update_available: true,
            skipped,
            release: Some(UpdateReleaseInfo {
                version: version_str,
                tag_name: rel.tag_name.clone(),
                name: rel.name.filter(|s| !s.trim().is_empty()).unwrap_or(rel.tag_name),
                notes: rel.body.unwrap_or_default(),
                published_at_utc: rel.published_at.unwrap_or_else(|| checked_at_utc.clone()),
                html_url: rel.html_url,
                is_prerelease: rel.prerelease,
                asset_name: asset.name,
                download_url: asset.browser_download_url,
                asset_size: asset.size,
                sha256,
                update_mode,
            }),
            checked_at_utc,
        })
    }

    /// Downloads the update installer to `<dataDir>/updates/<version>/<assetName>`,
    /// verifying SHA-256 in streaming when available. Safe to run while Minecraft is open.
    pub async fn download_update<F>(
        &self,
        release: &UpdateReleaseInfo,
        task_id: &str,
        mut on_progress: F,
        cancel: &CancellationToken,
    ) -> CoreResult<DownloadedUpdate>
    where
        F: FnMut(TaskProgressEvent) + Send,
    {
        let safe_name = sanitize_asset_name(&release.asset_name)?;
        let safe_ver = sanitize_asset_name(&release.version)?;
        let dest = self.paths.updates_dir().join(&safe_ver).join(&safe_name);

        let expected = release.sha256.as_ref().map(|h| ExpectedChecksum {
            algorithm: HashAlgorithm::Sha256,
            hex_digest: h.clone(),
        });

        let tid = task_id.to_string();
        let total_hint = release.asset_size.max(1);
        let label = format!("Downloading update {}", release.version);
        on_progress(TaskProgressEvent {
            task_id: tid.clone(),
            kind: "app_update".to_string(),
            step: "download".to_string(),
            current: 0,
            total: total_hint,
            bytes_per_sec: None,
            message: label.clone(),
            state: TaskState::Running,
        });

        let mut chunk_cb = |downloaded: u64, total: Option<u64>| {
            on_progress(TaskProgressEvent {
                task_id: tid.clone(),
                kind: "app_update".to_string(),
                step: "download".to_string(),
                current: downloaded,
                total: total.unwrap_or(total_hint).max(1),
                bytes_per_sec: None,
                message: label.clone(),
                state: TaskState::Running,
            });
        };

        self.net
            .download_cached(
                &release.download_url,
                &dest,
                expected.as_ref(),
                false,
                false,
                cancel,
                Some(&mut chunk_cb),
            )
            .await?;

        on_progress(TaskProgressEvent {
            task_id: task_id.to_string(),
            kind: "app_update".to_string(),
            step: "ready".to_string(),
            current: total_hint,
            total: total_hint,
            bytes_per_sec: None,
            message: format!("Update {} ready to install", release.version),
            state: TaskState::Succeeded,
        });

        Ok(DownloadedUpdate {
            version: release.version.clone(),
            installer_path: dest.to_string_lossy().to_string(),
            sha256_verified: expected.is_some(),
            update_mode: release.update_mode,
        })
    }

    /// Applies a downloaded update:
    /// - For standalone executables (`UpdateMode::InPlace`), atomically swaps the running `.exe`
    ///   (renaming current -> `.old`, copying new `.exe` with rollback on error) and spawns the new process.
    /// - For NSIS installers (`*-setup.exe`, `UpdateMode::Installer`), launches the installer with `RUNASINVOKER`.
    ///
    /// Fails with `CoreError::Conflict` if any Minecraft instance is currently running.
    pub fn launch_installer(&self, installer_path: &str) -> CoreResult<()> {
        if self.instances.has_running_instance() {
            return Err(CoreError::Conflict {
                message: "Cannot install update while a Minecraft instance is running. Close the game first."
                    .to_string(),
            });
        }

        let canonical_update = validate_installer_path(&self.paths.updates_dir(), installer_path)?;
        let is_nsis_installer = canonical_update
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.to_ascii_lowercase().ends_with("-setup.exe"))
            .unwrap_or(false);

        if !is_nsis_installer {
            let current_exe = std::env::current_exe().map_err(|err| {
                CoreError::storage(format!("unable to resolve current executable path: {err}"))
            })?;
            apply_in_place_swap(&current_exe, &canonical_update)?;
            let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
            std::process::Command::new(&current_exe)
                .args(&args)
                .spawn()
                .map_err(|err| {
                    CoreError::storage(format!(
                        "updated executable was placed at {}, but failed to relaunch: {err}",
                        current_exe.display()
                    ))
                })?;
            return Ok(());
        }

        #[cfg(windows)]
        {
            std::process::Command::new(&canonical_update)
                .env("__COMPAT_LAYER", "RUNASINVOKER")
                .spawn()
                .map_err(|err| {
                    CoreError::storage(format!(
                        "failed to launch update installer {}: {err}",
                        canonical_update.display()
                    ))
                })?;
        }
        #[cfg(not(windows))]
        {
            let _ = canonical_update;
        }

        Ok(())
    }

    async fn resolve_asset_sha256(
        &self,
        assets: &[GitHubAsset],
        installer_name: &str,
        cancel: &CancellationToken,
    ) -> Option<String> {
        let sums_asset = assets
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt"))?;
        let bytes = self
            .net
            .get_bytes(&sums_asset.browser_download_url, cancel)
            .await
            .ok()?;
        let text = String::from_utf8(bytes).ok()?;
        parse_sha256sums(&text, installer_name)
    }
}

/// Renames `current_exe` -> `<current_exe>.old`, copies `new_exe` into `current_exe`,
/// and rolls back to the original executable if the copy fails.
pub fn apply_in_place_swap(current_exe: &Path, new_exe: &Path) -> CoreResult<()> {
    if !new_exe.is_file() {
        return Err(CoreError::not_found(
            "update_binary",
            new_exe.to_string_lossy().to_string(),
        ));
    }
    let backup_exe = backup_path_for(current_exe);
    if backup_exe.exists() {
        let _ = std::fs::remove_file(&backup_exe);
    }

    std::fs::rename(current_exe, &backup_exe).map_err(|err| {
        CoreError::storage(format!(
            "failed to stage current executable for in-place update: {err}"
        ))
    })?;

    if let Err(copy_err) = std::fs::copy(new_exe, current_exe) {
        let _ = std::fs::remove_file(current_exe);
        let _ = std::fs::rename(&backup_exe, current_exe);
        return Err(CoreError::storage(format!(
            "failed to copy updated executable (rolled back): {copy_err}"
        )));
    }

    Ok(())
}

/// Removes leftover `<current_exe>.old` created during an in-place self-update.
pub fn cleanup_old_executable(current_exe: &Path) {
    let backup_exe = backup_path_for(current_exe);
    if backup_exe.is_file() {
        let _ = std::fs::remove_file(&backup_exe);
    }
}

fn backup_path_for(exe_path: &Path) -> PathBuf {
    let mut os = exe_path.as_os_str().to_os_string();
    os.push(".old");
    PathBuf::from(os)
}

fn is_exe_dir_writable(exe_path: &Path) -> bool {
    let Some(dir) = exe_path.parent() else {
        return false;
    };
    let probe = dir.join(format!(
        ".onyx-update-probe-{}-{}.onyx.tmp",
        std::process::id(),
        ulid::Ulid::new()
    ));
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn select_windows_update_asset(
    assets: &[GitHubAsset],
    can_in_place: bool,
) -> Option<(&GitHubAsset, UpdateMode)> {
    let arch_tag = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    };

    if can_in_place {
        // 1. Standalone binary matching architecture (e.g. Onyx-Launcher-x64.exe)
        if let Some(a) = assets.iter().find(|a| {
            let lower = a.name.to_ascii_lowercase();
            lower.ends_with(".exe") && !lower.ends_with("-setup.exe") && lower.contains(arch_tag)
        }) {
            return Some((a, UpdateMode::InPlace));
        }
        // 2. Any standalone .exe binary (excluding NSIS -setup.exe)
        if let Some(a) = assets.iter().find(|a| {
            let lower = a.name.to_ascii_lowercase();
            lower.ends_with(".exe") && !lower.ends_with("-setup.exe")
        }) {
            return Some((a, UpdateMode::InPlace));
        }
    }

    // 3. Fallback: exact architecture NSIS setup.exe
    if let Some(a) = assets.iter().find(|a| {
        let lower = a.name.to_ascii_lowercase();
        lower.ends_with("-setup.exe") && lower.contains(arch_tag)
    }) {
        return Some((a, UpdateMode::Installer));
    }
    // 4. Fallback: any NSIS setup.exe
    if let Some(a) = assets
        .iter()
        .find(|a| a.name.to_ascii_lowercase().ends_with("-setup.exe"))
    {
        return Some((a, UpdateMode::Installer));
    }
    None
}

fn sanitize_asset_name(name: &str) -> CoreResult<String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        return Err(CoreError::validation(
            Some("assetName".to_string()),
            format!("unsafe update asset name: {name}"),
        ));
    }
    Ok(trimmed.to_string())
}

fn validate_installer_path(updates_dir: &Path, installer_path: &str) -> CoreResult<PathBuf> {
    let path = Path::new(installer_path);
    if !path.is_file() {
        return Err(CoreError::not_found("update_installer", installer_path));
    }
    let ext_ok = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("exe"))
        .unwrap_or(false);
    if !ext_ok {
        return Err(CoreError::validation(
            Some("installerPath".to_string()),
            "update installer must be a .exe file",
        ));
    }
    let canon_root = std::fs::canonicalize(updates_dir).map_err(|_| {
        CoreError::not_found("updates_dir", updates_dir.to_string_lossy().to_string())
    })?;
    let canon_file = std::fs::canonicalize(path)?;
    if !canon_file.starts_with(&canon_root) {
        return Err(CoreError::validation(
            Some("installerPath".to_string()),
            "installer path must reside inside the managed updates directory",
        ));
    }
    Ok(canon_file)
}
