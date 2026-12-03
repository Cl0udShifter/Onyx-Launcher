use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use futures_util::future::try_join_all;
use serde::{Deserialize, Serialize};
use specta::Type;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;
use url::Url;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::content::{
    ContentService, ModProjectSummary, ModSearchResponse, ModSearchSort, ModVersionDependency,
    ModVersionSummary, ReleaseChannel,
};
use crate::error::{CoreError, CoreResult};
use crate::instance::{
    CreateInstanceInput, InstanceManifest, InstanceRunState, ManagedPackMetadata,
    UpdateInstanceInput,
};
use crate::launch::{TaskProgressEvent, TaskState};
use crate::meta::LoaderKind;
use crate::net::{ExpectedChecksum, HashAlgorithm, compute_file_hash};
use crate::storage::{read_json_optional, write_bytes_atomic, write_json_atomic};

/// Official Modrinth `.mrpack` download host whitelist (HTTPS required).
pub const MRPACK_ALLOWED_HOSTS: &[&str] = &[
    "cdn.modrinth.com",
    "github.com",
    "raw.githubusercontent.com",
    "gitlab.com",
];

const DEFAULT_EXPORT_EXCLUDES: &[&str] = &[
    "logs",
    "crash-reports",
    "saves",
    "screenshots",
    "natives",
    ".fabric",
    ".mixin.out",
    "usercache.json",
    "usernamecache.json",
    "command_history.txt",
];

