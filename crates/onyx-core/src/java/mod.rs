use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use specta::Type;
use tokio_util::sync::CancellationToken;

use crate::error::{CoreError, CoreResult, JavaErrorKind};
use crate::meta::UID_MOJANG_JAVA;
use crate::net::{ExpectedChecksum, HashAlgorithm, NetClient};
use crate::storage::DataPaths;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum JavaArch {
    X64,
    X86,
    Arm64,
}

impl JavaArch {
    pub fn mojang_bits(self) -> &'static str {
        match self {
            Self::X86 => "32",
            Self::X64 | Self::Arm64 => "64",
        }
    }

    pub fn rule_arch(self) -> &'static str {
        match self {
            Self::X64 => "x64",
            Self::X86 => "x86",
            Self::Arm64 => "arm64",
        }
    }

    pub fn windows_runtime_os(self) -> &'static str {
        match self {
            Self::X64 => "windows-x64",
            Self::X86 => "windows-x86",
            Self::Arm64 => "windows-arm64",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum JavaSource {
    Registry,
    Path,
    Mojang,
    Managed,
    Custom,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct JavaInstallation {
    pub path: String,
    pub version: String,
    pub major: u32,
    pub vendor: String,
    pub arch: JavaArch,
    pub source: JavaSource,
    pub is_valid: bool,
}

/// Parses Java version strings (`"1.8.0_402"` -> `8`, `"21.0.2"` -> `21`, `"17"` -> `17`).
pub fn parse_java_major(version: &str) -> Option<u32> {
    let cleaned = version.trim().trim_matches('"');
    let parts: Vec<&str> = cleaned.split(['.', '_', '-', '+']).collect();
    let first: u32 = parts.first()?.parse().ok()?;
    if first == 1 {
        parts.get(1)?.parse().ok()
    } else {
        Some(first)
    }
}

pub fn parse_java_arch(raw: &str) -> JavaArch {
    match raw.trim().trim_matches('"').to_ascii_lowercase().as_str() {
        "aarch64" | "arm64" => JavaArch::Arm64,
        "x86" | "i386" | "i486" | "i586" | "i686" => JavaArch::X86,
        _ => JavaArch::X64,
    }
}

/// Fast-path inspection via `<jdkRoot>/release` file without spawning a subprocess.
pub fn inspect_release_file(java_bin: &Path, source: JavaSource) -> Option<JavaInstallation> {
    let bin_dir = java_bin.parent()?;
    let jdk_root = bin_dir.parent()?;
    let release_path = jdk_root.join("release");
    let content = std::fs::read_to_string(&release_path).ok()?;

    let mut version = None;
    let mut vendor = None;
    let mut arch = None;

    for line in content.lines() {
        if let Some((k, v)) = line.split_once('=') {
            let val = v.trim().trim_matches('"').to_string();
            match k.trim() {
                "JAVA_VERSION" => version = Some(val),
                "IMPLEMENTOR" => vendor = Some(val),
                "OS_ARCH" => arch = Some(parse_java_arch(&val)),
                _ => {}
            }
        }
    }

    let version = version?;
    let major = parse_java_major(&version)?;
    Some(JavaInstallation {
        path: java_bin.to_string_lossy().to_string(),
        version,
        major,
        vendor: vendor.unwrap_or_else(|| "Unknown".to_string()),
        arch: arch.unwrap_or(JavaArch::X64),
        source,
        is_valid: true,
    })
}

/// Validates a Java binary, using `<jdkRoot>/release` fast-path and falling back to
/// `javaw -XshowSettings:properties -version` with clean environment and 15s timeout.
pub async fn validate_java_path(path: &Path, source: JavaSource) -> CoreResult<JavaInstallation> {
    if !path.is_file() {
        return Err(CoreError::Java {
            kind: JavaErrorKind::InvalidBinary,
            message: format!("Java executable not found at {}", path.display()),
        });
    }

    if let Some(fast) = inspect_release_file(path, source) {
        return Ok(fast);
    }

    let mut cmd = tokio::process::Command::new(path);
    cmd.args(["-XshowSettings:properties", "-version"]);
    for var in [
        "JAVA_ARGS",
        "CLASSPATH",
        "CONFIGPATH",
        "JAVA_HOME",
        "JRE_HOME",
        "_JAVA_OPTIONS",
        "JAVA_OPTIONS",
        "JAVA_TOOL_OPTIONS",
    ] {
        cmd.env_remove(var);
    }

    let output = tokio::time::timeout(Duration::from_secs(15), cmd.output())
        .await
        .map_err(|_| CoreError::Java {
            kind: JavaErrorKind::ValidationTimeout,
            message: format!("timed out validating Java binary {}", path.display()),
        })?
        .map_err(|err| CoreError::Java {
            kind: JavaErrorKind::InvalidBinary,
            message: format!("failed to execute {}: {err}", path.display()),
        })?;

    let stderr = String::from_utf8_lossy(&output.stderr);
    let mut version = None;
    let mut vendor = None;
    let mut arch = None;

    for line in stderr.lines() {
        let trimmed = line.trim();
        if let Some((k, v)) = trimmed.split_once('=') {
            match k.trim() {
                "java.version" => version = Some(v.trim().to_string()),
                "java.vendor" => vendor = Some(v.trim().to_string()),
                "os.arch" => arch = Some(parse_java_arch(v)),
                _ => {}
            }
        }
    }

    let version = version.ok_or_else(|| CoreError::Java {
        kind: JavaErrorKind::InvalidBinary,
        message: format!("unable to parse java.version from {}", path.display()),
    })?;
    let major = parse_java_major(&version).ok_or_else(|| CoreError::Java {
        kind: JavaErrorKind::InvalidBinary,
        message: format!("unable to parse major Java version from '{version}'"),
    })?;

    Ok(JavaInstallation {
        path: path.to_string_lossy().to_string(),
        version,
        major,
        vendor: vendor.unwrap_or_else(|| "Unknown".to_string()),
        arch: arch.unwrap_or(JavaArch::X64),
        source,
        is_valid: true,
    })
}

pub async fn detect_all_java(paths: &DataPaths) -> Vec<JavaInstallation> {
    let candidates = collect_java_candidates(paths);
    let mut seen = HashSet::new();
    let mut results = Vec::new();

    for (candidate, source) in candidates {
        let canonical = std::fs::canonicalize(&candidate).unwrap_or(candidate);
        let key = canonical.to_string_lossy().to_ascii_lowercase();
        if !seen.insert(key) {
            continue;
        }
        if let Ok(inst) = validate_java_path(&canonical, source).await {
            results.push(inst);
        }
    }

    // Prefer 64-bit, then higher major version.
    results.sort_by(|a, b| {
        let a_64 = a.arch != JavaArch::X86;
        let b_64 = b.arch != JavaArch::X86;
        b_64.cmp(&a_64).then_with(|| b.major.cmp(&a.major))
    });
    results
}

pub fn select_compatible_java(
    installations: &[JavaInstallation],
    required_majors: &[u32],
    pinned_by_major: &HashMap<u32, String>,
    preferred_path: Option<&str>,
) -> Option<JavaInstallation> {
    if let Some(pref) = preferred_path
        && let Some(found) = installations
            .iter()
            .find(|j| j.path.eq_ignore_ascii_case(pref) && j.is_valid)
        && (required_majors.is_empty() || required_majors.contains(&found.major))
    {
        return Some(found.clone());
    }

    for major in required_majors {
        if let Some(pinned) = pinned_by_major.get(major)
            && let Some(found) = installations
                .iter()
                .find(|j| j.path.eq_ignore_ascii_case(pinned) && j.is_valid)
        {
            return Some(found.clone());
        }
    }

    if required_majors.is_empty() {
        return installations.first().cloned();
    }

    installations
        .iter()
        .find(|j| j.is_valid && required_majors.contains(&j.major))
        .cloned()
}

pub async fn install_managed_runtime<F>(
    major: u32,
    net: &NetClient,
    paths: &DataPaths,
    meta_base_url: &str,
    mut on_progress: F,
    cancel: &CancellationToken,
) -> CoreResult<JavaInstallation>
where
    F: FnMut(u64, u64, &str) + Send,
{
    #[derive(Deserialize)]
    struct JavaMetaVersion {
        #[serde(default)]
        runtimes: Vec<JavaRuntimeEntry>,
    }
    #[derive(Deserialize)]
    struct JavaRuntimeEntry {
        name: String,
        #[serde(rename = "runtimeOS")]
        runtime_os: String,
        #[serde(rename = "downloadType")]
        download_type: String,
        url: String,
        #[serde(default)]
        checksum: Option<JavaChecksum>,
        version: JavaRuntimeVersion,
    }
    #[derive(Deserialize)]
    struct JavaChecksum {
        #[serde(rename = "type")]
        algo: String,
        hash: String,
    }
    #[derive(Deserialize)]
    struct JavaRuntimeVersion {
        major: u32,
    }

    let host_arch = if cfg!(target_arch = "aarch64") {
        JavaArch::Arm64
    } else if cfg!(target_arch = "x86") {
        JavaArch::X86
    } else {
        JavaArch::X64
    };
    let runtime_os = host_arch.windows_runtime_os();

    let pkg_url = format!("{}/{UID_MOJANG_JAVA}/index.json", meta_base_url.trim_end_matches('/'));
    let pkg: crate::meta::PackageIndex = net.get_json(&pkg_url, cancel).await?;

    let mut chosen: Option<JavaRuntimeEntry> = None;
    for ver in pkg.versions {
        let ver_url = format!(
            "{}/{UID_MOJANG_JAVA}/{}.json",
            meta_base_url.trim_end_matches('/'),
            ver.version
        );
        let details: JavaMetaVersion = match net.get_json(&ver_url, cancel).await {
            Ok(d) => d,
            Err(_) => continue,
        };
        if let Some(rt) = details
            .runtimes
            .into_iter()
            .find(|r| r.runtime_os == runtime_os && r.version.major == major)
        {
            chosen = Some(rt);
            break;
        }
    }

    let runtime = chosen.ok_or_else(|| CoreError::Java {
        kind: JavaErrorKind::NotFound,
        message: format!("no managed Java {major} runtime found for {runtime_os}"),
    })?;

    let target_dir = paths.java_dir().join(&runtime.name);
    let javaw_path = target_dir.join("bin").join("javaw.exe");
    if javaw_path.is_file()
        && let Ok(existing) = validate_java_path(&javaw_path, JavaSource::Managed).await
    {
        return Ok(existing);
    }

    let install_res: CoreResult<()> = async {
        std::fs::create_dir_all(&target_dir)?;
        if runtime.download_type == "archive" {
            let archive_path = paths.java_dir().join(format!("{}.zip", runtime.name));
            let expected = runtime.checksum.as_ref().and_then(|c| {
                let algo = match c.algo.as_str() {
                    "sha1" => HashAlgorithm::Sha1,
                    "sha256" => HashAlgorithm::Sha256,
                    "sha512" => HashAlgorithm::Sha512,
                    _ => return None,
                };
                Some(ExpectedChecksum {
                    algorithm: algo,
                    hex_digest: c.hash.clone(),
                })
            });
            on_progress(0, 100, "Downloading Java runtime archive");
            net.download_cached(
                &runtime.url,
                &archive_path,
                expected.as_ref(),
                false,
                false,
                cancel,
                None,
            )
            .await?;
            on_progress(70, 100, "Extracting Java runtime");
            extract_zip_strip_root(&archive_path, &target_dir)?;
            let _ = std::fs::remove_file(&archive_path);
            on_progress(100, 100, "Java runtime installed");
        } else {
            #[derive(Deserialize)]
            struct MojangManifest {
                files: HashMap<String, MojangManifestFile>,
            }
            #[derive(Deserialize)]
            struct MojangManifestFile {
                #[serde(rename = "type")]
                kind: String,
                #[serde(default)]
                downloads: Option<MojangManifestDownloads>,
            }
            #[derive(Deserialize)]
            struct MojangManifestDownloads {
                raw: Option<MojangRawDownload>,
            }
            #[derive(Deserialize)]
            struct MojangRawDownload {
                url: String,
                sha1: String,
            }

            let manifest: MojangManifest = net.get_json(&runtime.url, cancel).await?;
            let total = manifest.files.len() as u64;
            let mut done = 0u64;
            for (rel_path, entry) in manifest.files {
                if cancel.is_cancelled() {
                    return Err(CoreError::Cancelled);
                }
                let dest = safe_join(&target_dir, &rel_path)?;
                if entry.kind == "directory" {
                    std::fs::create_dir_all(&dest)?;
                } else if entry.kind == "file"
                    && let Some(raw) = entry.downloads.and_then(|d| d.raw)
                {
                    let check = ExpectedChecksum {
                        algorithm: HashAlgorithm::Sha1,
                        hex_digest: raw.sha1,
                    };
                    net.download_cached(&raw.url, &dest, Some(&check), true, false, cancel, None)
                        .await?;
                }
                done += 1;
                on_progress(done, total.max(1), "Downloading Java runtime files");
            }
        }
        Ok(())
    }
    .await;

    if let Err(err) = install_res {
        let _ = std::fs::remove_dir_all(&target_dir);
        return Err(err);
    }

    validate_java_path(&javaw_path, JavaSource::Managed).await
}

fn safe_join(root: &Path, rel: &str) -> CoreResult<PathBuf> {
    let mut out = root.to_path_buf();
    for comp in Path::new(rel).components() {
        match comp {
            std::path::Component::Normal(seg) => out.push(seg),
            std::path::Component::CurDir => {}
            _ => {
                return Err(CoreError::validation(
                    Some("path".to_string()),
                    format!("unsafe path traversal in runtime manifest: {rel}"),
                ));
            }
        }
    }
    Ok(out)
}

fn extract_zip_strip_root(archive_path: &Path, target_dir: &Path) -> CoreResult<()> {
    let file = std::fs::File::open(archive_path)?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|err| CoreError::storage(format!("failed to open Java zip: {err}")))?;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|err| CoreError::storage(format!("zip read error: {err}")))?;
        let name = entry.name().to_string();
        let stripped = match name.split_once('/') {
            Some((_, rest)) if !rest.is_empty() => rest,
            _ => continue,
        };
        let dest = safe_join(target_dir, stripped)?;
        if entry.is_dir() {
            std::fs::create_dir_all(&dest)?;
        } else {
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut out = std::fs::File::create(&dest)?;
            let mut buf = Vec::new();
            entry.read_to_end(&mut buf)?;
            std::io::Write::write_all(&mut out, &buf)?;
        }
    }
    Ok(())
}

