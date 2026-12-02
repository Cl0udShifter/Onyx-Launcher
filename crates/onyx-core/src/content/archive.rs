use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use specta::Type;
use tokio_util::sync::CancellationToken;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::content::{
    ContentService, CurseforgeBlockedFile, CurseforgeImportModpackInput, MrpackImportInput,
    MrpackOptionalPolicy, sanitize_mrpack_rel_path,
};
use crate::error::{CoreError, CoreResult};
use crate::instance::{
    CreateInstanceInput, InstanceManifest, InstanceOverrides, MemoryOverride, UpdateInstanceInput,
    WindowOverride,
};
use crate::launch::{TaskProgressEvent, TaskState};
use crate::meta::LoaderKind;
use crate::storage::write_bytes_atomic;

const ALWAYS_EXCLUDED_EXPORT_DIRS: &[&str] = &[
    "natives",
    ".fabric",
    ".mixin.out",
    "usercache.json",
    "usernamecache.json",
    "command_history.txt",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum InstanceArchiveFormat {
    Onyx,
    Prism,
    Modrinth,
    Curseforge,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InstanceArchiveInspectResult {
    pub format: InstanceArchiveFormat,
    pub supported: bool,
    pub unsupported_reason: Option<String>,
    pub name: String,
    pub minecraft_version: String,
    pub loader: LoaderKind,
    pub loader_version: Option<String>,
    pub summary: Option<String>,
    pub files_count: u32,
    #[specta(type = f64)]
    pub total_uncompressed_bytes: u64,
    pub root_prefix: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InstanceImportArchiveInput {
    pub name: Option<String>,
    pub group_id: Option<String>,
    pub icon_key: Option<String>,
    pub mrpack_optional_policy: Option<MrpackOptionalPolicy>,
    pub mrpack_selected_optional_paths: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InstanceImportArchiveResult {
    pub format: InstanceArchiveFormat,
    pub manifest: InstanceManifest,
    pub files_extracted: u32,
    #[serde(default)]
    pub blocked_files: Vec<CurseforgeBlockedFile>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InstanceExportZipInput {
    pub output_path: String,
    #[serde(default = "default_true")]
    pub include_mods: bool,
    #[serde(default = "default_true")]
    pub include_config: bool,
    #[serde(default = "default_true")]
    pub include_resourcepacks: bool,
    #[serde(default = "default_true")]
    pub include_shaderpacks: bool,
    #[serde(default = "default_true")]
    pub include_datapacks: bool,
    #[serde(default)]
    pub include_saves: bool,
    #[serde(default)]
    pub include_screenshots: bool,
    #[serde(default = "default_true")]
    pub include_options_txt: bool,
    #[serde(default)]
    pub include_servers_dat: bool,
    #[serde(default)]
    pub include_logs: bool,
    pub exclude_paths: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InstanceExportZipResult {
    pub output_path: String,
    pub files_packed: u32,
    #[specta(type = f64)]
    pub total_size_bytes: u64,
}

#[derive(Debug, Clone)]
struct DetectedArchive {
    format: InstanceArchiveFormat,
    root_prefix: String,
    files_count: u32,
    total_uncompressed_bytes: u64,
}

fn detect_archive_format(archive: &mut ZipArchive<File>) -> CoreResult<DetectedArchive> {
    let mut all_names: Vec<String> = Vec::with_capacity(archive.len());
    let mut files_count = 0u32;
    let mut total_uncompressed_bytes = 0u64;

    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(|err| {
            CoreError::validation(
                Some("archivePath".to_string()),
                format!("corrupted zip entry: {err}"),
            )
        })?;
        let norm = entry.name().replace('\\', "/");
        if !entry.is_dir() {
            files_count += 1;
            total_uncompressed_bytes = total_uncompressed_bytes.saturating_add(entry.size());
        }
        all_names.push(norm);
    }

    // Collect candidate root prefixes: "" (root) plus single common top-level directory if present.
    let mut candidate_prefixes = vec![String::new()];
    let top_dirs: HashSet<String> = all_names
        .iter()
        .filter_map(|n| n.split('/').next().map(ToString::to_string))
        .filter(|s| !s.is_empty())
        .collect();
    if top_dirs.len() == 1
        && let Some(only) = top_dirs.into_iter().next()
        && all_names.iter().any(|n| n.starts_with(&format!("{only}/")))
    {
        candidate_prefixes.push(format!("{only}/"));
    }

    let name_set: HashSet<&str> = all_names.iter().map(String::as_str).collect();

    for prefix in candidate_prefixes {
        if name_set.contains(format!("{prefix}instance.json").as_str()) {
            return Ok(DetectedArchive {
                format: InstanceArchiveFormat::Onyx,
                root_prefix: prefix,
                files_count,
                total_uncompressed_bytes,
            });
        }
        if name_set.contains(format!("{prefix}modrinth.index.json").as_str()) {
            return Ok(DetectedArchive {
                format: InstanceArchiveFormat::Modrinth,
                root_prefix: prefix,
                files_count,
                total_uncompressed_bytes,
            });
        }
        if name_set.contains(format!("{prefix}mmc-pack.json").as_str())
            || name_set.contains(format!("{prefix}instance.cfg").as_str())
        {
            return Ok(DetectedArchive {
                format: InstanceArchiveFormat::Prism,
                root_prefix: prefix,
                files_count,
                total_uncompressed_bytes,
            });
        }
        if name_set.contains(format!("{prefix}manifest.json").as_str()) {
            return Ok(DetectedArchive {
                format: InstanceArchiveFormat::Curseforge,
                root_prefix: prefix,
                files_count,
                total_uncompressed_bytes,
            });
        }
    }

    Err(CoreError::validation(
        Some("archivePath".to_string()),
        "unrecognized archive format (expected instance.json, modrinth.index.json, mmc-pack.json/instance.cfg, or manifest.json)",
    ))
}

fn read_zip_entry_string(archive: &mut ZipArchive<File>, name: &str) -> CoreResult<Option<String>> {
    match archive.by_name(name) {
        Ok(mut f) => {
            let mut buf = String::new();
            f.read_to_string(&mut buf)?;
            Ok(Some(buf))
        }
        Err(zip::result::ZipError::FileNotFound) => Ok(None),
        Err(err) => Err(CoreError::validation(
            Some("archivePath".to_string()),
            format!("failed to read '{name}' in archive: {err}"),
        )),
    }
}

fn unescape_qt_ini_value(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        let inner = &trimmed[1..trimmed.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(c);
            }
        }
        out
    } else {
        trimmed.to_string()
    }
}

fn parse_prism_jvm_args(raw: &str) -> Vec<String> {
    let forbidden = [
        "-Xms",
        "-Xmx",
        "-XX:PermSize=",
        "-XX:MaxHeapSize",
        "-XX:InitialHeapSize",
        "-version:",
    ];
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut chars = raw.chars().peekable();

    while let Some(c) = chars.next() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                } else if c == '\\' && q == '"' {
                    if let Some(&next) = chars.peek()
                        && (next == '"' || next == '\\')
                    {
                        current.push(chars.next().unwrap());
                    } else {
                        current.push(c);
                    }
                } else {
                    current.push(c);
                }
            }
            None => match c {
                '"' | '\'' => {
                    quote = Some(c);
                }
                c if c.is_whitespace() => {
                    if !current.is_empty() {
                        tokens.push(std::mem::take(&mut current));
                    }
                }
                _ => current.push(c),
            },
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }

    tokens
        .into_iter()
        .filter(|arg| !forbidden.iter().any(|prefix| arg.starts_with(prefix)))
        .collect()
}

