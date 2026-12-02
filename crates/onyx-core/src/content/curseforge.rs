use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use chrono::Utc;
use futures_util::future::try_join_all;
use md5::{Digest as Md5Digest, Md5};
use serde::{Deserialize, Serialize};
use specta::Type;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;
use ulid::Ulid;
use url::Url;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::content::{ContentKind, ContentService, sanitize_filename, sanitize_mrpack_rel_path};
use crate::error::{CoreError, CoreResult};
use crate::instance::{CreateInstanceInput, InstanceManifest, ManagedPackMetadata};
use crate::launch::{TaskProgressEvent, TaskState};
use crate::meta::LoaderKind;
use crate::net::{ExpectedChecksum, HashAlgorithm, compute_file_hash};
use crate::storage::{ContentIndexRecord, write_bytes_atomic};

pub const DEFAULT_CURSEFORGE_API_URL: &str = "https://api.curseforge.com/v1";
pub const CF_GAME_ID_MINECRAFT: u32 = 432;
pub const CF_CLASS_MOD: u32 = 6;
pub const CF_CLASS_RESOURCEPACK: u32 = 12;
pub const CF_CLASS_WORLD: u32 = 17;
pub const CF_CLASS_MODPACK: u32 = 4471;
pub const CF_CLASS_SHADER: u32 = 6552;
pub const CF_CLASS_DATAPACK: u32 = 6945;

