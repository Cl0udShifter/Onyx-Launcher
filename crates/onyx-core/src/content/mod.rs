pub mod archive;
pub mod curseforge;
pub mod datapacks;
pub mod deps;
pub mod mrpack;
pub mod packs;
pub mod queue;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Utc;
use futures_util::future::try_join_all;
use serde::{Deserialize, Serialize};
use specta::Type;
use tokio_util::sync::CancellationToken;
use ulid::Ulid;
use url::Url;

use crate::error::{CoreError, CoreResult};
use crate::instance::{InstanceRunState, InstanceService};
use crate::launch::{TaskProgressEvent, TaskState};
use crate::meta::LoaderKind;
use crate::net::{ExpectedChecksum, HashAlgorithm, NetClient, compute_file_hash};
use crate::storage::{ContentIndexRecord, DataPaths, Database, SecretStore};

pub use archive::{
    InstanceArchiveFormat, InstanceArchiveInspectResult, InstanceExportZipInput,
    InstanceExportZipResult, InstanceImportArchiveInput, InstanceImportArchiveResult,
};
pub use curseforge::{
    CurseforgeApiKeySource, CurseforgeApiKeyStatus, CurseforgeBlockedFile, CurseforgeContentKind,
    CurseforgeExportModpackInput, CurseforgeExportModpackResult, CurseforgeFileDependency,
    CurseforgeFileSummary, CurseforgeImportModpackInput, CurseforgeImportModpackResult,
    CurseforgeInstallFileResult, CurseforgeProjectDetail, CurseforgeProjectSummary,
    CurseforgeSearchQuery, CurseforgeSearchResponse, CurseforgeSearchSort, CurseforgeWatchResult,
    DEFAULT_CURSEFORGE_API_URL, compute_curseforge_murmur2, compute_file_murmur2,
};
pub use datapacks::{DataPackCopyResult, DataPackItem, DataPackScope};
pub use deps::{
    DependentModItem, InstanceDependencyReport, MissingDependencyItem, ModConflictDirection,
    ModConflictItem, ModDependentsImpact, ModImpactAction, ModInstallAnalysis,
    ResolvedDependencyItem,
};
pub use mrpack::{
    MRPACK_ALLOWED_HOSTS, ModpackSearchQuery, MrpackExportInput, MrpackExportResult,
    MrpackImportInput, MrpackImportResult, MrpackInspectResult, MrpackOptionalFileInfo,
    MrpackOptionalPolicy, MrpackUpdateCheckResult, MrpackUpdateInput, MrpackUpdateResult,
    sanitize_mrpack_rel_path, validate_mrpack_download_url,
};
pub use packs::{
    LocalPackItem, LocalPackVersionsResponse, PackUpdateApplyInput, PackUpdateCheckResponse,
    PackUpdateItem, SwitchPackVersionResult,
};
pub use queue::{
    ContentInstallQueue, ContentInstallTarget, ContentQueueItem, ContentQueueObserver,
    ContentQueueStatus, ContentQueueUpdatedEvent,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ContentKind {
    #[default]
    Mod,
    Resourcepack,
    Shader,
    Datapack,
}

impl ContentKind {
    pub fn as_db_str(self) -> &'static str {
        match self {
            Self::Mod => "mod",
            Self::Resourcepack => "resourcepack",
            Self::Shader => "shader",
            Self::Datapack => "datapack",
        }
    }

    pub fn as_modrinth_project_type(self) -> &'static str {
        match self {
            Self::Mod => "mod",
            Self::Resourcepack => "resourcepack",
            Self::Shader => "shader",
            Self::Datapack => "datapack",
        }
    }

    pub fn subdir(self) -> &'static str {
        match self {
            Self::Mod => "mods",
            Self::Resourcepack => "resourcepacks",
            Self::Shader => "shaderpacks",
            Self::Datapack => "datapacks",
        }
    }
}

pub const DEFAULT_MODRINTH_API_URL: &str = "https://api.modrinth.com/v2";

const MAX_DEPENDENCY_DEPTH: usize = 20;
const PROJECT_CACHE_TTL: Duration = Duration::from_secs(300);
const CATEGORY_CACHE_TTL: Duration = Duration::from_secs(600);

// Quilt compatibility overrides from Prism Launcher spec section 4.1.
const FABRIC_API_PROJECT_ID: &str = "P7dR8mSH";
const QFAPI_PROJECT_ID: &str = "qvIfYCYJ";
const FABRIC_KOTLIN_PROJECT_ID: &str = "Ha28R6CL";
const QKL_PROJECT_ID: &str = "lwVhp9o5";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ModSearchSort {
    Relevance,
    Downloads,
    Follows,
    Newest,
    Updated,
}