fn parse_ini_key_values(raw: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('#')
            || trimmed.starts_with(';')
            || (trimmed.starts_with('[') && trimmed.ends_with(']'))
        {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            map.insert(k.trim().to_string(), unescape_qt_ini_value(v));
        }
    }
    map
}

fn parse_ini_bool(map: &HashMap<String, String>, key: &str) -> bool {
    map.get(key)
        .map(|v| v.eq_ignore_ascii_case("true") || v == "1")
        .unwrap_or(false)
}

#[derive(Debug)]
struct ParsedPrismMeta {
    name: String,
    notes: String,
    minecraft_version: String,
    loader: LoaderKind,
    loader_version: Option<String>,
    overrides: InstanceOverrides,
}

fn parse_prism_metadata(
    archive: &mut ZipArchive<File>,
    prefix: &str,
    fallback_name: &str,
) -> CoreResult<ParsedPrismMeta> {
    #[derive(Deserialize)]
    struct MmcComponent {
        uid: String,
        version: String,
        #[serde(default)]
        disabled: bool,
    }
    #[derive(Deserialize)]
    struct MmcPack {
        #[serde(default)]
        components: Vec<MmcComponent>,
    }

    let mut mc_version = String::new();
    let mut loader = LoaderKind::Vanilla;
    let mut loader_version: Option<String> = None;

    if let Some(pack_raw) = read_zip_entry_string(archive, &format!("{prefix}mmc-pack.json"))? {
        let pack: MmcPack = serde_json::from_str(&pack_raw).map_err(|err| {
            CoreError::validation(
                Some("mmc-pack.json".to_string()),
                format!("invalid mmc-pack.json: {err}"),
            )
        })?;
        for comp in pack.components {
            if comp.disabled {
                continue;
            }
            match comp.uid.as_str() {
                "net.minecraft" => mc_version = comp.version,
                "net.fabricmc.fabric-loader" => {
                    loader = LoaderKind::Fabric;
                    loader_version = Some(comp.version);
                }
                "org.quiltmc.quilt-loader" => {
                    loader = LoaderKind::Quilt;
                    loader_version = Some(comp.version);
                }
                "net.minecraftforge" => {
                    loader = LoaderKind::Forge;
                    loader_version = Some(comp.version);
                }
                "net.neoforged" => {
                    loader = LoaderKind::NeoForge;
                    loader_version = Some(comp.version);
                }
                _ => {}
            }
        }
    }

    let cfg = read_zip_entry_string(archive, &format!("{prefix}instance.cfg"))?
        .map(|s| parse_ini_key_values(&s))
        .unwrap_or_default();

    if mc_version.is_empty()
        && let Some(intended) = cfg.get("IntendedVersion").filter(|s| !s.is_empty())
    {
        mc_version = intended.clone();
    }
    if mc_version.is_empty() {
        return Err(CoreError::validation(
            Some("mmc-pack.json".to_string()),
            "Prism/MultiMC archive is missing net.minecraft version",
        ));
    }

    let name = cfg
        .get("name")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fallback_name.to_string());
    let notes = cfg
        .get("notes")
        .map(|s| s.replace("\\n", "\n"))
        .unwrap_or_default();

    let mut overrides = InstanceOverrides::default();
    if parse_ini_bool(&cfg, "OverrideMemory") {
        let min_mb = cfg
            .get("MinMemAlloc")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(512)
            .max(128);
        let max_mb = cfg
            .get("MaxMemAlloc")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(4096)
            .max(256);
        overrides.memory = Some(MemoryOverride { min_mb, max_mb });
    }
    if parse_ini_bool(&cfg, "OverrideWindow") {
        let width = cfg
            .get("MinecraftWinWidth")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(854);
        let height = cfg
            .get("MinecraftWinHeight")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(480);
        let maximized = parse_ini_bool(&cfg, "LaunchMaximized");
        overrides.window = Some(WindowOverride {
            width,
            height,
            maximized,
        });
    }
    if parse_ini_bool(&cfg, "OverrideJavaArgs")
        && let Some(raw_args) = cfg.get("JvmArgs").filter(|s| !s.trim().is_empty())
    {
        let args = parse_prism_jvm_args(raw_args);
        if !args.is_empty() {
            overrides.jvm_args = Some(args);
        }
    }
    if parse_ini_bool(&cfg, "OverrideCommands") {
        overrides.pre_launch_command = cfg
            .get("PreLaunchCommand")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        overrides.post_exit_command = cfg
            .get("PostExitCommand")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
    }
    // Always sanitize local JavaPath and accountId on import.
    overrides.java_path = None;
    overrides.account_id = None;

    Ok(ParsedPrismMeta {
        name,
        notes,
        minecraft_version: mc_version,
        loader,
        loader_version,
        overrides,
    })
}