fn collect_java_candidates(paths: &DataPaths) -> Vec<(PathBuf, JavaSource)> {
    let mut out = Vec::new();

    // 1. Managed runtimes under <dataDir>/java/
    if let Ok(entries) = std::fs::read_dir(paths.java_dir()) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                for rel in ["bin/javaw.exe", "jre/bin/javaw.exe", "javaw.exe"] {
                    let cand = p.join(rel);
                    if cand.is_file() {
                        out.push((cand, JavaSource::Managed));
                    }
                }
            }
        }
    }

    // 2. Windows Registry + well-known Windows directories
    #[cfg(windows)]
    {
        collect_windows_registry_javas(&mut out);

        for base in [
            r"C:\Program Files\Java",
            r"C:\Program Files\Eclipse Adoptium",
            r"C:\Program Files\Microsoft",
            r"C:\Program Files\Zulu",
            r"C:\Program Files (x86)\Java",
        ] {
            if let Ok(entries) = std::fs::read_dir(base) {
                for entry in entries.flatten() {
                    let cand = entry.path().join("bin").join("javaw.exe");
                    if cand.is_file() {
                        out.push((cand, JavaSource::Registry));
                    }
                }
            }
        }

        // Mojang official launcher runtimes
        if let Some(appdata) = dirs::config_dir() {
            collect_mojang_runtimes(&appdata.join(".minecraft").join("runtime"), &mut out);
        }
        if let Some(local_appdata) = dirs::data_local_dir() {
            let store_runtime = local_appdata
                .join("Packages")
                .join("Microsoft.4297127D64EC6_8wekyb3d8bbwe")
                .join("LocalCache")
                .join("Local")
                .join("runtime");
            collect_mojang_runtimes(&store_runtime, &mut out);
        }
    }

    // 3. PATH entries
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let cand = dir.join("javaw.exe");
            if cand.is_file() {
                out.push((cand, JavaSource::Path));
            }
        }
    }

    // 4. ONYX_JAVA_PATHS override
    if let Ok(custom_var) = std::env::var("ONYX_JAVA_PATHS") {
        for entry in std::env::split_paths(&custom_var) {
            if entry.is_file() {
                out.push((entry, JavaSource::Custom));
            }
        }
    }

    out
}