const CF_API_KEY_SECRET: &str = "curseforge:api_key";
const CF_DOWNLOAD_CONCURRENCY: usize = 6;
const CF_DEFAULT_EXPORT_EXCLUDES: &[&str] = &[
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum CurseforgeApiKeySource {
    Dpapi,
    Env,
    Bundled,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CurseforgeApiKeyStatus {
    pub configured: bool,
    pub source: CurseforgeApiKeySource,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum CurseforgeContentKind {
    #[default]
    Mod,
    Resourcepack,
    Shader,
    Modpack,
    Datapack,
}

impl CurseforgeContentKind {
    pub fn class_id(self) -> u32 {
        match self {
            Self::Mod => CF_CLASS_MOD,
            Self::Resourcepack => CF_CLASS_RESOURCEPACK,
            Self::Shader => CF_CLASS_SHADER,
            Self::Modpack => CF_CLASS_MODPACK,
            Self::Datapack => CF_CLASS_DATAPACK,
        }
    }

    pub fn target_subdir(self) -> &'static str {
        match self {
            Self::Mod => "mods",
            Self::Resourcepack => "resourcepacks",
            Self::Shader => "shaderpacks",
            Self::Datapack => "datapacks",
            Self::Modpack => "mods",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum CurseforgeSearchSort {
    Featured,
    #[default]
    Popularity,
    LastUpdated,
    Name,
    Author,
    TotalDownloads,
    ReleasedDate,
}

impl CurseforgeSearchSort {
    fn sort_field_id(self) -> u32 {
        match self {
            Self::Featured => 1,
            Self::Popularity => 2,
            Self::LastUpdated => 3,
            Self::Name => 4,
            Self::Author => 5,
            Self::TotalDownloads => 6,
            Self::ReleasedDate => 11,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CurseforgeSearchQuery {
    pub query: String,
    #[serde(default)]
    pub kind: CurseforgeContentKind,
    pub minecraft_version: Option<String>,
    pub loader: Option<LoaderKind>,
    pub offset: u32,
    pub limit: u32,
    #[serde(default)]
    pub sort: CurseforgeSearchSort,
    pub category_id: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CurseforgeProjectSummary {
    pub mod_id: u32,
    pub slug: String,
    pub name: String,
    pub summary: String,
    pub icon_url: Option<String>,
    pub website_url: Option<String>,
    pub author: String,
    #[specta(type = f64)]
    pub download_count: u64,
    pub class_id: u32,
    pub categories: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CurseforgeSearchResponse {
    pub hits: Vec<CurseforgeProjectSummary>,
    #[specta(type = f64)]
    pub total_count: u64,
    pub offset: u32,
    pub limit: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CurseforgeProjectDetail {
    pub summary: CurseforgeProjectSummary,
    pub description_html: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CurseforgeFileDependency {
    pub mod_id: u32,
    pub relation_type: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CurseforgeFileSummary {
    pub file_id: u32,
    pub mod_id: u32,
    pub display_name: String,
    pub file_name: String,
    pub release_type: String,
    pub file_date_utc: String,
    #[specta(type = f64)]
    pub file_length: u64,
    pub download_url: Option<String>,
    pub sha1: Option<String>,
    pub md5: Option<String>,
    pub fingerprint: u32,
    pub game_versions: Vec<String>,
    pub dependencies: Vec<CurseforgeFileDependency>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CurseforgeBlockedFile {
    pub mod_id: u32,
    pub file_id: u32,
    pub file_name: String,
    pub download_page_url: String,
    pub expected_sha1: Option<String>,
    pub expected_md5: Option<String>,
    pub target_subdir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CurseforgeInstallFileResult {
    pub installed_files: Vec<String>,
    pub modrinth_fallbacks_used: u32,
    pub blocked_files: Vec<CurseforgeBlockedFile>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CurseforgeImportModpackInput {
    pub name: Option<String>,
    pub group_id: Option<String>,
    pub icon_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CurseforgeImportModpackResult {
    pub manifest: InstanceManifest,
    pub files_downloaded: u32,
    pub modrinth_fallbacks_used: u32,
    pub overrides_applied: u32,
    pub blocked_files: Vec<CurseforgeBlockedFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CurseforgeWatchResult {
    pub resolved_files: Vec<String>,
    pub remaining_blocked: Vec<CurseforgeBlockedFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CurseforgeExportModpackInput {
    pub output_path: String,
    pub name: Option<String>,
    pub version: String,
    pub author: Option<String>,
    pub include_paths: Option<Vec<String>>,
    pub exclude_paths: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CurseforgeExportModpackResult {
    pub output_path: String,
    pub indexed_files_count: u32,
    pub overrides_files_count: u32,
    #[specta(type = f64)]
    pub total_size_bytes: u64,
}

/// Computes CurseForge MurmurHash2 (32-bit LE, `m = 0x5bd1e995`, `r = 24`, `seed = 1`),
/// ignoring whitespace bytes `0x09` (`\t`), `0x0A` (`\n`), `0x0D` (`\r`), and `0x20` (` `).
pub fn compute_curseforge_murmur2(data: &[u8]) -> u32 {
    const M: u32 = 0x5bd1_e995;
    const R: u32 = 24;
    const SEED: u32 = 1;

    let is_ws = |b: u8| matches!(b, 0x09 | 0x0A | 0x0D | 0x20);

    // Pass 1: count non-whitespace bytes
    let normalized_len = data.iter().filter(|&&b| !is_ws(b)).count() as u32;

    // Pass 2: MurmurHash2 over filtered stream
    let mut h: u32 = SEED ^ normalized_len;
    let mut acc: u32 = 0;
    let mut shift: u32 = 0;

    for &b in data {
        if is_ws(b) {
            continue;
        }
        acc |= (b as u32) << shift;
        shift += 8;
        if shift == 32 {
            let mut k = acc.wrapping_mul(M);
            k ^= k >> R;
            k = k.wrapping_mul(M);
            h = h.wrapping_mul(M);
            h ^= k;
            acc = 0;
            shift = 0;
        }
    }

    if shift > 0 {
        h ^= acc;
        h = h.wrapping_mul(M);
    }

    h ^= h >> 13;
    h = h.wrapping_mul(M);
    h ^= h >> 15;
    h
}

pub fn compute_file_murmur2(path: &Path) -> CoreResult<u32> {
    let bytes = std::fs::read(path)?;
    Ok(compute_curseforge_murmur2(&bytes))
}

fn compute_file_md5(path: &Path) -> CoreResult<String> {
    let bytes = std::fs::read(path)?;
    Ok(hex::encode(Md5::digest(&bytes)))
}

fn loader_to_cf_id(loader: LoaderKind) -> Option<u32> {
    match loader {
        LoaderKind::Forge => Some(1),
        LoaderKind::Fabric => Some(4),
        LoaderKind::Quilt => Some(5),
        LoaderKind::NeoForge => Some(6),
        LoaderKind::Vanilla => None,
    }
}

fn cf_release_type_str(rt: u32) -> String {
    match rt {
        1 => "release".to_string(),
        2 => "beta".to_string(),
        _ => "alpha".to_string(),
    }
}

// --- Raw CurseForge API v1 serde models ---

#[derive(Deserialize)]
struct CfDataWrap<T> {
    data: T,
}

#[derive(Deserialize)]
struct CfPagination {
    #[serde(rename = "totalCount", default)]
    total_count: u64,
    #[serde(default)]
    index: u32,
    #[serde(rename = "resultCount", default)]
    result_count: u32,
}

#[derive(Deserialize)]
struct CfSearchResp {
    #[serde(default)]
    data: Vec<CfModRaw>,
    pagination: Option<CfPagination>,
}

#[derive(Deserialize)]
struct CfLogo {
    #[serde(rename = "thumbnailUrl")]
    thumbnail_url: Option<String>,
    url: Option<String>,
}

#[derive(Deserialize)]
struct CfLinks {
    #[serde(rename = "websiteUrl")]
    website_url: Option<String>,
}

#[derive(Deserialize)]
struct CfAuthor {
    name: String,
}

#[derive(Deserialize)]
struct CfCategory {
    name: String,
}

#[derive(Deserialize)]
struct CfModRaw {
    id: u32,
    #[serde(default)]
    slug: String,
    name: String,
    #[serde(default)]
    summary: String,
    logo: Option<CfLogo>,
    links: Option<CfLinks>,
    #[serde(default)]
    authors: Vec<CfAuthor>,
    #[serde(rename = "downloadCount", default)]
    download_count: u64,
    #[serde(rename = "classId", default)]
    class_id: u32,
    #[serde(default)]
    categories: Vec<CfCategory>,
}

#[derive(Deserialize)]
struct CfHashRaw {
    value: String,
    algo: u32, // 1 = sha1, 2 = md5
}

#[derive(Deserialize)]
struct CfDepRaw {
    #[serde(rename = "modId")]
    mod_id: u32,
    #[serde(rename = "relationType")]
    relation_type: u32,
}

#[derive(Deserialize)]
struct CfFileRaw {
    id: u32,
    #[serde(rename = "modId")]
    mod_id: u32,
    #[serde(rename = "displayName", default)]
    display_name: String,
    #[serde(rename = "fileName")]
    file_name: String,
    #[serde(rename = "releaseType", default = "default_release_type")]
    release_type: u32,
    #[serde(rename = "fileDate", default)]
    file_date: String,
    #[serde(rename = "fileLength", default)]
    file_length: u64,
    #[serde(rename = "downloadUrl")]
    download_url: Option<String>,
    #[serde(default)]
    hashes: Vec<CfHashRaw>,
    #[serde(rename = "fileFingerprint", default)]
    file_fingerprint: u32,
    #[serde(rename = "gameVersions", default)]
    game_versions: Vec<String>,
    #[serde(default)]
    dependencies: Vec<CfDepRaw>,
    #[serde(rename = "isAvailable", default = "default_true_bool")]
    is_available: bool,
}

fn default_release_type() -> u32 {
    1
}

fn default_true_bool() -> bool {
    true
}

fn cf_mod_to_summary(m: CfModRaw) -> CurseforgeProjectSummary {
    let icon_url = m.logo.and_then(|l| l.thumbnail_url.or(l.url));
    let website_url = m.links.and_then(|l| l.website_url);
    let author = m
        .authors
        .into_iter()
        .next()
        .map(|a| a.name)
        .unwrap_or_else(|| "Unknown".to_string());
    CurseforgeProjectSummary {
        mod_id: m.id,
        slug: m.slug,
        name: m.name,
        summary: m.summary,
        icon_url,
        website_url,
        author,
        download_count: m.download_count,
        class_id: m.class_id,
        categories: m.categories.into_iter().map(|c| c.name).collect(),
    }
}

fn cf_file_to_summary(f: CfFileRaw) -> CurseforgeFileSummary {
    let sha1 = f
        .hashes
        .iter()
        .find(|h| h.algo == 1)
        .map(|h| h.value.to_ascii_lowercase());
    let md5 = f
        .hashes
        .iter()
        .find(|h| h.algo == 2)
        .map(|h| h.value.to_ascii_lowercase());
    CurseforgeFileSummary {
        file_id: f.id,
        mod_id: f.mod_id,
        display_name: if f.display_name.is_empty() {
            f.file_name.clone()
        } else {
            f.display_name
        },
        file_name: f.file_name,
        release_type: cf_release_type_str(f.release_type),
        file_date_utc: f.file_date,
        file_length: f.file_length,
        download_url: f.download_url.filter(|u| !u.trim().is_empty()),
        sha1,
        md5,
        fingerprint: f.file_fingerprint,
        game_versions: f.game_versions,
        dependencies: f
            .dependencies
            .into_iter()
            .map(|d| CurseforgeFileDependency {
                mod_id: d.mod_id,
                relation_type: d.relation_type,
            })
            .collect(),
    }
}

fn subdir_for_cf_class(class_id: u32) -> &'static str {
    match class_id {
        CF_CLASS_RESOURCEPACK => "resourcepacks",
        CF_CLASS_SHADER => "shaderpacks",
        CF_CLASS_DATAPACK => "datapacks",
        CF_CLASS_WORLD => "saves",
        _ => "mods",
    }
}

// --- CurseForge modpack manifest.json ---

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfManifestLoader {
    id: String,
    #[serde(default)]
    primary: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfManifestMinecraft {
    version: String,
    #[serde(default)]
    mod_loaders: Vec<CfManifestLoader>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CfManifestFile {
    #[serde(rename = "projectID")]
    project_id: u32,
    #[serde(rename = "fileID")]
    file_id: u32,
    #[serde(default = "default_true_bool")]
    required: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfModpackManifest {
    #[serde(default)]
    manifest_type: String,
    #[serde(default)]
    manifest_version: u32,
    #[serde(default)]
    name: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    author: String,
    #[serde(default = "default_overrides_dir")]
    overrides: String,
    minecraft: CfManifestMinecraft,
    #[serde(default)]
    files: Vec<CfManifestFile>,
}

fn default_overrides_dir() -> String {
    "overrides".to_string()
}

fn parse_cf_modloader(id: &str) -> (LoaderKind, Option<String>) {
    if let Some(rest) = id.strip_prefix("fabric-") {
        (LoaderKind::Fabric, Some(rest.to_string()))
    } else if let Some(rest) = id.strip_prefix("quilt-") {
        (LoaderKind::Quilt, Some(rest.to_string()))
    } else if let Some(rest) = id.strip_prefix("neoforge-") {
        // Prism/CF spec: strip `1.20.1-` prefix on NeoForge 1.20.1 when importing
        let clean = rest.strip_prefix("1.20.1-").unwrap_or(rest);
        (LoaderKind::NeoForge, Some(clean.to_string()))
    } else if let Some(rest) = id.strip_prefix("forge-") {
        (LoaderKind::Forge, Some(rest.to_string()))
    } else {
        (LoaderKind::Vanilla, None)
    }
}

fn format_cf_modloader_id(
    mc_version: &str,
    loader: LoaderKind,
    loader_version: Option<&str>,
) -> Option<String> {
    let ver = loader_version.map(str::trim).filter(|s| !s.is_empty())?;
    match loader {
        LoaderKind::Fabric => Some(format!("fabric-{ver}")),
        LoaderKind::Quilt => Some(format!("quilt-{ver}")),
        LoaderKind::Forge => Some(format!("forge-{ver}")),
        LoaderKind::NeoForge => {
            if mc_version.trim() == "1.20.1" && !ver.starts_with("1.20.1-") {
                Some(format!("neoforge-1.20.1-{ver}"))
            } else {
                Some(format!("neoforge-{ver}"))
            }
        }
        LoaderKind::Vanilla => None,
    }
}

impl ContentService {
    /// Stores or removes the user's CurseForge API key in Windows DPAPI.
    pub fn curseforge_set_api_key(&self, api_key: Option<&str>) -> CoreResult<CurseforgeApiKeyStatus> {
        match api_key.map(str::trim).filter(|s| !s.is_empty()) {
            Some(key) => {
                self.secrets.set(CF_API_KEY_SECRET, key)?;
            }
            None => {
                let _ = self.secrets.remove(CF_API_KEY_SECRET);
            }
        }
        self.curseforge_get_api_key_status()
    }

    /// Reports whether a CurseForge API key is available and from which source (`dpapi`, `env`, `bundled`, `none`).
    pub fn curseforge_get_api_key_status(&self) -> CoreResult<CurseforgeApiKeyStatus> {
        let (_, source) = self.resolve_curseforge_api_key_with_source()?;
        Ok(CurseforgeApiKeyStatus {
            configured: source != CurseforgeApiKeySource::None,
            source,
        })
    }

    pub(crate) fn has_curseforge_api_key(&self) -> bool {
        self.resolve_curseforge_api_key_with_source()
            .map(|(k, _)| k.is_some())
            .unwrap_or(false)
    }

    fn resolve_curseforge_api_key_with_source(
        &self,
    ) -> CoreResult<(Option<String>, CurseforgeApiKeySource)> {
        if let Ok(Some(saved)) = self.secrets.get(CF_API_KEY_SECRET) {
            let t = saved.trim();
            if !t.is_empty() {
                return Ok((Some(t.to_string()), CurseforgeApiKeySource::Dpapi));
            }
        }
        if let Ok(env_key) = std::env::var("ONYX_CURSEFORGE_API_KEY") {
            let t = env_key.trim();
            if !t.is_empty() {
                return Ok((Some(t.to_string()), CurseforgeApiKeySource::Env));
            }
        }
        if let Some(bundled) = option_env!("ONYX_CURSEFORGE_API_KEY") {
            let t = bundled.trim();
            if !t.is_empty() {
                return Ok((Some(t.to_string()), CurseforgeApiKeySource::Bundled));
            }
        }
        Ok((None, CurseforgeApiKeySource::None))
    }

    fn require_curseforge_api_key(&self) -> CoreResult<String> {
        let (key_opt, _) = self.resolve_curseforge_api_key_with_source()?;
        key_opt.ok_or_else(|| {
            CoreError::validation(
                Some("curseforgeApiKey".to_string()),
                "CurseForge API key is not configured. Configure it via curseforge_set_api_key or ONYX_CURSEFORGE_API_KEY.",
            )
        })
    }

    async fn cf_get_json<T: serde::de::DeserializeOwned>(
        &self,
        url: &str,
        api_key: &str,
        cancel: &CancellationToken,
    ) -> CoreResult<T> {
        let req = self
            .net
            .http()
            .get(url)
            .header("x-api-key", api_key)
            .header("Accept", "application/json");
        let resp = tokio::select! {
            _ = cancel.cancelled() => return Err(CoreError::Cancelled),
            r = req.send() => r.map_err(|err| CoreError::network(None, format!("CurseForge request failed: {err}")))?,
        };
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(CoreError::network(
                Some(status.as_u16()),
                format!("CurseForge HTTP {}: {body}", status.as_u16()),
            ));
        }
        resp.json::<T>().await.map_err(|err| {
            CoreError::network(
                Some(status.as_u16()),
                format!("invalid CurseForge JSON: {err}"),
            )
        })
    }

    async fn cf_post_json<B: Serialize, T: serde::de::DeserializeOwned>(
        &self,
        url: &str,
        api_key: &str,
        body: &B,
        cancel: &CancellationToken,
    ) -> CoreResult<T> {
        let req = self
            .net
            .http()
            .post(url)
            .header("x-api-key", api_key)
            .header("Accept", "application/json")
            .json(body);
        let resp = tokio::select! {
            _ = cancel.cancelled() => return Err(CoreError::Cancelled),
            r = req.send() => r.map_err(|err| CoreError::network(None, format!("CurseForge POST failed: {err}")))?,
        };
        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(CoreError::network(
                Some(status.as_u16()),
                format!("CurseForge HTTP {}: {text}", status.as_u16()),
            ));
        }
        resp.json::<T>().await.map_err(|err| {
            CoreError::network(
                Some(status.as_u16()),
                format!("invalid CurseForge POST JSON: {err}"),
            )
        })
    }

    /// Searches CurseForge mods, resource packs, shaders, modpacks, or data packs (`gameId=432`).
    pub async fn curseforge_search(
        &self,
        query: &CurseforgeSearchQuery,
        cancel: &CancellationToken,
    ) -> CoreResult<CurseforgeSearchResponse> {
        let api_key = self.require_curseforge_api_key()?;
        let limit = query.limit.clamp(1, 50);
        let mut url = Url::parse(&format!(
            "{}/mods/search",
            self.curseforge_base_url.trim_end_matches('/')
        ))
        .map_err(|err| CoreError::storage(format!("invalid CurseForge URL: {err}")))?;

        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("gameId", &CF_GAME_ID_MINECRAFT.to_string());
            pairs.append_pair("classId", &query.kind.class_id().to_string());
            pairs.append_pair("index", &query.offset.to_string());
            pairs.append_pair("pageSize", &limit.to_string());
            pairs.append_pair("sortField", &query.sort.sort_field_id().to_string());
            pairs.append_pair("sortOrder", "desc");
            if !query.query.trim().is_empty() {
                pairs.append_pair("searchFilter", query.query.trim());
            }
            if let Some(mc) = query
                .minecraft_version
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                pairs.append_pair("gameVersion", mc.trim_end_matches('.'));
            }
            if let Some(loader) = query.loader
                && let Some(cf_loader) = loader_to_cf_id(loader)
            {
                pairs.append_pair("modLoaderType", &cf_loader.to_string());
            }
            if let Some(cat_id) = query.category_id {
                pairs.append_pair("categoryId", &cat_id.to_string());
            }
        }

        let resp: CfSearchResp = self.cf_get_json(url.as_str(), &api_key, cancel).await?;
        let total_count = resp
            .pagination
            .as_ref()
            .map(|p| p.total_count)
            .unwrap_or(resp.data.len() as u64);
        let offset = resp
            .pagination
            .as_ref()
            .map(|p| p.index)
            .unwrap_or(query.offset);
        let _ = resp.pagination.as_ref().map(|p| p.result_count);

        Ok(CurseforgeSearchResponse {
            hits: resp.data.into_iter().map(cf_mod_to_summary).collect(),
            total_count,
            offset,
            limit,
        })
    }

    /// Fetches project metadata and HTML description from CurseForge.
    pub async fn curseforge_get_project(
        &self,
        mod_id: u32,
        cancel: &CancellationToken,
    ) -> CoreResult<CurseforgeProjectDetail> {
        let api_key = self.require_curseforge_api_key()?;
        let base = self.curseforge_base_url.trim_end_matches('/');
        let meta_url = format!("{base}/mods/{mod_id}");
        let desc_url = format!("{base}/mods/{mod_id}/description");

        let meta_fut = self.cf_get_json::<CfDataWrap<CfModRaw>>(&meta_url, &api_key, cancel);
        let desc_fut = self.cf_get_json::<CfDataWrap<String>>(&desc_url, &api_key, cancel);
        let (meta, desc_res) = tokio::join!(meta_fut, desc_fut);

        Ok(CurseforgeProjectDetail {
            summary: cf_mod_to_summary(meta?.data),
            description_html: desc_res.map(|d| d.data).unwrap_or_default(),
        })
    }

    /// Lists files for a CurseForge project, optionally filtered by Minecraft version and loader.
    pub async fn curseforge_list_files(
        &self,
        mod_id: u32,
        minecraft_version: Option<&str>,
        loader: Option<LoaderKind>,
        cancel: &CancellationToken,
    ) -> CoreResult<Vec<CurseforgeFileSummary>> {
        let api_key = self.require_curseforge_api_key()?;
        let mut url = Url::parse(&format!(
            "{}/mods/{mod_id}/files",
            self.curseforge_base_url.trim_end_matches('/')
        ))
        .map_err(|err| CoreError::storage(format!("invalid CurseForge URL: {err}")))?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("pageSize", "50");
            if let Some(mc) = minecraft_version.map(str::trim).filter(|s| !s.is_empty()) {
                pairs.append_pair("gameVersion", mc.trim_end_matches('.'));
            }
            if let Some(l) = loader
                && let Some(cf_loader) = loader_to_cf_id(l)
            {
                pairs.append_pair("modLoaderType", &cf_loader.to_string());
            }
        }

        let resp: CfDataWrap<Vec<CfFileRaw>> =
            self.cf_get_json(url.as_str(), &api_key, cancel).await?;
        Ok(resp.data.into_iter().map(cf_file_to_summary).collect())
    }

    /// Attempts to resolve blocked CurseForge files (`downloadUrl == null`) via Modrinth `POST /v2/version_files` (SHA-1).
    async fn resolve_blocked_via_modrinth_sha1(
        &self,
        sha1_hashes: &[String],
        cancel: &CancellationToken,
    ) -> HashMap<String, String> {
        let mut out = HashMap::new();
        if sha1_hashes.is_empty() {
            return out;
        }
        #[derive(Deserialize)]
        struct MrFile {
            url: String,
            #[serde(default)]
            hashes: HashMap<String, String>,
        }
        #[derive(Deserialize)]
        struct MrVer {
            files: Vec<MrFile>,
        }

        for chunk in sha1_hashes.chunks(100) {
            let url = format!("{}/version_files", self.modrinth_base_url);
            let payload = serde_json::json!({
                "hashes": chunk,
                "algorithm": "sha1",
            });
            if let Ok(map) = self
                .net
                .post_json::<_, HashMap<String, MrVer>>(&url, &payload, cancel)
                .await
            {
                for (hash, ver) in map {
                    if let Some(f) = ver.files.into_iter().find(|f| {
                        f.hashes
                            .get("sha1")
                            .map(|h| h.eq_ignore_ascii_case(&hash))
                            .unwrap_or(false)
                    }) {
                        out.insert(hash.to_ascii_lowercase(), f.url);
                    }
                }
            }
        }
        out
    }

    async fn fetch_cf_mods_batch(
        &self,
        mod_ids: &[u32],
        api_key: &str,
        cancel: &CancellationToken,
    ) -> HashMap<u32, CfModRaw> {
        let mut unique: Vec<u32> = mod_ids.to_vec();
        unique.sort_unstable();
        unique.dedup();
        let mut out = HashMap::new();
        if unique.is_empty() {
            return out;
        }
        let url = format!("{}/mods", self.curseforge_base_url.trim_end_matches('/'));
        for chunk in unique.chunks(100) {
            let payload = serde_json::json!({ "modIds": chunk });
            if let Ok(resp) = self
                .cf_post_json::<_, CfDataWrap<Vec<CfModRaw>>>(&url, api_key, &payload, cancel)
                .await
            {
                for m in resp.data {
                    out.insert(m.id, m);
                }
            }
        }
        out
    }

    /// Installs a CurseForge file (+ `RequiredDependency` `relationType == 3` when `kind == Mod`) into an instance.
    /// Automatically falls back to Modrinth via SHA-1 when `downloadUrl == null`, returning any remaining
    /// blocked files in `blockedFiles` for assisted manual download.
    #[allow(clippy::too_many_arguments)]
    pub async fn curseforge_install_file<F>(
        &self,
        instance_id: &str,
        mod_id: u32,
        file_id: u32,
        kind: CurseforgeContentKind,
        task_id: &str,
        cancel: &CancellationToken,
        on_progress: F,
    ) -> CoreResult<CurseforgeInstallFileResult>
    where
        F: Fn(TaskProgressEvent) + Send + Sync + 'static,
    {
        self.ensure_instance_not_running(instance_id, "install CurseForge file")?;
        let api_key = self.require_curseforge_api_key()?;
        let instance = self.instances.get(instance_id)?;
        let game_root = self.paths.instance_game_root(instance_id);
        let base = self.curseforge_base_url.trim_end_matches('/');

        let file_url = format!("{base}/mods/{mod_id}/files/{file_id}");
        let primary_raw: CfDataWrap<CfFileRaw> = self.cf_get_json(&file_url, &api_key, cancel).await?;
        let primary = cf_file_to_summary(primary_raw.data);

        let mut files_to_install = vec![primary.clone()];
        if kind == CurseforgeContentKind::Mod {
            let mut visited_mods = HashSet::from([mod_id]);
            for dep in &primary.dependencies {
                if dep.relation_type != 3 || !visited_mods.insert(dep.mod_id) {
                    continue;
                }
                if let Ok(dep_files) = self
                    .curseforge_list_files(
                        dep.mod_id,
                        Some(&instance.minecraft_version),
                        Some(instance.loader),
                        cancel,
                    )
                    .await
                    && let Some(best) = dep_files.into_iter().next()
                {
                    files_to_install.push(best);
                }
            }
        }

        let blocked_sha1s: Vec<String> = files_to_install
            .iter()
            .filter(|f| f.download_url.is_none())
            .filter_map(|f| f.sha1.clone())
            .collect();
        let modrinth_fallbacks = self
            .resolve_blocked_via_modrinth_sha1(&blocked_sha1s, cancel)
            .await;

        let blocked_mod_ids: Vec<u32> = files_to_install
            .iter()
            .filter(|f| {
                f.download_url.is_none()
                    && !f
                        .sha1
                        .as_deref()
                        .map(|h| modrinth_fallbacks.contains_key(&h.to_ascii_lowercase()))
                        .unwrap_or(false)
            })
            .map(|f| f.mod_id)
            .collect();
        let mods_meta = self.fetch_cf_mods_batch(&blocked_mod_ids, &api_key, cancel).await;

        let subdir = kind.target_subdir();
        let target_dir = game_root.join(subdir);
        std::fs::create_dir_all(&target_dir)?;

        let mut installed_files = Vec::new();
        let mut blocked_files = Vec::new();
        let mut modrinth_fallbacks_used = 0u32;

        for (idx, f) in files_to_install.iter().enumerate() {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            let safe_name = sanitize_filename(&f.file_name)?;
            let dest = target_dir.join(&safe_name);

            let (dl_url, used_fallback) = if let Some(u) = &f.download_url {
                (Some(u.clone()), false)
            } else if let Some(sha1) = &f.sha1
                && let Some(mr_url) = modrinth_fallbacks.get(&sha1.to_ascii_lowercase())
            {
                (Some(mr_url.clone()), true)
            } else {
                (None, false)
            };

            if let Some(url) = dl_url {
                on_progress(TaskProgressEvent {
                    task_id: task_id.to_string(),
                    kind: "curseforge_install".to_string(),
                    step: "download".to_string(),
                    current: idx as u64,
                    total: files_to_install.len() as u64,
                    bytes_per_sec: None,
                    message: format!("Baixando {safe_name}..."),
                    state: TaskState::Running,
                });

                let expected = f.sha1.as_ref().map(|h| ExpectedChecksum {
                    algorithm: HashAlgorithm::Sha1,
                    hex_digest: h.clone(),
                });
                self.net
                    .download_cached(&url, &dest, expected.as_ref(), false, false, cancel, None)
                    .await?;
                if used_fallback {
                    modrinth_fallbacks_used += 1;
                }
                installed_files.push(safe_name.clone());

                let db_kind = match kind {
                    CurseforgeContentKind::Mod => Some(ContentKind::Mod.as_db_str()),
                    CurseforgeContentKind::Resourcepack => {
                        Some(ContentKind::Resourcepack.as_db_str())
                    }
                    CurseforgeContentKind::Shader => Some(ContentKind::Shader.as_db_str()),
                    CurseforgeContentKind::Datapack => Some("datapack:global"),
                    CurseforgeContentKind::Modpack => None,
                };
                if let Some(db_kind) = db_kind {
                    let sha512 = compute_file_hash(&dest, HashAlgorithm::Sha512)?;
                    let display_name = mods_meta
                        .get(&f.mod_id)
                        .map(|m| m.name.clone())
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| f.display_name.clone());
                    let rec = ContentIndexRecord {
                        id: Ulid::new().to_string(),
                        instance_id: instance_id.to_string(),
                        kind: db_kind.to_string(),
                        provider: "curseforge".to_string(),
                        project_id: Some(f.mod_id.to_string()),
                        version_id: Some(f.file_id.to_string()),
                        name: display_name,
                        version: Some(f.file_id.to_string()),
                        filename: safe_name,
                        sha512,
                        enabled: true,
                        installed_at: Utc::now().to_rfc3339(),
                    };
                    let _ = self.db.upsert_content(&rec);
                }
            } else {
                let web_base = mods_meta
                    .get(&f.mod_id)
                    .and_then(|m| m.links.as_ref())
                    .and_then(|l| l.website_url.clone())
                    .unwrap_or_else(|| {
                        format!("https://www.curseforge.com/minecraft/mc-mods/{}", f.mod_id)
                    });
                blocked_files.push(CurseforgeBlockedFile {
                    mod_id: f.mod_id,
                    file_id: f.file_id,
                    file_name: safe_name,
                    download_page_url: format!(
                        "{}/download/{}",
                        web_base.trim_end_matches('/'),
                        f.file_id
                    ),
                    expected_sha1: f.sha1.clone(),
                    expected_md5: f.md5.clone(),
                    target_subdir: subdir.to_string(),
                });
            }
        }

        on_progress(TaskProgressEvent {
            task_id: task_id.to_string(),
            kind: "curseforge_install".to_string(),
            step: "done".to_string(),
            current: files_to_install.len() as u64,
            total: files_to_install.len() as u64,
            bytes_per_sec: None,
            message: format!(
                "Concluido ({} baixados, {} bloqueados).",
                installed_files.len(),
                blocked_files.len()
            ),
            state: TaskState::Succeeded,
        });

        Ok(CurseforgeInstallFileResult {
            installed_files,
            modrinth_fallbacks_used,
            blocked_files,
        })
    }

    /// Imports a CurseForge `.zip` modpack (`manifest.json`), resolving files in batch via `POST /v1/mods/files`,
    /// trying Modrinth SHA-1 fallback for blocked files, applying `overrides/`, and returning any remaining
    /// `blockedFiles` for assisted manual download.
    pub async fn curseforge_import_modpack<F>(
        &self,
        zip_path: &str,
        input: CurseforgeImportModpackInput,
        task_id: &str,
        cancel: &CancellationToken,
        on_progress: F,
    ) -> CoreResult<CurseforgeImportModpackResult>
    where
        F: Fn(TaskProgressEvent) + Send + Sync + 'static,
    {
        let api_key = self.require_curseforge_api_key()?;
        let path = Path::new(zip_path);
        let file = File::open(path).map_err(|err| {
            CoreError::validation(
                Some("zipPath".to_string()),
                format!("unable to open CurseForge zip '{}': {err}", path.display()),
            )
        })?;
        let mut archive = ZipArchive::new(file).map_err(|err| {
            CoreError::validation(
                Some("zipPath".to_string()),
                format!("invalid zip archive: {err}"),
            )
        })?;

        let mut raw_manifest = String::new();
        {
            let mut mfile = archive.by_name("manifest.json").map_err(|_| {
                CoreError::validation(
                    Some("zipPath".to_string()),
                    "CurseForge archive is missing manifest.json",
                )
            })?;
            mfile.read_to_string(&mut raw_manifest)?;
        }
        let cf_manifest: CfModpackManifest = serde_json::from_str(&raw_manifest).map_err(|err| {
            CoreError::validation(
                Some("manifest.json".to_string()),
                format!("invalid CurseForge manifest.json: {err}"),
            )
        })?;

        let overrides_prefix = format!("{}/", cf_manifest.overrides.trim_matches('/'));
        // Pre-validate all override paths against path traversal.
        for i in 0..archive.len() {
            let entry = archive.by_index(i).map_err(|err| {
                CoreError::validation(Some("zipPath".to_string()), format!("corrupted zip: {err}"))
            })?;
            if entry.is_dir() {
                continue;
            }
            let norm = entry.name().replace('\\', "/");
            if let Some(rel) = norm.strip_prefix(&overrides_prefix)
                && !rel.is_empty()
            {
                sanitize_mrpack_rel_path(rel)?;
            }
        }

        let chosen_loader = cf_manifest
            .minecraft
            .mod_loaders
            .iter()
            .find(|l| l.primary)
            .or_else(|| cf_manifest.minecraft.mod_loaders.first());
        let (loader, loader_version) = match chosen_loader {
            Some(l) => parse_cf_modloader(&l.id),
            None => (LoaderKind::Vanilla, None),
        };

        let instance_name = input
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                let n = cf_manifest.name.trim();
                if n.is_empty() { None } else { Some(n) }
            })
            .unwrap_or("CurseForge Modpack")
            .to_string();

        // Batch resolve all fileIDs via POST /v1/mods/files
        let file_ids: Vec<u32> = cf_manifest.files.iter().map(|f| f.file_id).collect();
        let mod_ids: Vec<u32> = cf_manifest.files.iter().map(|f| f.project_id).collect();
        let base = self.curseforge_base_url.trim_end_matches('/');

        let mut resolved_files: Vec<CurseforgeFileSummary> = Vec::new();
        for chunk in file_ids.chunks(100) {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            let url = format!("{base}/mods/files");
            let payload = serde_json::json!({ "fileIds": chunk });
            let resp: CfDataWrap<Vec<CfFileRaw>> =
                self.cf_post_json(&url, &api_key, &payload, cancel).await?;
            resolved_files.extend(resp.data.into_iter().map(cf_file_to_summary));
        }

        let mods_meta = self.fetch_cf_mods_batch(&mod_ids, &api_key, cancel).await;

        let blocked_sha1s: Vec<String> = resolved_files
            .iter()
            .filter(|f| f.download_url.is_none())
            .filter_map(|f| f.sha1.clone())
            .collect();
        let modrinth_fallbacks = self
            .resolve_blocked_via_modrinth_sha1(&blocked_sha1s, cancel)
            .await;

        let created = self.instances.create(CreateInstanceInput {
            name: instance_name,
            minecraft_version: cf_manifest.minecraft.version.trim().to_string(),
            loader,
            loader_version,
            icon_key: input.icon_key,
            group_id: input.group_id,
            notes: if cf_manifest.author.trim().is_empty() {
                None
            } else {
                Some(format!("By {}", cf_manifest.author.trim()))
            },
        })?;
        let instance_id = created.id.clone();
        let instance_dir = self.paths.instance_dir(&instance_id);
        let game_root = self.paths.instance_game_root(&instance_id);
        let on_progress = Arc::new(on_progress);

        let import_res: CoreResult<CurseforgeImportModpackResult> = async {
            let mut downloadable: Vec<(CurseforgeFileSummary, String, String, bool)> = Vec::new();
            let mut blocked_files: Vec<CurseforgeBlockedFile> = Vec::new();

            for f in resolved_files {
                let class_id = mods_meta
                    .get(&f.mod_id)
                    .map(|m| m.class_id)
                    .unwrap_or(CF_CLASS_MOD);
                let subdir = subdir_for_cf_class(class_id).to_string();
                let safe_name = sanitize_filename(&f.file_name)?;

                if let Some(u) = &f.download_url {
                    downloadable.push((f.clone(), u.clone(), subdir, false));
                } else if let Some(sha1) = &f.sha1
                    && let Some(mr_url) = modrinth_fallbacks.get(&sha1.to_ascii_lowercase())
                {
                    downloadable.push((f.clone(), mr_url.clone(), subdir, true));
                } else {
                    let web_base = mods_meta
                        .get(&f.mod_id)
                        .and_then(|m| m.links.as_ref())
                        .and_then(|l| l.website_url.clone())
                        .unwrap_or_else(|| {
                            format!("https://www.curseforge.com/minecraft/mc-mods/{}", f.mod_id)
                        });
                    blocked_files.push(CurseforgeBlockedFile {
                        mod_id: f.mod_id,
                        file_id: f.file_id,
                        file_name: safe_name,
                        download_page_url: format!(
                            "{}/download/{}",
                            web_base.trim_end_matches('/'),
                            f.file_id
                        ),
                        expected_sha1: f.sha1.clone(),
                        expected_md5: f.md5.clone(),
                        target_subdir: subdir,
                    });
                }
            }

            let modrinth_fallbacks_used = downloadable.iter().filter(|(_, _, _, fb)| *fb).count() as u32;
            let total_dl = downloadable.len() as u64;
            let completed = Arc::new(AtomicU64::new(0));
            let sem = Arc::new(Semaphore::new(CF_DOWNLOAD_CONCURRENCY));

            let futs = downloadable.iter().map(|(f, url, subdir, _)| {
                let svc = self.clone();
                let f = f.clone();
                let url = url.clone();
                let dest_dir = game_root.join(subdir);
                let sem = sem.clone();
                let completed = completed.clone();
                let cancel = cancel.clone();
                let on_progress = on_progress.clone();
                let tid = task_id.to_string();
                async move {
                    let _permit = sem.acquire_owned().await.map_err(|_| CoreError::Cancelled)?;
                    if cancel.is_cancelled() {
                        return Err(CoreError::Cancelled);
                    }
                    std::fs::create_dir_all(&dest_dir)?;
                    let safe_name = sanitize_filename(&f.file_name)?;
                    let dest = dest_dir.join(&safe_name);
                    let expected = f.sha1.as_ref().map(|h| ExpectedChecksum {
                        algorithm: HashAlgorithm::Sha1,
                        hex_digest: h.clone(),
                    });
                    svc.net
                        .download_cached(&url, &dest, expected.as_ref(), false, false, &cancel, None)
                        .await?;
                    let done = completed.fetch_add(1, Ordering::Relaxed) + 1;
                    on_progress(TaskProgressEvent {
                        task_id: tid,
                        kind: "curseforge_import".to_string(),
                        step: "download".to_string(),
                        current: done,
                        total: total_dl.max(1),
                        bytes_per_sec: None,
                        message: format!("Baixado {done}/{total_dl}: {safe_name}"),
                        state: TaskState::Running,
                    });
                    Ok::<(), CoreError>(())
                }
            });
            try_join_all(futs).await?;

            // Apply overrides/
            let mut overrides_list = Vec::new();
            for i in 0..archive.len() {
                if cancel.is_cancelled() {
                    return Err(CoreError::Cancelled);
                }
                let mut entry = archive
                    .by_index(i)
                    .map_err(|err| CoreError::storage(format!("zip read error: {err}")))?;
                if entry.is_dir() {
                    continue;
                }
                let norm = entry.name().replace('\\', "/");
                if let Some(rel) = norm.strip_prefix(&overrides_prefix)
                    && !rel.is_empty()
                {
                    let clean = sanitize_mrpack_rel_path(rel)?;
                    let mut buf = Vec::new();
                    entry.read_to_end(&mut buf)?;
                    write_bytes_atomic(&game_root.join(&clean), &buf)?;
                    overrides_list.push(clean);
                }
            }

            // Save tracking metadata under <instanceDir>/flame/
            let flame_dir = instance_dir.join("flame");
            std::fs::create_dir_all(&flame_dir)?;
            write_bytes_atomic(&flame_dir.join("manifest.json"), raw_manifest.as_bytes())?;
            write_bytes_atomic(
                &flame_dir.join("overrides.txt"),
                overrides_list.join("\n").as_bytes(),
            )?;

            let managed = ManagedPackMetadata {
                provider: "curseforge".to_string(),
                project_id: None,
                version_id: None,
                name: cf_manifest.name.clone(),
                version_number: cf_manifest.version.clone(),
                summary: None,
            };
            let manifest = self.instances.set_managed_pack(&instance_id, Some(managed))?;
            let _ = self.list_installed_mods(&instance_id);

            on_progress(TaskProgressEvent {
                task_id: task_id.to_string(),
                kind: "curseforge_import".to_string(),
                step: "done".to_string(),
                current: 1,
                total: 1,
                bytes_per_sec: None,
                message: format!("Modpack CurseForge '{}' importado.", manifest.name),
                state: TaskState::Succeeded,
            });

            Ok(CurseforgeImportModpackResult {
                manifest,
                files_downloaded: downloadable.len() as u32,
                modrinth_fallbacks_used,
                overrides_applied: overrides_list.len() as u32,
                blocked_files,
            })
        }
        .await;

        if import_res.is_err() {
            let _ = self.instances.delete(&instance_id, false);
        }

        import_res
    }

    /// Watches `downloads_dir` (defaulting to the OS Downloads folder) for manually downloaded CurseForge
    /// blocked files, validating by SHA-1, MD5, or exact filename and moving them into the instance.
    pub async fn curseforge_watch_manual_downloads<F>(
        &self,
        instance_id: &str,
        blocked_files: Vec<CurseforgeBlockedFile>,
        downloads_dir: Option<&Path>,
        task_id: &str,
        cancel: &CancellationToken,
        on_progress: F,
    ) -> CoreResult<CurseforgeWatchResult>
    where
        F: Fn(TaskProgressEvent) + Send + Sync + 'static,
    {
        self.ensure_instance_not_running(instance_id, "watch manual downloads")?;
        let _ = self.instances.get(instance_id)?;
        let watch_dir = match downloads_dir {
            Some(p) => p.to_path_buf(),
            None => dirs::download_dir().ok_or_else(|| {
                CoreError::storage("unable to locate OS Downloads directory")
            })?,
        };
        if !watch_dir.is_dir() {
            return Err(CoreError::validation(
                Some("downloadsDir".to_string()),
                format!("Downloads directory does not exist: {}", watch_dir.display()),
            ));
        }

        let game_root = self.paths.instance_game_root(instance_id);
        let total = blocked_files.len() as u64;
        let mut remaining = blocked_files;
        let mut resolved_files = Vec::new();

        loop {
            if remaining.is_empty() {
                break;
            }
            if cancel.is_cancelled() {
                return Ok(CurseforgeWatchResult {
                    resolved_files,
                    remaining_blocked: remaining,
                });
            }

            if let Ok(entries) = std::fs::read_dir(&watch_dir) {
                let candidate_files: Vec<PathBuf> = entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.is_file())
                    .filter(|p| {
                        let name = p
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("")
                            .to_ascii_lowercase();
                        !name.ends_with(".crdownload")
                            && !name.ends_with(".part")
                            && !name.ends_with(".tmp")
                    })
                    .collect();

                let mut still_remaining = Vec::new();
                for bf in remaining {
                    let mut matched_path: Option<PathBuf> = None;
                    for cand in &candidate_files {
                        let cand_name = cand
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("");
                        let name_match = cand_name.eq_ignore_ascii_case(&bf.file_name);
                        let hash_match = if let Some(exp_sha1) = &bf.expected_sha1 {
                            compute_file_hash(cand, HashAlgorithm::Sha1)
                                .map(|h| h.eq_ignore_ascii_case(exp_sha1))
                                .unwrap_or(false)
                        } else if let Some(exp_md5) = &bf.expected_md5 {
                            compute_file_md5(cand)
                                .map(|h| h.eq_ignore_ascii_case(exp_md5))
                                .unwrap_or(false)
                        } else {
                            name_match
                        };

                        if hash_match || (bf.expected_sha1.is_none() && bf.expected_md5.is_none() && name_match) {
                            matched_path = Some(cand.clone());
                            break;
                        }
                    }

                    if let Some(src) = matched_path {
                        let subdir = sanitize_mrpack_rel_path(&bf.target_subdir)?;
                        let safe_name = sanitize_filename(&bf.file_name)?;
                        let dest_dir = game_root.join(subdir);
                        std::fs::create_dir_all(&dest_dir)?;
                        let dest = dest_dir.join(&safe_name);
                        if std::fs::rename(&src, &dest).is_err() {
                            std::fs::copy(&src, &dest)?;
                            let _ = std::fs::remove_file(&src);
                        }
                        resolved_files.push(safe_name.clone());
                        on_progress(TaskProgressEvent {
                            task_id: task_id.to_string(),
                            kind: "curseforge_watch".to_string(),
                            step: "resolved".to_string(),
                            current: resolved_files.len() as u64,
                            total: total.max(1),
                            bytes_per_sec: None,
                            message: format!("Arquivo detectado e instalado: {safe_name}"),
                            state: TaskState::Running,
                        });
                    } else {
                        still_remaining.push(bf);
                    }
                }
                remaining = still_remaining;
            }

            if remaining.is_empty() {
                break;
            }

            tokio::select! {
                _ = cancel.cancelled() => {
                    return Ok(CurseforgeWatchResult {
                        resolved_files,
                        remaining_blocked: remaining,
                    });
                }
                _ = tokio::time::sleep(Duration::from_millis(250)) => {}
            }
        }

        let _ = self.list_installed_mods(instance_id);
        on_progress(TaskProgressEvent {
            task_id: task_id.to_string(),
            kind: "curseforge_watch".to_string(),
            step: "done".to_string(),
            current: total.max(1),
            total: total.max(1),
            bytes_per_sec: None,
            message: format!(
                "Todos os {} arquivo(s) bloqueados foram resolvidos.",
                resolved_files.len()
            ),
            state: TaskState::Succeeded,
        });

        Ok(CurseforgeWatchResult {
            resolved_files,
            remaining_blocked: Vec::new(),
        })
    }

    /// Exports an instance as a CurseForge `.zip` modpack (`manifest.json`, `modlist.html`, `overrides/`),
    /// resolving files via Murmur2 `POST /v1/fingerprints/432` (only indexing `isAvailable == true` files).
    pub async fn curseforge_export_modpack<F>(
        &self,
        instance_id: &str,
        input: CurseforgeExportModpackInput,
        task_id: &str,
        cancel: &CancellationToken,
        on_progress: F,
    ) -> CoreResult<CurseforgeExportModpackResult>
    where
        F: Fn(TaskProgressEvent) + Send + Sync + 'static,
    {
        self.ensure_instance_not_running(instance_id, "export CurseForge modpack")?;
        let api_key = self.require_curseforge_api_key()?;
        let out_trimmed = input.output_path.trim();
        if out_trimmed.is_empty() {
            return Err(CoreError::validation(
                Some("outputPath".to_string()),
                "outputPath cannot be empty",
            ));
        }

        let manifest = self.instances.get(instance_id)?;
        let game_root = self.paths.instance_game_root(instance_id);

        let mut all_files = Vec::new();
        collect_cf_game_files(&game_root, &game_root, &mut all_files)?;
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

        let selected: Vec<String> = all_files
            .into_iter()
            .filter(|rel| {
                if extra_excludes.iter().any(|ex| cf_matches_prefix(rel, ex)) {
                    return false;
                }
                if let Some(inc) = &include_prefixes {
                    return inc.iter().any(|p| cf_matches_prefix(rel, p));
                }
                !CF_DEFAULT_EXPORT_EXCLUDES
                    .iter()
                    .any(|ex| cf_matches_prefix(rel, ex))
            })
            .collect();

        let mut fingerprinted: Vec<(String, u32)> = Vec::new();
        let mut overrides_to_pack: Vec<String> = Vec::new();

        for rel in selected {
            let is_content = rel.starts_with("mods/")
                || rel.starts_with("resourcepacks/")
                || rel.starts_with("shaderpacks/");
            if is_content && !rel.to_ascii_lowercase().ends_with(".disabled") {
                let fp = compute_file_murmur2(&game_root.join(&rel))?;
                fingerprinted.push((rel, fp));
            } else {
                overrides_to_pack.push(rel);
            }
        }

        #[derive(Deserialize)]
        struct CfFingerprintMatch {
            file: CfFileRaw,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct CfFingerprintResp {
            #[serde(default)]
            exact_matches: Vec<CfFingerprintMatch>,
        }

        let mut matched_by_fp: HashMap<u32, CfFileRaw> = HashMap::new();
        let fps: Vec<u32> = fingerprinted.iter().map(|(_, fp)| *fp).collect();
        let fp_url = format!(
            "{}/fingerprints/{CF_GAME_ID_MINECRAFT}",
            self.curseforge_base_url.trim_end_matches('/')
        );
        for chunk in fps.chunks(100) {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            let payload = serde_json::json!({ "fingerprints": chunk });
            if let Ok(resp) = self
                .cf_post_json::<_, CfDataWrap<CfFingerprintResp>>(
                    &fp_url, &api_key, &payload, cancel,
                )
                .await
            {
                for m in resp.data.exact_matches {
                    if m.file.is_available {
                        matched_by_fp.insert(m.file.file_fingerprint, m.file);
                    }
                }
            }
        }

        let mut manifest_files: Vec<CfManifestFile> = Vec::new();
        let mut modlist_entries: Vec<(u32, String)> = Vec::new();
        for (rel, fp) in fingerprinted {
            if let Some(cf_file) = matched_by_fp.get(&fp) {
                manifest_files.push(CfManifestFile {
                    project_id: cf_file.mod_id,
                    file_id: cf_file.id,
                    required: true,
                });
                modlist_entries.push((cf_file.mod_id, cf_file.display_name.clone()));
            } else {
                overrides_to_pack.push(rel);
            }
        }

        let mut mod_loaders = Vec::new();
        if let Some(loader_id) = format_cf_modloader_id(
            &manifest.minecraft_version,
            manifest.loader,
            manifest.loader_version.as_deref(),
        ) {
            mod_loaders.push(CfManifestLoader {
                id: loader_id,
                primary: true,
            });
        }

        let cf_manifest = CfModpackManifest {
            manifest_type: "minecraftModpack".to_string(),
            manifest_version: 1,
            name: input
                .name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&manifest.name)
                .to_string(),
            version: input.version.trim().to_string(),
            author: input
                .author
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Onyx User")
                .to_string(),
            overrides: "overrides".to_string(),
            minecraft: CfManifestMinecraft {
                version: manifest.minecraft_version.clone(),
                mod_loaders,
            },
            files: manifest_files,
        };

        let mut modlist_html = String::from("<ul>\n");
        for (pid, name) in &modlist_entries {
            modlist_html.push_str(&format!(
                "  <li><a href=\"https://www.curseforge.com/projects/{pid}\">{name}</a></li>\n"
            ));
        }
        modlist_html.push_str("</ul>\n");

        let out_path = PathBuf::from(out_trimmed);
        if let Some(parent) = out_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let tmp_path = crate::storage::atomic::temp_path_for(&out_path);
        let indexed_files_count = cf_manifest.files.len() as u32;
        let overrides_files_count = overrides_to_pack.len() as u32;

        {
            let file = File::create(&tmp_path)?;
            let mut zip = ZipWriter::new(file);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

            zip.start_file("manifest.json", opts)
                .map_err(|err| CoreError::storage(format!("zip write error: {err}")))?;
            zip.write_all(&serde_json::to_vec_pretty(&cf_manifest)?)?;

            zip.start_file("modlist.html", opts)
                .map_err(|err| CoreError::storage(format!("zip write error: {err}")))?;
            zip.write_all(modlist_html.as_bytes())?;

            for rel in &overrides_to_pack {
                if cancel.is_cancelled() {
                    let _ = std::fs::remove_file(&tmp_path);
                    return Err(CoreError::Cancelled);
                }
                let full = game_root.join(rel);
                if !full.is_file() {
                    continue;
                }
                zip.start_file(format!("overrides/{rel}"), opts)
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
                "failed to commit CurseForge modpack '{}': {err}",
                out_path.display()
            ))
        })?;

        let total_size_bytes = std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);
        on_progress(TaskProgressEvent {
            task_id: task_id.to_string(),
            kind: "curseforge_export".to_string(),
            step: "done".to_string(),
            current: 1,
            total: 1,
            bytes_per_sec: None,
            message: format!(
                "Modpack CurseForge exportado ({indexed_files_count} indexados, {overrides_files_count} overrides)."
            ),
            state: TaskState::Succeeded,
        });

        Ok(CurseforgeExportModpackResult {
            output_path: out_path.to_string_lossy().to_string(),
            indexed_files_count,
            overrides_files_count,
            total_size_bytes,
        })
    }
}

fn collect_cf_game_files(root: &Path, dir: &Path, out: &mut Vec<String>) -> CoreResult<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in std::fs::read_dir(dir)?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_cf_game_files(root, &path, out)?;
        } else if path.is_file()
            && let Ok(rel) = path.strip_prefix(root)
        {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}

fn cf_matches_prefix(rel: &str, prefix: &str) -> bool {
    let p = prefix.trim_matches('/');
    !p.is_empty() && (rel == p || rel.starts_with(&format!("{p}/")))
}