struct ParsedCurseforgeSummary {
    name: String,
    minecraft_version: String,
    loader: LoaderKind,
    loader_version: Option<String>,
    version: Option<String>,
}

fn parse_curseforge_manifest_summary(
    raw: &str,
    fallback_name: &str,
) -> CoreResult<ParsedCurseforgeSummary> {
    #[derive(Deserialize)]
    struct CfLoader {
        id: String,
        #[serde(default)]
        primary: bool,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct CfMinecraft {
        version: String,
        #[serde(default)]
        mod_loaders: Vec<CfLoader>,
    }
    #[derive(Deserialize)]
    struct CfManifest {
        name: Option<String>,
        version: Option<String>,
        minecraft: CfMinecraft,
    }

    let parsed: CfManifest = serde_json::from_str(raw).map_err(|err| {
        CoreError::validation(
            Some("manifest.json".to_string()),
            format!("invalid CurseForge manifest.json: {err}"),
        )
    })?;

    let name = parsed
        .name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| fallback_name.to_string());

    let chosen_loader = parsed
        .minecraft
        .mod_loaders
        .iter()
        .find(|l| l.primary)
        .or_else(|| parsed.minecraft.mod_loaders.first());

    let (loader, loader_version) = match chosen_loader {
        Some(l) if l.id.starts_with("fabric-") => (
            LoaderKind::Fabric,
            Some(l.id.trim_start_matches("fabric-").to_string()),
        ),
        Some(l) if l.id.starts_with("quilt-") => (
            LoaderKind::Quilt,
            Some(l.id.trim_start_matches("quilt-").to_string()),
        ),
        Some(l) if l.id.starts_with("neoforge-") => {
            let raw_ver = l.id.trim_start_matches("neoforge-");
            let clean_ver = raw_ver
                .strip_prefix("1.20.1-")
                .unwrap_or(raw_ver)
                .to_string();
            (LoaderKind::NeoForge, Some(clean_ver))
        }
        Some(l) if l.id.starts_with("forge-") => (
            LoaderKind::Forge,
            Some(l.id.trim_start_matches("forge-").to_string()),
        ),
        _ => (LoaderKind::Vanilla, None),
    };

    Ok(ParsedCurseforgeSummary {
        name,
        minecraft_version: parsed.minecraft.version,
        loader,
        loader_version,
        version: parsed.version,
    })
}