const MRPACK_DOWNLOAD_CONCURRENCY: usize = 6;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum MrpackOptionalPolicy {
    #[default]
    Enable,
    Disable,
    Skip,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ModpackSearchQuery {
    pub query: String,
    pub minecraft_version: Option<String>,
    pub loader: Option<LoaderKind>,
    pub offset: u32,
    pub limit: u32,
    pub sort: ModSearchSort,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub open_source_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MrpackOptionalFileInfo {
    pub path: String,
    #[specta(type = f64)]
    pub file_size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MrpackInspectResult {
    pub name: String,
    pub version_id: String,
    pub summary: Option<String>,
    pub minecraft_version: String,
    pub loader: LoaderKind,
    pub loader_version: Option<String>,
    pub required_files_count: u32,
    pub optional_files: Vec<MrpackOptionalFileInfo>,
    pub unsupported_files_count: u32,
    pub overrides_count: u32,
    #[specta(type = f64)]
    pub total_download_bytes: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MrpackImportInput {
    pub name: Option<String>,
    pub group_id: Option<String>,
    pub icon_key: Option<String>,
    pub optional_policy: Option<MrpackOptionalPolicy>,
    pub selected_optional_paths: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MrpackImportResult {
    pub manifest: InstanceManifest,
    pub files_downloaded: u32,
    pub optional_skipped: u32,
    pub unsupported_skipped: u32,
    pub overrides_applied: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MrpackUpdateCheckResult {
    pub instance_id: String,
    pub managed_pack: ManagedPackMetadata,
    pub update_available: bool,
    pub latest_version: Option<ModVersionSummary>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MrpackUpdateInput {
    pub target_version_id: Option<String>,
    pub local_mrpack_path: Option<String>,
    pub optional_policy: Option<MrpackOptionalPolicy>,
    pub selected_optional_paths: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MrpackUpdateResult {
    pub manifest: InstanceManifest,
    pub added_count: u32,
    pub updated_count: u32,
    pub unchanged_count: u32,
    pub removed_count: u32,
    pub overrides_applied: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MrpackExportInput {
    pub output_path: String,
    pub name: Option<String>,
    pub version_id: String,
    pub summary: Option<String>,
    pub include_paths: Option<Vec<String>>,
    pub exclude_paths: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MrpackExportResult {
    pub output_path: String,
    pub indexed_files_count: u32,
    pub overrides_files_count: u32,
    #[specta(type = f64)]
    pub total_size_bytes: u64,
}

// --- Raw Modrinth .mrpack JSON schema ---

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MrpackIndex {
    pub format_version: u32,
    pub game: String,
    pub version_id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default)]
    pub files: Vec<MrpackIndexFile>,
    #[serde(default)]
    pub dependencies: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MrpackIndexFile {
    pub path: String,
    pub hashes: MrpackHashes,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<MrpackEnv>,
    #[serde(default)]
    pub downloads: Vec<String>,
    #[serde(default)]
    pub file_size: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MrpackHashes {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha512: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha1: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MrpackEnv {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
}

// --- Persisted tracking state inside <instanceDir>/mrpack/state.json ---

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MrpackTrackedFile {
    normalized_path: String,
    installed_rel_path: String,
    sha512: Option<String>,
    sha1: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MrpackTrackedState {
    schema_version: u32,
    files: Vec<MrpackTrackedFile>,
    overrides: Vec<String>,
    client_overrides: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClientEnvMode {
    Required,
    Optional,
    Unsupported,
}

#[derive(Debug, Clone)]
struct PlannedMrpackFile {
    normalized_path: String,
    installed_rel_path: String,
    entry: MrpackIndexFile,
}

/// Validates and normalizes a relative path from `.mrpack` (`files[].path` or `overrides/`),
/// strictly rejecting path traversal, absolute paths, drive prefixes, and NUL bytes.
pub fn sanitize_mrpack_rel_path(raw: &str) -> CoreResult<String> {
    if raw.is_empty() || raw.contains('\0') {
        return Err(CoreError::validation(
            Some("path".to_string()),
            "mrpack path cannot be empty or contain NUL bytes",
        ));
    }
    let normalized_slashes = raw.replace('\\', "/");
    if normalized_slashes.starts_with('/') || normalized_slashes.starts_with("//") {
        return Err(CoreError::validation(
            Some("path".to_string()),
            format!("mrpack path must be relative: {raw}"),
        ));
    }
    // Reject Windows drive letters like `C:` even on non-Windows hosts.
    let bytes = normalized_slashes.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(CoreError::validation(
            Some("path".to_string()),
            format!("mrpack path cannot contain drive prefix: {raw}"),
        ));
    }

    // Reject empty, `.`, or `..` segments explicitly (Path::components() strips interior `.`).
    for seg in normalized_slashes.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(CoreError::validation(
                Some("path".to_string()),
                format!("path traversal or non-normalized segment rejected in mrpack: {raw}"),
            ));
        }
    }

    let mut clean_parts: Vec<String> = Vec::new();
    for comp in Path::new(&normalized_slashes).components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_string_lossy();
                if s.is_empty() || s == "." || s == ".." {
                    return Err(CoreError::validation(
                        Some("path".to_string()),
                        format!("invalid path segment in mrpack: {raw}"),
                    ));
                }
                clean_parts.push(s.to_string());
            }
            Component::ParentDir
            | Component::RootDir
            | Component::Prefix(_)
            | Component::CurDir => {
                return Err(CoreError::validation(
                    Some("path".to_string()),
                    format!("path traversal or non-normalized segment rejected in mrpack: {raw}"),
                ));
            }
        }
    }

    if clean_parts.is_empty() {
        return Err(CoreError::validation(
            Some("path".to_string()),
            format!("mrpack path resolved to empty: {raw}"),
        ));
    }

    Ok(clean_parts.join("/"))
}

/// Validates a download URL from `.mrpack` against the official Modrinth host whitelist.
/// In production (`test_allowed_host == None`), only HTTPS URLs on `MRPACK_ALLOWED_HOSTS` are accepted.
pub fn validate_mrpack_download_url(
    raw_url: &str,
    test_allowed_host: Option<&str>,
) -> CoreResult<Url> {
    let trimmed = raw_url.trim();
    let parsed = Url::parse(trimmed).map_err(|err| {
        CoreError::validation(
            Some("downloads".to_string()),
            format!("invalid download URL in mrpack '{trimmed}': {err}"),
        )
    })?;

    let host = parsed.host_str().ok_or_else(|| {
        CoreError::validation(
            Some("downloads".to_string()),
            format!("download URL missing host: {trimmed}"),
        )
    })?;
    let host_lower = host.to_ascii_lowercase();

    if let Some(allowed_test) = test_allowed_host
        && host_lower == allowed_test.to_ascii_lowercase()
        && matches!(parsed.scheme(), "http" | "https")
    {
        return Ok(parsed);
    }

    if parsed.scheme() != "https" {
        return Err(CoreError::validation(
            Some("downloads".to_string()),
            format!("mrpack download URL must use https: {trimmed}"),
        ));
    }

    if !MRPACK_ALLOWED_HOSTS.contains(&host_lower.as_str()) {
        return Err(CoreError::validation(
            Some("downloads".to_string()),
            format!("mrpack download host '{host_lower}' is not in the official Modrinth whitelist"),
        ));
    }

    Ok(parsed)
}

fn parse_client_env(env: Option<&MrpackEnv>) -> ClientEnvMode {
    match env
        .and_then(|e| e.client.as_deref())
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("unsupported") => ClientEnvMode::Unsupported,
        Some("optional") => ClientEnvMode::Optional,
        _ => ClientEnvMode::Required,
    }
}

fn parse_mrpack_dependencies(
    deps: &HashMap<String, String>,
) -> CoreResult<(String, LoaderKind, Option<String>)> {
    let mc_version = deps
        .get("minecraft")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            CoreError::validation(
                Some("dependencies.minecraft".to_string()),
                "modrinth.index.json is missing required dependency 'minecraft'",
            )
        })?;

    let mut matched: Vec<(LoaderKind, String)> = Vec::new();
    for (key, loader) in [
        ("fabric-loader", LoaderKind::Fabric),
        ("quilt-loader", LoaderKind::Quilt),
        ("forge", LoaderKind::Forge),
        ("neoforge", LoaderKind::NeoForge),
    ] {
        if let Some(ver) = deps
            .get(key)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            matched.push((loader, ver));
        }
    }

    if matched.len() > 1 {
        return Err(CoreError::validation(
            Some("dependencies".to_string()),
            "modrinth.index.json declares multiple conflicting mod loaders",
        ));
    }

    if let Some((loader, ver)) = matched.into_iter().next() {
        Ok((mc_version, loader, Some(ver)))
    } else {
        Ok((mc_version, LoaderKind::Vanilla, None))
    }
}

fn read_mrpack_archive_meta(mrpack_path: &Path) -> CoreResult<(MrpackIndex, String, u32)> {
    let file = File::open(mrpack_path).map_err(|err| {
        CoreError::validation(
            Some("mrpackPath".to_string()),
            format!("unable to open mrpack '{}': {err}", mrpack_path.display()),
        )
    })?;
    let mut archive = ZipArchive::new(file).map_err(|err| {
        CoreError::validation(
            Some("mrpackPath".to_string()),
            format!("invalid .mrpack zip archive: {err}"),
        )
    })?;

    let mut raw_index = String::new();
    {
        let mut idx_file = archive.by_name("modrinth.index.json").map_err(|_| {
            CoreError::validation(
                Some("mrpackPath".to_string()),
                "archive is missing modrinth.index.json",
            )
        })?;
        idx_file.read_to_string(&mut raw_index)?;
    }

    let index: MrpackIndex = serde_json::from_str(&raw_index).map_err(|err| {
        CoreError::validation(
            Some("modrinth.index.json".to_string()),
            format!("invalid modrinth.index.json: {err}"),
        )
    })?;

    if index.format_version != 1 {
        return Err(CoreError::validation(
            Some("formatVersion".to_string()),
            format!(
                "unsupported mrpack formatVersion {} (expected 1)",
                index.format_version
            ),
        ));
    }
    if index.game.trim() != "minecraft" {
        return Err(CoreError::validation(
            Some("game".to_string()),
            format!("unsupported mrpack game '{}'", index.game),
        ));
    }

    // Validate every file path in index upfront.
    for entry in &index.files {
        sanitize_mrpack_rel_path(&entry.path)?;
    }

    // Validate every override entry upfront against path traversal and count files.
    let mut overrides_count = 0u32;
    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(|err| {
            CoreError::validation(
                Some("mrpackPath".to_string()),
                format!("corrupted zip entry in mrpack: {err}"),
            )
        })?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().replace('\\', "/");
        if let Some(rel) = name
            .strip_prefix("overrides/")
            .or_else(|| name.strip_prefix("client-overrides/"))
            && !rel.is_empty()
        {
            sanitize_mrpack_rel_path(rel)?;
            overrides_count += 1;
        }
    }

    Ok((index, raw_index, overrides_count))
}

fn plan_mrpack_files(
    index: &MrpackIndex,
    optional_policy: MrpackOptionalPolicy,
    selected_optional_paths: Option<&[String]>,
) -> CoreResult<(Vec<PlannedMrpackFile>, u32, u32)> {
    let selected_set: Option<HashSet<String>> = selected_optional_paths
        .map(|paths| {
            paths
                .iter()
                .map(|p| sanitize_mrpack_rel_path(p))
                .collect::<CoreResult<HashSet<String>>>()
        })
        .transpose()?;

    let mut planned = Vec::new();
    let mut optional_skipped = 0u32;
    let mut unsupported_skipped = 0u32;

    for entry in &index.files {
        let normalized_path = sanitize_mrpack_rel_path(&entry.path)?;
        match parse_client_env(entry.env.as_ref()) {
            ClientEnvMode::Unsupported => {
                unsupported_skipped += 1;
            }
            ClientEnvMode::Required => {
                planned.push(PlannedMrpackFile {
                    installed_rel_path: normalized_path.clone(),
                    normalized_path,
                    entry: entry.clone(),
                });
            }
            ClientEnvMode::Optional => {
                if let Some(selected) = &selected_set {
                    if selected.contains(&normalized_path) {
                        planned.push(PlannedMrpackFile {
                            installed_rel_path: normalized_path.clone(),
                            normalized_path,
                            entry: entry.clone(),
                        });
                    } else if optional_policy == MrpackOptionalPolicy::Disable {
                        planned.push(PlannedMrpackFile {
                            installed_rel_path: format!("{normalized_path}.disabled"),
                            normalized_path,
                            entry: entry.clone(),
                        });
                    } else {
                        optional_skipped += 1;
                    }
                } else {
                    match optional_policy {
                        MrpackOptionalPolicy::Enable => {
                            planned.push(PlannedMrpackFile {
                                installed_rel_path: normalized_path.clone(),
                                normalized_path,
                                entry: entry.clone(),
                            });
                        }
                        MrpackOptionalPolicy::Disable => {
                            planned.push(PlannedMrpackFile {
                                installed_rel_path: format!("{normalized_path}.disabled"),
                                normalized_path,
                                entry: entry.clone(),
                            });
                        }
                        MrpackOptionalPolicy::Skip => {
                            optional_skipped += 1;
                        }
                    }
                }
            }
        }
    }

    Ok((planned, optional_skipped, unsupported_skipped))
}

fn expected_checksum_for_entry(hashes: &MrpackHashes) -> CoreResult<ExpectedChecksum> {
    if let Some(sha512) = hashes
        .sha512
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Ok(ExpectedChecksum {
            algorithm: HashAlgorithm::Sha512,
            hex_digest: sha512.to_ascii_lowercase(),
        })
    } else if let Some(sha1) = hashes
        .sha1
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Ok(ExpectedChecksum {
            algorithm: HashAlgorithm::Sha1,
            hex_digest: sha1.to_ascii_lowercase(),
        })
    } else {
        Err(CoreError::validation(
            Some("hashes".to_string()),
            "mrpack file entry is missing both sha512 and sha1 hashes",
        ))
    }
}

fn loader_to_modrinth_str(loader: LoaderKind) -> &'static str {
    match loader {
        LoaderKind::Fabric => "fabric",
        LoaderKind::Quilt => "quilt",
        LoaderKind::Forge => "forge",
        LoaderKind::NeoForge => "neoforge",
        LoaderKind::Vanilla => "vanilla",
    }
}

fn mrpack_progress(
    task_id: &str,
    kind: &str,
    step: &str,
    current: u64,
    total: u64,
    message: String,
    state: TaskState,
) -> TaskProgressEvent {
    TaskProgressEvent {
        task_id: task_id.to_string(),
        kind: kind.to_string(),
        step: step.to_string(),
        current,
        total,
        bytes_per_sec: None,
        message,
        state,
    }
}

