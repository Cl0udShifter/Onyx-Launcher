use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use specta::Type;
use tokio_util::sync::CancellationToken;

use crate::error::{CoreError, CoreResult};
use crate::net::{ExpectedChecksum, HashAlgorithm, NetClient};
use crate::storage::DataPaths;

pub const DEFAULT_META_URL: &str = "https://meta.prismlauncher.org/v1";
pub const MOJANG_LIBRARIES_URL: &str = "https://libraries.minecraft.net/";
pub const MOJANG_ASSETS_URL: &str = "https://resources.download.minecraft.net/";

pub const UID_MINECRAFT: &str = "net.minecraft";
pub const UID_LWJGL3: &str = "org.lwjgl3";
pub const UID_LWJGL2: &str = "org.lwjgl";
pub const UID_FABRIC: &str = "net.fabricmc.fabric-loader";
pub const UID_QUILT: &str = "org.quiltmc.quilt-loader";
pub const UID_FORGE: &str = "net.minecraftforge";
pub const UID_NEOFORGE: &str = "net.neoforged";
pub const UID_MOJANG_JAVA: &str = "net.minecraft.java";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum LoaderKind {
    Vanilla,
    Fabric,
    Quilt,
    Forge,
    NeoForge,
}

impl LoaderKind {
    pub fn meta_uid(self) -> Option<&'static str> {
        match self {
            Self::Vanilla => None,
            Self::Fabric => Some(UID_FABRIC),
            Self::Quilt => Some(UID_QUILT),
            Self::Forge => Some(UID_FORGE),
            Self::NeoForge => Some(UID_NEOFORGE),
        }
    }

    pub fn modrinth_slug(self) -> Option<&'static str> {
        match self {
            Self::Vanilla => None,
            Self::Fabric => Some("fabric"),
            Self::Quilt => Some("quilt"),
            Self::Forge => Some("forge"),
            Self::NeoForge => Some("neoforge"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MinecraftVersionSummary {
    pub id: String,
    pub release_type: String,
    pub release_time_utc: String,
    pub recommended: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LoaderVersionSummary {
    pub loader: LoaderKind,
    pub version: String,
    pub stable: bool,
    pub recommended: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ComponentSpec {
    pub uid: String,
    pub version: String,
    pub dependency_only: bool,
    pub disabled: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RootMetaIndex {
    pub format_version: u32,
    pub packages: Vec<MetaPackageRef>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetaPackageRef {
    pub uid: String,
    pub name: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageIndex {
    pub format_version: u32,
    pub uid: String,
    pub name: String,
    pub versions: Vec<PackageVersionEntry>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageVersionEntry {
    pub version: String,
    #[serde(default)]
    pub release_time: String,
    #[serde(rename = "type", default)]
    pub release_type: String,
    #[serde(default)]
    pub recommended: bool,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub requires: Vec<ComponentRequirement>,
    #[serde(default)]
    pub conflicts: Vec<ComponentRequirement>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComponentRequirement {
    pub uid: String,
    #[serde(default)]
    pub equals: Option<String>,
    #[serde(default)]
    pub suggests: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionFile {
    pub format_version: u32,
    pub uid: String,
    #[serde(default)]
    pub name: String,
    pub version: String,
    #[serde(rename = "type", default)]
    pub release_type: String,
    #[serde(default)]
    pub main_class: Option<String>,
    #[serde(default)]
    pub minecraft_arguments: Option<String>,
    #[serde(default)]
    pub compatible_java_majors: Vec<u32>,
    #[serde(default)]
    pub compatible_java_name: Option<String>,
    #[serde(default)]
    pub main_jar: Option<Library>,
    #[serde(default)]
    pub libraries: Vec<Library>,
    #[serde(default)]
    pub maven_files: Vec<Library>,
    #[serde(default)]
    pub asset_index: Option<AssetIndexRef>,
    #[serde(rename = "+jvmArgs", default)]
    pub addn_jvm_args: Vec<String>,
    #[serde(rename = "+tweakers", default)]
    pub addn_tweakers: Vec<String>,
    #[serde(rename = "+traits", default)]
    pub addn_traits: Vec<String>,
    #[serde(default)]
    pub requires: Vec<ComponentRequirement>,
    #[serde(default)]
    pub conflicts: Vec<ComponentRequirement>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetIndexRef {
    pub id: String,
    pub sha1: String,
    pub size: u64,
    #[serde(default)]
    pub total_size: u64,
    pub url: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Library {
    pub name: String,
    #[serde(default)]
    pub downloads: Option<LibraryDownloads>,
    #[serde(default)]
    pub natives: HashMap<String, String>,
    #[serde(default)]
    pub rules: Vec<LibraryRule>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub extract: Option<LibraryExtract>,
    #[serde(rename = "MMC-hint", default)]
    pub mmc_hint: Option<String>,
    #[serde(rename = "MMC-absoluteUrl", default)]
    pub mmc_absolute_url: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryDownloads {
    #[serde(default)]
    pub artifact: Option<LibraryArtifact>,
    #[serde(default)]
    pub classifiers: HashMap<String, LibraryArtifact>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryArtifact {
    pub url: String,
    #[serde(default)]
    pub sha1: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub path: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryRule {
    pub action: String,
    #[serde(default)]
    pub os: Option<LibraryOsRule>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryOsRule {
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryExtract {
    #[serde(default)]
    pub exclude: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GradleSpecifier {
    pub group: String,
    pub artifact: String,
    pub version: String,
    pub classifier: Option<String>,
    pub extension: String,
}

impl GradleSpecifier {
    /// Parses `groupId:artifactId:version[:classifier][@ext]` into Maven coordinates.
    pub fn parse(spec: &str) -> CoreResult<Self> {
        let (coords, ext) = match spec.split_once('@') {
            Some((c, e)) => (c, e.to_string()),
            None => (spec, "jar".to_string()),
        };
        let parts: Vec<&str> = coords.split(':').collect();
        if parts.len() < 3 || parts.len() > 4 {
            return Err(CoreError::validation(
                Some("library.name".to_string()),
                format!("invalid Gradle specifier: {spec}"),
            ));
        }
        Ok(Self {
            group: parts[0].to_string(),
            artifact: parts[1].to_string(),
            version: parts[2].to_string(),
            classifier: parts.get(3).map(|s| (*s).to_string()),
            extension: ext,
        })
    }

    pub fn dedup_key(&self) -> String {
        match &self.classifier {
            Some(c) => format!("{}:{}:{c}", self.group, self.artifact),
            None => format!("{}:{}", self.group, self.artifact),
        }
    }

    pub fn relative_path(&self) -> String {
        let group_path = self.group.replace('.', "/");
        match &self.classifier {
            Some(c) => format!(
                "{group_path}/{}/{}/{}-{}-{c}.{}",
                self.artifact, self.version, self.artifact, self.version, self.extension
            ),
            None => format!(
                "{group_path}/{}/{}/{}-{}.{}",
                self.artifact, self.version, self.artifact, self.version, self.extension
            ),
        }
    }
}

/// Evaluates Mojang/Prism OS library rules for Windows architectures (`"x64"`, `"x86"`, `"arm64"`).
pub fn library_allowed_on_windows(rules: &[LibraryRule], arch: &str) -> bool {
    if rules.is_empty() {
        return true;
    }
    let exact_os = match arch {
        "arm64" => "windows-arm64",
        "x86" => "windows-x86",
        _ => "windows-x86_64",
    };

    let mut allowed = false;
    for rule in rules {
        let matches = match &rule.os {
            None => true,
            Some(os) => match os.name.as_deref() {
                None => true,
                Some(name) if name == exact_os => true,
                Some("windows") => arch != "arm64",
                _ => false,
            },
        };
        if matches {
            allowed = rule.action == "allow";
        }
    }
    allowed
}

#[derive(Clone)]
pub struct MetaService {
    paths: DataPaths,
    net: NetClient,
    base_url: String,
}

impl MetaService {
    pub fn new(paths: DataPaths, net: NetClient) -> Self {
        Self::with_base_url(paths, net, DEFAULT_META_URL.to_string())
    }

    pub fn with_base_url(paths: DataPaths, net: NetClient, base_url: String) -> Self {
        Self {
            paths,
            net,
            base_url: base_url.trim_end_matches('/').to_string(),
        }
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub async fn fetch_root_index(&self, cancel: &CancellationToken) -> CoreResult<RootMetaIndex> {
        let url = format!("{}/index.json", self.base_url);
        let dest = self.paths.meta_dir().join("index.json");
        self.net
            .download_cached(&url, &dest, None, false, true, cancel, None)
            .await?;
        let bytes = std::fs::read(&dest)?;
        let index: RootMetaIndex = serde_json::from_slice(&bytes)?;
        if index.format_version != 1 {
            return Err(CoreError::network(
                None,
                format!("unsupported meta index formatVersion {}", index.format_version),
            ));
        }
        Ok(index)
    }

    pub async fn fetch_package_index(
        &self,
        uid: &str,
        cancel: &CancellationToken,
    ) -> CoreResult<PackageIndex> {
        let root = self.fetch_root_index(cancel).await?;
        let expected_sha = root
            .packages
            .iter()
            .find(|p| p.uid == uid)
            .map(|p| ExpectedChecksum {
                algorithm: HashAlgorithm::Sha256,
                hex_digest: p.sha256.clone(),
            });

        let url = format!("{}/{uid}/index.json", self.base_url);
        let dest = self.paths.meta_dir().join(uid).join("index.json");
        self.net
            .download_cached(&url, &dest, expected_sha.as_ref(), false, true, cancel, None)
            .await?;
        let bytes = std::fs::read(&dest)?;
        let pkg: PackageIndex = serde_json::from_slice(&bytes)?;
        Ok(pkg)
    }

    pub async fn fetch_version_file(
        &self,
        uid: &str,
        version: &str,
        expected_sha256: Option<&str>,
        cancel: &CancellationToken,
    ) -> CoreResult<VersionFile> {
        let checksum = expected_sha256
            .filter(|s| !s.is_empty())
            .map(|sha| ExpectedChecksum {
                algorithm: HashAlgorithm::Sha256,
                hex_digest: sha.to_string(),
            });

        let url = format!("{}/{uid}/{version}.json", self.base_url);
        let dest = self.version_file_path(uid, version);
        self.net
            .download_cached(&url, &dest, checksum.as_ref(), true, true, cancel, None)
            .await?;
        let bytes = std::fs::read(&dest)?;
        let vf: VersionFile = serde_json::from_slice(&bytes)?;
        Ok(vf)
    }

    pub async fn list_minecraft_versions(
        &self,
        include_snapshots: bool,
        cancel: &CancellationToken,
    ) -> CoreResult<Vec<MinecraftVersionSummary>> {
        let pkg = self.fetch_package_index(UID_MINECRAFT, cancel).await?;
        let mut out = Vec::new();
        for v in pkg.versions {
            if !include_snapshots && v.release_type != "release" {
                continue;
            }
            out.push(MinecraftVersionSummary {
                id: v.version,
                release_type: normalize_release_type(&v.release_type),
                release_time_utc: v.release_time,
                recommended: v.recommended,
            });
        }
        Ok(out)
    }

    pub async fn list_loader_versions(
        &self,
        loader: LoaderKind,
        minecraft_version: &str,
        cancel: &CancellationToken,
    ) -> CoreResult<Vec<LoaderVersionSummary>> {
        let Some(uid) = loader.meta_uid() else {
            return Ok(Vec::new());
        };
        let pkg = self.fetch_package_index(uid, cancel).await?;
        let mut out = Vec::new();
        for v in pkg.versions {
            let mc_req = v.requires.iter().find(|r| r.uid == UID_MINECRAFT);
            if let Some(req) = mc_req
                && let Some(eq) = &req.equals
                && eq != minecraft_version
            {
                continue;
            }
            let stable = !v.version.contains("beta")
                && !v.version.contains("alpha")
                && v.release_type != "beta";
            out.push(LoaderVersionSummary {
                loader,
                version: v.version,
                stable,
                recommended: v.recommended,
            });
        }
        Ok(out)
    }

    /// Resolves `net.minecraft` + optional mod loader + all transitive `requires`
    /// into an ordered list of `VersionFile`s (dependencies before dependents, loaders after MC).
    pub async fn resolve_components(
        &self,
        minecraft_version: &str,
        loader: LoaderKind,
        loader_version: Option<&str>,
        cancel: &CancellationToken,
    ) -> CoreResult<Vec<VersionFile>> {
        let mut requested: Vec<(String, String)> =
            vec![(UID_MINECRAFT.to_string(), minecraft_version.to_string())];
        if let Some(loader_uid) = loader.meta_uid() {
            let lv = loader_version.ok_or_else(|| {
                CoreError::validation(
                    Some("loaderVersion".to_string()),
                    format!("loaderVersion is required for loader {loader:?}"),
                )
            })?;
            requested.push((loader_uid.to_string(), lv.to_string()));
        }

        let mut resolved: HashMap<String, VersionFile> = HashMap::new();
        let mut queue: VecDeque<(String, String)> = requested.into_iter().collect();
        let mut seen_pairs: HashSet<(String, String)> = HashSet::new();

        while let Some((uid, version)) = queue.pop_front() {
            if !seen_pairs.insert((uid.clone(), version.clone())) {
                continue;
            }
            if let Some(existing) = resolved.get(&uid) {
                if existing.version != version {
                    return Err(CoreError::Conflict {
                        message: format!(
                            "component {uid} required at both {} and {version}",
                            existing.version
                        ),
                    });
                }
                continue;
            }

            let pkg = self.fetch_package_index(&uid, cancel).await?;
            let entry = pkg
                .versions
                .iter()
                .find(|e| e.version == version)
                .ok_or_else(|| CoreError::not_found(format!("meta:{uid}"), &version))?;
            let vf = self
                .fetch_version_file(&uid, &version, Some(&entry.sha256), cancel)
                .await?;

            for req in &vf.requires {
                if resolved.contains_key(&req.uid) {
                    continue;
                }
                let dep_ver = if let Some(eq) = &req.equals {
                    eq.clone()
                } else if let Some(sug) = &req.suggests {
                    sug.clone()
                } else {
                    let dep_pkg = self.fetch_package_index(&req.uid, cancel).await?;
                    let is_mc_compatible = |e: &&PackageVersionEntry| match e
                        .requires
                        .iter()
                        .find(|r| r.uid == UID_MINECRAFT)
                    {
                        Some(mc_req) => mc_req
                            .equals
                            .as_deref()
                            .map(|eq| eq == minecraft_version)
                            .unwrap_or(true),
                        None => true,
                    };
                    dep_pkg
                        .versions
                        .iter()
                        .filter(is_mc_compatible)
                        .find(|e| e.recommended)
                        .or_else(|| {
                            dep_pkg
                                .versions
                                .iter()
                                .filter(is_mc_compatible)
                                .find(|e| e.version == minecraft_version)
                        })
                        .or_else(|| dep_pkg.versions.iter().find(is_mc_compatible))
                        .map(|e| e.version.clone())
                        .ok_or_else(|| {
                            CoreError::not_found(
                                format!("meta:{}", req.uid),
                                format!("compatible with Minecraft {minecraft_version}"),
                            )
                        })?
                };
                queue.push_back((req.uid.clone(), dep_ver));
            }

            resolved.insert(uid, vf);
        }

        // Topological ordering: base libraries (LWJGL) -> Minecraft -> intermediary/hashed -> mod loader
        let mut ordered = Vec::with_capacity(resolved.len());
        let mut placed = HashSet::new();

        fn visit(
            uid: &str,
            resolved: &HashMap<String, VersionFile>,
            placed: &mut HashSet<String>,
            visiting: &mut HashSet<String>,
            ordered: &mut Vec<VersionFile>,
        ) {
            if placed.contains(uid) || visiting.contains(uid) {
                return;
            }
            visiting.insert(uid.to_string());
            if let Some(vf) = resolved.get(uid) {
                for req in &vf.requires {
                    if resolved.contains_key(&req.uid) {
                        visit(&req.uid, resolved, placed, visiting, ordered);
                    }
                }
                ordered.push(vf.clone());
                placed.insert(uid.to_string());
            }
            visiting.remove(uid);
        }

        let mut visiting = HashSet::new();
        for priority_uid in [UID_LWJGL3, UID_LWJGL2, UID_MINECRAFT] {
            if resolved.contains_key(priority_uid) {
                visit(
                    priority_uid,
                    &resolved,
                    &mut placed,
                    &mut visiting,
                    &mut ordered,
                );
            }
        }
        let mut remaining_keys: Vec<String> = resolved.keys().cloned().collect();
        remaining_keys.sort();
        for uid in remaining_keys {
            visit(&uid, &resolved, &mut placed, &mut visiting, &mut ordered);
        }

        Ok(ordered)
    }

    fn version_file_path(&self, uid: &str, version: &str) -> PathBuf {
        self.paths
            .meta_dir()
            .join(uid)
            .join(format!("{version}.json"))
    }
}

fn normalize_release_type(raw: &str) -> String {
    match raw {
        "old_beta" => "oldBeta".to_string(),
        "old_alpha" => "oldAlpha".to_string(),
        other => other.to_string(),
    }
}