fn sanitize_manifest_for_export(manifest: &InstanceManifest) -> InstanceManifest {
    let mut clean = manifest.clone();
    clean.total_playtime_secs = 0;
    clean.last_launched_at_utc = None;
    clean.overrides.java_path = None;
    clean.overrides.account_id = None;
    clean
}

fn should_include_export_file(rel: &str, input: &InstanceExportZipInput, extra_excludes: &[String]) -> bool {
    let lower = rel.to_ascii_lowercase();
    for always in ALWAYS_EXCLUDED_EXPORT_DIRS {
        if lower == *always || lower.starts_with(&format!("{always}/")) {
            return false;
        }
    }
    for ex in extra_excludes {
        let ex_l = ex.to_ascii_lowercase();
        if lower == ex_l || lower.starts_with(&format!("{ex_l}/")) {
            return false;
        }
    }

    if lower == "mods" || lower.starts_with("mods/") {
        return input.include_mods;
    }
    if lower == "config" || lower.starts_with("config/") {
        return input.include_config;
    }
    if lower == "resourcepacks" || lower.starts_with("resourcepacks/") {
        return input.include_resourcepacks;
    }
    if lower == "shaderpacks" || lower.starts_with("shaderpacks/") {
        return input.include_shaderpacks;
    }
    if lower == "datapacks" || lower.starts_with("datapacks/") {
        return input.include_datapacks;
    }
    if lower == "saves" || lower.starts_with("saves/") {
        return input.include_saves;
    }
    if lower == "screenshots" || lower.starts_with("screenshots/") {
        return input.include_screenshots;
    }
    if lower == "options.txt" {
        return input.include_options_txt;
    }
    if lower == "servers.dat" {
        return input.include_servers_dat;
    }
    if lower == "logs"
        || lower.starts_with("logs/")
        || lower == "crash-reports"
        || lower.starts_with("crash-reports/")
    {
        return input.include_logs;
    }

    // Other custom gameRoot files (e.g. defaultconfigs/, kubejs/, scripts/) are included when config is enabled.
    input.include_config
}

fn collect_dir_files(root: &Path, dir: &Path, out: &mut Vec<String>) -> CoreResult<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in std::fs::read_dir(dir)?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_dir_files(root, &path, out)?;
        } else if path.is_file()
            && let Ok(rel) = path.strip_prefix(root)
        {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}