fn file_matches_hashes(path: &Path, hashes: &MrpackHashes) -> bool {
    if !path.is_file() {
        return false;
    }
    if let Some(expected) = hashes
        .sha512
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return compute_file_hash(path, HashAlgorithm::Sha512)
            .map(|actual| actual.eq_ignore_ascii_case(expected))
            .unwrap_or(false);
    }
    if let Some(expected) = hashes
        .sha1
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return compute_file_hash(path, HashAlgorithm::Sha1)
            .map(|actual| actual.eq_ignore_ascii_case(expected))
            .unwrap_or(false);
    }
    false
}

/// Extracts `overrides/` first, then `client-overrides/` on top, returning both relative file lists.
fn apply_mrpack_overrides(
    mrpack_path: &Path,
    game_root: &Path,
) -> CoreResult<(Vec<String>, Vec<String>)> {
    let file = File::open(mrpack_path)?;
    let mut archive = ZipArchive::new(file)
        .map_err(|err| CoreError::storage(format!("failed to read mrpack archive: {err}")))?;

    let mut override_entries: Vec<(usize, String)> = Vec::new();
    let mut client_override_entries: Vec<(usize, String)> = Vec::new();

    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|err| CoreError::storage(format!("failed to read zip entry {i}: {err}")))?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().replace('\\', "/");
        if let Some(rel) = name.strip_prefix("overrides/")
            && !rel.is_empty()
        {
            let clean = sanitize_mrpack_rel_path(rel)?;
            override_entries.push((i, clean));
        } else if let Some(rel) = name.strip_prefix("client-overrides/")
            && !rel.is_empty()
        {
            let clean = sanitize_mrpack_rel_path(rel)?;
            client_override_entries.push((i, clean));
        }
    }

    let mut applied_overrides = Vec::with_capacity(override_entries.len());
    for (idx, rel) in override_entries {
        let mut entry = archive
            .by_index(idx)
            .map_err(|err| CoreError::storage(format!("failed to extract override: {err}")))?;
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf)?;
        let dest = game_root.join(&rel);
        write_bytes_atomic(&dest, &buf)?;
        applied_overrides.push(rel);
    }

    let mut applied_client_overrides = Vec::with_capacity(client_override_entries.len());
    for (idx, rel) in client_override_entries {
        let mut entry = archive.by_index(idx).map_err(|err| {
            CoreError::storage(format!("failed to extract client-override: {err}"))
        })?;
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf)?;
        let dest = game_root.join(&rel);
        write_bytes_atomic(&dest, &buf)?;
        applied_client_overrides.push(rel);
    }

    Ok((applied_overrides, applied_client_overrides))
}

fn mrpack_dir(instance_dir: &Path) -> PathBuf {
    instance_dir.join("mrpack")
}

fn save_mrpack_tracking(
    instance_dir: &Path,
    raw_index_json: &str,
    state: &MrpackTrackedState,
) -> CoreResult<()> {
    let dir = mrpack_dir(instance_dir);
    std::fs::create_dir_all(&dir)?;
    write_bytes_atomic(&dir.join("modrinth.index.json"), raw_index_json.as_bytes())?;
    write_json_atomic(&dir.join("state.json"), state)?;
    Ok(())
}

fn load_mrpack_tracking(instance_dir: &Path) -> CoreResult<MrpackTrackedState> {
    let dir = mrpack_dir(instance_dir);
    if let Some(state) = read_json_optional::<MrpackTrackedState>(&dir.join("state.json"))? {
        return Ok(state);
    }
    if let Some(index) = read_json_optional::<MrpackIndex>(&dir.join("modrinth.index.json"))? {
        let files = index
            .files
            .into_iter()
            .filter_map(|f| {
                let norm = sanitize_mrpack_rel_path(&f.path).ok()?;
                Some(MrpackTrackedFile {
                    installed_rel_path: norm.clone(),
                    normalized_path: norm,
                    sha512: f.hashes.sha512,
                    sha1: f.hashes.sha1,
                })
            })
            .collect();
        return Ok(MrpackTrackedState {
            schema_version: 1,
            files,
            overrides: Vec::new(),
            client_overrides: Vec::new(),
        });
    }
    Ok(MrpackTrackedState::default())
}

fn remove_empty_parent_dirs(path: &Path, stop_at: &Path) {
    let mut current = path.parent();
    while let Some(dir) = current {
        if dir == stop_at || !dir.starts_with(stop_at) {
            break;
        }
        if std::fs::remove_dir(dir).is_err() {
            break;
        }
        current = dir.parent();
    }
}

fn collect_game_files(root: &Path, dir: &Path, out: &mut Vec<String>) -> CoreResult<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in std::fs::read_dir(dir)?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_game_files(root, &path, out)?;
        } else if path.is_file()
            && let Ok(rel) = path.strip_prefix(root)
        {
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            out.push(rel_str);
        }
    }
    Ok(())
}

fn matches_path_prefix(rel_path: &str, prefix: &str) -> bool {
    let p = prefix.trim_matches('/');
    if p.is_empty() {
        return false;
    }
    rel_path == p || rel_path.starts_with(&format!("{p}/"))
}

fn release_type_matches_channel(release_type: &str, channel: ReleaseChannel) -> bool {
    match channel {
        ReleaseChannel::Release => release_type.eq_ignore_ascii_case("release"),
        ReleaseChannel::Beta => {
            release_type.eq_ignore_ascii_case("release")
                || release_type.eq_ignore_ascii_case("beta")
        }
        ReleaseChannel::Alpha => true,
    }
}

impl ContentService {
    /// Inspects a local `.mrpack` archive without creating an instance, validating paths and metadata.
    pub fn mrpack_inspect_file(&self, mrpack_path: &str) -> CoreResult<MrpackInspectResult> {
        let path = Path::new(mrpack_path);
        let (index, _raw, overrides_count) = read_mrpack_archive_meta(path)?;
        let (mc_version, loader, loader_version) = parse_mrpack_dependencies(&index.dependencies)?;

        let mut required_files_count = 0u32;
        let mut unsupported_files_count = 0u32;
        let mut optional_files = Vec::new();
        let mut total_download_bytes = 0u64;

        for entry in &index.files {
            let norm = sanitize_mrpack_rel_path(&entry.path)?;
            match parse_client_env(entry.env.as_ref()) {
                ClientEnvMode::Unsupported => {
                    unsupported_files_count += 1;
                }
                ClientEnvMode::Optional => {
                    optional_files.push(MrpackOptionalFileInfo {
                        path: norm,
                        file_size: entry.file_size,
                    });
                    total_download_bytes = total_download_bytes.saturating_add(entry.file_size);
                }
                ClientEnvMode::Required => {
                    required_files_count += 1;
                    total_download_bytes = total_download_bytes.saturating_add(entry.file_size);
                }
            }
        }

        Ok(MrpackInspectResult {
            name: index.name,
            version_id: index.version_id,
            summary: index.summary,
            minecraft_version: mc_version,
            loader,
            loader_version,
            required_files_count,
            optional_files,
            unsupported_files_count,
            overrides_count,
            total_download_bytes,
        })
    }

    /// Searches Modrinth modpacks (`project_type:modpack`).
    pub async fn mrpack_search_modpacks(
        &self,
        query: &ModpackSearchQuery,
        cancel: &CancellationToken,
    ) -> CoreResult<ModSearchResponse> {
        let limit = query.limit.clamp(1, 100);
        let mut facets: Vec<Vec<String>> = vec![vec!["project_type:modpack".to_string()]];

        if let Some(mc_ver) = query
            .minecraft_version
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let mc_facet = mc_ver.replace(" Pre-Release ", "-pre").replace(' ', "-");
            facets.push(vec![format!("versions:{mc_facet}")]);
        }

        if let Some(loader) = query.loader {
            match loader {
                LoaderKind::Fabric => facets.push(vec!["categories:fabric".to_string()]),
                LoaderKind::Quilt => facets.push(vec![
                    "categories:quilt".to_string(),
                    "categories:fabric".to_string(),
                ]),
                LoaderKind::Forge => facets.push(vec!["categories:forge".to_string()]),
                LoaderKind::NeoForge => facets.push(vec!["categories:neoforge".to_string()]),
                LoaderKind::Vanilla => {}
            }
        }

        for cat in &query.categories {
            let trimmed = cat.trim();
            if !trimmed.is_empty() {
                facets.push(vec![format!("categories:{trimmed}")]);
            }
        }

        if query.open_source_only {
            facets.push(vec!["open_source:true".to_string()]);
        }