impl ModSearchSort {
    fn as_api_str(self) -> &'static str {
        match self {
            Self::Relevance => "relevance",
            Self::Downloads => "downloads",
            Self::Follows => "follows",
            Self::Newest => "newest",
            Self::Updated => "updated",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ModEnvironmentFilter {
    Client,
    Server,
    Universal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ReleaseChannel {
    Release,
    Beta,
    Alpha,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ShaderLoaderFilter {
    Iris,
    Optifine,
}

impl ShaderLoaderFilter {
    pub fn as_api_str(self) -> &'static str {
        match self {
            Self::Iris => "iris",
            Self::Optifine => "optifine",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ModSearchQuery {
    pub query: String,
    pub minecraft_version: String,
    pub loader: LoaderKind,
    pub offset: u32,
    pub limit: u32,
    pub sort: ModSearchSort,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub environment: Option<ModEnvironmentFilter>,
    #[serde(default)]
    pub open_source_only: bool,
    #[serde(default)]
    pub kind: ContentKind,
    #[serde(default)]
    pub shader_loader: Option<ShaderLoaderFilter>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ModCategory {
    pub name: String,
    pub icon_svg: String,
    pub header: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ModProjectSummary {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub icon_url: Option<String>,
    pub author: String,
    #[specta(type = f64)]
    pub downloads: u64,
    pub categories: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ModSearchResponse {
    pub hits: Vec<ModProjectSummary>,
    #[specta(type = f64)]
    pub total_hits: u64,
    pub offset: u32,
    pub limit: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ModGalleryImage {
    pub url: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub featured: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ModProjectDetail {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub body: String,
    pub icon_url: Option<String>,
    pub categories: Vec<String>,
    pub client_side: String,
    pub server_side: String,
    #[specta(type = f64)]
    pub downloads: u64,
    #[specta(type = f64)]
    pub followers: u64,
    pub license_id: Option<String>,
    pub license_url: Option<String>,
    pub source_url: Option<String>,
    pub issues_url: Option<String>,
    pub wiki_url: Option<String>,
    pub discord_url: Option<String>,
    pub published_at_utc: String,
    pub updated_at_utc: String,
    pub game_versions: Vec<String>,
    pub loaders: Vec<String>,
    pub gallery: Vec<ModGalleryImage>,
    pub versions_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ModVersionDependency {
    pub project_id: Option<String>,
    pub version_id: Option<String>,
    pub dependency_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ModVersionSummary {
    pub version_id: String,
    pub project_id: String,
    pub version_number: String,
    pub name: String,
    pub release_type: String,
    pub date_published_utc: String,
    pub file_name: String,
    #[specta(type = f64)]
    pub file_size: u64,
    pub sha512: String,
    #[serde(default)]
    pub changelog: Option<String>,
    #[serde(default)]
    pub dependencies: Vec<ModVersionDependency>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InstalledMod {
    pub id: String,
    pub instance_id: String,
    #[serde(default)]
    pub provider: Option<String>,
    pub project_id: Option<String>,
    pub version_id: Option<String>,
    pub name: String,
    pub version: Option<String>,
    pub file_name: String,
    pub sha512: String,
    pub enabled: bool,
    pub installed_at_utc: String,
    #[serde(default)]
    pub icon_base64: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InstallModResult {
    pub primary: InstalledMod,
    pub dependencies: Vec<InstalledMod>,
    pub skipped_already_installed: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InstalledModVersionsResponse {
    pub recognized: bool,
    pub mod_item: InstalledMod,
    pub versions: Vec<ModVersionSummary>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ModUpdateStatus {
    UpdateAvailable,
    UpToDate,
    Unrecognized,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ModUpdateItem {
    pub content_id: String,
    pub name: String,
    pub file_name: String,
    pub enabled: bool,
    pub project_id: Option<String>,
    pub current_version_id: Option<String>,
    pub current_version: Option<String>,
    pub status: ModUpdateStatus,
    pub latest_version: Option<ModVersionSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ModUpdateCheckResponse {
    pub instance_id: String,
    pub channel: ReleaseChannel,
    pub checked_count: u32,
    pub updates_available_count: u32,
    pub unrecognized_count: u32,
    pub items: Vec<ModUpdateItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ModUpdateApplyInput {
    pub content_id: String,
    pub title: String,
    pub project_id: String,
    pub target_version_id: String,
}

type ProjectCache = Arc<Mutex<HashMap<String, (Instant, ModProjectDetail)>>>;
type CategoryCache = Arc<Mutex<HashMap<ContentKind, (Instant, Vec<ModCategory>)>>>;
type VersionCache = Arc<Mutex<HashMap<String, (Instant, ApiModVersion)>>>;
type ProjectVersionsCacheKey = (String, String, LoaderKind, ContentKind);
type ProjectVersionsCache = Arc<Mutex<HashMap<ProjectVersionsCacheKey, (Instant, Vec<ApiModVersion>)>>>;
type IconCache = Arc<Mutex<HashMap<String, Option<String>>>>;

#[derive(Clone)]
pub struct ContentService {
    paths: DataPaths,
    db: Database,
    net: NetClient,
    instances: InstanceService,
    secrets: SecretStore,
    modrinth_base_url: String,
    curseforge_base_url: String,
    mrpack_test_allowed_host: Option<String>,
    project_cache: ProjectCache,
    category_cache: CategoryCache,
    version_cache: VersionCache,
    project_versions_cache: ProjectVersionsCache,
    icon_cache: IconCache,
}

impl ContentService {
    pub fn new(
        paths: DataPaths,
        db: Database,
        net: NetClient,
        instances: InstanceService,
    ) -> Self {
        Self::with_base_url(
            paths,
            db,
            net,
            instances,
            DEFAULT_MODRINTH_API_URL.to_string(),
        )
    }

    pub fn with_base_url(
        paths: DataPaths,
        db: Database,
        net: NetClient,
        instances: InstanceService,
        modrinth_base_url: String,
    ) -> Self {
        let secrets = SecretStore::new(paths.secrets_file());
        Self {
            paths,
            db,
            net,
            instances,
            secrets,
            modrinth_base_url: modrinth_base_url.trim_end_matches('/').to_string(),
            curseforge_base_url: DEFAULT_CURSEFORGE_API_URL.to_string(),
            mrpack_test_allowed_host: None,
            project_cache: Arc::new(Mutex::new(HashMap::new())),
            category_cache: Arc::new(Mutex::new(HashMap::new())),
            version_cache: Arc::new(Mutex::new(HashMap::new())),
            project_versions_cache: Arc::new(Mutex::new(HashMap::new())),
            icon_cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Overrides the CurseForge API v1 base URL (used in integration tests).
    pub fn with_curseforge_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.curseforge_base_url = base_url.into().trim_end_matches('/').to_string();
        self
    }

    /// Allows an additional host (including `http://`) for `.mrpack` download URLs in integration tests.
    pub fn with_mrpack_test_allowed_host(mut self, host: impl Into<String>) -> Self {
        self.mrpack_test_allowed_host = Some(host.into());
        self
    }

    pub async fn list_categories(&self, cancel: &CancellationToken) -> CoreResult<Vec<ModCategory>> {
        self.list_categories_for_kind(ContentKind::Mod, cancel).await
    }

    pub async fn list_categories_for_kind(
        &self,
        kind: ContentKind,
        cancel: &CancellationToken,
    ) -> CoreResult<Vec<ModCategory>> {
        if let Ok(guard) = self.category_cache.lock()
            && let Some((ts, cached)) = guard.get(&kind)
            && ts.elapsed() < CATEGORY_CACHE_TTL
        {
            return Ok(cached.clone());
        }

        #[derive(Deserialize)]
        struct ApiCategory {
            name: String,
            #[serde(default)]
            icon: String,
            #[serde(default)]
            header: String,
            #[serde(default)]
            project_type: String,
        }

        let target_type = kind.as_modrinth_project_type();
        let url = format!("{}/tag/category", self.modrinth_base_url);
        let raw: Vec<ApiCategory> = self.net.get_json(&url, cancel).await?;
        let categories: Vec<ModCategory> = raw
            .into_iter()
            .filter(|c| c.project_type == target_type && c.header == "categories")
            .map(|c| ModCategory {
                name: c.name,
                icon_svg: c.icon,
                header: c.header,
            })
            .collect();

        if let Ok(mut guard) = self.category_cache.lock() {
            guard.insert(kind, (Instant::now(), categories.clone()));
        }
        Ok(categories)
    }

    pub async fn get_project(
        &self,
        project_id: &str,
        cancel: &CancellationToken,
    ) -> CoreResult<ModProjectDetail> {
        let key = project_id.trim();
        if key.is_empty() {
            return Err(CoreError::validation(
                Some("projectId".to_string()),
                "projectId cannot be empty",
            ));
        }

        if let Ok(guard) = self.project_cache.lock()
            && let Some((ts, cached)) = guard.get(key)
            && ts.elapsed() < PROJECT_CACHE_TTL
        {
            return Ok(cached.clone());
        }

        #[derive(Deserialize)]
        struct ApiLicense {
            id: Option<String>,
            url: Option<String>,
        }
        #[derive(Deserialize)]
        struct ApiGalleryItem {
            url: String,
            title: Option<String>,
            description: Option<String>,
            #[serde(default)]
            featured: bool,
        }
        #[derive(Deserialize)]
        struct ApiProjectDetail {
            id: String,
            slug: String,
            title: String,
            description: String,
            #[serde(default)]
            body: String,
            icon_url: Option<String>,
            #[serde(default)]
            categories: Vec<String>,
            #[serde(default)]
            client_side: String,
            #[serde(default)]
            server_side: String,
            #[serde(default)]
            downloads: u64,
            #[serde(default)]
            followers: u64,
            #[serde(default)]
            license: Option<ApiLicense>,
            source_url: Option<String>,
            issues_url: Option<String>,
            wiki_url: Option<String>,
            discord_url: Option<String>,
            #[serde(default)]
            published: String,
            #[serde(default)]
            updated: String,
            #[serde(default)]
            game_versions: Vec<String>,
            #[serde(default)]
            loaders: Vec<String>,
            #[serde(default)]
            gallery: Vec<ApiGalleryItem>,
            #[serde(default)]
            versions: Vec<String>,
        }

        let url = format!("{}/project/{key}", self.modrinth_base_url);
        let raw: ApiProjectDetail = self.net.get_json(&url, cancel).await?;
        let detail = ModProjectDetail {
            project_id: raw.id,
            slug: raw.slug,
            title: raw.title,
            description: raw.description,
            body: raw.body,
            icon_url: raw.icon_url,
            categories: raw.categories,
            client_side: raw.client_side,
            server_side: raw.server_side,
            downloads: raw.downloads,
            followers: raw.followers,
            license_id: raw.license.as_ref().and_then(|l| l.id.clone()),
            license_url: raw.license.and_then(|l| l.url),
            source_url: raw.source_url,
            issues_url: raw.issues_url,
            wiki_url: raw.wiki_url,
            discord_url: raw.discord_url,
            published_at_utc: raw.published,
            updated_at_utc: raw.updated,
            game_versions: raw.game_versions,
            loaders: raw.loaders,
            gallery: raw
                .gallery
                .into_iter()
                .map(|g| ModGalleryImage {
                    url: g.url,
                    title: g.title,
                    description: g.description,
                    featured: g.featured,
                })
                .collect(),
            versions_count: raw.versions.len() as u32,
        };

        if let Ok(mut guard) = self.project_cache.lock() {
            guard.insert(key.to_string(), (Instant::now(), detail.clone()));
            if detail.project_id != key {
                guard.insert(detail.project_id.clone(), (Instant::now(), detail.clone()));
            }
        }
        Ok(detail)
    }

    pub async fn search_mods(
        &self,
        query: ModSearchQuery,
        cancel: &CancellationToken,
    ) -> CoreResult<ModSearchResponse> {
        #[derive(Deserialize)]
        struct ApiSearchResp {
            hits: Vec<ApiSearchHit>,
            total_hits: u64,
            offset: u32,
            limit: u32,
        }
        #[derive(Deserialize)]
        struct ApiSearchHit {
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

        let mut facets: Vec<Vec<String>> = vec![vec![format!(
            "project_type:{}",
            query.kind.as_modrinth_project_type()
        )]];
        if !query.minecraft_version.trim().is_empty() {
            let norm_ver = query
                .minecraft_version
                .trim()
                .replace(" Pre-Release ", "-pre")
                .replace(' ', "-");
            facets.push(vec![format!("versions:{norm_ver}")]);
        }

        if query.kind == ContentKind::Mod {
            let loader_facets = compatible_modrinth_loaders(query.loader, &query.minecraft_version);
            if !loader_facets.is_empty() {
                facets.push(
                    loader_facets
                        .into_iter()
                        .map(|l| format!("categories:{l}"))
                        .collect(),
                );
            }
        } else if query.kind == ContentKind::Shader
            && let Some(shader_loader) = query.shader_loader
        {
            facets.push(vec![format!("categories:{}", shader_loader.as_api_str())]);
        }

        for cat in &query.categories {
            let trimmed = cat.trim();
            if !trimmed.is_empty() {
                facets.push(vec![format!("categories:{trimmed}")]);
            }
        }

        if let Some(env) = query.environment {
            match env {
                ModEnvironmentFilter::Client => {
                    facets.push(vec![
                        "client_side:required".to_string(),
                        "client_side:optional".to_string(),
                    ]);
                }
                ModEnvironmentFilter::Server => {
                    facets.push(vec![
                        "server_side:required".to_string(),
                        "server_side:optional".to_string(),
                    ]);
                }
                ModEnvironmentFilter::Universal => {
                    facets.push(vec![
                        "client_side:required".to_string(),
                        "client_side:optional".to_string(),
                    ]);
                    facets.push(vec![
                        "server_side:required".to_string(),
                        "server_side:optional".to_string(),
                    ]);
                }
            }
        }

        if query.open_source_only {
            facets.push(vec!["open_source:true".to_string()]);
        }

        let facets_json = serde_json::to_string(&facets)?;
        let limit = query.limit.clamp(1, 100);
        let mut url = Url::parse(&format!("{}/search", self.modrinth_base_url))
            .map_err(|err| CoreError::validation(None, format!("invalid Modrinth URL: {err}")))?;
        url.query_pairs_mut()
            .append_pair("query", &query.query)
            .append_pair("offset", &query.offset.to_string())
            .append_pair("limit", &limit.to_string())
            .append_pair("index", query.sort.as_api_str())
            .append_pair("facets", &facets_json);

        let resp: ApiSearchResp = self.net.get_json(url.as_str(), cancel).await?;
        Ok(ModSearchResponse {
            hits: resp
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
            total_hits: resp.total_hits,
            offset: resp.offset,
            limit: resp.limit,
        })
    }

    pub async fn list_mod_versions(
        &self,
        project_id: &str,
        minecraft_version: &str,
        loader: LoaderKind,
        cancel: &CancellationToken,
    ) -> CoreResult<Vec<ModVersionSummary>> {
        self.list_versions_for_kind(project_id, minecraft_version, loader, ContentKind::Mod, cancel)
            .await
    }

    pub async fn list_versions_for_kind(
        &self,
        project_id: &str,
        minecraft_version: &str,
        loader: LoaderKind,
        kind: ContentKind,
        cancel: &CancellationToken,
    ) -> CoreResult<Vec<ModVersionSummary>> {
        let versions = self
            .fetch_api_project_versions_with_options(
                project_id,
                minecraft_version,
                loader,
                kind,
                false,
                cancel,
            )
            .await?;
        Ok(versions
            .into_iter()
            .filter_map(api_version_to_summary)
            .collect())
    }

    /// Backwards-compatible installer returning the primary `InstalledMod` while also
    /// resolving and downloading all required dependencies in parallel.
    pub async fn install_mod<F>(
        &self,
        instance_id: &str,
        version_id: &str,
        task_id: &str,
        on_progress: F,
        cancel: &CancellationToken,
    ) -> CoreResult<InstalledMod>
    where
        F: FnMut(TaskProgressEvent) + Send,
    {
        let res = self
            .install_mod_with_deps(instance_id, version_id, task_id, on_progress, cancel)
            .await?;
        Ok(res.primary)
    }

    /// Installs a specific Modrinth `version_id` AND all transitive `required` dependencies in parallel.
    pub async fn install_mod_with_deps<F>(
        &self,
        instance_id: &str,
        version_id: &str,
        task_id: &str,
        on_progress: F,
        cancel: &CancellationToken,
    ) -> CoreResult<InstallModResult>
    where
        F: FnMut(TaskProgressEvent) + Send,
    {
        self.install_version_for_kind(
            instance_id,
            version_id,
            ContentKind::Mod,
            task_id,
            on_progress,
            cancel,
        )
        .await
    }

    pub async fn install_version_for_kind<F>(
        &self,
        instance_id: &str,
        version_id: &str,
        kind: ContentKind,
        task_id: &str,
        mut on_progress: F,
        cancel: &CancellationToken,
    ) -> CoreResult<InstallModResult>
    where
        F: FnMut(TaskProgressEvent) + Send,
    {
        let instance = self.instances.get(instance_id)?;

        on_progress(TaskProgressEvent {
            task_id: task_id.to_string(),
            kind: "content_install".to_string(),
            step: "dependencies".to_string(),
            current: 0,
            total: 100,
            bytes_per_sec: None,
            message: "Resolving version and required dependencies".to_string(),
            state: TaskState::Running,
        });

        let ver_url = format!("{}/version/{version_id}", self.modrinth_base_url);
        let root_ver: ApiModVersion = self.net.get_json(&ver_url, cancel).await?;

        self.install_resolved_tree(
            &instance.id,
            &instance.minecraft_version,
            instance.loader,
            kind,
            root_ver,
            None,
            task_id,
            on_progress,
            cancel,
        )
        .await
    }

    /// Picks the best compatible version for `(instance.minecraft_version, instance.loader)`
    /// respecting `preferred_channel` (`release` > `beta` > `alpha`) and installs it with all required dependencies.
    pub async fn install_latest_with_deps<F>(
        &self,
        instance_id: &str,
        project_id: &str,
        preferred_channel: Option<ReleaseChannel>,
        task_id: &str,
        on_progress: F,
        cancel: &CancellationToken,
    ) -> CoreResult<InstallModResult>
    where
        F: FnMut(TaskProgressEvent) + Send,
    {
        self.install_latest_for_kind(
            instance_id,
            project_id,
            ContentKind::Mod,
            preferred_channel,
            task_id,
            on_progress,
            cancel,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn install_latest_for_kind<F>(
        &self,
        instance_id: &str,
        project_id: &str,
        kind: ContentKind,
        preferred_channel: Option<ReleaseChannel>,
        task_id: &str,
        mut on_progress: F,
        cancel: &CancellationToken,
    ) -> CoreResult<InstallModResult>
    where
        F: FnMut(TaskProgressEvent) + Send,
    {
        let instance = self.instances.get(instance_id)?;
        let channel = preferred_channel.unwrap_or(ReleaseChannel::Release);

        on_progress(TaskProgressEvent {
            task_id: task_id.to_string(),
            kind: "content_install".to_string(),
            step: "dependencies".to_string(),
            current: 0,
            total: 100,
            bytes_per_sec: None,
            message: "Selecting best compatible version and resolving dependencies".to_string(),
            state: TaskState::Running,
        });

        let versions = self
            .fetch_api_project_versions_for_kind(
                project_id,
                &instance.minecraft_version,
                instance.loader,
                kind,
                cancel,
            )
            .await?;
        let root_ver = pick_best_version(versions, channel).ok_or_else(|| {
            CoreError::not_found(
                "compatible_mod_version",
                format!(
                    "{project_id} ({}, {:?}, {:?})",
                    instance.minecraft_version, instance.loader, kind
                ),
            )
        })?;

        self.install_resolved_tree(
            &instance.id,
            &instance.minecraft_version,
            instance.loader,
            kind,
            root_ver,
            None,
            task_id,
            on_progress,
            cancel,
        )
        .await
    }

    pub(crate) fn ensure_instance_not_running(
        &self,
        instance_id: &str,
        action: &str,
    ) -> CoreResult<()> {
        if matches!(
            self.instances.get_run_state(instance_id),
            InstanceRunState::Preparing | InstanceRunState::Running | InstanceRunState::Stopping
        ) {
            return Err(CoreError::Conflict {
                message: format!("cannot {action} while instance {instance_id} is running"),
            });
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn install_resolved_tree<F>(
        &self,
        instance_id: &str,
        minecraft_version: &str,
        loader: LoaderKind,
        kind: ContentKind,
        root_ver: ApiModVersion,
        replace_content_id: Option<&str>,
        task_id: &str,
        mut on_progress: F,
        cancel: &CancellationToken,
    ) -> CoreResult<InstallModResult>
    where
        F: FnMut(TaskProgressEvent) + Send,
    {
        if kind == ContentKind::Mod {
            self.sync_local_mods(instance_id)?;
        }
        let existing = self.db.list_content(instance_id, kind.as_db_str())?;
        let installed_projects: HashSet<String> = existing
            .iter()
            .filter_map(|r| r.project_id.clone())
            .collect();
        let installed_loose_names: HashSet<String> = existing
            .iter()
            .map(|r| loose_filename_key(&r.filename))
            .collect();

        let (dep_versions, skipped_already_installed) = if kind == ContentKind::Mod {
            self.resolve_required_dependencies(
                &root_ver,
                minecraft_version,
                loader,
                &installed_projects,
                &installed_loose_names,
                cancel,
            )
            .await?
        } else {
            (Vec::new(), Vec::new())
        };

        let total_items = (1 + dep_versions.len()) as u64;
        on_progress(TaskProgressEvent {
            task_id: task_id.to_string(),
            kind: "content_install".to_string(),
            step: "download".to_string(),
            current: 0,
            total: total_items,
            bytes_per_sec: None,
            message: format!("Downloading {total_items} file(s)"),
            state: TaskState::Running,
        });

        let target_dir = self.paths.instance_game_root(instance_id).join(kind.subdir());
        std::fs::create_dir_all(&target_dir)?;

        // Download primary + required dependencies concurrently (bounded by NetClient's semaphore).
        let primary_fut = self.download_and_index_single(
            instance_id,
            kind,
            &target_dir,
            root_ver,
            replace_content_id,
            cancel,
        );
        let dep_futs = dep_versions.into_iter().map(|ver| {
            self.download_and_index_single(instance_id, kind, &target_dir, ver, None, cancel)
        });
        let (primary, dependencies) = tokio::try_join!(primary_fut, try_join_all(dep_futs))?;

        on_progress(TaskProgressEvent {
            task_id: task_id.to_string(),
            kind: "content_install".to_string(),
            step: "done".to_string(),
            current: total_items,
            total: total_items,
            bytes_per_sec: None,
            message: format!(
                "Installed {} (+{} dependencies)",
                primary.name,
                dependencies.len()
            ),
            state: TaskState::Succeeded,
        });

        Ok(InstallModResult {
            primary,
            dependencies,
            skipped_already_installed,
        })
    }

    async fn resolve_required_dependencies(
        &self,
        root: &ApiModVersion,
        minecraft_version: &str,
        loader: LoaderKind,
        installed_projects: &HashSet<String>,
        installed_loose_names: &HashSet<String>,
        cancel: &CancellationToken,
    ) -> CoreResult<(Vec<ApiModVersion>, Vec<String>)> {
        let mut resolved = Vec::new();
        let mut skipped = Vec::new();
        let mut visited_projects: HashSet<String> = HashSet::new();
        let mut visited_versions: HashSet<String> = HashSet::new();
        let mut seen_loose_names: HashSet<String> = installed_loose_names.clone();

        visited_projects.insert(root.project_id.clone());
        visited_versions.insert(root.id.clone());
        if let Some(f) = pick_primary_file(&root.files) {
            seen_loose_names.insert(loose_filename_key(&f.filename));
        }

        let mut queue: VecDeque<(Option<String>, Option<String>, usize)> = VecDeque::new();
        for dep in &root.dependencies {
            if dep.dependency_type == "required" {
                queue.push_back((dep.project_id.clone(), dep.version_id.clone(), 1));
            }
        }

        while let Some((dep_proj_opt, dep_ver_opt, depth)) = queue.pop_front() {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            if depth > MAX_DEPENDENCY_DEPTH {
                continue;
            }

            if let Some(ref pid) = dep_proj_opt {
                if visited_projects.contains(pid) {
                    continue;
                }
                if installed_projects.contains(pid) {
                    visited_projects.insert(pid.clone());
                    skipped.push(pid.clone());
                    continue;
                }
            }
            if let Some(ref vid) = dep_ver_opt
                && visited_versions.contains(vid)
            {
                continue;
            }

            // Quilt compatibility override (Fabric API -> QFAPI, FLK -> QKL) with fallback.
            let mut resolved_ver: Option<ApiModVersion> = None;
            if loader == LoaderKind::Quilt
                && let Some(ref pid) = dep_proj_opt
                && let Some(quilt_override_id) = quilt_override_project_id(pid)
            {
                if installed_projects.contains(quilt_override_id) {
                    visited_projects.insert(pid.clone());
                    visited_projects.insert(quilt_override_id.to_string());
                    skipped.push(quilt_override_id.to_string());
                    continue;
                }
                if visited_projects.contains(quilt_override_id) {
                    visited_projects.insert(pid.clone());
                    continue;
                }
                if let Ok(q_vers) = self
                    .fetch_api_project_versions(
                        quilt_override_id,
                        minecraft_version,
                        LoaderKind::Quilt,
                        cancel,
                    )
                    .await
                    && let Some(best_q) = pick_best_version(q_vers, ReleaseChannel::Release)
                {
                    visited_projects.insert(pid.clone());
                    resolved_ver = Some(best_q);
                }
            }

            if resolved_ver.is_none() {
                resolved_ver = if let Some(ref vid) = dep_ver_opt {
                    let url = format!("{}/version/{vid}", self.modrinth_base_url);
                    Some(self.net.get_json::<ApiModVersion>(&url, cancel).await?)
                } else if let Some(ref pid) = dep_proj_opt {
                    let vers = self
                        .fetch_api_project_versions(pid, minecraft_version, loader, cancel)
                        .await?;
                    pick_best_version(vers, ReleaseChannel::Release)
                } else {
                    None
                };
            }

            let Some(ver) = resolved_ver else {
                continue;
            };

            if installed_projects.contains(&ver.project_id) {
                visited_projects.insert(ver.project_id.clone());
                skipped.push(ver.project_id.clone());
                continue;
            }
            if !visited_projects.insert(ver.project_id.clone())
                || !visited_versions.insert(ver.id.clone())
            {
                continue;
            }

            if let Some(file) = pick_primary_file(&ver.files) {
                let loose = loose_filename_key(&file.filename);
                if !seen_loose_names.insert(loose) {
                    skipped.push(ver.project_id.clone());
                    continue;
                }
            }

            for child in &ver.dependencies {
                if child.dependency_type == "required" {
                    queue.push_back((child.project_id.clone(), child.version_id.clone(), depth + 1));
                }
            }

            resolved.push(ver);
        }

        Ok((resolved, skipped))
    }

    async fn download_and_index_single(
        &self,
        instance_id: &str,
        kind: ContentKind,
        target_dir: &std::path::Path,
        ver: ApiModVersion,
        replace_content_id: Option<&str>,
        cancel: &CancellationToken,
    ) -> CoreResult<InstalledMod> {
        let file = pick_primary_file(&ver.files)
            .ok_or_else(|| CoreError::not_found("modrinth_version_file", &ver.id))?;

        let safe_filename = sanitize_filename(&file.filename)?;

        // Determine if we are replacing an existing entry (by explicit content_id or matching project_id)
        // so we preserve its stable ULID and enabled / .disabled state.
        let existing_list = self
            .db
            .list_content(instance_id, kind.as_db_str())
            .unwrap_or_default();
        let matched_primary = replace_content_id
            .and_then(|cid| existing_list.iter().find(|r| r.id == cid))
            .or_else(|| {
                existing_list
                    .iter()
                    .find(|r| r.project_id.as_deref() == Some(ver.project_id.as_str()))
            });

        let preserve_enabled = matched_primary.map(|r| r.enabled).unwrap_or(true);
        let record_id = matched_primary
            .map(|r| r.id.clone())
            .unwrap_or_else(|| Ulid::new().to_string());

        let base_dest = target_dir.join(&safe_filename);
        let final_dest = if preserve_enabled {
            base_dest.clone()
        } else {
            disabled_path_for(&base_dest)
        };

        let expected = file
            .hashes
            .get("sha512")
            .map(|h| ExpectedChecksum {
                algorithm: HashAlgorithm::Sha512,
                hex_digest: h.clone(),
            })
            .or_else(|| {
                file.hashes.get("sha1").map(|h| ExpectedChecksum {
                    algorithm: HashAlgorithm::Sha1,
                    hex_digest: h.clone(),
                })
            });

        // Download and verify SHA-512 BEFORE removing any previous file.
        // If we already know the mod's display name (e.g. version switch), skip redundant GET /project/{id};
        // otherwise fetch project title concurrently with the JAR download.
        let clean_url = file.url.replace(' ', "%20");
        let existing_title = matched_primary
            .map(|r| r.name.clone())
            .filter(|n| !n.trim().is_empty());

        let proj_title = if let Some(known_title) = existing_title {
            self.net
                .download_cached(
                    &clean_url,
                    &final_dest,
                    expected.as_ref(),
                    false,
                    false,
                    cancel,
                    None,
                )
                .await?;
            known_title
        } else {
            let dl_fut = self.net.download_cached(
                &clean_url,
                &final_dest,
                expected.as_ref(),
                false,
                false,
                cancel,
                None,
            );
            let title_fut = self.get_project(&ver.project_id, cancel);
            let (dl_res, title_res) = tokio::join!(dl_fut, title_fut);
            dl_res?;
            title_res
                .map(|p| p.title)
                .unwrap_or_else(|_| ver.name.clone())
        };

        let sha512 = file.hashes.get("sha512").cloned().unwrap_or_else(|| {
            compute_file_hash(&final_dest, HashAlgorithm::Sha512).unwrap_or_default()
        });

        // Clean up any superseded files / duplicate index entries for the replaced mod.
        for old in &existing_list {
            let is_replaced = (replace_content_id == Some(old.id.as_str()))
                || (old.project_id.as_deref() == Some(ver.project_id.as_str()));
            if !is_replaced {
                continue;
            }
            if !old.filename.eq_ignore_ascii_case(&safe_filename) {
                let old_enabled = target_dir.join(&old.filename);
                let old_disabled = disabled_path_for(&old_enabled);
                let _ = std::fs::remove_file(&old_enabled);
                let _ = std::fs::remove_file(&old_disabled);
            } else if preserve_enabled {
                let _ = std::fs::remove_file(disabled_path_for(&base_dest));
            } else {
                let _ = std::fs::remove_file(&base_dest);
            }
            if old.id != record_id {
                let _ = self.db.delete_content(instance_id, &old.id);
            }
        }

        let record = ContentIndexRecord {
            id: record_id,
            instance_id: instance_id.to_string(),
            kind: kind.as_db_str().to_string(),
            provider: "modrinth".to_string(),
            project_id: Some(ver.project_id),
            version_id: Some(ver.id),
            name: proj_title,
            version: Some(ver.version_number),
            filename: safe_filename,
            sha512,
            enabled: preserve_enabled,
            installed_at: Utc::now().to_rfc3339(),
        };
        self.db.upsert_content(&record)?;
        let icon_base64 = if kind == ContentKind::Mod {
            self.get_cached_jar_icon(&final_dest, &record.sha512)
        } else {
            None
        };
        Ok(record_to_installed_mod(record, icon_base64))
    }

    async fn fetch_api_project_versions(
        &self,
        project_id: &str,
        minecraft_version: &str,
        loader: LoaderKind,
        cancel: &CancellationToken,
    ) -> CoreResult<Vec<ApiModVersion>> {
        self.fetch_api_project_versions_with_options(
            project_id,
            minecraft_version,
            loader,
            ContentKind::Mod,
            false,
            cancel,
        )
        .await
    }

    async fn fetch_api_project_versions_for_kind(
        &self,
        project_id: &str,
        minecraft_version: &str,
        loader: LoaderKind,
        kind: ContentKind,
        cancel: &CancellationToken,
    ) -> CoreResult<Vec<ApiModVersion>> {
        self.fetch_api_project_versions_with_options(
            project_id,
            minecraft_version,
            loader,
            kind,
            false,
            cancel,
        )
        .await
    }

    async fn fetch_api_project_versions_with_options(
        &self,
        project_id: &str,
        minecraft_version: &str,
        loader: LoaderKind,
        kind: ContentKind,
        include_changelog: bool,
        cancel: &CancellationToken,
    ) -> CoreResult<Vec<ApiModVersion>> {
        let cache_key = (
            project_id.trim().to_string(),
            minecraft_version.trim().to_string(),
            loader,
            kind,
        );
        if !include_changelog
            && let Ok(guard) = self.project_versions_cache.lock()
            && let Some((ts, cached)) = guard.get(&cache_key)
            && ts.elapsed() < PROJECT_CACHE_TTL
        {
            return Ok(cached.clone());
        }

        let mut url = Url::parse(&format!(
            "{}/project/{project_id}/version",
            self.modrinth_base_url
        ))
        .map_err(|err| CoreError::validation(None, format!("invalid project URL: {err}")))?;

        url.query_pairs_mut().append_pair(
            "include_changelog",
            if include_changelog { "true" } else { "false" },
        );
        if !minecraft_version.trim().is_empty() {
            let gv_json = serde_json::to_string(&[minecraft_version.trim()])?;
            url.query_pairs_mut().append_pair("game_versions", &gv_json);
        }
        if kind == ContentKind::Mod {
            let loaders = compatible_modrinth_loaders(loader, minecraft_version);
            if !loaders.is_empty() {
                let l_json = serde_json::to_string(&loaders)?;
                url.query_pairs_mut().append_pair("loaders", &l_json);
            }
        } else if kind == ContentKind::Datapack {
            url.query_pairs_mut()
                .append_pair("loaders", r#"["datapack"]"#);
        }

        let versions: Vec<ApiModVersion> = self.net.get_json(url.as_str(), cancel).await?;
        self.cache_versions(&versions);
        if !include_changelog
            && let Ok(mut guard) = self.project_versions_cache.lock()
        {
            guard.insert(cache_key, (Instant::now(), versions.clone()));
        }
        Ok(versions)
    }

    fn cache_versions(&self, versions: &[ApiModVersion]) {
        if let Ok(mut guard) = self.version_cache.lock() {
            let now = Instant::now();
            for v in versions {
                guard.insert(v.id.clone(), (now, v.clone()));
            }
        }
    }

    async fn fetch_api_version_cached(
        &self,
        version_id: &str,
        cancel: &CancellationToken,
    ) -> CoreResult<ApiModVersion> {
        if let Ok(guard) = self.version_cache.lock()
            && let Some((ts, cached)) = guard.get(version_id)
            && ts.elapsed() < PROJECT_CACHE_TTL
        {
            return Ok(cached.clone());
        }
        let ver_url = format!("{}/version/{version_id}", self.modrinth_base_url);
        let ver: ApiModVersion = self.net.get_json(&ver_url, cancel).await?;
        self.cache_versions(std::slice::from_ref(&ver));
        Ok(ver)
    }

    fn get_cached_jar_icon(&self, jar_path: &std::path::Path, sha512: &str) -> Option<String> {
        let key = if !sha512.is_empty() {
            sha512.to_ascii_lowercase()
        } else {
            let len = std::fs::metadata(jar_path).map(|m| m.len()).unwrap_or(0);
            format!("{}:{len}", jar_path.to_string_lossy())
        };
        if let Ok(guard) = self.icon_cache.lock()
            && let Some(cached) = guard.get(&key)
        {
            return cached.clone();
        }
        let extracted = extract_mod_jar_icon_base64(jar_path);
        if let Ok(mut guard) = self.icon_cache.lock() {
            guard.insert(key, extracted.clone());
        }
        extracted
    }

    /// Queries Modrinth `POST /v2/version_files` in batch using SHA-512 hashes.
    /// Returns a map keyed by lowercase SHA-512 digest.
    async fn lookup_versions_by_sha512(
        &self,
        hashes: &[String],
        cancel: &CancellationToken,
    ) -> CoreResult<HashMap<String, ApiModVersion>> {
        if hashes.is_empty() {
            return Ok(HashMap::new());
        }
        #[derive(Serialize)]
        struct Req<'a> {
            hashes: &'a [String],
            algorithm: &'static str,
        }
        let url = format!("{}/version_files", self.modrinth_base_url);
        let raw: HashMap<String, ApiModVersion> = self
            .net
            .post_json(
                &url,
                &Req {
                    hashes,
                    algorithm: "sha512",
                },
                cancel,
            )
            .await?;
        Ok(raw
            .into_iter()
            .map(|(k, v)| (k.to_ascii_lowercase(), v))
            .collect())
    }

    /// Resolves unlinked local `.jar` mods in SQLite `content_index` against Modrinth
    /// `POST /v2/version_files` (chunked by 100 SHA-512 hashes) and persists `project_id` /
    /// `version_id` so the Modrinth browser recognizes imported mods as already installed.
    /// Fail-open on network errors so offline imports still succeed.
    pub async fn hydrate_unlinked_mods_from_modrinth(
        &self,
        instance_id: &str,
        cancel: &CancellationToken,
    ) -> usize {
        if self.sync_local_mods(instance_id).is_err() {
            return 0;
        }
        let Ok(mut records) = self.db.list_content(instance_id, "mod") else {
            return 0;
        };
        let hashes: Vec<String> = records
            .iter()
            .filter(|r| r.project_id.is_none() && !r.sha512.is_empty())
            .map(|r| r.sha512.to_ascii_lowercase())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        if hashes.is_empty() {
            return 0;
        }

        let mut resolved: HashMap<String, ApiModVersion> = HashMap::new();
        for chunk in hashes.chunks(100) {
            if cancel.is_cancelled() {
                break;
            }
            match self.lookup_versions_by_sha512(chunk, cancel).await {
                Ok(map) => resolved.extend(map),
                Err(_) => break,
            }
        }
        if resolved.is_empty() {
            return 0;
        }

        let mut linked = 0usize;
        for rec in &mut records {
            if rec.project_id.is_some() || rec.sha512.is_empty() {
                continue;
            }
            let h = rec.sha512.to_ascii_lowercase();
            if let Some(ver) = resolved.get(&h) {
                rec.provider = "modrinth".to_string();
                rec.project_id = Some(ver.project_id.clone());
                rec.version_id = Some(ver.id.clone());
                if rec.version.is_none() {
                    rec.version = Some(ver.version_number.clone());
                }
                if self.db.upsert_content(rec).is_ok() {
                    linked += 1;
                }
            }
        }
        linked
    }

    /// Lists compatible Modrinth versions (with changelogs) for an installed mod so the user can
    /// upgrade or downgrade. If the mod was dropped manually without a `project_id`, resolves it via
    /// SHA-512 (`POST /v2/version_files`) and persists the link in SQLite when recognized.
    pub async fn list_installed_mod_versions(
        &self,
        instance_id: &str,
        content_id: &str,
        cancel: &CancellationToken,
    ) -> CoreResult<InstalledModVersionsResponse> {
        let instance = self.instances.get(instance_id)?;
        self.sync_local_mods(instance_id)?;

        let mut rec = self
            .db
            .get_content(instance_id, content_id)?
            .ok_or_else(|| CoreError::not_found("installed_mod", content_id))?;

        let mods_dir = self.paths.instance_game_root(instance_id).join("mods");
        let jar_path = if rec.enabled {
            mods_dir.join(&rec.filename)
        } else {
            disabled_path_for(&mods_dir.join(&rec.filename))
        };

        if rec.sha512.is_empty() && jar_path.is_file() {
            rec.sha512 = compute_file_hash(&jar_path, HashAlgorithm::Sha512).unwrap_or_default();
            self.db.upsert_content(&rec)?;
        }

        if rec.project_id.is_none() && !rec.sha512.is_empty() {
            let hash_key = rec.sha512.to_ascii_lowercase();
            let resolved = self
                .lookup_versions_by_sha512(std::slice::from_ref(&hash_key), cancel)
                .await?;
            if let Some(ver) = resolved.get(&hash_key) {
                rec.provider = "modrinth".to_string();
                rec.project_id = Some(ver.project_id.clone());
                rec.version_id = Some(ver.id.clone());
                rec.version = Some(ver.version_number.clone());
                self.db.upsert_content(&rec)?;
            }
        }

        let icon = extract_mod_jar_icon_base64(&jar_path);
        let Some(project_id) = rec.project_id.clone() else {
            return Ok(InstalledModVersionsResponse {
                recognized: false,
                mod_item: record_to_installed_mod(rec, icon),
                versions: Vec::new(),
            });
        };

        let api_versions = self
            .fetch_api_project_versions_with_options(
                &project_id,
                &instance.minecraft_version,
                instance.loader,
                ContentKind::Mod,
                true,
                cancel,
            )
            .await?;
        let versions = api_versions
            .into_iter()
            .filter_map(api_version_to_summary)
            .collect();

        Ok(InstalledModVersionsResponse {
            recognized: true,
            mod_item: record_to_installed_mod(rec, icon),
            versions,
        })
    }

    /// Switches an installed mod (`content_id`) to `target_version_id` (upgrade or downgrade),
    /// resolving any missing `required` dependencies, preserving `.disabled` state and `content_id`,
    /// and rejecting with `CoreError::Conflict` if the instance is running.
    pub async fn switch_mod_version<F>(
        &self,
        instance_id: &str,
        content_id: &str,
        target_version_id: &str,
        task_id: &str,
        mut on_progress: F,
        cancel: &CancellationToken,
    ) -> CoreResult<InstallModResult>
    where
        F: FnMut(TaskProgressEvent) + Send,
    {
        let instance = self.instances.get(instance_id)?;
        self.ensure_instance_not_running(instance_id, "switch mod version")?;

        let mut rec = match self.db.get_content(instance_id, content_id)? {
            Some(r) => r,
            None => {
                self.sync_local_mods(instance_id)?;
                self.db
                    .get_content(instance_id, content_id)?
                    .ok_or_else(|| CoreError::not_found("installed_mod", content_id))?
            }
        };

        on_progress(TaskProgressEvent {
            task_id: task_id.to_string(),
            kind: "content_install".to_string(),
            step: "dependencies".to_string(),
            current: 0,
            total: 100,
            bytes_per_sec: None,
            message: "Resolving target version and required dependencies".to_string(),
            state: TaskState::Running,
        });

        // If manual mod lacked project_id, try linking via SHA-512 first.
        if rec.project_id.is_none() && !rec.sha512.is_empty() {
            let hash_key = rec.sha512.to_ascii_lowercase();
            if let Ok(resolved) = self
                .lookup_versions_by_sha512(std::slice::from_ref(&hash_key), cancel)
                .await
                && let Some(ver) = resolved.get(&hash_key)
            {
                rec.provider = "modrinth".to_string();
                rec.project_id = Some(ver.project_id.clone());
                rec.version_id = Some(ver.id.clone());
                self.db.upsert_content(&rec)?;
            }
        }

        let target_ver = self
            .fetch_api_version_cached(target_version_id, cancel)
            .await?;

        if let Some(ref existing_pid) = rec.project_id
            && existing_pid != &target_ver.project_id
        {
            return Err(CoreError::validation(
                Some("targetVersionId".to_string()),
                format!(
                    "version {target_version_id} belongs to project {}, expected {existing_pid}",
                    target_ver.project_id
                ),
            ));
        }

        self.install_resolved_tree(
            &instance.id,
            &instance.minecraft_version,
            instance.loader,
            ContentKind::Mod,
            target_ver,
            Some(content_id),
            task_id,
            on_progress,
            cancel,
        )
        .await
    }

    /// Checks Modrinth updates for all installed mods (when `content_ids` is `None`) or only the
    /// specified subset (`Some(ids)`), including `.jar.disabled` mods and manually dropped `.jar`s
    /// in `mods/` (root only, ignoring subfolders).
    /// Respects `channel` (`Release` default; never downgrades stability from Release to Beta/Alpha
    /// unless requested).
    pub async fn check_mod_updates(
        &self,
        instance_id: &str,
        content_ids: Option<&[String]>,
        channel: Option<ReleaseChannel>,
        cancel: &CancellationToken,
    ) -> CoreResult<ModUpdateCheckResponse> {
        let instance = self.instances.get(instance_id)?;
        let target_channel = channel.unwrap_or(ReleaseChannel::Release);
        let loaders = compatible_modrinth_loaders(instance.loader, &instance.minecraft_version);
        if loaders.is_empty() {
            return Err(CoreError::validation(
                Some("loader".to_string()),
                "cannot check mod updates on a Vanilla instance without a mod loader",
            ));
        }

        self.sync_local_mods(instance_id)?;
        let all_records = self.db.list_content(instance_id, "mod")?;

        let mut target_records: Vec<ContentIndexRecord> = match content_ids {
            None => all_records,
            Some(ids) => {
                if ids.is_empty() {
                    return Ok(ModUpdateCheckResponse {
                        instance_id: instance_id.to_string(),
                        channel: target_channel,
                        checked_count: 0,
                        updates_available_count: 0,
                        unrecognized_count: 0,
                        items: Vec::new(),
                    });
                }
                let by_id: HashMap<&str, &ContentIndexRecord> =
                    all_records.iter().map(|r| (r.id.as_str(), r)).collect();
                let mut selected = Vec::with_capacity(ids.len());
                let mut seen = HashSet::new();
                for id in ids {
                    if !seen.insert(id.as_str()) {
                        continue;
                    }
                    if let Some(rec) = by_id.get(id.as_str()) {
                        selected.push((*rec).clone());
                    } else {
                        return Err(CoreError::not_found("installed_mod", id));
                    }
                }
                selected
            }
        };

        if target_records.is_empty() {
            return Ok(ModUpdateCheckResponse {
                instance_id: instance_id.to_string(),
                channel: target_channel,
                checked_count: 0,
                updates_available_count: 0,
                unrecognized_count: 0,
                items: Vec::new(),
            });
        }

        // Ensure every target mod has a non-empty SHA-512 hash computed from disk.
        let mods_dir = self.paths.instance_game_root(instance_id).join("mods");
        for rec in &mut target_records {
            if rec.sha512.is_empty() {
                let path = if rec.enabled {
                    mods_dir.join(&rec.filename)
                } else {
                    disabled_path_for(&mods_dir.join(&rec.filename))
                };
                if path.is_file() {
                    rec.sha512 = compute_file_hash(&path, HashAlgorithm::Sha512).unwrap_or_default();
                    self.db.upsert_content(rec)?;
                }
            }
        }

        // 1. Batch lookup current versions via POST /v2/version_files for all hashes
        // (links manual JARs AND gives us current date_published for accurate comparison).
        let all_hashes: Vec<String> = target_records
            .iter()
            .filter(|r| !r.sha512.is_empty())
            .map(|r| r.sha512.to_ascii_lowercase())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();

        let current_by_hash = self.lookup_versions_by_sha512(&all_hashes, cancel).await?;

        for rec in &mut target_records {
            let h = rec.sha512.to_ascii_lowercase();
            if let Some(cur_ver) = current_by_hash.get(&h) {
                let changed = rec.project_id.as_deref() != Some(cur_ver.project_id.as_str())
                    || rec.version_id.as_deref() != Some(cur_ver.id.as_str());
                if changed {
                    rec.provider = "modrinth".to_string();
                    rec.project_id = Some(cur_ver.project_id.clone());
                    rec.version_id = Some(cur_ver.id.clone());
                    if rec.version.is_none() {
                        rec.version = Some(cur_ver.version_number.clone());
                    }
                    self.db.upsert_content(rec)?;
                }
            }
        }

        // 2. Batch query POST /v2/version_files/update for all recognized hashes.
        let recognized_hashes: Vec<String> = target_records
            .iter()
            .filter(|r| r.project_id.is_some() && !r.sha512.is_empty())
            .map(|r| r.sha512.to_ascii_lowercase())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();

        let updates_by_hash: HashMap<String, ApiModVersion> = if recognized_hashes.is_empty() {
            HashMap::new()
        } else {
            #[derive(Serialize)]
            struct UpdateReq<'a> {
                hashes: &'a [String],
                algorithm: &'static str,
                loaders: &'a [&'static str],
                game_versions: [&'a str; 1],
            }
            let url = format!("{}/version_files/update", self.modrinth_base_url);
            let raw: HashMap<String, ApiModVersion> = self
                .net
                .post_json(
                    &url,
                    &UpdateReq {
                        hashes: &recognized_hashes,
                        algorithm: "sha512",
                        loaders: &loaders,
                        game_versions: [instance.minecraft_version.trim()],
                    },
                    cancel,
                )
                .await?;
            raw.into_iter()
                .map(|(k, v)| (k.to_ascii_lowercase(), v))
                .collect()
        };

        let mut items = Vec::with_capacity(target_records.len());
        let mut updates_available_count = 0u32;
        let mut unrecognized_count = 0u32;

        for rec in target_records {
            let Some(ref project_id) = rec.project_id else {
                unrecognized_count += 1;
                items.push(ModUpdateItem {
                    content_id: rec.id,
                    name: rec.name,
                    file_name: rec.filename,
                    enabled: rec.enabled,
                    project_id: None,
                    current_version_id: None,
                    current_version: rec.version,
                    status: ModUpdateStatus::Unrecognized,
                    latest_version: None,
                });
                continue;
            };

            let hash_key = rec.sha512.to_ascii_lowercase();
            let current_api_ver = current_by_hash.get(&hash_key);

            // Resolve candidate version respecting target_channel (never downgrading stability).
            let mut candidate: Option<ApiModVersion> = updates_by_hash.get(&hash_key).cloned();
            if let Some(ref cand) = candidate
                && !is_version_type_allowed(&cand.version_type, target_channel)
            {
                // Bulk endpoint returned a pre-release (beta/alpha) disallowed by target_channel;
                // fetch project versions to check if a newer allowed version (e.g. release) exists.
                let all_proj_vers = self
                    .fetch_api_project_versions_with_options(
                        project_id,
                        &instance.minecraft_version,
                        instance.loader,
                        ContentKind::Mod,
                        true,
                        cancel,
                    )
                    .await?;
                candidate = pick_newest_allowed_version(all_proj_vers, target_channel);
            } else if candidate.is_none() && current_api_ver.is_none() {
                // Mod had a known project_id (e.g. older MC version) whose hash wasn't matched;
                // check project versions directly for this MC version + loader.
                let all_proj_vers = self
                    .fetch_api_project_versions_with_options(
                        project_id,
                        &instance.minecraft_version,
                        instance.loader,
                        ContentKind::Mod,
                        true,
                        cancel,
                    )
                    .await?;
                candidate = pick_newest_allowed_version(all_proj_vers, target_channel);
            }

            let is_newer = if let Some(ref cand) = candidate {
                let cand_sha = pick_primary_file(&cand.files)
                    .and_then(|f| f.hashes.get("sha512"))
                    .map(|s| s.to_ascii_lowercase())
                    .unwrap_or_default();
                let different_id = rec.version_id.as_deref() != Some(cand.id.as_str());
                let different_hash = cand_sha.is_empty() || cand_sha != hash_key;
                let newer_timestamp = current_api_ver
                    .map(|cur| cand.date_published > cur.date_published)
                    .unwrap_or(true);
                different_id && different_hash && newer_timestamp
            } else {
                false
            };

            if is_newer
                && let Some(cand) = candidate
                && let Some(summary) = api_version_to_summary(cand)
            {
                updates_available_count += 1;
                items.push(ModUpdateItem {
                    content_id: rec.id,
                    name: rec.name,
                    file_name: rec.filename,
                    enabled: rec.enabled,
                    project_id: Some(project_id.clone()),
                    current_version_id: rec.version_id,
                    current_version: rec.version,
                    status: ModUpdateStatus::UpdateAvailable,
                    latest_version: Some(summary),
                });
            } else {
                items.push(ModUpdateItem {
                    content_id: rec.id,
                    name: rec.name,
                    file_name: rec.filename,
                    enabled: rec.enabled,
                    project_id: Some(project_id.clone()),
                    current_version_id: rec.version_id,
                    current_version: rec.version,
                    status: ModUpdateStatus::UpToDate,
                    latest_version: None,
                });
            }
        }

        let checked_count = items.len() as u32;
        Ok(ModUpdateCheckResponse {
            instance_id: instance_id.to_string(),
            channel: target_channel,
            checked_count,
            updates_available_count,
            unrecognized_count,
            items,
        })
    }

    pub fn list_installed_mods(&self, instance_id: &str) -> CoreResult<Vec<InstalledMod>> {
        let _ = self.instances.get(instance_id)?;
        self.sync_local_mods(instance_id)?;
        let mods_dir = self.paths.instance_game_root(instance_id).join("mods");
        let records = self.db.list_content(instance_id, "mod")?;
        Ok(records
            .into_iter()
            .map(|rec| {
                let jar_path = if rec.enabled {
                    mods_dir.join(&rec.filename)
                } else {
                    disabled_path_for(&mods_dir.join(&rec.filename))
                };
                let icon = self.get_cached_jar_icon(&jar_path, &rec.sha512);
                record_to_installed_mod(rec, icon)
            })
            .collect())
    }

    /// Reconciles `<instance>/minecraft/mods/` on disk with SQLite `content_index`,
    /// discovering externally added `.jar`/`.jar.disabled` mods (e.g. Hotwire or manual drop),
    /// updating externally toggled states, and pruning deleted files.
    pub fn sync_local_mods(&self, instance_id: &str) -> CoreResult<()> {
        let mods_dir = self.paths.instance_game_root(instance_id).join("mods");
        let existing = self.db.list_content(instance_id, "mod")?;

        let mut disk_mods: HashMap<String, (String, PathBuf, bool)> = HashMap::new();
        if mods_dir.is_dir() {
            for entry in std::fs::read_dir(&mods_dir)?.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let Some(raw_name) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if raw_name.ends_with(".onyx.tmp") {
                    continue;
                }

                let lower = raw_name.to_ascii_lowercase();
                let (base_filename, enabled) = if lower.ends_with(".jar.disabled") {
                    (&raw_name[..raw_name.len() - ".disabled".len()], false)
                } else if lower.ends_with(".jar") {
                    (raw_name, true)
                } else {
                    continue;
                };

                let key = base_filename.to_ascii_lowercase();
                // If both enabled and disabled copies exist, prefer enabled.
                if let Some((_, _, prev_enabled)) = disk_mods.get(&key)
                    && *prev_enabled
                    && !enabled
                {
                    continue;
                }
                disk_mods.insert(key, (base_filename.to_string(), path, enabled));
            }
        }

        let mut tracked_keys: HashSet<String> = HashSet::new();
        for mut rec in existing {
            let key = rec.filename.to_ascii_lowercase();
            if let Some((_, _, disk_enabled)) = disk_mods.get(&key) {
                tracked_keys.insert(key);
                if rec.enabled != *disk_enabled {
                    rec.enabled = *disk_enabled;
                    self.db.upsert_content(&rec)?;
                }
            } else {
                // File was removed outside the launcher; prune stale index entry.
                self.db.delete_content(instance_id, &rec.id)?;
            }
        }

        for (key, (base_filename, path, enabled)) in disk_mods {
            if tracked_keys.contains(&key) {
                continue;
            }
            let (name, version) = inspect_mod_jar_metadata(&path, &base_filename);
            let sha512 = compute_file_hash(&path, HashAlgorithm::Sha512).unwrap_or_default();
            let rec = ContentIndexRecord {
                id: Ulid::new().to_string(),
                instance_id: instance_id.to_string(),
                kind: "mod".to_string(),
                provider: "local".to_string(),
                project_id: None,
                version_id: None,
                name,
                version,
                filename: base_filename,
                sha512,
                enabled,
                installed_at: Utc::now().to_rfc3339(),
            };
            self.db.upsert_content(&rec)?;
        }

        Ok(())
    }

    pub fn toggle_mod(
        &self,
        instance_id: &str,
        content_id: &str,
        enabled: bool,
    ) -> CoreResult<InstalledMod> {
        self.ensure_instance_not_running(instance_id, "toggle mod")?;
        let mut rec = self
            .db
            .get_content(instance_id, content_id)?
            .ok_or_else(|| CoreError::not_found("installed_mod", content_id))?;

        let mods_dir = self.paths.instance_game_root(instance_id).join("mods");
        let enabled_path = mods_dir.join(&rec.filename);
        let disabled_path = disabled_path_for(&enabled_path);

        if rec.enabled == enabled {
            let jar_path = if enabled { &enabled_path } else { &disabled_path };
            return Ok(record_to_installed_mod(rec, extract_mod_jar_icon_base64(jar_path)));
        }

        if enabled {
            if disabled_path.exists() {
                crate::storage::atomic::rename_with_retry(&disabled_path, &enabled_path)?;
            }
        } else if enabled_path.exists() {
            crate::storage::atomic::rename_with_retry(&enabled_path, &disabled_path)?;
        }

        rec.enabled = enabled;
        self.db.upsert_content(&rec)?;
        let jar_path = if enabled { &enabled_path } else { &disabled_path };
        Ok(record_to_installed_mod(rec, extract_mod_jar_icon_base64(jar_path)))
    }

    pub fn batch_toggle_mods(
        &self,
        instance_id: &str,
        content_ids: &[String],
        enabled: bool,
    ) -> CoreResult<Vec<InstalledMod>> {
        let _ = self.instances.get(instance_id)?;
        self.ensure_instance_not_running(instance_id, "batch toggle mods")?;
        let mut out = Vec::with_capacity(content_ids.len());
        let mut seen = HashSet::new();
        for id in content_ids {
            if seen.insert(id.as_str()) {
                out.push(self.toggle_mod(instance_id, id, enabled)?);
            }
        }
        Ok(out)
    }

    pub fn remove_mod(&self, instance_id: &str, content_id: &str) -> CoreResult<()> {
        self.remove_mod_with_options(instance_id, content_id, false)
    }

    pub fn remove_mod_with_options(
        &self,
        instance_id: &str,
        content_id: &str,
        move_to_trash: bool,
    ) -> CoreResult<()> {
        self.ensure_instance_not_running(instance_id, "remove mod")?;
        let rec = self
            .db
            .get_content(instance_id, content_id)?
            .ok_or_else(|| CoreError::not_found("installed_mod", content_id))?;

        let mods_dir = self.paths.instance_game_root(instance_id).join("mods");
        let enabled_path = mods_dir.join(&rec.filename);
        let disabled_path = disabled_path_for(&enabled_path);

        for path in [&enabled_path, &disabled_path] {
            if path.exists() {
                if move_to_trash {
                    trash::delete(path).map_err(|err| {
                        CoreError::storage(format!("failed to move mod to recycle bin: {err}"))
                    })?;
                } else {
                    std::fs::remove_file(path)?;
                }
            }
        }
        self.db.delete_content(instance_id, content_id)?;
        Ok(())
    }

    pub fn batch_remove_mods(
        &self,
        instance_id: &str,
        content_ids: &[String],
        move_to_trash: bool,
    ) -> CoreResult<u32> {
        let _ = self.instances.get(instance_id)?;
        self.ensure_instance_not_running(instance_id, "batch remove mods")?;
        let mut removed = 0u32;
        let mut seen = HashSet::new();
        for id in content_ids {
            if seen.insert(id.as_str()) {
                self.remove_mod_with_options(instance_id, id, move_to_trash)?;
                removed += 1;
            }
        }
        Ok(removed)
    }
}

#[derive(Debug, Clone, Deserialize)]
struct ApiModVersion {
    id: String,
    project_id: String,
    name: String,
    version_number: String,
    version_type: String,
    date_published: String,
    #[serde(default)]
    changelog: Option<String>,
    files: Vec<ApiModFile>,
    #[serde(default)]
    dependencies: Vec<ApiModDependency>,
}

#[derive(Debug, Clone, Deserialize)]
struct ApiModDependency {
    #[serde(default)]
    version_id: Option<String>,
    #[serde(default)]
    project_id: Option<String>,
    dependency_type: String,
}

#[derive(Debug, Clone, Deserialize)]
struct ApiModFile {
    url: String,
    filename: String,
    #[serde(default)]
    primary: bool,
    size: u64,
    #[serde(default)]
    hashes: HashMap<String, String>,
}

fn compatible_modrinth_loaders(loader: LoaderKind, mc_version: &str) -> Vec<&'static str> {
    match loader {
        LoaderKind::Vanilla => Vec::new(),
        LoaderKind::Fabric => vec!["fabric"],
        LoaderKind::Quilt => vec!["quilt", "fabric"],
        LoaderKind::Forge => vec!["forge"],
        LoaderKind::NeoForge => {
            if mc_version.trim() == "1.20.1" {
                vec!["neoforge", "forge"]
            } else {
                vec!["neoforge"]
            }
        }
    }
}

fn quilt_override_project_id(fabric_project_id: &str) -> Option<&'static str> {
    match fabric_project_id {
        FABRIC_API_PROJECT_ID => Some(QFAPI_PROJECT_ID),
        FABRIC_KOTLIN_PROJECT_ID => Some(QKL_PROJECT_ID),
        _ => None,
    }
}

fn is_version_type_allowed(version_type: &str, channel: ReleaseChannel) -> bool {
    match channel {
        ReleaseChannel::Release => version_type == "release",
        ReleaseChannel::Beta => matches!(version_type, "release" | "beta"),
        ReleaseChannel::Alpha => true,
    }
}

fn pick_newest_allowed_version(
    versions: Vec<ApiModVersion>,
    channel: ReleaseChannel,
) -> Option<ApiModVersion> {
    let mut allowed: Vec<ApiModVersion> = versions
        .into_iter()
        .filter(|v| !v.files.is_empty() && is_version_type_allowed(&v.version_type, channel))
        .collect();
    allowed.sort_by(|a, b| b.date_published.cmp(&a.date_published));
    allowed.into_iter().next()
}

fn api_version_to_summary(v: ApiModVersion) -> Option<ModVersionSummary> {
    let file = pick_primary_file(&v.files)?;
    let sha512 = file.hashes.get("sha512").cloned().unwrap_or_default();
    let filename = file.filename.clone();
    let file_size = file.size;
    Some(ModVersionSummary {
        version_id: v.id,
        project_id: v.project_id,
        version_number: v.version_number,
        name: v.name,
        release_type: v.version_type,
        date_published_utc: v.date_published,
        file_name: filename,
        file_size,
        sha512,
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
    })
}

fn channel_rank(version_type: &str, preferred: ReleaseChannel) -> u8 {
    match preferred {
        ReleaseChannel::Release => match version_type {
            "release" => 0,
            "beta" => 1,
            _ => 2,
        },
        ReleaseChannel::Beta => match version_type {
            "release" | "beta" => 0,
            _ => 1,
        },
        ReleaseChannel::Alpha => 0,
    }
}

fn pick_best_version(
    mut versions: Vec<ApiModVersion>,
    preferred: ReleaseChannel,
) -> Option<ApiModVersion> {
    versions.sort_by(|a, b| {
        channel_rank(&a.version_type, preferred)
            .cmp(&channel_rank(&b.version_type, preferred))
            .then_with(|| b.date_published.cmp(&a.date_published))
    });
    versions.into_iter().find(|v| !v.files.is_empty())
}

fn pick_primary_file(files: &[ApiModFile]) -> Option<&ApiModFile> {
    files.iter().find(|f| f.primary).or_else(|| files.last())
}

fn loose_filename_key(filename: &str) -> String {
    filename
        .chars()
        .filter(|c| !matches!(c, '-' | '+' | '.' | '_'))
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn sanitize_filename(name: &str) -> CoreResult<String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        return Err(CoreError::validation(
            Some("filename".to_string()),
            format!("unsafe mod filename: {name}"),
        ));
    }
    Ok(trimmed.to_string())
}

fn disabled_path_for(path: &std::path::Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".disabled");
    PathBuf::from(os)
}

/// Extracts `(display_name, version)` from Fabric, Quilt, NeoForge, or Forge mod JARs,
/// falling back to the filename stem when metadata is missing or unreadable.
fn inspect_mod_jar_metadata(jar_path: &std::path::Path, base_filename: &str) -> (String, Option<String>) {
    let fallback_name = base_filename
        .strip_suffix(".jar")
        .or_else(|| base_filename.strip_suffix(".JAR"))
        .unwrap_or(base_filename)
        .to_string();

    let Ok(file) = std::fs::File::open(jar_path) else {
        return (fallback_name, None);
    };
    let Ok(mut archive) = zip::ZipArchive::new(file) else {
        return (fallback_name, None);
    };

    // 1. Fabric: fabric.mod.json
    if let Some(raw) = read_zip_text(&mut archive, "fabric.mod.json")
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw)
    {
        let name = val
            .get("name")
            .and_then(|v| v.as_str())
            .or_else(|| val.get("id").and_then(|v| v.as_str()))
            .filter(|s| !s.trim().is_empty())
            .map(ToString::to_string)
            .unwrap_or(fallback_name);
        let version = val
            .get("version")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(ToString::to_string);
        return (name, version);
    }

    // 2. Quilt: quilt.mod.json
    if let Some(raw) = read_zip_text(&mut archive, "quilt.mod.json")
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw)
        && let Some(ql) = val.get("quilt_loader")
    {
        let name = ql
            .get("metadata")
            .and_then(|m| m.get("name"))
            .and_then(|v| v.as_str())
            .or_else(|| ql.get("id").and_then(|v| v.as_str()))
            .filter(|s| !s.trim().is_empty())
            .map(ToString::to_string)
            .unwrap_or(fallback_name);
        let version = ql
            .get("version")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(ToString::to_string);
        return (name, version);
    }

    // 3. NeoForge / Forge: META-INF/neoforge.mods.toml or META-INF/mods.toml
    for toml_path in ["META-INF/neoforge.mods.toml", "META-INF/mods.toml"] {
        if let Some(raw) = read_zip_text(&mut archive, toml_path) {
            let (name_opt, mut ver_opt) = parse_forge_mods_toml(&raw);
            if ver_opt.as_deref() == Some("${file.jarVersion}") {
                ver_opt = read_zip_text(&mut archive, "META-INF/MANIFEST.MF")
                    .and_then(|m| parse_manifest_impl_version(&m));
            }
            if name_opt.is_some() || ver_opt.is_some() {
                return (name_opt.unwrap_or(fallback_name), ver_opt);
            }
        }
    }

    (fallback_name, None)
}

fn read_zip_text(archive: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Option<String> {
    use std::io::Read;
    let mut entry = archive.by_name(name).ok()?;
    let mut buf = String::new();
    entry.read_to_string(&mut buf).ok()?;
    Some(buf)
}

fn parse_forge_mods_toml(raw: &str) -> (Option<String>, Option<String>) {
    let mut in_mods_block = false;
    let mut display_name = None;
    let mut mod_id = None;
    let mut version = None;

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') || trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('[') {
            if trimmed == "[[mods]]" {
                if in_mods_block {
                    break;
                }
                in_mods_block = true;
            } else if in_mods_block {
                break;
            }
            continue;
        }
        if !in_mods_block {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            let key = k.trim();
            let val = v
                .split('#')
                .next()
                .unwrap_or("")
                .trim()
                .trim_matches('"')
                .trim_matches('\'')
                .to_string();
            if val.is_empty() {
                continue;
            }
            match key {
                "displayName" => display_name = Some(val),
                "modId" => mod_id = Some(val),
                "version" => version = Some(val),
                _ => {}
            }
        }
    }

    (display_name.or(mod_id), version)
}

fn parse_manifest_impl_version(manifest: &str) -> Option<String> {
    for line in manifest.lines() {
        if let Some(rest) = line.strip_prefix("Implementation-Version:") {
            let trimmed = rest.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn extract_mod_jar_icon_base64(jar_path: &std::path::Path) -> Option<String> {
    use base64::Engine;
    use std::io::Read;

    let file = std::fs::File::open(jar_path).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;

    let mut candidate_paths: Vec<String> = Vec::new();

    // 1. Fabric: fabric.mod.json -> "icon" (string or size->path map)
    if let Some(raw) = read_zip_text(&mut archive, "fabric.mod.json")
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw)
        && let Some(icon_val) = val.get("icon")
    {
        collect_json_icon_paths(icon_val, &mut candidate_paths);
    }

    // 2. Quilt: quilt.mod.json -> quilt_loader.metadata.icon
    if candidate_paths.is_empty()
        && let Some(raw) = read_zip_text(&mut archive, "quilt.mod.json")
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw)
        && let Some(icon_val) = val
            .get("quilt_loader")
            .and_then(|ql| ql.get("metadata"))
            .and_then(|m| m.get("icon"))
    {
        collect_json_icon_paths(icon_val, &mut candidate_paths);
    }

    // 3. NeoForge / Forge: META-INF/neoforge.mods.toml or META-INF/mods.toml -> logoFile
    if candidate_paths.is_empty() {
        for toml_path in ["META-INF/neoforge.mods.toml", "META-INF/mods.toml"] {
            if let Some(raw) = read_zip_text(&mut archive, toml_path)
                && let Some(logo) = parse_forge_logo_file(&raw)
            {
                candidate_paths.push(logo);
                break;
            }
        }
    }

    // Fallback common icon names at JAR root
    candidate_paths.push("icon.png".to_string());
    candidate_paths.push("logo.png".to_string());

    const MAX_ICON_BYTES: u64 = 4 * 1024 * 1024;
    for raw_path in candidate_paths {
        let normalized = raw_path.trim().trim_start_matches('/').trim_start_matches("./");
        if normalized.is_empty() {
            continue;
        }
        if let Ok(mut entry) = archive.by_name(normalized) {
            if entry.size() == 0 || entry.size() > MAX_ICON_BYTES {
                continue;
            }
            let mut buf = Vec::with_capacity(entry.size() as usize);
            if entry.read_to_end(&mut buf).is_ok() && !buf.is_empty() {
                return Some(base64::engine::general_purpose::STANDARD.encode(buf));
            }
        }
    }

    None
}

fn collect_json_icon_paths(val: &serde_json::Value, out: &mut Vec<String>) {
    if let Some(s) = val.as_str() {
        if !s.trim().is_empty() {
            out.push(s.to_string());
        }
    } else if let Some(map) = val.as_object() {
        let mut entries: Vec<(u32, String)> = map
            .iter()
            .filter_map(|(k, v)| {
                let s = v.as_str()?.trim();
                if s.is_empty() {
                    return None;
                }
                Some((k.parse::<u32>().unwrap_or(0), s.to_string()))
            })
            .collect();
        // Prefer highest resolution icon first.
        entries.sort_by_key(|a| std::cmp::Reverse(a.0));
        for (_, path) in entries {
            out.push(path);
        }
    }
}

fn parse_forge_logo_file(raw: &str) -> Option<String> {
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') || trimmed.is_empty() {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=')
            && k.trim() == "logoFile"
        {
            let val = v
                .split('#')
                .next()
                .unwrap_or("")
                .trim()
                .trim_matches('"')
                .trim_matches('\'')
                .to_string();
            if !val.is_empty() {
                return Some(val);
            }
        }
    }
    None
}

fn record_to_installed_mod(r: ContentIndexRecord, icon_base64: Option<String>) -> InstalledMod {
    InstalledMod {
        id: r.id,
        instance_id: r.instance_id,
        provider: if r.provider.is_empty() {
            None
        } else {
            Some(r.provider)
        },
        project_id: r.project_id,
        version_id: r.version_id,
        name: r.name,
        version: r.version,
        file_name: r.filename,
        sha512: r.sha512,
        enabled: r.enabled,
        installed_at_utc: r.installed_at,
        icon_base64,
    }
}

#[cfg(test)]
mod icon_tests {
    use super::*;
    use base64::Engine;
    use std::io::Write;
    use tempfile::TempDir;

    #[test]
    fn extract_mod_jar_icon_reads_full_png_above_256kb() {
        let tmp = TempDir::new().expect("tempdir");
        let jar_path = tmp.path().join("atmospherics.jar");
        let large_icon: Vec<u8> = (0..(380 * 1024)).map(|i| (i % 251) as u8).collect();

        {
            let file = std::fs::File::create(&jar_path).expect("create jar");
            let mut zip = zip::ZipWriter::new(file);
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            zip.start_file("fabric.mod.json", opts).unwrap();
            zip.write_all(br#"{"id":"atmospherics","icon":"assets/atmospherics/icon.png"}"#)
                .unwrap();
            zip.start_file("assets/atmospherics/icon.png", opts).unwrap();
            zip.write_all(&large_icon).unwrap();
            zip.finish().unwrap();
        }

        let b64 = extract_mod_jar_icon_base64(&jar_path).expect("icon should be extracted");
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .expect("valid base64");
        assert_eq!(decoded.len(), large_icon.len());
        assert_eq!(decoded, large_icon);
    }
}