impl ContentService {
    /// Inspects a `.zip` or `.mrpack` archive, auto-detecting Onyx, Prism/MultiMC, Modrinth, or CurseForge
    /// (including single top-level subfolder wrapping) and validating paths against path traversal.
    pub fn inspect_instance_archive(
        &self,
        archive_path: &str,
    ) -> CoreResult<InstanceArchiveInspectResult> {
        let path = Path::new(archive_path);
        let fallback_name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Imported Instance")
            .to_string();

        let file = File::open(path).map_err(|err| {
            CoreError::validation(
                Some("archivePath".to_string()),
                format!("unable to open archive '{}': {err}", path.display()),
            )
        })?;
        let mut archive = ZipArchive::new(file).map_err(|err| {
            CoreError::validation(
                Some("archivePath".to_string()),
                format!("invalid zip archive: {err}"),
            )
        })?;

        let detected = detect_archive_format(&mut archive)?;

        // Validate every non-dir entry path against path traversal upfront.
        for i in 0..archive.len() {
            let entry = archive.by_index(i).map_err(|err| {
                CoreError::validation(
                    Some("archivePath".to_string()),
                    format!("corrupted zip entry: {err}"),
                )
            })?;
            if entry.is_dir() {
                continue;
            }
            let norm = entry.name().replace('\\', "/");
            if let Some(rel) = norm.strip_prefix(&detected.root_prefix)
                && !rel.is_empty()
            {
                sanitize_mrpack_rel_path(rel)?;
            }
        }

        let root_prefix_opt = if detected.root_prefix.is_empty() {
            None
        } else {
            Some(detected.root_prefix.trim_end_matches('/').to_string())
        };

        match detected.format {
            InstanceArchiveFormat::Modrinth => {
                if !detected.root_prefix.is_empty() {
                    return Err(CoreError::validation(
                        Some("archivePath".to_string()),
                        "Modrinth .mrpack must place modrinth.index.json at the archive root",
                    ));
                }
                let mr = self.mrpack_inspect_file(archive_path)?;
                Ok(InstanceArchiveInspectResult {
                    format: InstanceArchiveFormat::Modrinth,
                    supported: true,
                    unsupported_reason: None,
                    name: mr.name,
                    minecraft_version: mr.minecraft_version,
                    loader: mr.loader,
                    loader_version: mr.loader_version,
                    summary: mr.summary,
                    files_count: detected.files_count,
                    total_uncompressed_bytes: detected.total_uncompressed_bytes,
                    root_prefix: None,
                })
            }
            InstanceArchiveFormat::Onyx => {
                let raw = read_zip_entry_string(
                    &mut archive,
                    &format!("{}instance.json", detected.root_prefix),
                )?
                .ok_or_else(|| {
                    CoreError::validation(
                        Some("instance.json".to_string()),
                        "missing instance.json",
                    )
                })?;
                let manifest: InstanceManifest = serde_json::from_str(&raw).map_err(|err| {
                    CoreError::validation(
                        Some("instance.json".to_string()),
                        format!("invalid Onyx instance.json: {err}"),
                    )
                })?;
                Ok(InstanceArchiveInspectResult {
                    format: InstanceArchiveFormat::Onyx,
                    supported: true,
                    unsupported_reason: None,
                    name: manifest.name,
                    minecraft_version: manifest.minecraft_version,
                    loader: manifest.loader,
                    loader_version: manifest.loader_version,
                    summary: if manifest.notes.trim().is_empty() {
                        None
                    } else {
                        Some(manifest.notes)
                    },
                    files_count: detected.files_count,
                    total_uncompressed_bytes: detected.total_uncompressed_bytes,
                    root_prefix: root_prefix_opt,
                })
            }
            InstanceArchiveFormat::Prism => {
                let meta = parse_prism_metadata(&mut archive, &detected.root_prefix, &fallback_name)?;
                Ok(InstanceArchiveInspectResult {
                    format: InstanceArchiveFormat::Prism,
                    supported: true,
                    unsupported_reason: None,
                    name: meta.name,
                    minecraft_version: meta.minecraft_version,
                    loader: meta.loader,
                    loader_version: meta.loader_version,
                    summary: if meta.notes.trim().is_empty() {
                        None
                    } else {
                        Some(meta.notes)
                    },
                    files_count: detected.files_count,
                    total_uncompressed_bytes: detected.total_uncompressed_bytes,
                    root_prefix: root_prefix_opt,
                })
            }
            InstanceArchiveFormat::Curseforge => {
                let raw = read_zip_entry_string(
                    &mut archive,
                    &format!("{}manifest.json", detected.root_prefix),
                )?
                .ok_or_else(|| {
                    CoreError::validation(
                        Some("manifest.json".to_string()),
                        "missing manifest.json",
                    )
                })?;
                let cf = parse_curseforge_manifest_summary(&raw, &fallback_name)?;
                let has_key = self.has_curseforge_api_key();
                Ok(InstanceArchiveInspectResult {
                    format: InstanceArchiveFormat::Curseforge,
                    supported: has_key,
                    unsupported_reason: if has_key {
                        None
                    } else {
                        Some(
                            "Configure uma chave de API da CurseForge (curseforge_set_api_key ou ONYX_CURSEFORGE_API_KEY) para importar modpacks CurseForge (.zip)."
                                .to_string(),
                        )
                    },
                    name: cf.name,
                    minecraft_version: cf.minecraft_version,
                    loader: cf.loader,
                    loader_version: cf.loader_version,
                    summary: cf.version.map(|v| format!("CurseForge pack v{v}")),
                    files_count: detected.files_count,
                    total_uncompressed_bytes: detected.total_uncompressed_bytes,
                    root_prefix: root_prefix_opt,
                })
            }
        }
    }