        let facets_json = serde_json::to_string(&facets)?;
        let mut url = Url::parse(&format!("{}/search", self.modrinth_base_url))
            .map_err(|err| CoreError::storage(format!("invalid modrinth url: {err}")))?;
        url.query_pairs_mut()
            .append_pair("query", query.query.trim())
            .append_pair("offset", &query.offset.to_string())
            .append_pair("limit", &limit.to_string())
            .append_pair("index", query.sort.as_api_str())
            .append_pair("facets", &facets_json);

        #[derive(Deserialize)]
        struct ApiHit {
            project_id: String,
            slug: String,
            title: String,
            description: String,
            icon_url: Option<String>,
            author: String,
            downloads: u64,
            #[serde(default)]
            categories: Vec<String>,
        }
        #[derive(Deserialize)]
        struct ApiSearch {
            hits: Vec<ApiHit>,
            total_hits: u64,
            offset: u32,
            limit: u32,
        }

        let raw: ApiSearch = self.net.get_json(url.as_str(), cancel).await?;
        Ok(ModSearchResponse {
            hits: raw
                .hits
                .into_iter()
                .map(|h| ModProjectSummary {
                    project_id: h.project_id,
                    slug: h.slug,
                    title: h.title,
                    description: h.description,
                    icon_url: h.icon_url,
                    author: h.author,
                    downloads: h.downloads,
                    categories: h.categories,
                })
                .collect(),
            total_hits: raw.total_hits,
            offset: raw.offset,
            limit: raw.limit,
        })
    }

    /// Lists versions of a Modrinth modpack project (optionally filtered by MC version and loader).
    pub async fn mrpack_list_modpack_versions(
        &self,
        project_id: &str,
        minecraft_version: Option<&str>,
        loader: Option<LoaderKind>,
        cancel: &CancellationToken,
    ) -> CoreResult<Vec<ModVersionSummary>> {
        let mut url = Url::parse(&format!(
            "{}/project/{}/version",
            self.modrinth_base_url,
            project_id.trim()
        ))
        .map_err(|err| CoreError::storage(format!("invalid modrinth url: {err}")))?;

        {
            let mut pairs = url.query_pairs_mut();
            if let Some(mc) = minecraft_version.map(str::trim).filter(|s| !s.is_empty()) {
                let gv = serde_json::to_string(&[mc])?;
                pairs.append_pair("game_versions", &gv);
            }
            if let Some(l) = loader
                && l != LoaderKind::Vanilla
            {
                let loaders_json = serde_json::to_string(&[loader_to_modrinth_str(l)])?;
                pairs.append_pair("loaders", &loaders_json);
            }
        }

        #[derive(Deserialize)]
        struct ApiVersionFile {
            url: String,
            filename: String,
            #[serde(default)]
            primary: bool,
            size: u64,
            #[serde(default)]
            hashes: HashMap<String, String>,
        }
        #[derive(Deserialize)]
        struct ApiDep {
            project_id: Option<String>,
            version_id: Option<String>,
            dependency_type: String,
        }
        #[derive(Deserialize)]
        struct ApiVersion {
            id: String,
            project_id: String,
            version_number: String,
            name: String,
            version_type: String,
            date_published: String,
            changelog: Option<String>,
            #[serde(default)]
            dependencies: Vec<ApiDep>,
            files: Vec<ApiVersionFile>,
        }

        let raw: Vec<ApiVersion> = self.net.get_json(url.as_str(), cancel).await?;
        let mut out = Vec::new();
        for v in raw {
            let file = v
                .files
                .iter()
                .find(|f| f.primary && f.filename.to_ascii_lowercase().ends_with(".mrpack"))
                .or_else(|| {
                    v.files
                        .iter()
                        .find(|f| f.filename.to_ascii_lowercase().ends_with(".mrpack"))
                })
                .or_else(|| v.files.iter().find(|f| f.primary))
                .or_else(|| v.files.first());

            let Some(f) = file else {
                continue;
            };
            let _ = &f.url;
            out.push(ModVersionSummary {
                version_id: v.id,
                project_id: v.project_id,
                version_number: v.version_number,
                name: v.name,
                release_type: v.version_type,
                date_published_utc: v.date_published,
                file_name: f.filename.clone(),
                file_size: f.size,
                sha512: f.hashes.get("sha512").cloned().unwrap_or_default(),
                changelog: v.changelog,
                dependencies: v
                    .dependencies
                    .into_iter()
                    .map(|d| ModVersionDependency {
                        project_id: d.project_id,
                        version_id: d.version_id,
                        dependency_type: d.dependency_type,
                    })
                    .collect(),
            });
        }
        Ok(out)
    }

    async fn download_mrpack_file_entry(
        &self,
        entry: &MrpackIndexFile,
        dest: &Path,
        cancel: &CancellationToken,
    ) -> CoreResult<()> {
        if entry.downloads.is_empty() {
            return Err(CoreError::validation(
                Some("downloads".to_string()),
                format!("mrpack file '{}' has no download URLs", entry.path),
            ));
        }

        let expected = expected_checksum_for_entry(&entry.hashes)?;
        let test_host = self.mrpack_test_allowed_host.as_deref();
        let mut valid_urls: Vec<Url> = Vec::new();
        let mut last_validation_err: Option<CoreError> = None;

        for raw_url in &entry.downloads {
            match validate_mrpack_download_url(raw_url, test_host) {
                Ok(u) => valid_urls.push(u),
                Err(err) => last_validation_err = Some(err),
            }
        }

        if valid_urls.is_empty() {
            return Err(last_validation_err.unwrap_or_else(|| {
                CoreError::validation(
                    Some("downloads".to_string()),
                    format!("no allowed download URLs for '{}'", entry.path),
                )
            }));
        }

        let mut last_err: Option<CoreError> = None;
        for url in valid_urls {
            match self
                .net
                .download_cached(url.as_str(), dest, Some(&expected), false, false, cancel, None)
                .await
            {
                Ok(()) => return Ok(()),
                Err(CoreError::Cancelled) => return Err(CoreError::Cancelled),
                Err(err) => last_err = Some(err),
            }
        }

        Err(last_err.unwrap_or_else(|| {
            CoreError::storage(format!("failed to download mrpack file '{}'", entry.path))
        }))
    }

    async fn download_mrpack_from_modrinth(
        &self,
        project_id: &str,
        version_id: Option<&str>,
        cancel: &CancellationToken,
    ) -> CoreResult<(PathBuf, String, String)> {
        #[derive(Deserialize)]
        struct ApiFile {
            url: String,
            filename: String,
            #[serde(default)]
            primary: bool,
            #[serde(default)]
            hashes: HashMap<String, String>,
        }
        #[derive(Deserialize)]
        struct ApiVer {
            id: String,
            project_id: String,
            version_number: String,
            files: Vec<ApiFile>,
        }

        let ver: ApiVer = if let Some(vid) = version_id.map(str::trim).filter(|s| !s.is_empty()) {
            let url = format!("{}/version/{vid}", self.modrinth_base_url);
            self.net.get_json(&url, cancel).await?
        } else {
            let url = format!("{}/project/{}/version", self.modrinth_base_url, project_id.trim());
            let versions: Vec<ApiVer> = self.net.get_json(&url, cancel).await?;
            versions.into_iter().next().ok_or_else(|| {
                CoreError::not_found("modpack_version", project_id)
            })?
        };

        let mrpack_file = ver
            .files
            .iter()
            .find(|f| f.primary && f.filename.to_ascii_lowercase().ends_with(".mrpack"))
            .or_else(|| {
                ver.files
                    .iter()
                    .find(|f| f.filename.to_ascii_lowercase().ends_with(".mrpack"))
            })
            .or_else(|| ver.files.first())
            .ok_or_else(|| {
                CoreError::validation(
                    Some("versionId".to_string()),
                    format!("modpack version '{}' has no downloadable .mrpack file", ver.id),
                )
            })?;

        validate_mrpack_download_url(&mrpack_file.url, self.mrpack_test_allowed_host.as_deref())?;

        let checksum = if let Some(sha512) = mrpack_file.hashes.get("sha512") {
            Some(ExpectedChecksum {
                algorithm: HashAlgorithm::Sha512,
                hex_digest: sha512.clone(),
            })
        } else {
            mrpack_file.hashes.get("sha1").map(|sha1| ExpectedChecksum {
                algorithm: HashAlgorithm::Sha1,
                hex_digest: sha1.clone(),
            })
        };

        let tmp_dir = self.paths.instances_dir().join(".tmp").join("mrpack-downloads");
        std::fs::create_dir_all(&tmp_dir)?;
        let tmp_file = tmp_dir.join(format!("{}-{}.mrpack", ver.project_id, ver.id));

        self.net
            .download_cached(
                &mrpack_file.url,
                &tmp_file,
                checksum.as_ref(),
                false,
                false,
                cancel,
                None,
            )
            .await?;

        Ok((tmp_file, ver.id, ver.version_number))
    }

    /// Imports a local `.mrpack` file into a new managed Onyx instance.
    pub async fn mrpack_import_file<F>(
        &self,
        mrpack_path: &str,
        input: MrpackImportInput,
        task_id: &str,
        cancel: &CancellationToken,
        on_progress: F,
    ) -> CoreResult<MrpackImportResult>
    where
        F: Fn(TaskProgressEvent) + Send + Sync + 'static,
    {
        self.mrpack_import_internal(
            Path::new(mrpack_path),
            input,
            None,
            None,
            task_id,
            cancel,
            Arc::new(on_progress),
        )
        .await
    }

    /// Downloads a Modrinth modpack directly (by `project_id` and optional `version_id`) and imports it as a managed instance.
    pub async fn mrpack_install_from_modrinth<F>(
        &self,
        project_id: &str,
        version_id: Option<&str>,
        input: MrpackImportInput,
        task_id: &str,
        cancel: &CancellationToken,
        on_progress: F,
    ) -> CoreResult<MrpackImportResult>
    where
        F: Fn(TaskProgressEvent) + Send + Sync + 'static,
    {
        let on_progress = Arc::new(on_progress);
        on_progress(mrpack_progress(
            task_id,
            "mrpack_import",
            "mrpack_download_archive",
            0,
            1,
            format!("Baixando modpack {project_id} do Modrinth..."),
            TaskState::Running,
        ));

        let (tmp_mrpack, resolved_version_id, _version_number) = self
            .download_mrpack_from_modrinth(project_id, version_id, cancel)
            .await?;

        let res = self
            .mrpack_import_internal(
                &tmp_mrpack,
                input,
                Some(project_id.trim().to_string()),
                Some(resolved_version_id),
                task_id,
                cancel,
                on_progress,
            )
            .await;

        let _ = std::fs::remove_file(&tmp_mrpack);
        res
    }

    #[allow(clippy::too_many_arguments)]
    async fn mrpack_import_internal(
        &self,
        mrpack_path: &Path,
        input: MrpackImportInput,
        project_id: Option<String>,
        version_id: Option<String>,
        task_id: &str,
        cancel: &CancellationToken,
        on_progress: Arc<dyn Fn(TaskProgressEvent) + Send + Sync>,
    ) -> CoreResult<MrpackImportResult> {
        let (index, raw_index, _overrides_count) = read_mrpack_archive_meta(mrpack_path)?;
        let (mc_version, loader, loader_version) = parse_mrpack_dependencies(&index.dependencies)?;

        let policy = input.optional_policy.unwrap_or_default();
        let (planned, optional_skipped, unsupported_skipped) =
            plan_mrpack_files(&index, policy, input.selected_optional_paths.as_deref())?;

        // Validate every planned download URL upfront before creating the instance.
        for item in &planned {
            let mut has_valid = false;
            let mut last_err = None;
            for u in &item.entry.downloads {
                match validate_mrpack_download_url(u, self.mrpack_test_allowed_host.as_deref()) {
                    Ok(_) => {
                        has_valid = true;
                        break;
                    }
                    Err(e) => last_err = Some(e),
                }
            }
            if !has_valid {
                return Err(last_err.unwrap_or_else(|| {
                    CoreError::validation(
                        Some("downloads".to_string()),
                        format!("mrpack file '{}' has no valid download URLs", item.entry.path),
                    )
                }));
            }
            expected_checksum_for_entry(&item.entry.hashes)?;
        }

        let instance_name = input
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&index.name)
            .to_string();

        let created = self.instances.create(CreateInstanceInput {
            name: instance_name,
            minecraft_version: mc_version,
            loader,
            loader_version,
            icon_key: input.icon_key,
            group_id: input.group_id,
            notes: index.summary.clone(),
        })?;

        let instance_id = created.id.clone();
        let instance_dir = self.paths.instance_dir(&instance_id);
        let game_root = self.paths.instance_game_root(&instance_id);

        let result: CoreResult<MrpackImportResult> = async {
            let total_files = planned.len() as u64;
            let completed = Arc::new(AtomicU64::new(0));
            let sem = Arc::new(Semaphore::new(MRPACK_DOWNLOAD_CONCURRENCY));

            on_progress(mrpack_progress(
                task_id,
                "mrpack_import",
                "mrpack_download_files",
                0,
                total_files.max(1),
                format!("Baixando {total_files} arquivo(s) do modpack..."),
                TaskState::Running,
            ));

            let futs = planned.iter().map(|item| {
                let svc = self.clone();
                let item = item.clone();
                let dest = game_root.join(&item.installed_rel_path);
                let sem = sem.clone();
                let completed = completed.clone();
                let cancel = cancel.clone();
                let on_progress = on_progress.clone();
                let task_id = task_id.to_string();
                async move {
                    let _permit = sem
                        .acquire_owned()
                        .await
                        .map_err(|_| CoreError::Cancelled)?;
                    if cancel.is_cancelled() {
                        return Err(CoreError::Cancelled);
                    }
                    svc.download_mrpack_file_entry(&item.entry, &dest, &cancel)
                        .await?;
                    let done = completed.fetch_add(1, Ordering::Relaxed) + 1;
                    on_progress(mrpack_progress(
                        &task_id,
                        "mrpack_import",
                        "mrpack_download_files",
                        done,
                        total_files.max(1),
                        format!("Baixado {done}/{total_files}: {}", item.normalized_path),
                        TaskState::Running,
                    ));
                    Ok::<MrpackTrackedFile, CoreError>(MrpackTrackedFile {
                        normalized_path: item.normalized_path,
                        installed_rel_path: item.installed_rel_path,
                        sha512: item.entry.hashes.sha512.clone(),
                        sha1: item.entry.hashes.sha1.clone(),
                    })
                }
            });

            let tracked_files = try_join_all(futs).await?;

            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }

            on_progress(mrpack_progress(
                task_id,
                "mrpack_import",
                "mrpack_apply_overrides",
                0,
                1,
                "Aplicando overrides do modpack...".to_string(),
                TaskState::Running,
            ));

            let (overrides, client_overrides) = apply_mrpack_overrides(mrpack_path, &game_root)?;
            let overrides_applied = (overrides.len() + client_overrides.len()) as u32;

            let tracked_state = MrpackTrackedState {
                schema_version: 1,
                files: tracked_files,
                overrides,
                client_overrides,
            };
            save_mrpack_tracking(&instance_dir, &raw_index, &tracked_state)?;

            let managed = ManagedPackMetadata {
                provider: "modrinth".to_string(),
                project_id,
                version_id,
                name: index.name.clone(),
                version_number: index.version_id.clone(),
                summary: index.summary.clone(),
            };
            let manifest = self.instances.set_managed_pack(&instance_id, Some(managed))?;

            // Sync installed mods into SQLite content_index.
            let _ = self.list_installed_mods(&instance_id);

            on_progress(mrpack_progress(
                task_id,
                "mrpack_import",
                "mrpack_done",
                1,
                1,
                format!("Modpack '{}' importado com sucesso.", manifest.name),
                TaskState::Succeeded,
            ));

            Ok(MrpackImportResult {
                manifest,
                files_downloaded: planned.len() as u32,
                optional_skipped,
                unsupported_skipped,
                overrides_applied,
            })
        }
        .await;

        if result.is_err() {
            // Rollback newly created instance on failure or cancellation.
            let _ = self.instances.delete(&instance_id, false);
        }

        result
    }

    /// Checks whether a managed Modrinth modpack instance has a newer version available.
    pub async fn mrpack_check_update(
        &self,
        instance_id: &str,
        channel: Option<ReleaseChannel>,
        cancel: &CancellationToken,
    ) -> CoreResult<MrpackUpdateCheckResult> {
        let manifest = self.instances.get(instance_id)?;
        let managed = manifest.managed_pack.ok_or_else(|| {
            CoreError::validation(
                Some("instanceId".to_string()),
                "instance is not linked to a managed Modrinth modpack",
            )
        })?;
        let project_id = managed.project_id.as_deref().ok_or_else(|| {
            CoreError::validation(
                Some("projectId".to_string()),
                "managed modpack has no Modrinth projectId (imported from local file without project link)",
            )
        })?;

        let channel = channel.unwrap_or(ReleaseChannel::Release);
        let versions = self
            .mrpack_list_modpack_versions(
                project_id,
                Some(&manifest.minecraft_version),
                Some(manifest.loader),
                cancel,
            )
            .await?;

        let latest = versions
            .into_iter()
            .find(|v| release_type_matches_channel(&v.release_type, channel));

        let update_available = match &latest {
            Some(v) => {
                if let Some(current_vid) = managed.version_id.as_deref() {
                    v.version_id != current_vid
                } else {
                    v.version_number != managed.version_number
                }
            }
            None => false,
        };

        Ok(MrpackUpdateCheckResult {
            instance_id: instance_id.to_string(),
            managed_pack: managed,
            update_available,
            latest_version: latest,
        })
    }

    /// Incrementally updates a managed modpack instance by hash diff, preserving user-added files.
    pub async fn mrpack_update_instance<F>(
        &self,
        instance_id: &str,
        input: MrpackUpdateInput,
        task_id: &str,
        cancel: &CancellationToken,
        on_progress: F,
    ) -> CoreResult<MrpackUpdateResult>
    where
        F: Fn(TaskProgressEvent) + Send + Sync + 'static,
    {
        if matches!(
            self.instances.get_run_state(instance_id),
            InstanceRunState::Preparing | InstanceRunState::Running | InstanceRunState::Stopping
        ) {
            return Err(CoreError::Conflict {
                message: format!(
                    "cannot update modpack while instance {instance_id} is running"
                ),
            });
        }

        let on_progress = Arc::new(on_progress);
        let manifest = self.instances.get(instance_id)?;
        let existing_managed = manifest.managed_pack.clone();

        let _ = self.instances.maybe_create_auto_backup(
            instance_id,
            crate::instance::InstanceBackupReason::BeforeModpackUpdate,
            format!("Auto-backup antes de atualizar modpack '{}'", manifest.name),
        );

        let (mrpack_path, temp_to_delete, resolved_project_id, resolved_version_id) =
            if let Some(local_path) = input
                .local_mrpack_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                (
                    PathBuf::from(local_path),
                    None,
                    existing_managed.as_ref().and_then(|m| m.project_id.clone()),
                    None,
                )
            } else {
                let project_id = existing_managed
                    .as_ref()
                    .and_then(|m| m.project_id.clone())
                    .ok_or_else(|| {
                        CoreError::validation(
                            Some("instanceId".to_string()),
                            "instance has no linked Modrinth projectId; provide localMrpackPath to update locally",
                        )
                    })?;

                on_progress(mrpack_progress(
                    task_id,
                    "mrpack_update",
                    "mrpack_download_archive",
                    0,
                    1,
                    "Baixando nova versao do modpack...".to_string(),
                    TaskState::Running,
                ));

                let (tmp, vid, _ver_num) = self
                    .download_mrpack_from_modrinth(
                        &project_id,
                        input.target_version_id.as_deref(),
                        cancel,
                    )
                    .await?;
                (tmp.clone(), Some(tmp), Some(project_id), Some(vid))
            };

        let result = self
            .mrpack_apply_incremental_update(
                instance_id,
                &mrpack_path,
                input.optional_policy.unwrap_or_default(),
                input.selected_optional_paths.as_deref(),
                resolved_project_id,
                resolved_version_id,
                task_id,
                cancel,
                on_progress,
            )
            .await;

        if let Some(tmp) = temp_to_delete {
            let _ = std::fs::remove_file(tmp);
        }

        result
    }

    #[allow(clippy::too_many_arguments)]
    async fn mrpack_apply_incremental_update(
        &self,
        instance_id: &str,
        mrpack_path: &Path,
        optional_policy: MrpackOptionalPolicy,
        selected_optional_paths: Option<&[String]>,
        project_id: Option<String>,
        version_id: Option<String>,
        task_id: &str,
        cancel: &CancellationToken,
        on_progress: Arc<dyn Fn(TaskProgressEvent) + Send + Sync>,
    ) -> CoreResult<MrpackUpdateResult> {
        let (new_index, raw_index, _overrides_count) = read_mrpack_archive_meta(mrpack_path)?;
        let (mc_version, loader, loader_version) =
            parse_mrpack_dependencies(&new_index.dependencies)?;
        let (planned, _opt_skipped, _unsup_skipped) =
            plan_mrpack_files(&new_index, optional_policy, selected_optional_paths)?;

        // Pre-validate all URLs and checksums before mutating anything.
        for item in &planned {
            let mut has_valid = false;
            let mut last_err = None;
            for u in &item.entry.downloads {
                match validate_mrpack_download_url(u, self.mrpack_test_allowed_host.as_deref()) {
                    Ok(_) => {
                        has_valid = true;
                        break;
                    }
                    Err(e) => last_err = Some(e),
                }
            }
            if !has_valid {
                return Err(last_err.unwrap_or_else(|| {
                    CoreError::validation(
                        Some("downloads".to_string()),
                        format!("mrpack file '{}' has no valid download URLs", item.entry.path),
                    )
                }));
            }
            expected_checksum_for_entry(&item.entry.hashes)?;
        }

        let instance_dir = self.paths.instance_dir(instance_id);
        let game_root = self.paths.instance_game_root(instance_id);
        let prev_state = load_mrpack_tracking(&instance_dir)?;

        let prev_by_norm: HashMap<String, MrpackTrackedFile> = prev_state
            .files
            .iter()
            .map(|f| (f.normalized_path.clone(), f.clone()))
            .collect();

        let mut to_download: Vec<PlannedMrpackFile> = Vec::new();
        let mut new_tracked_files: Vec<MrpackTrackedFile> = Vec::new();
        let mut added_count = 0u32;
        let mut updated_count = 0u32;
        let mut unchanged_count = 0u32;
        let mut stale_paths_to_remove: Vec<String> = Vec::new();

        for item in &planned {
            let target_path = game_root.join(&item.installed_rel_path);
            if let Some(prev) = prev_by_norm.get(&item.normalized_path) {
                let prev_disk = game_root.join(&prev.installed_rel_path);
                if prev.installed_rel_path == item.installed_rel_path
                    && file_matches_hashes(&target_path, &item.entry.hashes)
                {
                    unchanged_count += 1;
                    new_tracked_files.push(MrpackTrackedFile {
                        normalized_path: item.normalized_path.clone(),
                        installed_rel_path: item.installed_rel_path.clone(),
                        sha512: item.entry.hashes.sha512.clone(),
                        sha1: item.entry.hashes.sha1.clone(),
                    });
                    continue;
                }
                if prev.installed_rel_path != item.installed_rel_path && prev_disk.is_file() {
                    stale_paths_to_remove.push(prev.installed_rel_path.clone());
                }
                updated_count += 1;
                to_download.push(item.clone());
            } else if file_matches_hashes(&target_path, &item.entry.hashes) {
                unchanged_count += 1;
                new_tracked_files.push(MrpackTrackedFile {
                    normalized_path: item.normalized_path.clone(),
                    installed_rel_path: item.installed_rel_path.clone(),
                    sha512: item.entry.hashes.sha512.clone(),
                    sha1: item.entry.hashes.sha1.clone(),
                });
            } else {
                added_count += 1;
                to_download.push(item.clone());
            }
        }

        let total_dl = to_download.len() as u64;
        if total_dl > 0 {
            let completed = Arc::new(AtomicU64::new(0));
            let sem = Arc::new(Semaphore::new(MRPACK_DOWNLOAD_CONCURRENCY));

            on_progress(mrpack_progress(
                task_id,
                "mrpack_update",
                "mrpack_update_download",
                0,
                total_dl,
                format!("Baixando {total_dl} arquivo(s) novos/atualizados..."),
                TaskState::Running,
            ));

            let futs = to_download.iter().map(|item| {
                let svc = self.clone();
                let item = item.clone();
                let dest = game_root.join(&item.installed_rel_path);
                let sem = sem.clone();
                let completed = completed.clone();
                let cancel = cancel.clone();
                let on_progress = on_progress.clone();
                let task_id = task_id.to_string();
                async move {
                    let _permit = sem
                        .acquire_owned()
                        .await
                        .map_err(|_| CoreError::Cancelled)?;
                    if cancel.is_cancelled() {
                        return Err(CoreError::Cancelled);
                    }
                    svc.download_mrpack_file_entry(&item.entry, &dest, &cancel)
                        .await?;
                    let done = completed.fetch_add(1, Ordering::Relaxed) + 1;
                    on_progress(mrpack_progress(
                        &task_id,
                        "mrpack_update",
                        "mrpack_update_download",
                        done,
                        total_dl,
                        format!("Atualizado {done}/{total_dl}: {}", item.normalized_path),
                        TaskState::Running,
                    ));
                    Ok::<MrpackTrackedFile, CoreError>(MrpackTrackedFile {
                        normalized_path: item.normalized_path,
                        installed_rel_path: item.installed_rel_path,
                        sha512: item.entry.hashes.sha512.clone(),
                        sha1: item.entry.hashes.sha1.clone(),
                    })
                }
            });

            let downloaded_tracked = try_join_all(futs).await?;
            new_tracked_files.extend(downloaded_tracked);
        }

        let new_installed_set: HashSet<String> = new_tracked_files
            .iter()
            .map(|f| f.installed_rel_path.clone())
            .collect();

        // Apply new overrides and client-overrides on top.
        let (new_overrides, new_client_overrides) = apply_mrpack_overrides(mrpack_path, &game_root)?;
        let overrides_applied = (new_overrides.len() + new_client_overrides.len()) as u32;

        let new_override_set: HashSet<String> = new_overrides
            .iter()
            .chain(new_client_overrides.iter())
            .cloned()
            .collect();

        // Remove ONLY files tracked by the previous modpack that are no longer part of the new modpack.
        let mut removed_count = 0u32;
        let mut candidates_to_remove: BTreeSet<String> = BTreeSet::new();
        for prev in &prev_state.files {
            if !new_installed_set.contains(&prev.installed_rel_path)
                && !new_override_set.contains(&prev.installed_rel_path)
            {
                candidates_to_remove.insert(prev.installed_rel_path.clone());
            }
        }
        for stale in stale_paths_to_remove {
            if !new_installed_set.contains(&stale) && !new_override_set.contains(&stale) {
                candidates_to_remove.insert(stale);
            }
        }
        for prev_ov in prev_state
            .overrides
            .iter()
            .chain(prev_state.client_overrides.iter())
        {
            if !new_override_set.contains(prev_ov) && !new_installed_set.contains(prev_ov) {
                candidates_to_remove.insert(prev_ov.clone());
            }
        }

        for rel in candidates_to_remove {
            let full = game_root.join(&rel);
            if full.is_file() && std::fs::remove_file(&full).is_ok() {
                removed_count += 1;
                remove_empty_parent_dirs(&full, &game_root);
            }
        }

        // Persist updated tracking state.
        let new_state = MrpackTrackedState {
            schema_version: 1,
            files: new_tracked_files,
            overrides: new_overrides,
            client_overrides: new_client_overrides,
        };
        save_mrpack_tracking(&instance_dir, &raw_index, &new_state)?;

        // Update instance MC version / loader / components and managed pack metadata.
        self.instances.update_without_auto_backup(
            instance_id,
            UpdateInstanceInput {
                minecraft_version: Some(mc_version),
                loader: Some(loader),
                loader_version: Some(loader_version),
                ..Default::default()
            },
        )?;

        let managed = ManagedPackMetadata {
            provider: "modrinth".to_string(),
            project_id,
            version_id,
            name: new_index.name,
            version_number: new_index.version_id,
            summary: new_index.summary,
        };
        let manifest = self.instances.set_managed_pack(instance_id, Some(managed))?;

        // Re-sync SQLite content_index with updated mods/.
        let _ = self.list_installed_mods(instance_id);

        on_progress(mrpack_progress(
            task_id,
            "mrpack_update",
            "mrpack_update_done",
            1,
            1,
            format!(
                "Modpack atualizado (+{added_count}, ~{updated_count}, ={unchanged_count}, -{removed_count})."
            ),
            TaskState::Succeeded,
        ));

        Ok(MrpackUpdateResult {
            manifest,
            added_count,
            updated_count,
            unchanged_count,
            removed_count,
            overrides_applied,
        })
    }

    /// Exports an existing instance to a `.mrpack` archive, resolving Modrinth files via SHA-512
    /// into `modrinth.index.json` and packaging remaining files into `overrides/`.
    pub async fn mrpack_export_instance<F>(
        &self,
        instance_id: &str,
        input: MrpackExportInput,
        task_id: &str,
        cancel: &CancellationToken,
        on_progress: F,
    ) -> CoreResult<MrpackExportResult>
    where
        F: Fn(TaskProgressEvent) + Send + Sync + 'static,
    {
        let output_path_trimmed = input.output_path.trim();
        if output_path_trimmed.is_empty() {
            return Err(CoreError::validation(
                Some("outputPath".to_string()),
                "outputPath cannot be empty",
            ));
        }
        let version_id_trimmed = input.version_id.trim();
        if version_id_trimmed.is_empty() {
            return Err(CoreError::validation(
                Some("versionId".to_string()),
                "versionId cannot be empty",
            ));
        }

        let manifest = self.instances.get(instance_id)?;
        let game_root = self.paths.instance_game_root(instance_id);

        on_progress(mrpack_progress(
            task_id,
            "mrpack_export",
            "mrpack_export_scan",
            0,
            1,
            "Escaneando arquivos da instancia...".to_string(),
            TaskState::Running,
        ));

        let mut all_files = Vec::new();
        collect_game_files(&game_root, &game_root, &mut all_files)?;
        all_files.sort();

        let include_prefixes: Option<Vec<String>> = input.include_paths.as_ref().map(|v| {
            v.iter()
                .filter_map(|p| sanitize_mrpack_rel_path(p).ok())
                .collect()
        });
        let extra_excludes: Vec<String> = input
            .exclude_paths
            .as_ref()
            .map(|v| {
                v.iter()
                    .filter_map(|p| sanitize_mrpack_rel_path(p).ok())
                    .collect()
            })
            .unwrap_or_default();

        let selected_files: Vec<String> = all_files
            .into_iter()
            .filter(|rel| {
                if extra_excludes.iter().any(|ex| matches_path_prefix(rel, ex)) {
                    return false;
                }
                if let Some(inc) = &include_prefixes {
                    return inc.iter().any(|p| matches_path_prefix(rel, p));
                }
                !DEFAULT_EXPORT_EXCLUDES
                    .iter()
                    .any(|ex| matches_path_prefix(rel, ex))
            })
            .collect();

        // Hash candidate Modrinth content files (mods/, resourcepacks/, shaderpacks/).
        struct HashedCandidate {
            rel_path: String,
            sha512: String,
            sha1: String,
            size: u64,
            is_disabled: bool,
        }

        let mut candidates: Vec<HashedCandidate> = Vec::new();
        let mut override_only: Vec<String> = Vec::new();

        for rel in selected_files {
            let is_content_dir = rel.starts_with("mods/")
                || rel.starts_with("resourcepacks/")
                || rel.starts_with("shaderpacks/");
            if is_content_dir {
                let full = game_root.join(&rel);
                let size = std::fs::metadata(&full).map(|m| m.len()).unwrap_or(0);
                let sha512 = compute_file_hash(&full, HashAlgorithm::Sha512)?;
                let sha1 = compute_file_hash(&full, HashAlgorithm::Sha1)?;
                candidates.push(HashedCandidate {
                    is_disabled: rel.to_ascii_lowercase().ends_with(".disabled"),
                    rel_path: rel,
                    sha512,
                    sha1,
                    size,
                });
            } else {
                override_only.push(rel);
            }
        }

        // Batch-resolve Modrinth files via POST /v2/version_files (chunked by 100).
        #[derive(Deserialize)]
        struct ApiResolvedFile {
            url: String,
            #[serde(default)]
            hashes: HashMap<String, String>,
        }
        #[derive(Deserialize)]
        struct ApiResolvedVersion {
            files: Vec<ApiResolvedFile>,
        }

        let mut resolved_urls: HashMap<String, String> = HashMap::new();
        if !candidates.is_empty() {
            on_progress(mrpack_progress(
                task_id,
                "mrpack_export",
                "mrpack_export_resolve",
                0,
                candidates.len() as u64,
                format!(
                    "Resolvendo {} arquivo(s) no Modrinth...",
                    candidates.len()
                ),
                TaskState::Running,
            ));

            let hashes: Vec<String> = candidates.iter().map(|c| c.sha512.clone()).collect();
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
                    .post_json::<_, HashMap<String, ApiResolvedVersion>>(&url, &payload, cancel)
                    .await
                {
                    for (hash, ver) in map {
                        if let Some(file) = ver.files.into_iter().find(|f| {
                            f.hashes
                                .get("sha512")
                                .map(|h| h.eq_ignore_ascii_case(&hash))
                                .unwrap_or(false)
                        }) && validate_mrpack_download_url(
                            &file.url,
                            self.mrpack_test_allowed_host.as_deref(),
                        )
                        .is_ok()
                        {
                            resolved_urls.insert(hash.to_ascii_lowercase(), file.url);
                        }
                    }
                }
            }
        }

        let mut index_files: Vec<MrpackIndexFile> = Vec::new();
        let mut overrides_to_pack: Vec<String> = override_only;

        for c in candidates {
            if let Some(download_url) = resolved_urls.get(&c.sha512.to_ascii_lowercase()) {
                let clean_path = if c.is_disabled {
                    c.rel_path
                        .strip_suffix(".disabled")
                        .unwrap_or(&c.rel_path)
                        .to_string()
                } else {
                    c.rel_path.clone()
                };
                let env_client = if c.is_disabled {
                    "optional"
                } else {
                    "required"
                };
                index_files.push(MrpackIndexFile {
                    path: clean_path,
                    hashes: MrpackHashes {
                        sha512: Some(c.sha512),
                        sha1: Some(c.sha1),
                    },
                    env: Some(MrpackEnv {
                        client: Some(env_client.to_string()),
                        server: Some(env_client.to_string()),
                    }),
                    downloads: vec![download_url.clone()],
                    file_size: c.size,
                });
            } else {
                overrides_to_pack.push(c.rel_path);
            }
        }

        let mut dependencies = HashMap::new();
        dependencies.insert("minecraft".to_string(), manifest.minecraft_version.clone());
        if let Some(loader_ver) = &manifest.loader_version {
            match manifest.loader {
                LoaderKind::Fabric => {
                    dependencies.insert("fabric-loader".to_string(), loader_ver.clone());
                }
                LoaderKind::Quilt => {
                    dependencies.insert("quilt-loader".to_string(), loader_ver.clone());
                }
                LoaderKind::Forge => {
                    dependencies.insert("forge".to_string(), loader_ver.clone());
                }
                LoaderKind::NeoForge => {
                    dependencies.insert("neoforge".to_string(), loader_ver.clone());
                }
                LoaderKind::Vanilla => {}
            }
        }

        let pack_name = input
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&manifest.name)
            .to_string();

        let index = MrpackIndex {
            format_version: 1,
            game: "minecraft".to_string(),
            version_id: version_id_trimmed.to_string(),
            name: pack_name,
            summary: input
                .summary
                .filter(|s| !s.trim().is_empty())
                .or_else(|| {
                    if manifest.notes.trim().is_empty() {
                        None
                    } else {
                        Some(manifest.notes.clone())
                    }
                }),
            files: index_files,
            dependencies,
        };

        let out_path = PathBuf::from(output_path_trimmed);
        if let Some(parent) = out_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let tmp_path = crate::storage::atomic::temp_path_for(&out_path);

        on_progress(mrpack_progress(
            task_id,
            "mrpack_export",
            "mrpack_export_zip",
            0,
            (overrides_to_pack.len() + 1) as u64,
            "Empacotando arquivo .mrpack...".to_string(),
            TaskState::Running,
        ));

        let indexed_files_count = index.files.len() as u32;
        let overrides_files_count = overrides_to_pack.len() as u32;

        {
            let file = File::create(&tmp_path)?;
            let mut zip = ZipWriter::new(file);
            let options = SimpleFileOptions::default()
                .compression_method(CompressionMethod::Deflated);

            let index_bytes = serde_json::to_vec_pretty(&index)?;
            zip.start_file("modrinth.index.json", options)
                .map_err(|err| CoreError::storage(format!("zip write error: {err}")))?;
            zip.write_all(&index_bytes)?;

            for rel in &overrides_to_pack {
                if cancel.is_cancelled() {
                    let _ = std::fs::remove_file(&tmp_path);
                    return Err(CoreError::Cancelled);
                }
                let full = game_root.join(rel);
                if !full.is_file() {
                    continue;
                }
                let zip_entry_name = format!("overrides/{rel}");
                zip.start_file(&zip_entry_name, options)
                    .map_err(|err| CoreError::storage(format!("zip write error: {err}")))?;
                let bytes = std::fs::read(&full)?;
                zip.write_all(&bytes)?;
            }

            let finished = zip
                .finish()
                .map_err(|err| CoreError::storage(format!("zip finalize error: {err}")))?;
            finished.sync_all()?;
        }

        crate::storage::atomic::rename_with_retry(&tmp_path, &out_path).map_err(|err| {
            let _ = std::fs::remove_file(&tmp_path);
            CoreError::storage(format!(
                "failed to commit exported mrpack '{}': {err}",
                out_path.display()
            ))
        })?;

        let total_size_bytes = std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);

        on_progress(mrpack_progress(
            task_id,
            "mrpack_export",
            "mrpack_export_done",
            1,
            1,
            format!(
                "Exportacao concluida ({indexed_files_count} indexados, {overrides_files_count} overrides)."
            ),
            TaskState::Succeeded,
        ));

        Ok(MrpackExportResult {
            output_path: out_path.to_string_lossy().to_string(),
            indexed_files_count,
            overrides_files_count,
            total_size_bytes,
        })
    }
}

