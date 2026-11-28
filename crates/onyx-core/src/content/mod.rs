use std::collections::HashMap;
use std::path::PathBuf;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use specta::Type;
use tokio_util::sync::CancellationToken;
use ulid::Ulid;
use url::Url;

use crate::error::{CoreError, CoreResult};
use crate::instance::InstanceService;
use crate::launch::{TaskProgressEvent, TaskState};
use crate::meta::LoaderKind;
use crate::net::{ExpectedChecksum, HashAlgorithm, NetClient, compute_file_hash};
use crate::storage::{ContentIndexRecord, DataPaths, Database};

pub const DEFAULT_MODRINTH_API_URL: &str = "https://api.modrinth.com/v2";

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

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ModSearchQuery {
    pub query: String,
    pub minecraft_version: String,
    pub loader: LoaderKind,
    pub offset: u32,
    pub limit: u32,
    pub sort: ModSearchSort,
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
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InstalledMod {
    pub id: String,
    pub instance_id: String,
    pub project_id: Option<String>,
    pub version_id: Option<String>,
    pub name: String,
    pub version: Option<String>,
    pub file_name: String,
    pub sha512: String,
    pub enabled: bool,
    pub installed_at_utc: String,
}

#[derive(Clone)]
pub struct ContentService {
    paths: DataPaths,
    db: Database,
    net: NetClient,
    instances: InstanceService,
    modrinth_base_url: String,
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
        Self {
            paths,
            db,
            net,
            instances,
            modrinth_base_url: modrinth_base_url.trim_end_matches('/').to_string(),
        }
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

        let mut facets: Vec<Vec<String>> = vec![vec!["project_type:mod".to_string()]];
        if !query.minecraft_version.trim().is_empty() {
            let norm_ver = query
                .minecraft_version
                .trim()
                .replace(" Pre-Release ", "-pre")
                .replace(' ', "-");
            facets.push(vec![format!("versions:{norm_ver}")]);
        }

        let loader_facets = compatible_modrinth_loaders(query.loader, &query.minecraft_version);
        if !loader_facets.is_empty() {
            facets.push(
                loader_facets
                    .into_iter()
                    .map(|l| format!("categories:{l}"))
                    .collect(),
            );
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
        let mut url = Url::parse(&format!(
            "{}/project/{project_id}/version",
            self.modrinth_base_url
        ))
        .map_err(|err| CoreError::validation(None, format!("invalid project URL: {err}")))?;

        let loaders = compatible_modrinth_loaders(loader, minecraft_version);
        url.query_pairs_mut()
            .append_pair("include_changelog", "false");
        if !minecraft_version.trim().is_empty() {
            let gv_json = serde_json::to_string(&[minecraft_version.trim()])?;
            url.query_pairs_mut().append_pair("game_versions", &gv_json);
        }
        if !loaders.is_empty() {
            let l_json = serde_json::to_string(&loaders)?;
            url.query_pairs_mut().append_pair("loaders", &l_json);
        }

        let versions: Vec<ApiModVersion> = self.net.get_json(url.as_str(), cancel).await?;
        let mut out = Vec::new();
        for v in versions {
            if let Some(file) = pick_primary_file(&v.files) {
                let sha512 = file.hashes.get("sha512").cloned().unwrap_or_default();
                out.push(ModVersionSummary {
                    version_id: v.id,
                    project_id: v.project_id,
                    version_number: v.version_number,
                    name: v.name,
                    release_type: v.version_type,
                    date_published_utc: v.date_published,
                    file_name: file.filename.clone(),
                    file_size: file.size,
                    sha512,
                });
            }
        }
        Ok(out)
    }

    pub async fn install_mod<F>(
        &self,
        instance_id: &str,
        version_id: &str,
        task_id: &str,
        mut on_progress: F,
        cancel: &CancellationToken,
    ) -> CoreResult<InstalledMod>
    where
        F: FnMut(TaskProgressEvent) + Send,
    {
        // Ensure instance exists.
        let _ = self.instances.get(instance_id)?;

        on_progress(TaskProgressEvent {
            task_id: task_id.to_string(),
            kind: "content_install".to_string(),
            step: "metadata".to_string(),
            current: 0,
            total: 100,
            bytes_per_sec: None,
            message: "Fetching mod version metadata".to_string(),
            state: TaskState::Running,
        });

        let ver_url = format!("{}/version/{version_id}", self.modrinth_base_url);
        let ver: ApiModVersion = self.net.get_json(&ver_url, cancel).await?;
        let file = pick_primary_file(&ver.files).ok_or_else(|| {
            CoreError::not_found("modrinth_version_file", version_id)
        })?;

        let proj_url = format!("{}/project/{}", self.modrinth_base_url, ver.project_id);
        let proj_title = self
            .net
            .get_json::<ApiProjectTitle>(&proj_url, cancel)
            .await
            .map(|p| p.title)
            .unwrap_or_else(|_| ver.name.clone());

        let safe_filename = sanitize_filename(&file.filename)?;
        let mods_dir = self.paths.instance_game_root(instance_id).join("mods");
        std::fs::create_dir_all(&mods_dir)?;
        let dest = mods_dir.join(&safe_filename);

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

        let clean_url = file.url.replace(' ', "%20");
        let task_id_owned = task_id.to_string();
        let mut chunk_cb = |downloaded: u64, total: Option<u64>| {
            on_progress(TaskProgressEvent {
                task_id: task_id_owned.clone(),
                kind: "content_install".to_string(),
                step: "download".to_string(),
                current: downloaded,
                total: total.unwrap_or(file.size).max(1),
                bytes_per_sec: None,
                message: format!("Downloading {safe_filename}"),
                state: TaskState::Running,
            });
        };

        self.net
            .download_cached(
                &clean_url,
                &dest,
                expected.as_ref(),
                false,
                false,
                cancel,
                Some(&mut chunk_cb),
            )
            .await?;

        let sha512 = file
            .hashes
            .get("sha512")
            .cloned()
            .unwrap_or_else(|| compute_file_hash(&dest, HashAlgorithm::Sha512).unwrap_or_default());

        let record = ContentIndexRecord {
            id: Ulid::new().to_string(),
            instance_id: instance_id.to_string(),
            kind: "mod".to_string(),
            provider: "modrinth".to_string(),
            project_id: Some(ver.project_id),
            version_id: Some(ver.id),
            name: proj_title,
            version: Some(ver.version_number),
            filename: safe_filename,
            sha512,
            enabled: true,
            installed_at: Utc::now().to_rfc3339(),
        };
        self.db.upsert_content(&record)?;

        on_progress(TaskProgressEvent {
            task_id: task_id.to_string(),
            kind: "content_install".to_string(),
            step: "done".to_string(),
            current: 100,
            total: 100,
            bytes_per_sec: None,
            message: "Mod installed".to_string(),
            state: TaskState::Succeeded,
        });

        Ok(record_to_installed_mod(record))
    }

    pub fn list_installed_mods(&self, instance_id: &str) -> CoreResult<Vec<InstalledMod>> {
        let _ = self.instances.get(instance_id)?;
        let records = self.db.list_content(instance_id, "mod")?;
        Ok(records.into_iter().map(record_to_installed_mod).collect())
    }

    pub fn toggle_mod(
        &self,
        instance_id: &str,
        content_id: &str,
        enabled: bool,
    ) -> CoreResult<InstalledMod> {
        let mut rec = self
            .db
            .get_content(instance_id, content_id)?
            .ok_or_else(|| CoreError::not_found("installed_mod", content_id))?;

        if rec.enabled == enabled {
            return Ok(record_to_installed_mod(rec));
        }

        let mods_dir = self.paths.instance_game_root(instance_id).join("mods");
        let enabled_path = mods_dir.join(&rec.filename);
        let disabled_path = disabled_path_for(&enabled_path);

        if enabled {
            if disabled_path.exists() {
                crate::storage::atomic::rename_with_retry(&disabled_path, &enabled_path)?;
            }
        } else if enabled_path.exists() {
            crate::storage::atomic::rename_with_retry(&enabled_path, &disabled_path)?;
        }

        rec.enabled = enabled;
        self.db.upsert_content(&rec)?;
        Ok(record_to_installed_mod(rec))
    }

    pub fn remove_mod(&self, instance_id: &str, content_id: &str) -> CoreResult<()> {
        let rec = self
            .db
            .get_content(instance_id, content_id)?
            .ok_or_else(|| CoreError::not_found("installed_mod", content_id))?;

        let mods_dir = self.paths.instance_game_root(instance_id).join("mods");
        let enabled_path = mods_dir.join(&rec.filename);
        let disabled_path = disabled_path_for(&enabled_path);

        if enabled_path.exists() {
            std::fs::remove_file(&enabled_path)?;
        }
        if disabled_path.exists() {
            std::fs::remove_file(&disabled_path)?;
        }
        self.db.delete_content(instance_id, content_id)?;
        Ok(())
    }
}

#[derive(Deserialize)]
struct ApiModVersion {
    id: String,
    project_id: String,
    name: String,
    version_number: String,
    version_type: String,
    date_published: String,
    files: Vec<ApiModFile>,
}

#[derive(Deserialize)]
struct ApiModFile {
    url: String,
    filename: String,
    #[serde(default)]
    primary: bool,
    size: u64,
    #[serde(default)]
    hashes: HashMap<String, String>,
}

#[derive(Deserialize)]
struct ApiProjectTitle {
    title: String,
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

fn pick_primary_file(files: &[ApiModFile]) -> Option<&ApiModFile> {
    files.iter().find(|f| f.primary).or_else(|| files.last())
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

fn record_to_installed_mod(r: ContentIndexRecord) -> InstalledMod {
    InstalledMod {
        id: r.id,
        instance_id: r.instance_id,
        project_id: r.project_id,
        version_id: r.version_id,
        name: r.name,
        version: r.version,
        file_name: r.filename,
        sha512: r.sha512,
        enabled: r.enabled,
        installed_at_utc: r.installed_at,
    }
}