    /// Unified instance archive importer: auto-detects Onyx `.zip`, Prism/MultiMC `.zip` (including legacy `.minecraft/`),
    /// or Modrinth `.mrpack` (delegated to `mrpack_import_file`). Performs rollback on error or cancellation.
    pub async fn import_instance_archive<F>(
        &self,
        archive_path: &str,
        input: InstanceImportArchiveInput,
        task_id: &str,
        cancel: &CancellationToken,
        on_progress: F,
    ) -> CoreResult<InstanceImportArchiveResult>
    where
        F: Fn(TaskProgressEvent) + Send + Sync + 'static,
    {
        let inspected = self.inspect_instance_archive(archive_path)?;
        if !inspected.supported {
            return Err(CoreError::validation(
                Some("archivePath".to_string()),
                inspected.unsupported_reason.unwrap_or_else(|| {
                    format!("archive format {:?} is not supported for import", inspected.format)
                }),
            ));
        }

        if inspected.format == InstanceArchiveFormat::Modrinth {
            let mr = self
                .mrpack_import_file(
                    archive_path,
                    MrpackImportInput {
                        name: input.name,
                        group_id: input.group_id,
                        icon_key: input.icon_key,
                        optional_policy: input.mrpack_optional_policy,
                        selected_optional_paths: input.mrpack_selected_optional_paths,
                    },
                    task_id,
                    cancel,
                    on_progress,
                )
                .await?;
            return Ok(InstanceImportArchiveResult {
                format: InstanceArchiveFormat::Modrinth,
                manifest: mr.manifest,
                files_extracted: mr.files_downloaded + mr.overrides_applied,
                blocked_files: Vec::new(),
            });
        }

        if inspected.format == InstanceArchiveFormat::Curseforge {
            let cf = self
                .curseforge_import_modpack(
                    archive_path,
                    CurseforgeImportModpackInput {
                        name: input.name,
                        group_id: input.group_id,
                        icon_key: input.icon_key,
                    },
                    task_id,
                    cancel,
                    on_progress,
                )
                .await?;
            return Ok(InstanceImportArchiveResult {
                format: InstanceArchiveFormat::Curseforge,
                manifest: cf.manifest,
                files_extracted: cf.files_downloaded + cf.overrides_applied,
                blocked_files: cf.blocked_files,
            });
        }

        let path = Path::new(archive_path);
        let file = File::open(path)?;
        let mut archive = ZipArchive::new(file)
            .map_err(|err| CoreError::storage(format!("failed to open archive: {err}")))?;
        let detected = detect_archive_format(&mut archive)?;

        let (default_name, notes, mc_version, loader, loader_version, mut overrides, default_icon) =
            match detected.format {
                InstanceArchiveFormat::Onyx => {
                    let raw = read_zip_entry_string(
                        &mut archive,
                        &format!("{}instance.json", detected.root_prefix),
                    )?
                    .ok_or_else(|| CoreError::validation(None, "missing instance.json"))?;
                    let m: InstanceManifest = serde_json::from_str(&raw)?;
                    let mut ov = m.overrides;
                    ov.java_path = None;
                    ov.account_id = None;
                    (
                        m.name,
                        m.notes,
                        m.minecraft_version,
                        m.loader,
                        m.loader_version,
                        ov,
                        Some(m.icon_key),
                    )
                }
                InstanceArchiveFormat::Prism => {
                    let fallback = path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("Imported Prism Instance");
                    let p = parse_prism_metadata(&mut archive, &detected.root_prefix, fallback)?;
                    (
                        p.name,
                        p.notes,
                        p.minecraft_version,
                        p.loader,
                        p.loader_version,
                        p.overrides,
                        None,
                    )
                }
                _ => unreachable!("handled above"),
            };

        overrides.java_path = None;
        overrides.account_id = None;

        let final_name = input
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&default_name)
            .to_string();