#[cfg(test)]
mod update_filter_tests {
    use super::*;
    use crate::OnyxCore;
    use crate::instance::{CreateInstanceInput, ManagedPackMetadata};
    use crate::storage::{DataPaths, write_json_atomic};
    use tempfile::TempDir;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn mrpack_check_update_filters_by_instance_mc_version_and_prevents_downgrade() {
        let server = MockServer::start().await;
        // Modrinth returns empty list when filtered to game_versions=["26.3"] & loaders=["fabric"]
        // (i.e. only 26.2 has a Release, so 26.3 must NOT downgrade to 26.2).
        Mock::given(method("GET"))
            .and(path("/v2/project/pack_proj/version"))
            .and(query_param("game_versions", "[\"26.3\"]"))
            .and(query_param("loaders", "[\"fabric\"]"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([])))
            .mount(&server)
            .await;

        let tmp = TempDir::new().expect("tempdir");
        let core = OnyxCore::from_paths(
            DataPaths::from_root(tmp.path().to_path_buf()).expect("paths"),
        )
        .expect("core init");
        let mut inst = core
            .instances
            .create(CreateInstanceInput {
                name: "Pack263".to_string(),
                minecraft_version: "26.3".to_string(),
                loader: LoaderKind::Fabric,
                loader_version: Some("0.16.10".to_string()),
                icon_key: None,
                group_id: None,
                notes: None,
            })
            .expect("create instance");

        inst.managed_pack = Some(ManagedPackMetadata {
            provider: "modrinth".to_string(),
            project_id: Some("pack_proj".to_string()),
            version_id: Some("ver_263_beta".to_string()),
            name: "Pack 26.3".to_string(),
            version_number: "2.0.0-beta".to_string(),
            summary: None,
        });
        write_json_atomic(&core.paths.instance_manifest_file(&inst.id), &inst)
            .expect("save manifest");

        let mut content = core.content.clone();
        content.modrinth_base_url = format!("{}/v2", server.uri());
        let check = content
            .mrpack_check_update(&inst.id, Some(ReleaseChannel::Release), &CancellationToken::new())
            .await
            .expect("check update");

        assert!(!check.update_available);
        assert!(check.latest_version.is_none());
    }
}