#[cfg(windows)]
fn collect_mojang_runtimes(runtime_root: &Path, out: &mut Vec<(PathBuf, JavaSource)>) {
    let Ok(entries) = std::fs::read_dir(runtime_root) else {
        return;
    };
    for rt in entries.flatten() {
        let rt_path = rt.path();
        if !rt_path.is_dir() {
            continue;
        }
        if let Ok(platforms) = std::fs::read_dir(&rt_path) {
            for plat in platforms.flatten() {
                let cand = plat
                    .path()
                    .join(rt.file_name())
                    .join("bin")
                    .join("javaw.exe");
                if cand.is_file() {
                    out.push((cand, JavaSource::Mojang));
                }
            }
        }
    }
}

#[cfg(windows)]
fn collect_windows_registry_javas(out: &mut Vec<(PathBuf, JavaSource)>) {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY};

    let roots = [
        (HKEY_LOCAL_MACHINE, KEY_READ | KEY_WOW64_64KEY),
        (HKEY_CURRENT_USER, KEY_READ | KEY_WOW64_64KEY),
        (HKEY_LOCAL_MACHINE, KEY_READ | KEY_WOW64_32KEY),
        (HKEY_CURRENT_USER, KEY_READ | KEY_WOW64_32KEY),
    ];

    let simple_keys = [
        (r"SOFTWARE\JavaSoft\Java Runtime Environment", "JavaHome"),
        (r"SOFTWARE\JavaSoft\Java Development Kit", "JavaHome"),
        (r"SOFTWARE\JavaSoft\JRE", "JavaHome"),
        (r"SOFTWARE\JavaSoft\JDK", "JavaHome"),
        (r"SOFTWARE\Azul Systems\Zulu", "InstallationPath"),
        (r"SOFTWARE\BellSoft\Liberica", "InstallationPath"),
    ];

    let msi_vendors = [
        (r"SOFTWARE\Eclipse Adoptium\JDK", r"hotspot\MSI", "Path"),
        (r"SOFTWARE\Eclipse Adoptium\JRE", r"hotspot\MSI", "Path"),
        (r"SOFTWARE\Microsoft\JDK", r"hotspot\MSI", "Path"),
        (r"SOFTWARE\AdoptOpenJDK\JDK", r"hotspot\MSI", "Path"),
        (r"SOFTWARE\Semeru\JDK", r"openj9\MSI", "Path"),
    ];

    for (hkey, flags) in roots {
        let root = RegKey::predef(hkey);
        for (subkey, value_name) in simple_keys {
            if let Ok(key) = root.open_subkey_with_flags(subkey, flags) {
                for ver_name in key.enum_keys().flatten() {
                    if let Ok(ver_key) = key.open_subkey_with_flags(&ver_name, flags)
                        && let Ok(home) = ver_key.get_value::<String, _>(value_name)
                    {
                        let cand = PathBuf::from(home).join("bin").join("javaw.exe");
                        if cand.is_file() {
                            out.push((cand, JavaSource::Registry));
                        }
                    }
                }
            }
        }
        for (subkey, leaf, value_name) in msi_vendors {
            if let Ok(key) = root.open_subkey_with_flags(subkey, flags) {
                for ver_name in key.enum_keys().flatten() {
                    if let Ok(ver_key) = key.open_subkey_with_flags(format!(r"{ver_name}\{leaf}"), flags)
                        && let Ok(home) = ver_key.get_value::<String, _>(value_name)
                    {
                        let cand = PathBuf::from(home).join("bin").join("javaw.exe");
                        if cand.is_file() {
                            out.push((cand, JavaSource::Registry));
                        }
                    }
                }
            }
        }
    }
}