        let created = self.instances.create(CreateInstanceInput {
            name: final_name,
            minecraft_version: mc_version,
            loader,
            loader_version,
            icon_key: input.icon_key.or(default_icon),
            group_id: input.group_id,
            notes: Some(notes),
        })?;
        let instance_id = created.id.clone();
        let game_root = self.paths.instance_game_root(&instance_id);

        let extract_res: CoreResult<(InstanceManifest, u32)> = (|| {
            let total = detected.files_count.max(1) as u64;
            let mut extracted = 0u32;

            on_progress(TaskProgressEvent {
                task_id: task_id.to_string(),
                kind: "instance_import".to_string(),
                step: "extract".to_string(),
                current: 0,
                total,
                bytes_per_sec: None,
                message: "Extraindo arquivos da instancia...".to_string(),
                state: TaskState::Running,
            });

            for i in 0..archive.len() {
                if cancel.is_cancelled() {
                    return Err(CoreError::Cancelled);
                }
                let mut entry = archive.by_index(i).map_err(|err| {
                    CoreError::storage(format!("failed reading archive entry {i}: {err}"))
                })?;
                if entry.is_dir() {
                    continue;
                }
                let norm = entry.name().replace('\\', "/");
                let Some(stripped) = norm.strip_prefix(&detected.root_prefix) else {
                    continue;
                };
                // Normalize both `minecraft/` and legacy `.minecraft/` into `game_root/`.
                let game_rel = if let Some(r) = stripped.strip_prefix("minecraft/") {
                    r
                } else if let Some(r) = stripped.strip_prefix(".minecraft/") {
                    r
                } else {
                    continue;
                };
                if game_rel.is_empty() {
                    continue;
                }
                let clean_rel = sanitize_mrpack_rel_path(game_rel)?;
                let mut buf = Vec::new();
                entry.read_to_end(&mut buf)?;
                write_bytes_atomic(&game_root.join(&clean_rel), &buf)?;
                extracted += 1;
                if extracted.is_multiple_of(10) || extracted as u64 == total {
                    on_progress(TaskProgressEvent {
                        task_id: task_id.to_string(),
                        kind: "instance_import".to_string(),
                        step: "extract".to_string(),
                        current: extracted as u64,
                        total,
                        bytes_per_sec: None,
                        message: format!("Extraidos {extracted} arquivo(s)..."),
                        state: TaskState::Running,
                    });
                }
            }

            let manifest = self.instances.update(
                &instance_id,
                UpdateInstanceInput {
                    overrides: Some(overrides),
                    ..Default::default()
                },
            )?;

            // Sync imported mods into SQLite content_index.
            let _ = self.list_installed_mods(&instance_id);

            Ok((manifest, extracted))
        })();

