use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Read;
use std::path::Path;

use futures_util::future::try_join_all;
use serde::{Deserialize, Serialize};
use specta::Type;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::content::{
    ApiModVersion, ContentKind, ContentService, InstalledMod, ReleaseChannel, loose_filename_key,
    pick_best_version, pick_primary_file, quilt_override_project_id,
};
use crate::error::{CoreError, CoreResult};
use crate::meta::LoaderKind;

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedDependencyItem {
    pub project_id: String,
    pub version_id: Option<String>,
    pub title: String,
    pub description: String,
    pub icon_url: Option<String>,
    pub version_number: Option<String>,
    pub file_name: Option<String>,
    pub already_installed: bool,
    pub disabled_in_instance: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ModConflictDirection {
    IncomingDeclaresIncompatible,
    InstalledDeclaresIncompatible,
    Mutual,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ModConflictItem {
    pub source_project_id: String,
    pub source_name: String,
    pub target_project_id: String,
    pub target_name: String,
    pub target_content_id: Option<String>,
    pub target_enabled: bool,
    pub direction: ModConflictDirection,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ModInstallAnalysis {
    pub project_id: String,
    pub version_id: String,
    pub version_number: String,
    pub title: String,
    pub required_dependencies: Vec<ResolvedDependencyItem>,
    pub optional_dependencies: Vec<ResolvedDependencyItem>,
    pub conflicts: Vec<ModConflictItem>,
    pub has_conflicts: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MissingDependencyItem {
    pub required_by_content_id: String,
    pub required_by_name: String,
    pub missing_project_id: String,
    pub missing_title: String,
    pub missing_icon_url: Option<String>,
    pub disabled_content_id: Option<String>,
    pub suggested_version_id: Option<String>,
    pub suggested_version_number: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InstanceDependencyReport {
    pub instance_id: String,
    pub checked_mods_count: u32,
    pub conflicts: Vec<ModConflictItem>,
    pub missing_required: Vec<MissingDependencyItem>,
    pub has_issues: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ModImpactAction {
    Disable,
    Remove,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DependentModItem {
    pub content_id: String,
    pub project_id: Option<String>,
    pub name: String,
    pub file_name: String,
    pub enabled: bool,
    pub icon_base64: Option<String>,
    pub direct: bool,
    pub via_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ModDependentsImpact {
    pub instance_id: String,
    pub action: ModImpactAction,
    pub target_content_ids: Vec<String>,
    pub target_names: Vec<String>,
    pub dependents: Vec<DependentModItem>,
    pub has_dependents: bool,
}

#[derive(Debug, Clone)]
struct BatchProjectMeta {
    title: String,
    description: String,
    icon_url: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct JarModDepsMeta {
    provided_ids: HashSet<String>,
    required_ids: HashSet<String>,
}

fn is_builtin_mod_id(id: &str) -> bool {
    matches!(
        id,
        "minecraft"
            | "java"
            | "fabricloader"
            | "fabric-loader"
            | "quilt_loader"
            | "quilt-loader"
            | "forge"
            | "neoforge"
            | "fmlcore"
            | "lowcodelanguage"
            | "javafml"
    )
}

fn parse_toml_quoted_value(line: &str, key: &str) -> Option<String> {
    let trimmed = line.trim();
    let rest = trimmed.strip_prefix(key)?.trim_start();
    let rest = rest.strip_prefix('=')?.trim_start();
    let quote = rest.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let after_open = &rest[1..];
    let end = after_open.find(quote)?;
    Some(after_open[..end].trim().to_ascii_lowercase())
}

fn parse_mods_toml_deps(toml_text: &str) -> JarModDepsMeta {
    let mut meta = JarModDepsMeta::default();
    enum Section {
        Other,
        Mod,
        Dep {
            mod_id: Option<String>,
            required: bool,
        },
    }
    let mut section = Section::Other;

    let flush = |sec: &mut Section, meta: &mut JarModDepsMeta| {
        if let Section::Dep {
            mod_id: Some(id),
            required: true,
        } = sec
            && !id.is_empty()
            && !is_builtin_mod_id(id)
        {
            meta.required_ids.insert(id.clone());
        }
    };

    for raw_line in toml_text.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            flush(&mut section, &mut meta);
            if line == "[[mods]]" {
                section = Section::Mod;
            } else if line.starts_with("[[dependencies.") && line.ends_with("]]") {
                section = Section::Dep {
                    mod_id: None,
                    required: true,
                };
            } else {
                section = Section::Other;
            }
            continue;
        }
        match &mut section {
            Section::Mod => {
                if let Some(id) = parse_toml_quoted_value(line, "modId")
                    && !id.is_empty()
                    && !is_builtin_mod_id(&id)
                {
                    meta.provided_ids.insert(id);
                }
            }
            Section::Dep { mod_id, required } => {
                if let Some(id) = parse_toml_quoted_value(line, "modId") {
                    *mod_id = Some(id);
                } else if line.starts_with("mandatory") {
                    if let Some(val) = line.split('=').nth(1)
                        && val.trim().eq_ignore_ascii_case("false")
                    {
                        *required = false;
                    }
                } else if let Some(kind) = parse_toml_quoted_value(line, "type")
                    && kind != "required"
                {
                    *required = false;
                }
            }
            Section::Other => {}
        }
    }
    flush(&mut section, &mut meta);
    meta
}

fn parse_jar_mod_dependencies(jar_path: &Path) -> JarModDepsMeta {
    let mut meta = JarModDepsMeta::default();
    let Ok(file) = std::fs::File::open(jar_path) else {
        return meta;
    };
    let Ok(mut archive) = zip::ZipArchive::new(file) else {
        return meta;
    };

    // 1. fabric.mod.json
    if let Ok(mut entry) = archive.by_name("fabric.mod.json") {
        let mut buf = String::new();
        if entry.read_to_string(&mut buf).is_ok()
            && let Ok(val) = serde_json::from_str::<serde_json::Value>(&buf)
        {
            if let Some(id) = val.get("id").and_then(|v| v.as_str()) {
                let norm = id.trim().to_ascii_lowercase();
                if !norm.is_empty() && !is_builtin_mod_id(&norm) {
                    if norm == "fabric-api" {
                        meta.provided_ids.insert("fabric".to_string());
                    }
                    meta.provided_ids.insert(norm);
                }
            }
            if let Some(provides) = val.get("provides").and_then(|v| v.as_array()) {
                for p in provides {
                    if let Some(id) = p.as_str() {
                        let norm = id.trim().to_ascii_lowercase();
                        if !norm.is_empty() && !is_builtin_mod_id(&norm) {
                            meta.provided_ids.insert(norm);
                        }
                    }
                }
            }
            if let Some(depends) = val.get("depends").and_then(|v| v.as_object()) {
                for key in depends.keys() {
                    let norm = key.trim().to_ascii_lowercase();
                    if !norm.is_empty() && !is_builtin_mod_id(&norm) {
                        meta.required_ids.insert(norm);
                    }
                }
            }
        }
        return meta;
    }

    // 2. quilt.mod.json
    if let Ok(mut entry) = archive.by_name("quilt.mod.json") {
        let mut buf = String::new();
        if entry.read_to_string(&mut buf).is_ok()
            && let Ok(val) = serde_json::from_str::<serde_json::Value>(&buf)
            && let Some(ql) = val.get("quilt_loader")
        {
            if let Some(id) = ql.get("id").and_then(|v| v.as_str()) {
                let norm = id.trim().to_ascii_lowercase();
                if !norm.is_empty() && !is_builtin_mod_id(&norm) {
                    meta.provided_ids.insert(norm);
                }
            }
            if let Some(provides) = ql.get("provides").and_then(|v| v.as_array()) {
                for p in provides {
                    let id_opt = p
                        .as_str()
                        .or_else(|| p.get("id").and_then(|v| v.as_str()));
                    if let Some(id) = id_opt {
                        let norm = id.trim().to_ascii_lowercase();
                        if !norm.is_empty() && !is_builtin_mod_id(&norm) {
                            meta.provided_ids.insert(norm);
                        }
                    }
                }
            }
            if let Some(depends) = ql.get("depends").and_then(|v| v.as_array()) {
                for d in depends {
                    let optional = d
                        .get("optional")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    if optional {
                        continue;
                    }
                    let id_opt = d
                        .as_str()
                        .or_else(|| d.get("id").and_then(|v| v.as_str()));
                    if let Some(id) = id_opt {
                        let norm = id.trim().to_ascii_lowercase();
                        if !norm.is_empty() && !is_builtin_mod_id(&norm) {
                            meta.required_ids.insert(norm);
                        }
                    }
                }
            }
        }
        return meta;
    }

    // 3. NeoForge / Forge mods.toml
    for toml_path in ["META-INF/neoforge.mods.toml", "META-INF/mods.toml"] {
        if let Ok(mut entry) = archive.by_name(toml_path) {
            let mut buf = String::new();
            if entry.read_to_string(&mut buf).is_ok() {
                return parse_mods_toml_deps(&buf);
            }
        }
    }

    meta
}

impl ContentService {
    async fn fetch_cached_version_by_id(
        &self,
        version_id: &str,
        cancel: &CancellationToken,
    ) -> CoreResult<ApiModVersion> {
        if let Ok(guard) = self.version_cache.lock()
            && let Some((ts, cached)) = guard.get(version_id)
            && ts.elapsed() < std::time::Duration::from_secs(300)
        {
            return Ok(cached.clone());
        }
        let url = format!("{}/version/{version_id}", self.modrinth_base_url);
        let ver: ApiModVersion = self.net.get_json(&url, cancel).await?;
        if let Ok(mut guard) = self.version_cache.lock() {
            guard.insert(version_id.to_string(), (std::time::Instant::now(), ver.clone()));
        }
        Ok(ver)
    }

    async fn fetch_projects_meta_map(
        &self,
        project_ids: &[String],
        cancel: &CancellationToken,
    ) -> HashMap<String, BatchProjectMeta> {
        let mut unique: Vec<String> = project_ids
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        unique.sort();
        unique.dedup();

        let mut out = HashMap::new();
        if unique.is_empty() {
            return out;
        }

        #[derive(Deserialize)]
        struct ApiBatchProject {
            id: String,
            title: String,
            #[serde(default)]
            description: String,
            icon_url: Option<String>,
        }

        for chunk in unique.chunks(100) {
            if cancel.is_cancelled() {
                break;
            }
            let Ok(ids_json) = serde_json::to_string(chunk) else {
                continue;
            };
            let Ok(mut url) = Url::parse(&format!("{}/projects", self.modrinth_base_url)) else {
                continue;
            };
            url.query_pairs_mut().append_pair("ids", &ids_json);
            if let Ok(list) = self.net.get_json::<Vec<ApiBatchProject>>(url.as_str(), cancel).await
            {
                for p in list {
                    out.insert(
                        p.id,
                        BatchProjectMeta {
                            title: p.title,
                            description: p.description,
                            icon_url: p.icon_url,
                        },
                    );
                }
            }
        }
        out
    }

    async fn hydrate_installed_mod_versions(
        &self,
        instance_id: &str,
        mods: &[InstalledMod],
        cancel: &CancellationToken,
    ) -> HashMap<String, ApiModVersion> {
        let mut by_content_id: HashMap<String, String> = HashMap::new();
        let mut unrecognized_hashes: Vec<(String, String)> = Vec::new();

        for m in mods {
            if let Some(vid) = m.version_id.as_deref().filter(|s| !s.is_empty()) {
                by_content_id.insert(m.id.clone(), vid.to_string());
            } else if !m.sha512.is_empty() {
                unrecognized_hashes.push((m.id.clone(), m.sha512.clone()));
            }
        }

        // Resolve manual/Hotwire mods via batch POST /v2/version_files (non-fatal if offline).
        if !unrecognized_hashes.is_empty() {
            let hashes: Vec<String> = unrecognized_hashes.iter().map(|(_, h)| h.clone()).collect();
            for chunk in hashes.chunks(100) {
                let url = format!("{}/version_files", self.modrinth_base_url);
                let payload = serde_json::json!({
                    "hashes": chunk,
                    "algorithm": "sha512",
                });
                if let Ok(resolved) = self
                    .net
                    .post_json::<_, HashMap<String, ApiModVersion>>(&url, &payload, cancel)
                    .await
                {
                    for (cid, hash) in &unrecognized_hashes {
                        if let Some(ver) = resolved.get(hash) {
                            by_content_id.insert(cid.clone(), ver.id.clone());
                            if let Ok(mut guard) = self.version_cache.lock() {
                                guard.insert(
                                    ver.id.clone(),
                                    (std::time::Instant::now(), ver.clone()),
                                );
                            }
                            if let Ok(Some(mut rec)) = self.db.get_content(instance_id, cid) {
                                rec.project_id = Some(ver.project_id.clone());
                                rec.version_id = Some(ver.id.clone());
                                rec.version = Some(ver.version_number.clone());
                                let _ = self.db.upsert_content(&rec);
                            }
                        }
                    }
                }
            }
        }

        let unique_vids: Vec<String> = {
            let mut v: Vec<String> = by_content_id.values().cloned().collect();
            v.sort();
            v.dedup();
            v
        };

        let mut ver_by_vid: HashMap<String, ApiModVersion> = HashMap::new();
        let mut uncached_vids: Vec<String> = Vec::new();
        if let Ok(guard) = self.version_cache.lock() {
            for vid in &unique_vids {
                if let Some((ts, cached)) = guard.get(vid)
                    && ts.elapsed() < std::time::Duration::from_secs(300)
                {
                    ver_by_vid.insert(vid.clone(), cached.clone());
                } else {
                    uncached_vids.push(vid.clone());
                }
            }
        } else {
            uncached_vids = unique_vids.clone();
        }

        // Batch fetch uncached versions in a single request per 100 IDs (GET /v2/versions?ids=[...])
        if !uncached_vids.is_empty() {
            for chunk in uncached_vids.chunks(100) {
                if cancel.is_cancelled() {
                    break;
                }
                let Ok(ids_json) = serde_json::to_string(chunk) else {
                    continue;
                };
                let Ok(mut url) = Url::parse(&format!("{}/versions", self.modrinth_base_url))
                else {
                    continue;
                };
                url.query_pairs_mut().append_pair("ids", &ids_json);
                if let Ok(list) = self.net.get_json::<Vec<ApiModVersion>>(url.as_str(), cancel).await
                {
                    if let Ok(mut guard) = self.version_cache.lock() {
                        for ver in &list {
                            guard.insert(ver.id.clone(), (std::time::Instant::now(), ver.clone()));
                        }
                    }
                    for ver in list {
                        ver_by_vid.insert(ver.id.clone(), ver);
                    }
                }
            }
        }

        // Fallback to individual /version/{id} only for any IDs not returned by the batch endpoint
        let missing_vids: Vec<String> = uncached_vids
            .into_iter()
            .filter(|vid| !ver_by_vid.contains_key(vid))
            .collect();
        if !missing_vids.is_empty() {
            let futs = missing_vids.into_iter().map(|vid| {
                let svc = self.clone();
                let cancel = cancel.clone();
                async move {
                    let res = svc.fetch_cached_version_by_id(&vid, &cancel).await;
                    Ok::<(String, Option<ApiModVersion>), CoreError>((vid, res.ok()))
                }
            });
            if let Ok(pairs) = try_join_all(futs).await {
                for (vid, opt) in pairs {
                    if let Some(v) = opt {
                        ver_by_vid.insert(vid, v);
                    }
                }
            }
        }

        let mut out = HashMap::new();
        for (cid, vid) in by_content_id {
            if let Some(v) = ver_by_vid.get(&vid) {
                out.insert(cid, v.clone());
            }
        }
        out
    }

    fn list_installed_mods_lightweight(&self, instance_id: &str) -> CoreResult<Vec<InstalledMod>> {
        let records = self.db.list_content(instance_id, ContentKind::Mod.as_db_str())?;
        Ok(records
            .into_iter()
            .map(|r| InstalledMod {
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
                icon_base64: None,
            })
            .collect())
    }

    /// Analyzes a mod installation before downloading: resolves recursive `required` dependencies,
    /// direct `optional` recommendations, and bidirectional `incompatible` conflicts against installed mods.
    pub async fn analyze_mod_install(
        &self,
        instance_id: &str,
        project_id: Option<&str>,
        version_id: Option<&str>,
        preferred_channel: Option<ReleaseChannel>,
        include_disabled: bool,
        cancel: &CancellationToken,
    ) -> CoreResult<ModInstallAnalysis> {
        let instance = self.instances.get(instance_id)?;
        let installed_all = self.list_installed_mods_lightweight(instance_id)?;

        let root_ver: ApiModVersion = if let Some(vid) =
            version_id.map(str::trim).filter(|s| !s.is_empty())
        {
            self.fetch_cached_version_by_id(vid, cancel).await?
        } else if let Some(pid) = project_id.map(str::trim).filter(|s| !s.is_empty()) {
            let channel = preferred_channel.unwrap_or(ReleaseChannel::Release);
            let versions = self
                .fetch_api_project_versions_for_kind(
                    pid,
                    &instance.minecraft_version,
                    instance.loader,
                    ContentKind::Mod,
                    cancel,
                )
                .await?;
            pick_best_version(versions, channel).ok_or_else(|| {
                CoreError::not_found(
                    "compatible_mod_version",
                    format!("{pid} ({}, {:?})", instance.minecraft_version, instance.loader),
                )
            })?
        } else {
            return Err(CoreError::validation(
                Some("projectId".to_string()),
                "either projectId or versionId must be provided",
            ));
        };

        let installed_by_project: HashMap<String, &InstalledMod> = installed_all
            .iter()
            .filter_map(|m| m.project_id.as_ref().map(|pid| (pid.clone(), m)))
            .collect();
        let installed_projects: HashSet<String> = installed_by_project.keys().cloned().collect();
        let installed_loose_names: HashSet<String> = installed_all
            .iter()
            .map(|m| loose_filename_key(&m.file_name))
            .collect();

        // 1-3. Resolve required deps, optional deps, and installed mod versions concurrently.
        let checked_installed: Vec<InstalledMod> = installed_all
            .iter()
            .filter(|m| include_disabled || m.enabled)
            .cloned()
            .collect();

        let req_fut = self.resolve_required_dependencies(
            &root_ver,
            &instance.minecraft_version,
            instance.loader,
            &installed_projects,
            &installed_loose_names,
            cancel,
        );

        let opt_fut = async {
            let mut optional_resolved: Vec<(String, Option<ApiModVersion>)> = Vec::new();
            let mut seen_opt_projects: HashSet<String> = HashSet::new();
            for dep in &root_ver.dependencies {
                if dep.dependency_type != "optional" {
                    continue;
                }
                let target_ver = if let Some(vid) = dep.version_id.as_deref() {
                    self.fetch_cached_version_by_id(vid, cancel).await.ok()
                } else if let Some(pid) = dep.project_id.as_deref() {
                    let effective_pid = if instance.loader == LoaderKind::Quilt {
                        quilt_override_project_id(pid).unwrap_or(pid)
                    } else {
                        pid
                    };
                    self.fetch_api_project_versions(
                        effective_pid,
                        &instance.minecraft_version,
                        instance.loader,
                        cancel,
                    )
                    .await
                    .ok()
                    .and_then(|v| pick_best_version(v, ReleaseChannel::Release))
                } else {
                    None
                };

                let resolved_pid = target_ver
                    .as_ref()
                    .map(|v| v.project_id.clone())
                    .or_else(|| dep.project_id.clone());
                let Some(pid) = resolved_pid else {
                    continue;
                };
                if pid == root_ver.project_id || !seen_opt_projects.insert(pid.clone()) {
                    continue;
                }
                optional_resolved.push((pid, target_ver));
            }
            optional_resolved
        };

        let hydrate_fut =
            self.hydrate_installed_mod_versions(instance_id, &checked_installed, cancel);

        let (req_res, optional_resolved, installed_versions_map) =
            tokio::join!(req_fut, opt_fut, hydrate_fut);
        let (required_vers, _skipped) = req_res?;

        let mut incoming_versions: Vec<&ApiModVersion> = Vec::with_capacity(1 + required_vers.len());
        incoming_versions.push(&root_ver);
        for rv in &required_vers {
            incoming_versions.push(rv);
        }

        // Map (incoming_project_id, installed_content_id) -> (forward, reverse, installed_mod)
        let mut conflict_flags: HashMap<(String, String), (bool, bool, InstalledMod)> =
            HashMap::new();

        for inc in &incoming_versions {
            for dep in &inc.dependencies {
                if dep.dependency_type != "incompatible" {
                    continue;
                }
                for inst_mod in &checked_installed {
                    let inst_pid = inst_mod
                        .project_id
                        .as_deref()
                        .or_else(|| installed_versions_map.get(&inst_mod.id).map(|v| v.project_id.as_str()));
                    let inst_vid = inst_mod
                        .version_id
                        .as_deref()
                        .or_else(|| installed_versions_map.get(&inst_mod.id).map(|v| v.id.as_str()));

                    let matches_proj = dep
                        .project_id
                        .as_deref()
                        .map(|p| inst_pid == Some(p))
                        .unwrap_or(false);
                    let matches_ver = dep
                        .version_id
                        .as_deref()
                        .map(|v| inst_vid == Some(v))
                        .unwrap_or(false);
                    if matches_proj || matches_ver {
                        let key = (inc.project_id.clone(), inst_mod.id.clone());
                        conflict_flags
                            .entry(key)
                            .and_modify(|(fwd, _, _)| *fwd = true)
                            .or_insert((true, false, inst_mod.clone()));
                    }
                }
            }
        }

        for inst_mod in &checked_installed {
            let Some(inst_ver) = installed_versions_map.get(&inst_mod.id) else {
                continue;
            };
            for dep in &inst_ver.dependencies {
                if dep.dependency_type != "incompatible" {
                    continue;
                }
                for inc in &incoming_versions {
                    let matches_proj = dep
                        .project_id
                        .as_deref()
                        .map(|p| p == inc.project_id)
                        .unwrap_or(false);
                    let matches_ver = dep
                        .version_id
                        .as_deref()
                        .map(|v| v == inc.id)
                        .unwrap_or(false);
                    if matches_proj || matches_ver {
                        let key = (inc.project_id.clone(), inst_mod.id.clone());
                        conflict_flags
                            .entry(key)
                            .and_modify(|(_, rev, _)| *rev = true)
                            .or_insert((false, true, inst_mod.clone()));
                    }
                }
            }
        }

        // 4. Batch-fetch project titles/descriptions/icons only when review details are needed.
        let needs_project_meta = !optional_resolved.is_empty() || !conflict_flags.is_empty();
        let meta_map = if needs_project_meta {
            let mut project_ids_to_fetch: Vec<String> = vec![root_ver.project_id.clone()];
            for rv in &required_vers {
                project_ids_to_fetch.push(rv.project_id.clone());
            }
            for (pid, _) in &optional_resolved {
                project_ids_to_fetch.push(pid.clone());
            }
            for ((inc_pid, _), (_, _, inst_mod)) in &conflict_flags {
                project_ids_to_fetch.push(inc_pid.clone());
                if let Some(pid) = &inst_mod.project_id {
                    project_ids_to_fetch.push(pid.clone());
                }
            }
            self.fetch_projects_meta_map(&project_ids_to_fetch, cancel)
                .await
        } else {
            HashMap::new()
        };

        let root_title = meta_map
            .get(&root_ver.project_id)
            .map(|m| m.title.clone())
            .unwrap_or_else(|| root_ver.name.clone());

        let required_dependencies: Vec<ResolvedDependencyItem> = required_vers
            .iter()
            .map(|v| {
                let meta = meta_map.get(&v.project_id);
                let existing = installed_by_project.get(&v.project_id);
                ResolvedDependencyItem {
                    project_id: v.project_id.clone(),
                    version_id: Some(v.id.clone()),
                    title: meta.map(|m| m.title.clone()).unwrap_or_else(|| v.name.clone()),
                    description: meta.map(|m| m.description.clone()).unwrap_or_default(),
                    icon_url: meta.and_then(|m| m.icon_url.clone()),
                    version_number: Some(v.version_number.clone()),
                    file_name: pick_primary_file(&v.files).map(|f| f.filename.clone()),
                    already_installed: existing.is_some(),
                    disabled_in_instance: existing.map(|m| !m.enabled).unwrap_or(false),
                }
            })
            .collect();

        let optional_dependencies: Vec<ResolvedDependencyItem> = optional_resolved
            .into_iter()
            .map(|(pid, ver_opt)| {
                let meta = meta_map.get(&pid);
                let existing = installed_by_project.get(&pid);
                ResolvedDependencyItem {
                    project_id: pid.clone(),
                    version_id: ver_opt.as_ref().map(|v| v.id.clone()),
                    title: meta
                        .map(|m| m.title.clone())
                        .or_else(|| ver_opt.as_ref().map(|v| v.name.clone()))
                        .unwrap_or(pid),
                    description: meta.map(|m| m.description.clone()).unwrap_or_default(),
                    icon_url: meta.and_then(|m| m.icon_url.clone()),
                    version_number: ver_opt.as_ref().map(|v| v.version_number.clone()),
                    file_name: ver_opt
                        .as_ref()
                        .and_then(|v| pick_primary_file(&v.files))
                        .map(|f| f.filename.clone()),
                    already_installed: existing.is_some(),
                    disabled_in_instance: existing.map(|m| !m.enabled).unwrap_or(false),
                }
            })
            .collect();

        let mut conflicts: Vec<ModConflictItem> = conflict_flags
            .into_iter()
            .map(|((inc_pid, _), (fwd, rev, inst_mod))| {
                let direction = match (fwd, rev) {
                    (true, true) => ModConflictDirection::Mutual,
                    (true, false) => ModConflictDirection::IncomingDeclaresIncompatible,
                    _ => ModConflictDirection::InstalledDeclaresIncompatible,
                };
                let source_name = meta_map
                    .get(&inc_pid)
                    .map(|m| m.title.clone())
                    .unwrap_or_else(|| inc_pid.clone());
                let target_pid = inst_mod
                    .project_id
                    .clone()
                    .or_else(|| installed_versions_map.get(&inst_mod.id).map(|v| v.project_id.clone()))
                    .unwrap_or_else(|| inst_mod.id.clone());
                ModConflictItem {
                    source_project_id: inc_pid,
                    source_name,
                    target_project_id: target_pid,
                    target_name: inst_mod.name.clone(),
                    target_content_id: Some(inst_mod.id.clone()),
                    target_enabled: inst_mod.enabled,
                    direction,
                }
            })
            .collect();
        conflicts.sort_by_key(|a| a.target_name.to_lowercase());

        let has_conflicts = !conflicts.is_empty();
        Ok(ModInstallAnalysis {
            project_id: root_ver.project_id,
            version_id: root_ver.id,
            version_number: root_ver.version_number,
            title: root_title,
            required_dependencies,
            optional_dependencies,
            conflicts,
            has_conflicts,
        })
    }

    /// Audits an instance before launch for bidirectional `incompatible` mod pairs and missing/disabled `required` dependencies.
    pub async fn check_instance_conflicts(
        &self,
        instance_id: &str,
        include_disabled: bool,
        cancel: &CancellationToken,
    ) -> CoreResult<InstanceDependencyReport> {
        let instance = self.instances.get(instance_id)?;
        let installed_all = self.list_installed_mods(instance_id)?;

        let checked_mods: Vec<InstalledMod> = installed_all
            .iter()
            .filter(|m| include_disabled || m.enabled)
            .cloned()
            .collect();
        let versions_map = self
            .hydrate_installed_mod_versions(instance_id, &checked_mods, cancel)
            .await;

        let active_projects: HashSet<String> = installed_all
            .iter()
            .filter(|m| m.enabled)
            .filter_map(|m| {
                m.project_id
                    .clone()
                    .or_else(|| versions_map.get(&m.id).map(|v| v.project_id.clone()))
            })
            .collect();

        // Also treat embedded dependencies of active mods as satisfied.
        let mut satisfied_projects = active_projects.clone();
        for m in &checked_mods {
            if !m.enabled {
                continue;
            }
            if let Some(ver) = versions_map.get(&m.id) {
                for dep in &ver.dependencies {
                    if dep.dependency_type == "embedded"
                        && let Some(pid) = &dep.project_id
                    {
                        satisfied_projects.insert(pid.clone());
                    }
                }
            }
        }

        let disabled_by_project: HashMap<String, String> = installed_all
            .iter()
            .filter(|m| !m.enabled)
            .filter_map(|m| m.project_id.as_ref().map(|pid| (pid.clone(), m.id.clone())))
            .collect();

        // 1. Detect incompatible pairs among checked mods
        let mut pair_flags: HashMap<(String, String), (bool, bool, InstalledMod, InstalledMod)> =
            HashMap::new();

        for a in &checked_mods {
            let Some(ver_a) = versions_map.get(&a.id) else {
                continue;
            };
            for dep in &ver_a.dependencies {
                if dep.dependency_type != "incompatible" {
                    continue;
                }
                for b in &checked_mods {
                    if a.id == b.id {
                        continue;
                    }
                    let b_pid = b
                        .project_id
                        .as_deref()
                        .or_else(|| versions_map.get(&b.id).map(|v| v.project_id.as_str()));
                    let b_vid = b
                        .version_id
                        .as_deref()
                        .or_else(|| versions_map.get(&b.id).map(|v| v.id.as_str()));
                    let hit = dep
                        .project_id
                        .as_deref()
                        .map(|p| b_pid == Some(p))
                        .unwrap_or(false)
                        || dep
                            .version_id
                            .as_deref()
                            .map(|v| b_vid == Some(v))
                            .unwrap_or(false);
                    if !hit {
                        continue;
                    }

                    let (key, is_forward) = if a.id < b.id {
                        ((a.id.clone(), b.id.clone()), true)
                    } else {
                        ((b.id.clone(), a.id.clone()), false)
                    };
                    pair_flags
                        .entry(key)
                        .and_modify(|(ab, ba, _, _)| {
                            if is_forward {
                                *ab = true;
                            } else {
                                *ba = true;
                            }
                        })
                        .or_insert_with(|| {
                            if is_forward {
                                (true, false, a.clone(), b.clone())
                            } else {
                                (false, true, b.clone(), a.clone())
                            }
                        });
                }
            }
        }

        // 2. Detect missing or disabled required dependencies for active mods
        let mut missing_raw: Vec<(InstalledMod, String, Option<String>, Option<String>)> =
            Vec::new();
        let mut seen_missing_keys: HashSet<(String, String)> = HashSet::new();

        for m in &checked_mods {
            if !m.enabled {
                continue;
            }
            let Some(ver) = versions_map.get(&m.id) else {
                continue;
            };
            for dep in &ver.dependencies {
                if dep.dependency_type != "required" {
                    continue;
                }
                let Some(dep_pid) = dep.project_id.as_deref() else {
                    continue;
                };
                if satisfied_projects.contains(dep_pid) {
                    continue;
                }
                // Account for Quilt compatibility overrides (Fabric API -> QFAPI, FLK -> QKL)
                if instance.loader == LoaderKind::Quilt
                    && let Some(q_override) = quilt_override_project_id(dep_pid)
                    && satisfied_projects.contains(q_override)
                {
                    continue;
                }
                if !seen_missing_keys.insert((m.id.clone(), dep_pid.to_string())) {
                    continue;
                }

                let disabled_cid = disabled_by_project.get(dep_pid).cloned().or_else(|| {
                    if instance.loader == LoaderKind::Quilt {
                        quilt_override_project_id(dep_pid)
                            .and_then(|q| disabled_by_project.get(q).cloned())
                    } else {
                        None
                    }
                });
                missing_raw.push((
                    m.clone(),
                    dep_pid.to_string(),
                    dep.version_id.clone(),
                    disabled_cid,
                ));
            }
        }

        // Fetch metadata & suggested versions for missing required deps
        let missing_pids: Vec<String> = missing_raw.iter().map(|(_, pid, _, _)| pid.clone()).collect();
        let meta_map = self.fetch_projects_meta_map(&missing_pids, cancel).await;

        let mut missing_required = Vec::with_capacity(missing_raw.len());
        for (owner, dep_pid, dep_vid, disabled_cid) in missing_raw {
            let (suggested_vid, suggested_vnum) = if disabled_cid.is_some() {
                (None, None)
            } else if let Some(vid) = dep_vid {
                let vnum = self
                    .fetch_cached_version_by_id(&vid, cancel)
                    .await
                    .ok()
                    .map(|v| v.version_number);
                (Some(vid), vnum)
            } else {
                let effective_pid = if instance.loader == LoaderKind::Quilt {
                    quilt_override_project_id(&dep_pid).unwrap_or(&dep_pid)
                } else {
                    &dep_pid
                };
                match self
                    .fetch_api_project_versions(
                        effective_pid,
                        &instance.minecraft_version,
                        instance.loader,
                        cancel,
                    )
                    .await
                    .ok()
                    .and_then(|v| pick_best_version(v, ReleaseChannel::Release))
                {
                    Some(best) => (Some(best.id), Some(best.version_number)),
                    None => (None, None),
                }
            };

            let meta = meta_map.get(&dep_pid);
            missing_required.push(MissingDependencyItem {
                required_by_content_id: owner.id,
                required_by_name: owner.name,
                missing_project_id: dep_pid.clone(),
                missing_title: meta.map(|m| m.title.clone()).unwrap_or(dep_pid),
                missing_icon_url: meta.and_then(|m| m.icon_url.clone()),
                disabled_content_id: disabled_cid,
                suggested_version_id: suggested_vid,
                suggested_version_number: suggested_vnum,
            });
        }

        let mut conflicts: Vec<ModConflictItem> = pair_flags
            .into_iter()
            .map(|(_, (ab, ba, mod_a, mod_b))| {
                let direction = match (ab, ba) {
                    (true, true) => ModConflictDirection::Mutual,
                    (true, false) => ModConflictDirection::IncomingDeclaresIncompatible,
                    _ => ModConflictDirection::InstalledDeclaresIncompatible,
                };
                let pid_a = mod_a
                    .project_id
                    .clone()
                    .or_else(|| versions_map.get(&mod_a.id).map(|v| v.project_id.clone()))
                    .unwrap_or_else(|| mod_a.id.clone());
                let pid_b = mod_b
                    .project_id
                    .clone()
                    .or_else(|| versions_map.get(&mod_b.id).map(|v| v.project_id.clone()))
                    .unwrap_or_else(|| mod_b.id.clone());
                ModConflictItem {
                    source_project_id: pid_a,
                    source_name: mod_a.name,
                    target_project_id: pid_b,
                    target_name: mod_b.name,
                    target_content_id: Some(mod_b.id),
                    target_enabled: mod_b.enabled,
                    direction,
                }
            })
            .collect();
        conflicts.sort_by_key(|a| a.source_name.to_lowercase());

        let has_issues = !conflicts.is_empty() || !missing_required.is_empty();
        Ok(InstanceDependencyReport {
            instance_id: instance_id.to_string(),
            checked_mods_count: checked_mods.len() as u32,
            conflicts,
            missing_required,
            has_issues,
        })
    }

    /// Computes all direct and transitive `required` dependents that would be affected by
    /// disabling or removing `target_content_ids`.
    /// - For `ModImpactAction::Disable`, only active (`enabled == true`) dependents outside the target set are inspected.
    /// - For `ModImpactAction::Remove`, both active and disabled dependents outside the target set are inspected.
    /// - Fail-open when offline: uses cached version metadata and never blocks toggle/remove on network errors.
    pub async fn check_mod_dependents_impact(
        &self,
        instance_id: &str,
        target_content_ids: &[String],
        action: ModImpactAction,
        cancel: &CancellationToken,
    ) -> CoreResult<ModDependentsImpact> {
        let instance = self.instances.get(instance_id)?;
        let installed_all = self.list_installed_mods_lightweight(instance_id)?;

        let target_set: HashSet<String> = target_content_ids.iter().cloned().collect();
        let target_mods: Vec<InstalledMod> = installed_all
            .iter()
            .filter(|m| target_set.contains(&m.id))
            .cloned()
            .collect();
        let target_names: Vec<String> = target_mods.iter().map(|m| m.name.clone()).collect();

        if target_mods.is_empty() {
            return Ok(ModDependentsImpact {
                instance_id: instance_id.to_string(),
                action,
                target_content_ids: Vec::new(),
                target_names: Vec::new(),
                dependents: Vec::new(),
                has_dependents: false,
            });
        }

        let candidates: Vec<InstalledMod> = installed_all
            .iter()
            .filter(|m| !target_set.contains(&m.id))
            .filter(|m| match action {
                ModImpactAction::Disable => m.enabled,
                ModImpactAction::Remove => true,
            })
            .cloned()
            .collect();

        if candidates.is_empty() {
            return Ok(ModDependentsImpact {
                instance_id: instance_id.to_string(),
                action,
                target_content_ids: target_mods.iter().map(|m| m.id.clone()).collect(),
                target_names,
                dependents: Vec::new(),
                has_dependents: false,
            });
        }

        // 1. Parse local .jar metadata (fabric.mod.json / quilt.mod.json / mods.toml) — fast & 100% offline.
        let mods_dir = self
            .paths
            .instance_dir(instance_id)
            .join("minecraft")
            .join("mods");
        let mut jar_meta_map: HashMap<String, JarModDepsMeta> =
            HashMap::with_capacity(installed_all.len());
        for m in &installed_all {
            let jar_path = mods_dir.join(&m.file_name);
            let meta = parse_jar_mod_dependencies(&jar_path);
            if !meta.provided_ids.is_empty() || !meta.required_ids.is_empty() {
                jar_meta_map.insert(m.id.clone(), meta);
            }
        }

        // 2. Also hydrate Modrinth version metadata via batch GET /v2/versions?ids=[...] (non-fatal if offline).
        let mut to_hydrate = Vec::with_capacity(target_mods.len() + candidates.len());
        to_hydrate.extend(target_mods.iter().cloned());
        to_hydrate.extend(candidates.iter().cloned());

        let versions_map = self
            .hydrate_installed_mod_versions(instance_id, &to_hydrate, cancel)
            .await;

        let resolve_pid = |m: &InstalledMod| -> Option<String> {
            m.project_id
                .clone()
                .or_else(|| versions_map.get(&m.id).map(|v| v.project_id.clone()))
        };
        let resolve_vid = |m: &InstalledMod| -> Option<String> {
            m.version_id
                .clone()
                .or_else(|| versions_map.get(&m.id).map(|v| v.id.clone()))
        };
        let resolve_jar_ids = |m: &InstalledMod| -> HashSet<String> {
            jar_meta_map
                .get(&m.id)
                .map(|j| j.provided_ids.clone())
                .unwrap_or_default()
        };

        // Helper: checks whether a Modrinth `pid` is still satisfied by any non-affected enabled mod
        let is_pid_still_satisfied = |pid: &str, affected: &HashSet<String>| -> bool {
            for m in &installed_all {
                if affected.contains(&m.id) || !m.enabled {
                    continue;
                }
                if let Some(m_pid) = resolve_pid(m) {
                    if m_pid == pid {
                        return true;
                    }
                    if instance.loader == LoaderKind::Quilt
                        && quilt_override_project_id(pid) == Some(m_pid.as_str())
                    {
                        return true;
                    }
                }
                if let Some(ver) = versions_map.get(&m.id) {
                    for dep in &ver.dependencies {
                        if dep.dependency_type == "embedded"
                            && dep.project_id.as_deref() == Some(pid)
                        {
                            return true;
                        }
                    }
                }
            }
            false
        };

        // Helper: checks whether a local JAR mod ID is still provided by any non-affected enabled mod
        let is_jar_id_still_satisfied = |jar_id: &str, affected: &HashSet<String>| -> bool {
            for m in &installed_all {
                if affected.contains(&m.id) || !m.enabled {
                    continue;
                }
                if let Some(j) = jar_meta_map.get(&m.id)
                    && j.provided_ids.contains(jar_id)
                {
                    return true;
                }
            }
            false
        };

        struct FrontierItem {
            lost_pid: Option<String>,
            lost_vid: Option<String>,
            lost_jar_ids: HashSet<String>,
            via_name: String,
            is_direct: bool,
        }

        let mut affected_ids: HashSet<String> = target_set.clone();
        let mut frontier: VecDeque<FrontierItem> = VecDeque::new();

        for target in &target_mods {
            let pid = resolve_pid(target).filter(|p| !is_pid_still_satisfied(p, &affected_ids));
            let vid = resolve_vid(target);
            let jar_ids: HashSet<String> = resolve_jar_ids(target)
                .into_iter()
                .filter(|jid| !is_jar_id_still_satisfied(jid, &affected_ids))
                .collect();
            if pid.is_some() || vid.is_some() || !jar_ids.is_empty() {
                frontier.push_back(FrontierItem {
                    lost_pid: pid,
                    lost_vid: vid,
                    lost_jar_ids: jar_ids,
                    via_name: target.name.clone(),
                    is_direct: true,
                });
            }
        }

        let mut dependents: Vec<DependentModItem> = Vec::new();
        while let Some(FrontierItem {
            lost_pid,
            lost_vid,
            lost_jar_ids,
            via_name,
            is_direct,
        }) = frontier.pop_front()
        {
            for cand in &candidates {
                if affected_ids.contains(&cand.id) {
                    continue;
                }
                let modrinth_match = versions_map.get(&cand.id).is_some_and(|ver| {
                    ver.dependencies.iter().any(|dep| {
                        if dep.dependency_type != "required" {
                            return false;
                        }
                        let pid_match = match (dep.project_id.as_deref(), lost_pid.as_deref()) {
                            (Some(dp), Some(lp)) => {
                                dp == lp
                                    || (instance.loader == LoaderKind::Quilt
                                        && quilt_override_project_id(dp) == Some(lp))
                            }
                            _ => false,
                        };
                        let vid_match = match (dep.version_id.as_deref(), lost_vid.as_deref()) {
                            (Some(dv), Some(lv)) => dv == lv,
                            _ => false,
                        };
                        pid_match || vid_match
                    })
                });

                let jar_match = !lost_jar_ids.is_empty()
                    && jar_meta_map
                        .get(&cand.id)
                        .is_some_and(|j| j.required_ids.iter().any(|req| lost_jar_ids.contains(req)));

                if !modrinth_match && !jar_match {
                    continue;
                }

                affected_ids.insert(cand.id.clone());
                let cand_pid =
                    resolve_pid(cand).filter(|p| !is_pid_still_satisfied(p, &affected_ids));
                let cand_vid = resolve_vid(cand);
                let cand_jar_ids: HashSet<String> = resolve_jar_ids(cand)
                    .into_iter()
                    .filter(|jid| !is_jar_id_still_satisfied(jid, &affected_ids))
                    .collect();

                dependents.push(DependentModItem {
                    content_id: cand.id.clone(),
                    project_id: resolve_pid(cand),
                    name: cand.name.clone(),
                    file_name: cand.file_name.clone(),
                    enabled: cand.enabled,
                    icon_base64: cand.icon_base64.clone(),
                    direct: is_direct,
                    via_name: via_name.clone(),
                });

                if cand_pid.is_some() || cand_vid.is_some() || !cand_jar_ids.is_empty() {
                    frontier.push_back(FrontierItem {
                        lost_pid: cand_pid,
                        lost_vid: cand_vid,
                        lost_jar_ids: cand_jar_ids,
                        via_name: cand.name.clone(),
                        is_direct: false,
                    });
                }
            }
        }

        dependents.sort_by(|a, b| {
            b.direct
                .cmp(&a.direct)
                .then_with(|| b.enabled.cmp(&a.enabled))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });

        let has_dependents = !dependents.is_empty();
        Ok(ModDependentsImpact {
            instance_id: instance_id.to_string(),
            action,
            target_content_ids: target_mods.iter().map(|m| m.id.clone()).collect(),
            target_names,
            dependents,
            has_dependents,
        })
    }
}