        match extract_res {
            Ok((manifest, files_extracted)) => {
                let total = detected.files_count.max(1) as u64;
                on_progress(TaskProgressEvent {
                    task_id: task_id.to_string(),
                    kind: "instance_import".to_string(),
                    step: "hydrate".to_string(),
                    current: total,
                    total,
                    bytes_per_sec: None,
                    message: "Identificando mods no Modrinth...".to_string(),
                    state: TaskState::Running,
                });
                let _ = self
                    .hydrate_unlinked_mods_from_modrinth(&instance_id, cancel)
                    .await;
                on_progress(TaskProgressEvent {
                    task_id: task_id.to_string(),
                    kind: "instance_import".to_string(),
                    step: "done".to_string(),
                    current: total,
                    total,
                    bytes_per_sec: None,
                    message: format!("Instancia '{}' importada com sucesso.", manifest.name),
                    state: TaskState::Succeeded,
                });
                Ok(InstanceImportArchiveResult {
                    format: detected.format,
                    manifest,
                    files_extracted,
                    blocked_files: Vec::new(),
                })
            }
            Err(err) => {
                let _ = self.instances.delete(&instance_id, false);
                Err(err)
            }
        }
    }

    /// Exports an Onyx instance to a portable `.zip` archive with selective folder filters
    /// and automatic sanitization of playtime, local `javaPath`, and `accountId`.
    pub fn export_instance_zip<F>(
        &self,
        instance_id: &str,
        input: InstanceExportZipInput,
        task_id: &str,
        cancel: &CancellationToken,
        on_progress: F,
    ) -> CoreResult<InstanceExportZipResult>
    where
        F: Fn(TaskProgressEvent) + Send + Sync + 'static,
    {
        self.ensure_instance_not_running(instance_id, "export instance")?;
        let out_trimmed = input.output_path.trim();
        if out_trimmed.is_empty() {
            return Err(CoreError::validation(
                Some("outputPath".to_string()),
                "outputPath cannot be empty",
            ));
        }

        let manifest = self.instances.get(instance_id)?;
        let sanitized = sanitize_manifest_for_export(&manifest);
        let game_root = self.paths.instance_game_root(instance_id);

        let mut all_files = Vec::new();
        collect_dir_files(&game_root, &game_root, &mut all_files)?;
        all_files.sort();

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
            .filter(|rel| should_include_export_file(rel, &input, &extra_excludes))
            .collect();

        let out_path = PathBuf::from(out_trimmed);
        if let Some(parent) = out_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let tmp_path = crate::storage::atomic::temp_path_for(&out_path);
        let total = (selected.len() + 1) as u64;

        on_progress(TaskProgressEvent {
            task_id: task_id.to_string(),
            kind: "instance_export".to_string(),
            step: "pack".to_string(),
            current: 0,
            total,
            bytes_per_sec: None,
            message: format!("Empacotando {} arquivo(s)...", selected.len()),
            state: TaskState::Running,
        });

        let mut files_packed = 0u32;
        {
            let file = File::create(&tmp_path)?;
            let mut zip = ZipWriter::new(file);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

            let manifest_bytes = serde_json::to_vec_pretty(&sanitized)?;
            zip.start_file("instance.json", opts)
                .map_err(|err| CoreError::storage(format!("zip write error: {err}")))?;
            zip.write_all(&manifest_bytes)?;
            files_packed += 1;

            for rel in &selected {
                if cancel.is_cancelled() {
                    let _ = std::fs::remove_file(&tmp_path);
                    return Err(CoreError::Cancelled);
                }
                let full = game_root.join(rel);
                if !full.is_file() {
                    continue;
                }
                zip.start_file(format!("minecraft/{rel}"), opts)
                    .map_err(|err| CoreError::storage(format!("zip write error: {err}")))?;
                let bytes = std::fs::read(&full)?;
                zip.write_all(&bytes)?;
                files_packed += 1;
                if files_packed.is_multiple_of(10) || files_packed as u64 == total {
                    on_progress(TaskProgressEvent {
                        task_id: task_id.to_string(),
                        kind: "instance_export".to_string(),
                        step: "pack".to_string(),
                        current: files_packed as u64,
                        total,
                        bytes_per_sec: None,
                        message: format!("Empacotados {files_packed}/{total} arquivo(s)..."),
                        state: TaskState::Running,
                    });
                }
            }

            let finished = zip
                .finish()
                .map_err(|err| CoreError::storage(format!("zip finalize error: {err}")))?;
            finished.sync_all()?;
        }

        crate::storage::atomic::rename_with_retry(&tmp_path, &out_path).map_err(|err| {
            let _ = std::fs::remove_file(&tmp_path);
            CoreError::storage(format!(
                "failed to commit exported instance zip '{}': {err}",
                out_path.display()
            ))
        })?;

        let total_size_bytes = std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);

        on_progress(TaskProgressEvent {
            task_id: task_id.to_string(),
            kind: "instance_export".to_string(),
            step: "done".to_string(),
            current: total,
            total,
            bytes_per_sec: None,
            message: format!("Instancia '{}' exportada ({files_packed} arquivos).", manifest.name),
            state: TaskState::Succeeded,
        });

        Ok(InstanceExportZipResult {
            output_path: out_path.to_string_lossy().to_string(),
            files_packed,
            total_size_bytes,
        })
    }
}
