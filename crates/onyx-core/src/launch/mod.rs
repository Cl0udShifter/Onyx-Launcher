pub mod logs;

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use specta::Type;
use tokio_util::sync::CancellationToken;
use ulid::Ulid;

use crate::auth::{AuthService, AuthSession};
use crate::error::{CoreError, CoreResult, JavaErrorKind};
use crate::instance::{InstanceManifest, InstanceRunState, InstanceService};
use crate::java::{
    JavaInstallation, JavaSource, detect_all_java, install_managed_runtime, select_compatible_java,
    validate_java_path,
};
use crate::meta::{
    GradleSpecifier, Library, MOJANG_ASSETS_URL, MOJANG_LIBRARIES_URL, MetaService, VersionFile,
    library_allowed_on_windows,
};
use crate::net::{ExpectedChecksum, HashAlgorithm, NetClient};
use crate::storage::{
    DataPaths, Database, GlobalSettings, PlaytimeSessionRecord, ProxyKind, write_json_atomic,
};

pub use logs::{LogEntry, LogLevel, LogRingBuffer, LogSanitizer, StreamLogParser, anonymize_log_text};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum LaunchMode {
    Normal,
    Offline,
    Demo,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LaunchRequest {
    pub instance_id: String,
    pub account_id: Option<String>,
    pub mode: LaunchMode,
    pub quick_play_server: Option<String>,
    pub quick_play_world: Option<String>,
    #[serde(default)]
    pub ignore_low_mem_warning: Option<bool>,
    #[serde(default)]
    pub enforce_low_mem_check: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SystemMemoryCheck {
    pub configured_min_mb: u32,
    pub configured_max_mb: u32,
    #[specta(type = f64)]
    pub available_system_mb: u64,
    #[specta(type = f64)]
    pub total_system_mb: u64,
    pub warning_enabled: bool,
    pub low_memory: bool,
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CrashReportSummary {
    pub exit_code: Option<i32>,
    pub latest_crash_report_path: Option<String>,
    pub summary_line: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InstanceStateChangedEvent {
    pub instance_id: String,
    pub state: InstanceRunState,
    pub crash: Option<CrashReportSummary>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum TaskState {
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TaskProgressEvent {
    pub task_id: String,
    pub kind: String,
    pub step: String,
    #[specta(type = f64)]
    pub current: u64,
    #[specta(type = f64)]
    pub total: u64,
    #[specta(type = Option<f64>)]
    pub bytes_per_sec: Option<u64>,
    pub message: String,
    pub state: TaskState,
}

pub trait LaunchObserver: Send + Sync {
    fn on_progress(&self, event: TaskProgressEvent);
    fn on_logs(&self, entries: Vec<LogEntry>);
    fn on_state_changed(&self, event: InstanceStateChangedEvent);
}

#[derive(Debug, Clone)]
pub struct ResolvedLaunchProfile {
    pub main_class: String,
    pub minecraft_arguments: String,
    pub addn_jvm_args: Vec<String>,
    pub tweakers: Vec<String>,
    pub traits: HashSet<String>,
    pub compatible_java_majors: Vec<u32>,
    pub main_jar: Option<Library>,
    pub libraries: Vec<Library>,
    pub maven_files: Vec<Library>,
    pub asset_index: Option<crate::meta::AssetIndexRef>,
    pub version_type: String,
}

/// Validates user-supplied JVM args, rejecting manual memory/version flags per spec.
pub fn validate_custom_jvm_args(args: &[String]) -> CoreResult<()> {
    let forbidden = [
        "-Xms",
        "-Xmx",
        "-XX:PermSize=",
        "-XX:MaxHeapSize",
        "-XX:InitialHeapSize",
        "-version:",
    ];
    for arg in args {
        for prefix in forbidden {
            if arg.starts_with(prefix) {
                return Err(CoreError::validation(
                    Some("jvmArgs".to_string()),
                    format!("JVM argument '{arg}' is managed automatically by memory settings"),
                ));
            }
        }
    }
    Ok(())
}

/// Merges ordered `VersionFile`s into a single `ResolvedLaunchProfile`.
pub fn merge_version_files(files: &[VersionFile]) -> CoreResult<ResolvedLaunchProfile> {
    let mut main_class = None;
    let mut minecraft_arguments = None;
    let mut addn_jvm_args = Vec::new();
    let mut tweakers = Vec::new();
    let mut tweaker_set = HashSet::new();
    let mut traits = HashSet::new();
    let mut compatible_java_majors = Vec::new();
    let mut main_jar = None;
    let mut libs_by_key: HashMap<String, Vec<Library>> = HashMap::new();
    let mut lib_order: Vec<String> = Vec::new();
    let mut maven_files = Vec::new();
    let mut asset_index = None;
    let mut version_type = "release".to_string();

    for vf in files {
        if let Some(mc) = vf.main_class.as_deref().filter(|s| !s.is_empty()) {
            main_class = Some(mc.to_string());
        }
        if let Some(args) = vf.minecraft_arguments.as_deref().filter(|s| !s.is_empty()) {
            minecraft_arguments = Some(args.to_string());
        }
        if !vf.compatible_java_majors.is_empty() {
            compatible_java_majors = vf.compatible_java_majors.clone();
        }
        if vf.main_jar.is_some() {
            main_jar = vf.main_jar.clone();
        }
        if vf.asset_index.is_some() {
            asset_index = vf.asset_index.clone();
        }
        if vf.uid == crate::meta::UID_MINECRAFT && !vf.release_type.is_empty() {
            version_type = vf.release_type.clone();
        }

        addn_jvm_args.extend(vf.addn_jvm_args.iter().cloned());
        for tw in &vf.addn_tweakers {
            if tweaker_set.insert(tw.clone()) {
                tweakers.push(tw.clone());
            }
        }
        traits.extend(vf.addn_traits.iter().cloned());

        // Deduplicate by group:artifact[:classifier] across components while preserving
        // multiple platform-specific entries within the same component (e.g. Windows vs
        // macOS JNA in MC 1.20.1+) so `prepare_libraries` selects by target OS/arch.
        let mut component_keys = HashSet::new();
        for lib in &vf.libraries {
            let key = GradleSpecifier::parse(&lib.name)
                .map(|g| g.dedup_key())
                .unwrap_or_else(|_| lib.name.clone());
            if component_keys.insert(key.clone()) {
                if let Some(slot) = libs_by_key.get_mut(&key) {
                    slot.clear();
                } else {
                    lib_order.push(key.clone());
                    libs_by_key.insert(key.clone(), Vec::new());
                }
            }
            if let Some(slot) = libs_by_key.get_mut(&key) {
                slot.push(lib.clone());
            }
        }
        // mavenFiles are NEVER deduplicated per Prism spec.
        maven_files.extend(vf.maven_files.iter().cloned());
    }

    let libraries = lib_order
        .into_iter()
        .filter_map(|k| libs_by_key.remove(&k))
        .flatten()
        .collect();

    Ok(ResolvedLaunchProfile {
        main_class: main_class.ok_or_else(|| CoreError::Launch {
            step: "resolve_profile".to_string(),
            exit_code: None,
            message: "no mainClass defined in resolved components".to_string(),
        })?,
        minecraft_arguments: minecraft_arguments.unwrap_or_default(),
        addn_jvm_args,
        tweakers,
        traits,
        compatible_java_majors,
        main_jar,
        libraries,
        maven_files,
        asset_index,
        version_type,
    })
}

pub struct JvmBuildContext<'a> {
    pub instance: &'a InstanceManifest,
    pub settings: &'a GlobalSettings,
    pub profile: &'a ResolvedLaunchProfile,
    pub java: &'a JavaInstallation,
    pub session: &'a AuthSession,
    pub request: &'a LaunchRequest,
    pub game_root: &'a Path,
    pub natives_dir: &'a Path,
    pub libraries_dir: &'a Path,
    pub assets_root: &'a Path,
    pub game_assets_dir: &'a Path,
    pub classpath_entries: &'a [PathBuf],
}

/// Builds the full argument vector passed directly to `javaw.exe` (no `NewLaunch.jar`).
pub fn build_jvm_args(ctx: &JvmBuildContext<'_>) -> CoreResult<Vec<String>> {
    let custom_jvm = ctx.instance.effective_jvm_args(ctx.settings);
    validate_custom_jvm_args(&custom_jvm)?;

    let mem = ctx.instance.effective_memory(ctx.settings);
    let (min_mb, max_mb) = if mem.min_mb <= mem.max_mb {
        (mem.min_mb, mem.max_mb)
    } else {
        (mem.max_mb, mem.min_mb)
    };
    let win = ctx.instance.effective_window(ctx.settings);
    let asset_index_id = ctx
        .profile
        .asset_index
        .as_ref()
        .map(|a| a.id.as_str())
        .unwrap_or("legacy");

    let tokens: HashMap<&str, String> = HashMap::from([
        (
            "${library_directory}",
            ctx.libraries_dir.to_string_lossy().to_string(),
        ),
        ("${classpath_separator}", ";".to_string()),
        ("${version_name}", ctx.instance.minecraft_version.clone()),
        ("${version_type}", ctx.profile.version_type.clone()),
        ("${profile_name}", ctx.instance.name.clone()),
        (
            "${game_directory}",
            ctx.game_root.to_string_lossy().to_string(),
        ),
        (
            "${assets_root}",
            ctx.assets_root.to_string_lossy().to_string(),
        ),
        ("${assets_index_name}", asset_index_id.to_string()),
        (
            "${game_assets}",
            ctx.game_assets_dir.to_string_lossy().to_string(),
        ),
        ("${auth_player_name}", ctx.session.player_name.clone()),
        ("${auth_uuid}", ctx.session.uuid.clone()),
        ("${auth_access_token}", ctx.session.access_token.clone()),
        ("${auth_session}", ctx.session.session.clone()),
        ("${user_type}", ctx.session.user_type.clone()),
        ("${user_properties}", "{}".to_string()),
    ]);

    let expand = |raw: &str| -> String {
        let mut s = raw.to_string();
        for (k, v) in &tokens {
            if s.contains(k) {
                s = s.replace(k, v);
            }
        }
        s
    };

    let mut args = Vec::new();
    args.push("-Duser.language=en".to_string());
    args.push("-Dminecraft.launcher.brand=Onyx".to_string());
    args.push(format!(
        "-Dminecraft.launcher.version={}",
        env!("CARGO_PKG_VERSION")
    ));
    args.extend(custom_jvm);
    for a in &ctx.profile.addn_jvm_args {
        args.push(expand(a));
    }

    // Windows Intel driver workaround (MCL-767)
    args.push(
        "-XX:HeapDumpPath=MojangTricksIntelDriversForPerformance_javaw.exe_minecraft.exe.heapdump"
            .to_string(),
    );

    // Optional JVM proxy passthrough
    if ctx.settings.proxy.pass_to_jvm
        && let (Some(host), Some(port)) = (&ctx.settings.proxy.host, ctx.settings.proxy.port)
    {
        match ctx.settings.proxy.kind {
            ProxyKind::Http => {
                args.push(format!("-Dhttp.proxyHost={host}"));
                args.push(format!("-Dhttp.proxyPort={port}"));
                args.push(format!("-Dhttps.proxyHost={host}"));
                args.push(format!("-Dhttps.proxyPort={port}"));
            }
            ProxyKind::Socks5 => {
                args.push(format!("-DsocksProxyHost={host}"));
                args.push(format!("-DsocksProxyPort={port}"));
            }
            _ => {}
        }
    }

    args.push(format!("-Xms{min_mb}m"));
    args.push(format!("-Xmx{max_mb}m"));

    if ctx.java.major >= 9 && ctx.profile.traits.contains("legacyServices") {
        args.push("--add-opens".to_string());
        args.push("java.base/java.net=ALL-UNNAMED".to_string());
    }

    let natives_str = windows_safe_path(ctx.natives_dir, ctx.java.major < 9);
    args.push(format!("-Djava.library.path={natives_str}"));

    let cp = ctx
        .classpath_entries
        .iter()
        .map(|p| windows_safe_path(p, ctx.java.major < 9))
        .collect::<Vec<_>>()
        .join(";");
    args.push("-cp".to_string());
    args.push(cp);

    args.push(ctx.profile.main_class.clone());

    for token in ctx.profile.minecraft_arguments.split_whitespace() {
        args.push(expand(token));
    }

    for tw in &ctx.profile.tweakers {
        args.push("--tweakClass".to_string());
        args.push(tw.clone());
    }

    if !win.maximized {
        args.push("--width".to_string());
        args.push(win.width.to_string());
        args.push("--height".to_string());
        args.push(win.height.to_string());
    }

    if ctx.request.mode == LaunchMode::Demo {
        args.push("--demo".to_string());
    }

    if let Some(server) = ctx.request.quick_play_server.as_deref()
        && !server.trim().is_empty()
    {
        if ctx.profile.traits.contains("feature:is_quick_play_multiplayer") {
            args.push("--quickPlayMultiplayer".to_string());
            args.push(server.trim().to_string());
        } else {
            let (host, port) = server
                .trim()
                .rsplit_once(':')
                .unwrap_or((server.trim(), "25565"));
            args.push("--server".to_string());
            args.push(host.to_string());
            args.push("--port".to_string());
            args.push(port.to_string());
        }
    }

    if let Some(world) = ctx.request.quick_play_world.as_deref()
        && !world.trim().is_empty()
        && ctx.profile.traits.contains("feature:is_quick_play_singleplayer")
    {
        args.push("--quickPlaySingleplayer".to_string());
        args.push(world.trim().to_string());
    }

    Ok(args)
}

/// Converts a Windows path to 8.3 short path when required (Java 8 or non-ASCII paths).
pub fn windows_safe_path(path: &Path, prefer_short: bool) -> String {
    let raw = path.to_string_lossy().to_string();
    if !prefer_short && raw.is_ascii() {
        return raw;
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::{OsStrExt, OsStringExt};
        use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;

        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let len = unsafe { GetShortPathNameW(wide.as_ptr(), std::ptr::null_mut(), 0) };
        if len > 0 {
            let mut buf = vec![0u16; len as usize];
            let written = unsafe { GetShortPathNameW(wide.as_ptr(), buf.as_mut_ptr(), len) };
            if written > 0 && (written as usize) < buf.len() {
                let os = std::ffi::OsString::from_wide(&buf[..written as usize]);
                return os.to_string_lossy().to_string();
            }
        }
    }
    raw
}

/// Writes JVM arguments into a Java 9+ `@argfile` if total command length exceeds 16 KB.
pub fn maybe_write_argfile(
    args: &[String],
    java_major: u32,
    argfile_path: &Path,
) -> CoreResult<(Vec<String>, Option<PathBuf>)> {
    let total_len: usize = args.iter().map(|a| a.len() + 3).sum();
    if java_major < 9 || total_len < 16_000 {
        return Ok((args.to_vec(), None));
    }

    let mut content = String::new();
    for arg in args {
        let escaped = arg.replace('\\', "\\\\").replace('"', "\\\"");
        content.push('"');
        content.push_str(&escaped);
        content.push_str("\"\n");
    }
    crate::storage::write_bytes_atomic(argfile_path, content.as_bytes())?;
    Ok((
        vec![format!("@{}", argfile_path.to_string_lossy())],
        Some(argfile_path.to_path_buf()),
    ))
}

/// Extracts native JARs into `natives_dir`, always skipping `META-INF/` and `extract.exclude`.
pub fn extract_natives_jar(
    jar_path: &Path,
    natives_dir: &Path,
    exclude_prefixes: &[String],
) -> CoreResult<()> {
    std::fs::create_dir_all(natives_dir)?;
    let file = std::fs::File::open(jar_path)?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|err| CoreError::storage(format!("failed to read natives jar: {err}")))?;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|err| CoreError::storage(format!("zip entry error: {err}")))?;
        let name = entry.name().to_string();
        if entry.is_dir()
            || name.starts_with("META-INF/")
            || exclude_prefixes.iter().any(|p| name.starts_with(p.as_str()))
        {
            continue;
        }
        let mut dest = natives_dir.to_path_buf();
        let mut safe = true;
        for comp in Path::new(&name).components() {
            match comp {
                std::path::Component::Normal(s) => dest.push(s),
                std::path::Component::CurDir => {}
                _ => {
                    safe = false;
                    break;
                }
            }
        }
        if !safe {
            continue;
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf)?;
        std::fs::write(&dest, &buf)?;
    }
    Ok(())
}

const RUNNING_SESSION_FILE: &str = "running-session.json";
const SESSION_CONSOLE_LOG_FILE: &str = "session-console.log";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedRunningSession {
    pub instance_id: String,
    pub pid: u32,
    pub process_creation_time: Option<u64>,
    pub started_at: i64,
    pub natives_dir: String,
    pub argfile_path: String,
    pub log_file_path: String,
}

#[cfg(windows)]
fn query_process_creation_time(pid: u32) -> Option<u64> {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut creation = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut exit = creation;
        let mut kernel = creation;
        let mut user = creation;
        let ok = GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user);
        CloseHandle(handle);
        if ok != 0 {
            Some(((creation.dwHighDateTime as u64) << 32) | (creation.dwLowDateTime as u64))
        } else {
            None
        }
    }
}

#[cfg(not(windows))]
fn query_process_creation_time(_pid: u32) -> Option<u64> {
    None
}

#[cfg(windows)]
fn is_process_alive(pid: u32, expected_creation_time: Option<u64>) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    const STILL_ACTIVE: u32 = 259;

    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return false;
        }
        let mut exit_code: u32 = 0;
        let ok = GetExitCodeProcess(handle, &mut exit_code);
        if ok == 0 || exit_code != STILL_ACTIVE {
            CloseHandle(handle);
            return false;
        }
        if let Some(expected) = expected_creation_time {
            let mut creation = FILETIME {
                dwLowDateTime: 0,
                dwHighDateTime: 0,
            };
            let mut exit = creation;
            let mut kernel = creation;
            let mut user = creation;
            let times_ok =
                GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user);
            CloseHandle(handle);
            if times_ok == 0 {
                return false;
            }
            let actual =
                ((creation.dwHighDateTime as u64) << 32) | (creation.dwLowDateTime as u64);
            return actual == expected;
        }
        CloseHandle(handle);
        true
    }
}

#[cfg(not(windows))]
fn is_process_alive(_pid: u32, _expected_creation_time: Option<u64>) -> bool {
    false
}

#[cfg(windows)]
fn terminate_process_by_pid(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_TERMINATE, TerminateProcess,
    };

    unsafe {
        let handle = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if handle.is_null() {
            return false;
        }
        let ok = TerminateProcess(handle, 1) != 0;
        CloseHandle(handle);
        ok
    }
}

#[cfg(not(windows))]
fn terminate_process_by_pid(_pid: u32) -> bool {
    false
}

fn open_shared_log_file_for_write(path: &Path) -> std::io::Result<std::fs::File> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).write(true).truncate(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE
        opts.share_mode(0x0000_0001 | 0x0000_0002 | 0x0000_0004);
    }
    opts.open(path)
}

fn open_shared_log_file_for_read(path: &Path) -> std::io::Result<std::fs::File> {
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.share_mode(0x0000_0001 | 0x0000_0002 | 0x0000_0004);
    }
    opts.open(path)
}

fn read_new_log_lines(
    path: &Path,
    offset: &mut u64,
    partial: &mut String,
) -> Vec<String> {
    let Ok(mut file) = open_shared_log_file_for_read(path) else {
        return Vec::new();
    };
    let Ok(meta) = file.metadata() else {
        return Vec::new();
    };
    if meta.len() < *offset {
        *offset = 0;
        partial.clear();
    }
    if meta.len() == *offset {
        return Vec::new();
    }
    if file.seek(SeekFrom::Start(*offset)).is_err() {
        return Vec::new();
    }
    let mut reader = std::io::BufReader::new(file);
    let mut lines = Vec::new();
    loop {
        let mut buf = Vec::new();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) => break,
            Ok(n) => {
                *offset += n as u64;
                let ends_with_nl = buf.ends_with(b"\n");
                let text = String::from_utf8_lossy(&buf);
                partial.push_str(&text);
                if ends_with_nl {
                    let line = partial.trim_end_matches(&['\r', '\n'][..]).to_string();
                    partial.clear();
                    lines.push(line);
                }
            }
            Err(_) => break,
        }
    }
    lines
}

struct RunningInstanceHandle {
    kill_tx: Option<tokio::sync::oneshot::Sender<()>>,
}

#[derive(Clone)]
pub struct LaunchService {
    paths: DataPaths,
    db: Database,
    net: NetClient,
    auth: AuthService,
    meta: MetaService,
    instances: InstanceService,
    running: Arc<Mutex<HashMap<String, RunningInstanceHandle>>>,
    logs: Arc<Mutex<HashMap<String, LogRingBuffer>>>,
}

impl LaunchService {
    pub fn new(
        paths: DataPaths,
        db: Database,
        net: NetClient,
        auth: AuthService,
        meta: MetaService,
        instances: InstanceService,
    ) -> Self {
        Self {
            paths,
            db,
            net,
            auth,
            meta,
            instances,
            running: Arc::new(Mutex::new(HashMap::new())),
            logs: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn get_recent_logs(&self, instance_id: &str, limit: u32) -> CoreResult<Vec<LogEntry>> {
        let guard = self
            .logs
            .lock()
            .map_err(|_| CoreError::storage("logs mutex poisoned"))?;
        Ok(guard
            .get(instance_id)
            .map(|buf| buf.recent(limit as usize))
            .unwrap_or_default())
    }

    pub fn export_anonymized_log(&self, instance_id: &str) -> CoreResult<String> {
        let guard = self
            .logs
            .lock()
            .map_err(|_| CoreError::storage("logs mutex poisoned"))?;
        let raw = guard
            .get(instance_id)
            .map(LogRingBuffer::format_all)
            .unwrap_or_default();
        Ok(anonymize_log_text(&raw))
    }

    pub fn kill_instance(&self, instance_id: &str) -> CoreResult<()> {
        let mut guard = self
            .running
            .lock()
            .map_err(|_| CoreError::storage("running map poisoned"))?;
        let handle = guard
            .get_mut(instance_id)
            .ok_or_else(|| CoreError::not_found("running_instance", instance_id))?;
        self.instances
            .set_run_state(instance_id, InstanceRunState::Stopping);
        if let Some(tx) = handle.kill_tx.take() {
            let _ = tx.send(());
        }
        Ok(())
    }

    /// Scans `instances/*/running-session.json` on startup, reattaching to any Minecraft
    /// processes that survived a launcher restart (restoring `Running` state, console logs,
    /// kill support, and live log streaming) and cleaning up stale session files.
    pub fn recover_running_sessions(
        &self,
        max_log_lines: usize,
        on_logs: Arc<dyn Fn(String, Vec<LogEntry>) + Send + Sync>,
        on_state_changed: Arc<dyn Fn(InstanceStateChangedEvent) + Send + Sync>,
    ) -> Vec<String> {
        let mut recovered = Vec::new();
        let Ok(instances) = self.instances.list() else {
            return recovered;
        };

        for summary in instances {
            let session_path = self
                .paths
                .instance_dir(&summary.id)
                .join(RUNNING_SESSION_FILE);
            if !session_path.is_file() {
                continue;
            }
            let Ok(raw) = std::fs::read_to_string(&session_path) else {
                let _ = std::fs::remove_file(&session_path);
                continue;
            };
            let Ok(session) = serde_json::from_str::<PersistedRunningSession>(&raw) else {
                let _ = std::fs::remove_file(&session_path);
                continue;
            };

            if !is_process_alive(session.pid, session.process_creation_time) {
                let _ = std::fs::remove_file(&session_path);
                let _ = std::fs::remove_file(&session.argfile_path);
                let _ = std::fs::remove_dir_all(&session.natives_dir);
                continue;
            }

            let instance_id = session.instance_id.clone();
            self.instances
                .set_run_state(&instance_id, InstanceRunState::Running);
            self.init_log_buffer(&instance_id, max_log_lines.max(200));

            let primary_log = PathBuf::from(&session.log_file_path);
            let fallback_log = self
                .paths
                .instance_game_root(&instance_id)
                .join("logs")
                .join("latest.log");
            let active_log_path = if primary_log.is_file() {
                primary_log
            } else {
                fallback_log
            };

            let mut offset = 0u64;
            let mut partial = String::new();
            let mut parser = StreamLogParser::new(LogLevel::Info);
            let initial_lines = read_new_log_lines(&active_log_path, &mut offset, &mut partial);
            if !initial_lines.is_empty()
                && let Ok(mut guard) = self.logs.lock()
                && let Some(buf) = guard.get_mut(&instance_id)
            {
                for line in initial_lines {
                    let clean = anonymize_log_text(&line);
                    if let Some((lvl, thread, logger, msg)) = parser.feed_line(&clean) {
                        buf.push(lvl, thread, logger, msg);
                    }
                }
            }

            let (kill_tx, mut kill_rx) = tokio::sync::oneshot::channel();
            if let Ok(mut guard) = self.running.lock() {
                guard.insert(
                    instance_id.clone(),
                    RunningInstanceHandle {
                        kill_tx: Some(kill_tx),
                    },
                );
            }

            recovered.push(instance_id.clone());

            let this = self.clone();
            let on_logs_cb = on_logs.clone();
            let on_state_cb = on_state_changed.clone();
            tokio::spawn(async move {
                let mut tick = tokio::time::interval(Duration::from_millis(100));
                let mut killed = false;
                loop {
                    tick.tick().await;
                    if !killed && kill_rx.try_recv().is_ok() {
                        killed = true;
                        let _ = terminate_process_by_pid(session.pid);
                    }

                    let new_lines = read_new_log_lines(&active_log_path, &mut offset, &mut partial);
                    if !new_lines.is_empty() {
                        let mut batch = Vec::with_capacity(new_lines.len());
                        if let Ok(mut guard) = this.logs.lock()
                            && let Some(buf) = guard.get_mut(&instance_id)
                        {
                            for line in new_lines {
                                let clean = anonymize_log_text(&line);
                                if let Some((lvl, thread, logger, msg)) = parser.feed_line(&clean) {
                                    batch.push(buf.push(lvl, thread, logger, msg));
                                }
                            }
                        }
                        if !batch.is_empty() {
                            on_logs_cb(instance_id.clone(), batch);
                        }
                    }

                    if !is_process_alive(session.pid, session.process_creation_time) {
                        // Drain any final lines written just before exit
                        let tail_lines =
                            read_new_log_lines(&active_log_path, &mut offset, &mut partial);
                        if !tail_lines.is_empty() {
                            let mut batch = Vec::with_capacity(tail_lines.len());
                            if let Ok(mut guard) = this.logs.lock()
                                && let Some(buf) = guard.get_mut(&instance_id)
                            {
                                for line in tail_lines {
                                    let clean = anonymize_log_text(&line);
                                    if let Some((lvl, thread, logger, msg)) =
                                        parser.feed_line(&clean)
                                    {
                                        batch.push(buf.push(lvl, thread, logger, msg));
                                    }
                                }
                            }
                            if !batch.is_empty() {
                                on_logs_cb(instance_id.clone(), batch);
                            }
                        }
                        break;
                    }
                }

                if let Ok(mut guard) = this.running.lock() {
                    guard.remove(&instance_id);
                }

                let ended_at = Utc::now().timestamp();
                let duration_secs = (ended_at - session.started_at).max(0);
                let _ = this.db.record_playtime(&PlaytimeSessionRecord {
                    id: Ulid::new().to_string(),
                    instance_id: instance_id.clone(),
                    started_at: session.started_at,
                    ended_at,
                    duration_secs,
                });
                let _ = this
                    .instances
                    .mark_launched(&instance_id, duration_secs as u64);

                let _ = std::fs::remove_file(&session_path);
                let _ = std::fs::remove_file(&session.argfile_path);
                let _ = std::fs::remove_dir_all(&session.natives_dir);

                this.instances
                    .set_run_state(&instance_id, InstanceRunState::Idle);
                on_state_cb(InstanceStateChangedEvent {
                    instance_id,
                    state: InstanceRunState::Idle,
                    crash: None,
                });
            });
        }

        recovered
    }

    pub fn check_system_memory(
        &self,
        instance_id: &str,
        settings: &GlobalSettings,
    ) -> CoreResult<SystemMemoryCheck> {
        let instance = self.instances.get(instance_id)?;
        let mem = instance.effective_memory(settings);
        let (min_mb, max_mb) = if mem.min_mb <= mem.max_mb {
            (mem.min_mb, mem.max_mb)
        } else {
            (mem.max_mb, mem.min_mb)
        };
        let (total_mb, available_mb) = query_system_memory_mb();
        Ok(evaluate_memory_warning(
            min_mb,
            max_mb,
            total_mb,
            available_mb,
            settings.memory.low_mem_warning,
        ))
    }

    pub async fn launch_instance(
        &self,
        req: LaunchRequest,
        task_id: String,
        settings: GlobalSettings,
        observer: Arc<dyn LaunchObserver>,
        cancel: CancellationToken,
    ) -> CoreResult<()> {
        if matches!(
            self.instances.get_run_state(&req.instance_id),
            InstanceRunState::Preparing | InstanceRunState::Running
        ) {
            return Err(CoreError::Conflict {
                message: format!("instance {} is already running", req.instance_id),
            });
        }

        let instance = self.instances.get(&req.instance_id)?;
        self.init_log_buffer(&instance.id, settings.console.max_lines as usize);
        self.set_state(&instance.id, InstanceRunState::Preparing, None, &observer);

        let mut progress = ProgressThrottle::new(task_id.clone(), "launch".to_string(), observer.clone());

        let result = self
            .execute_pipeline(&instance, &req, &settings, &mut progress, &observer, &cancel)
            .await;

        if let Err(ref err) = result {
            let state = if matches!(err, CoreError::Cancelled) {
                TaskState::Cancelled
            } else {
                TaskState::Failed
            };
            self.emit_launcher_log(
                &instance.id,
                LogLevel::Error,
                "launch",
                format!("Launch failed: {err}"),
                &observer,
            );
            progress.emit_force("failed", 0, 1, &err.to_string(), state);
            if self.instances.get_run_state(&instance.id) != InstanceRunState::Crashed {
                self.set_state(&instance.id, InstanceRunState::Idle, None, &observer);
            }
        }
        result
    }

    async fn execute_pipeline(
        &self,
        instance: &InstanceManifest,
        req: &LaunchRequest,
        settings: &GlobalSettings,
        progress: &mut ProgressThrottle,
        observer: &Arc<dyn LaunchObserver>,
        cancel: &CancellationToken,
    ) -> CoreResult<()> {
        self.emit_launcher_log(
            &instance.id,
            LogLevel::Launcher,
            "launch",
            format!(
                "Preparing instance '{}' (Minecraft {}, loader: {:?}, mode: {:?})",
                instance.name, instance.minecraft_version, instance.loader, req.mode
            ),
            observer,
        );

        // Pre-flight low memory check
        if settings.memory.low_mem_warning && !req.ignore_low_mem_warning.unwrap_or(false) {
            let mem_check = self.check_system_memory(&instance.id, settings)?;
            if mem_check.low_memory {
                let msg = mem_check.message.unwrap_or_else(|| {
                    format!(
                        "Configured max RAM ({} MB) exceeds safe available memory ({} MB free).",
                        mem_check.configured_max_mb, mem_check.available_system_mb
                    )
                });
                self.emit_launcher_log(
                    &instance.id,
                    LogLevel::Warn,
                    "memory",
                    msg.clone(),
                    observer,
                );
                if req.enforce_low_mem_check.unwrap_or(false) {
                    return Err(CoreError::validation(Some("memory".to_string()), msg));
                }
            }
        }

        // Step 1: Resolve account & acquire lock (with automatic MSA refresh & transient offline fallback)
        progress.emit_force("auth", 0, 6, "Resolving account session", TaskState::Running);
        let account_id_opt = req
            .account_id
            .as_deref()
            .or(instance.overrides.account_id.as_deref());
        let resolved_session = self
            .auth
            .resolve_session_for_launch(
                account_id_opt,
                req.mode == LaunchMode::Offline,
                req.mode == LaunchMode::Demo,
                cancel,
            )
            .await?;
        let session = resolved_session.session;
        let effective_offline =
            req.mode == LaunchMode::Offline || resolved_session.offline_fallback_reason.is_some();
        if let Some(ref reason) = resolved_session.offline_fallback_reason {
            self.emit_launcher_log(
                &instance.id,
                LogLevel::Warn,
                "auth",
                format!("Falling back to offline launch: {reason}"),
                observer,
            );
        }
        self.emit_launcher_log(
            &instance.id,
            LogLevel::Launcher,
            "auth",
            format!("Using account '{}' ({})", session.player_name, session.user_type),
            observer,
        );
        let sanitizer = LogSanitizer::new(&session.session, &session.access_token, &session.uuid);
        let locked_account_id = session.uuid.clone();
        self.auth.acquire_account_lock(&locked_account_id)?;

        // Guaranteed reverse cleanup state
        let session_pid = std::process::id();
        let natives_dir = self.paths.instance_natives_dir(&instance.id, session_pid);
        let instance_dir = self.paths.instance_dir(&instance.id);
        let argfile_path = instance_dir.join(format!("launch-args-{session_pid}.txt"));
        let session_file_path = instance_dir.join(RUNNING_SESSION_FILE);
        let console_log_path = instance_dir.join(SESSION_CONSOLE_LOG_FILE);

        let run_result: CoreResult<()> = async {
            // Step 2: Create game folders
            let game_root = self.paths.instance_game_root(&instance.id);
            std::fs::create_dir_all(game_root.join("server-resource-packs"))?;

            // Step 3: Resolve components from Prism Meta
            progress.emit_force(
                "meta",
                1,
                6,
                "Resolving Minecraft and loader components",
                TaskState::Running,
            );
            self.emit_launcher_log(
                &instance.id,
                LogLevel::Launcher,
                "meta",
                "Resolving Minecraft and loader metadata...",
                observer,
            );
            let version_files = self
                .meta
                .resolve_components(
                    &instance.minecraft_version,
                    instance.loader,
                    instance.loader_version.as_deref(),
                    cancel,
                )
                .await?;
            let profile = merge_version_files(&version_files)?;
            let comp_summary = version_files
                .iter()
                .map(|c| format!("{}@{}", c.uid, c.version))
                .collect::<Vec<_>>()
                .join(", ");
            self.emit_launcher_log(
                &instance.id,
                LogLevel::Launcher,
                "meta",
                format!(
                    "Resolved {} component(s): {} (mainClass: {})",
                    version_files.len(),
                    comp_summary,
                    profile.main_class
                ),
                observer,
            );

            // Step 4: Select or auto-install Java
            progress.emit_force("java", 2, 6, "Selecting compatible Java runtime", TaskState::Running);
            self.emit_launcher_log(
                &instance.id,
                LogLevel::Launcher,
                "java",
                format!(
                    "Checking Java runtime (required majors: {:?})...",
                    profile.compatible_java_majors
                ),
                observer,
            );
            let java = self
                .resolve_java(
                    instance,
                    settings,
                    &profile.compatible_java_majors,
                    observer,
                    cancel,
                )
                .await?;
            self.emit_launcher_log(
                &instance.id,
                LogLevel::Launcher,
                "java",
                format!(
                    "Selected Java {} ({}, {:?}) at {}",
                    java.version, java.vendor, java.arch, java.path
                ),
                observer,
            );

            // Step 5: Download libraries & assets (or verify offline)
            progress.emit_force("libraries", 3, 6, "Preparing game libraries", TaskState::Running);
            let (classpath_entries, native_jars) = self
                .prepare_libraries(
                    &instance.id,
                    &profile,
                    &java,
                    effective_offline,
                    progress,
                    observer,
                    cancel,
                )
                .await?;

            progress.emit_force("assets", 4, 6, "Preparing game assets", TaskState::Running);
            let game_assets_dir = self
                .prepare_assets(
                    &instance.id,
                    &profile,
                    &game_root,
                    effective_offline,
                    progress,
                    observer,
                    cancel,
                )
                .await?;

            // Step 6: Extract natives
            progress.emit_force("natives", 5, 6, "Extracting native libraries", TaskState::Running);
            self.emit_launcher_log(
                &instance.id,
                LogLevel::Launcher,
                "natives",
                format!("Extracting {} native archive(s)...", native_jars.len()),
                observer,
            );
            for (jar, exclude) in &native_jars {
                extract_natives_jar(jar, &natives_dir, exclude)?;
            }

            // Optional Pre-Launch hook
            if let Some(pre_cmd) = instance.overrides.pre_launch_command.as_deref()
                && !pre_cmd.trim().is_empty()
            {
                run_hook_command(pre_cmd, &game_root, "pre_launch").await?;
            }

            // Optional non-blocking DNS SRV lookup for Quick Play multiplayer on default port 25565
            let mut effective_req = req.clone();
            if !effective_offline
                && let Some(raw_server) = req.quick_play_server.as_deref()
                && !raw_server.trim().is_empty()
            {
                let resolved_server = resolve_minecraft_srv(raw_server).await;
                if resolved_server != raw_server.trim() {
                    self.emit_launcher_log(
                        &instance.id,
                        LogLevel::Launcher,
                        "network",
                        format!("Resolved Minecraft SRV '{}' -> '{resolved_server}'", raw_server.trim()),
                        observer,
                    );
                    effective_req.quick_play_server = Some(resolved_server);
                }
            }

            // Build JVM args + optional @argfile
            let jvm_ctx = JvmBuildContext {
                instance,
                settings,
                profile: &profile,
                java: &java,
                session: &session,
                request: &effective_req,
                game_root: &game_root,
                natives_dir: &natives_dir,
                libraries_dir: &self.paths.libraries_dir(),
                assets_root: &self.paths.assets_dir(),
                game_assets_dir: &game_assets_dir,
                classpath_entries: &classpath_entries,
            };
            let full_args = build_jvm_args(&jvm_ctx)?;
            let (final_args, _argfile) =
                maybe_write_argfile(&full_args, java.major, &argfile_path)?;

            progress.emit_force("launch", 6, 6, "Starting Minecraft process", TaskState::Succeeded);
            self.emit_launcher_log(
                &instance.id,
                LogLevel::Launcher,
                "launch",
                format!("Launching {} (mainClass: {})", java.path, profile.main_class),
                observer,
            );
            self.set_state(&instance.id, InstanceRunState::Running, None, observer);

            // Prepare shared session console log so stdout/stderr survive launcher restarts
            let mut log_file_out = open_shared_log_file_for_write(&console_log_path).map_err(
                |err| CoreError::Launch {
                    step: "spawn".to_string(),
                    exit_code: None,
                    message: format!("failed to create session console log: {err}"),
                },
            )?;
            if let Ok(guard) = self.logs.lock()
                && let Some(buf) = guard.get(&instance.id)
            {
                let header = buf.format_all();
                if !header.is_empty() {
                    let _ = writeln!(log_file_out, "{header}");
                    let _ = log_file_out.flush();
                }
            }
            let initial_log_offset = log_file_out
                .metadata()
                .map(|m| m.len())
                .unwrap_or(0);
            let log_file_err = log_file_out.try_clone().map_err(|err| CoreError::Launch {
                step: "spawn".to_string(),
                exit_code: None,
                message: format!("failed to clone console log handle: {err}"),
            })?;

            // Spawn javaw.exe with clean environment + Onyx env vars
            let mut cmd = tokio::process::Command::new(&java.path);
            cmd.current_dir(&game_root)
                .args(&final_args)
                .stdout(Stdio::from(log_file_out))
                .stderr(Stdio::from(log_file_err));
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
            cmd.env("INST_NAME", &instance.name)
                .env("INST_ID", &instance.id)
                .env("INST_DIR", self.paths.instance_dir(&instance.id))
                .env("INST_MC_DIR", &game_root)
                .env("INST_JAVA", &java.path)
                .env("NO_COLOR", "1");
            if let Some(env_map) = &instance.overrides.env {
                for (k, v) in env_map {
                    cmd.env(k, v);
                }
            }

            let started_at = Utc::now().timestamp();
            let mut child = cmd.spawn().map_err(|err| CoreError::Launch {
                step: "spawn".to_string(),
                exit_code: None,
                message: format!("failed to spawn {}: {err}", java.path),
            })?;

            if let Some(child_pid) = child.id() {
                let persisted = PersistedRunningSession {
                    instance_id: instance.id.clone(),
                    pid: child_pid,
                    process_creation_time: query_process_creation_time(child_pid),
                    started_at,
                    natives_dir: natives_dir.to_string_lossy().to_string(),
                    argfile_path: argfile_path.to_string_lossy().to_string(),
                    log_file_path: console_log_path.to_string_lossy().to_string(),
                };
                let _ = write_json_atomic(&session_file_path, &persisted);
            }

            let (kill_tx, mut kill_rx) = tokio::sync::oneshot::channel();
            {
                let mut guard = self
                    .running
                    .lock()
                    .map_err(|_| CoreError::storage("running map poisoned"))?;
                guard.insert(
                    instance.id.clone(),
                    RunningInstanceHandle {
                        kill_tx: Some(kill_tx),
                    },
                );
            }

            // Tail session-console.log with 50ms/50-line batching
            let (done_tx, mut done_rx) = tokio::sync::oneshot::channel::<()>();
            let inst_id_tail = instance.id.clone();
            let logs_tail = self.logs.clone();
            let san_tail = sanitizer.clone();
            let obs_logs = observer.clone();
            let tail_path = console_log_path.clone();
            let tail_task = tokio::spawn(async move {
                let mut offset = initial_log_offset;
                let mut partial = String::new();
                let mut parser = StreamLogParser::new(LogLevel::Info);
                let mut tick = tokio::time::interval(Duration::from_millis(50));
                loop {
                    tokio::select! {
                        _ = &mut done_rx => {
                            let final_lines = read_new_log_lines(&tail_path, &mut offset, &mut partial);
                            if !final_lines.is_empty() {
                                let mut batch = Vec::with_capacity(final_lines.len());
                                if let Ok(mut guard) = logs_tail.lock()
                                    && let Some(buf) = guard.get_mut(&inst_id_tail)
                                {
                                    for line in final_lines {
                                        let clean = san_tail.redact(&line);
                                        if let Some((lvl, thread, logger, msg)) = parser.feed_line(&clean) {
                                            batch.push(buf.push(lvl, thread, logger, msg));
                                        }
                                    }
                                }
                                if !batch.is_empty() {
                                    obs_logs.on_logs(batch);
                                }
                            }
                            break;
                        }
                        _ = tick.tick() => {
                            let new_lines = read_new_log_lines(&tail_path, &mut offset, &mut partial);
                            if !new_lines.is_empty() {
                                let mut batch = Vec::with_capacity(50);
                                if let Ok(mut guard) = logs_tail.lock()
                                    && let Some(buf) = guard.get_mut(&inst_id_tail)
                                {
                                    for line in new_lines {
                                        let clean = san_tail.redact(&line);
                                        if let Some((lvl, thread, logger, msg)) = parser.feed_line(&clean) {
                                            batch.push(buf.push(lvl, thread, logger, msg));
                                            if batch.len() >= 50 {
                                                obs_logs.on_logs(std::mem::take(&mut batch));
                                            }
                                        }
                                    }
                                }
                                if !batch.is_empty() {
                                    obs_logs.on_logs(batch);
                                }
                            }
                        }
                    }
                }
            });

            let exit_status = tokio::select! {
                _ = &mut kill_rx => {
                    let _ = child.kill().await;
                    child.wait().await
                }
                _ = cancel.cancelled() => {
                    let _ = child.kill().await;
                    child.wait().await
                }
                status = child.wait() => status,
            };

            let _ = done_tx.send(());
            let _ = tail_task.await;

            if let Ok(mut guard) = self.running.lock() {
                guard.remove(&instance.id);
            }

            let ended_at = Utc::now().timestamp();
            let duration_secs = (ended_at - started_at).max(0);
            let _ = self.db.record_playtime(&PlaytimeSessionRecord {
                id: Ulid::new().to_string(),
                instance_id: instance.id.clone(),
                started_at,
                ended_at,
                duration_secs,
            });
            let _ = self.instances.mark_launched(&instance.id, duration_secs as u64);

            let status = exit_status.map_err(|err| CoreError::Launch {
                step: "wait".to_string(),
                exit_code: None,
                message: format!("failed waiting for game process: {err}"),
            })?;

            let code = status.code();
            if status.success() {
                if let Some(post_cmd) = instance.overrides.post_exit_command.as_deref()
                    && !post_cmd.trim().is_empty()
                {
                    let _ = run_hook_command(post_cmd, &game_root, "post_exit").await;
                }
                self.set_state(&instance.id, InstanceRunState::Idle, None, observer);
                Ok(())
            } else {
                let crash = detect_crash_report(&game_root, code);
                self.set_state(&instance.id, InstanceRunState::Crashed, Some(crash), observer);
                Err(CoreError::Launch {
                    step: "process".to_string(),
                    exit_code: code,
                    message: format!("Minecraft exited with code {:?}", code),
                })
            }
        }
        .await;

        // Guaranteed reverse finalize() cleanup
        let _ = std::fs::remove_file(&session_file_path);
        let _ = std::fs::remove_file(&argfile_path);
        let _ = std::fs::remove_dir_all(&natives_dir);
        self.auth.release_account_lock(&locked_account_id);

        run_result
    }

    async fn resolve_java(
        &self,
        instance: &InstanceManifest,
        settings: &GlobalSettings,
        required_majors: &[u32],
        observer: &Arc<dyn LaunchObserver>,
        cancel: &CancellationToken,
    ) -> CoreResult<JavaInstallation> {
        let ignore_compat = instance.overrides.ignore_java_compatibility.unwrap_or(false);

        if let Some(override_path) = instance.overrides.java_path.as_deref()
            && !override_path.trim().is_empty()
        {
            let java = validate_java_path(Path::new(override_path), JavaSource::Custom).await?;
            if !ignore_compat
                && !required_majors.is_empty()
                && !required_majors.contains(&java.major)
            {
                return Err(CoreError::Java {
                    kind: JavaErrorKind::IncompatibleMajor {
                        required: required_majors.to_vec(),
                        found: java.major,
                    },
                    message: format!(
                        "Java {} is incompatible with required versions {:?}",
                        java.major, required_majors
                    ),
                });
            }
            return Ok(java);
        }

        let detected = detect_all_java(&self.paths).await;
        if let Some(found) = select_compatible_java(
            &detected,
            if ignore_compat { &[] } else { required_majors },
            &settings.java.pinned_by_major,
            settings.java.default_path.as_deref(),
        ) {
            return Ok(found);
        }

        if settings.java.auto_download
            && let Some(&target_major) = required_majors.first()
        {
            self.emit_launcher_log(
                &instance.id,
                LogLevel::Launcher,
                "java",
                format!("No local Java {target_major} found; downloading managed runtime..."),
                observer,
            );
            let mut last_logged = 0u64;
            return install_managed_runtime(
                target_major,
                &self.net,
                &self.paths,
                self.meta.base_url(),
                |current, total, msg| {
                    if current == total || current.saturating_sub(last_logged) >= 25 {
                        last_logged = current;
                        self.emit_launcher_log(
                            &instance.id,
                            LogLevel::Launcher,
                            "java",
                            format!("{msg} ({current}/{total})"),
                            observer,
                        );
                    }
                },
                cancel,
            )
            .await;
        }

        Err(CoreError::Java {
            kind: JavaErrorKind::NotFound,
            message: format!("no compatible Java runtime found for {:?}", required_majors),
        })
    }

    #[allow(clippy::too_many_arguments)]
    async fn prepare_libraries(
        &self,
        instance_id: &str,
        profile: &ResolvedLaunchProfile,
        java: &JavaInstallation,
        offline: bool,
        progress: &mut ProgressThrottle,
        observer: &Arc<dyn LaunchObserver>,
        cancel: &CancellationToken,
    ) -> CoreResult<(Vec<PathBuf>, Vec<(PathBuf, Vec<String>)>)> {
        let mut classpath = Vec::new();
        let mut native_jars = Vec::new();
        let mut missing_offline = Vec::new();
        let mut downloaded_count = 0u64;
        let mut cached_count = 0u64;

        let all_libs: Vec<(&Library, bool)> = profile
            .libraries
            .iter()
            .map(|l| (l, true))
            .chain(profile.maven_files.iter().map(|l| (l, false)))
            .chain(profile.main_jar.iter().map(|l| (l, true)))
            .collect();

        let total = all_libs.len() as u64;
        self.emit_launcher_log(
            instance_id,
            LogLevel::Launcher,
            "libraries",
            format!("Checking {total} libraries and natives..."),
            observer,
        );

        for (idx, (lib, add_to_cp)) in all_libs.into_iter().enumerate() {
            if !library_allowed_on_windows(&lib.rules, java.arch.rule_arch()) {
                continue;
            }

            let spec = GradleSpecifier::parse(&lib.name)?;
            let is_native = !lib.natives.is_empty();

            if is_native {
                let native_key = match java.arch {
                    crate::java::JavaArch::Arm64 => lib
                        .natives
                        .get("windows-arm64")
                        .or_else(|| lib.natives.get("windows")),
                    _ => lib.natives.get("windows"),
                };
                if let Some(cls_template) = native_key {
                    let cls = cls_template.replace("${arch}", java.arch.mojang_bits());
                    if let Some(artifact) = lib
                        .downloads
                        .as_ref()
                        .and_then(|d| d.classifiers.get(&cls))
                    {
                        let rel = artifact.path.clone().unwrap_or_else(|| {
                            let mut s = spec.clone();
                            s.classifier = Some(cls.clone());
                            s.relative_path()
                        });
                        let dest = self.paths.libraries_dir().join(&rel);
                        let was_cached = dest.is_file();
                        if !was_cached && !offline {
                            self.emit_launcher_log(
                                instance_id,
                                LogLevel::Launcher,
                                "libraries",
                                format!("Downloading native: {rel}"),
                                observer,
                            );
                        }
                        self.ensure_artifact(
                            &artifact.url,
                            &dest,
                            artifact.sha1.as_deref(),
                            offline,
                            &mut missing_offline,
                            cancel,
                        )
                        .await?;
                        if was_cached {
                            cached_count += 1;
                        } else {
                            downloaded_count += 1;
                        }
                        let exclude = lib
                            .extract
                            .as_ref()
                            .map(|e| e.exclude.clone())
                            .unwrap_or_default();
                        native_jars.push((dest, exclude));
                    }
                }
            }

            if let Some((url, rel, sha1)) = resolve_library_artifact(lib, &spec) {
                let dest = self.paths.libraries_dir().join(&rel);
                let was_cached = dest.is_file();
                if !was_cached && !offline {
                    self.emit_launcher_log(
                        instance_id,
                        LogLevel::Launcher,
                        "libraries",
                        format!("Downloading library: {rel}"),
                        observer,
                    );
                }
                self.ensure_artifact(
                    &url,
                    &dest,
                    sha1.as_deref(),
                    offline,
                    &mut missing_offline,
                    cancel,
                )
                .await?;
                if was_cached {
                    cached_count += 1;
                } else {
                    downloaded_count += 1;
                }
                if add_to_cp && !is_native {
                    classpath.push(dest);
                }
            }

            progress.emit(
                "libraries",
                (idx + 1) as u64,
                total.max(1),
                "Downloading libraries",
                TaskState::Running,
            );
        }

        if !missing_offline.is_empty() {
            return Err(CoreError::Launch {
                step: "offline_libraries".to_string(),
                exit_code: None,
                message: format!(
                    "missing {} library files in offline mode: {}",
                    missing_offline.len(),
                    missing_offline.join(", ")
                ),
            });
        }

        self.emit_launcher_log(
            instance_id,
            LogLevel::Launcher,
            "libraries",
            format!(
                "Libraries ready ({downloaded_count} downloaded, {cached_count} cached, {} classpath entries)",
                classpath.len()
            ),
            observer,
        );

        Ok((classpath, native_jars))
    }

    async fn ensure_artifact(
        &self,
        url: &str,
        dest: &Path,
        sha1: Option<&str>,
        offline: bool,
        missing_offline: &mut Vec<String>,
        cancel: &CancellationToken,
    ) -> CoreResult<()> {
        if offline {
            if !dest.is_file() {
                missing_offline.push(dest.to_string_lossy().to_string());
            }
            return Ok(());
        }
        let check = sha1.filter(|s| !s.is_empty()).map(|s| ExpectedChecksum {
            algorithm: HashAlgorithm::Sha1,
            hex_digest: s.to_string(),
        });
        self.net
            .download_cached(url, dest, check.as_ref(), true, true, cancel, None)
            .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn prepare_assets(
        &self,
        instance_id: &str,
        profile: &ResolvedLaunchProfile,
        game_root: &Path,
        offline: bool,
        progress: &mut ProgressThrottle,
        observer: &Arc<dyn LaunchObserver>,
        cancel: &CancellationToken,
    ) -> CoreResult<PathBuf> {
        #[derive(Deserialize)]
        struct AssetIndexDoc {
            #[serde(default)]
            r#virtual: bool,
            #[serde(default)]
            map_to_resources: bool,
            #[serde(default)]
            objects: HashMap<String, AssetObj>,
        }
        #[derive(Deserialize)]
        struct AssetObj {
            hash: String,
            size: u64,
        }

        let Some(idx_ref) = &profile.asset_index else {
            return Ok(self.paths.assets_dir());
        };

        let index_path = self
            .paths
            .assets_dir()
            .join("indexes")
            .join(format!("{}.json", idx_ref.id));
        if !offline {
            let check = ExpectedChecksum {
                algorithm: HashAlgorithm::Sha1,
                hex_digest: idx_ref.sha1.clone(),
            };
            self.net
                .download_cached(
                    &idx_ref.url,
                    &index_path,
                    Some(&check),
                    true,
                    true,
                    cancel,
                    None,
                )
                .await?;
        } else if !index_path.is_file() {
            return Err(CoreError::Launch {
                step: "assets".to_string(),
                exit_code: None,
                message: format!("asset index {} missing in offline mode", idx_ref.id),
            });
        }

        let bytes = std::fs::read(&index_path)?;
        let doc: AssetIndexDoc = serde_json::from_slice(&bytes)?;
        let total = doc.objects.len() as u64;
        let objects_root = self.paths.assets_dir().join("objects");
        let mut downloaded_assets = 0u64;
        let mut cached_assets = 0u64;

        self.emit_launcher_log(
            instance_id,
            LogLevel::Launcher,
            "assets",
            format!("Checking asset index '{}' ({total} objects)...", idx_ref.id),
            observer,
        );

        let mut reconstructed_count = 0u64;
        let reconstruct_root = if doc.r#virtual {
            Some(self.paths.assets_dir().join("virtual").join(&idx_ref.id))
        } else if doc.map_to_resources {
            Some(game_root.join("resources"))
        } else {
            None
        };

        for (idx, (rel_path, obj)) in doc.objects.iter().enumerate() {
            if obj.hash.len() < 2 {
                continue;
            }
            let prefix = &obj.hash[..2];
            let obj_path = objects_root.join(prefix).join(&obj.hash);
            let needs_download = std::fs::metadata(&obj_path)
                .map(|m| m.len() != obj.size)
                .unwrap_or(true);
            if needs_download && !offline {
                let url = format!("{MOJANG_ASSETS_URL}{prefix}/{}", obj.hash);
                let check = ExpectedChecksum {
                    algorithm: HashAlgorithm::Sha1,
                    hex_digest: obj.hash.clone(),
                };
                self.net
                    .download_cached(&url, &obj_path, Some(&check), true, true, cancel, None)
                    .await?;
                downloaded_assets += 1;
                if downloaded_assets == 1 || downloaded_assets.is_multiple_of(50) {
                    self.emit_launcher_log(
                        instance_id,
                        LogLevel::Launcher,
                        "assets",
                        format!(
                            "Downloading assets: {downloaded_assets} downloaded ({}/{total} checked)",
                            idx + 1
                        ),
                        observer,
                    );
                }
            } else {
                cached_assets += 1;
            }

            if let Some(ref target_root) = reconstruct_root
                && obj_path.is_file()
                && reconstruct_legacy_asset(&obj_path, target_root, rel_path, obj.size)?
            {
                reconstructed_count += 1;
            }

            if idx % 20 == 0 || idx + 1 == doc.objects.len() {
                progress.emit(
                    "assets",
                    (idx + 1) as u64,
                    total.max(1),
                    "Verifying game assets",
                    TaskState::Running,
                );
            }
        }

        if let Some(ref target_root) = reconstruct_root {
            self.emit_launcher_log(
                instance_id,
                LogLevel::Launcher,
                "reconstruct_assets",
                format!(
                    "Reconstructed legacy assets in {} ({reconstructed_count} linked/copied)",
                    target_root.display()
                ),
                observer,
            );
        }

        self.emit_launcher_log(
            instance_id,
            LogLevel::Launcher,
            "assets",
            format!("Assets ready ({downloaded_assets} downloaded, {cached_assets} cached)"),
            observer,
        );

        Ok(reconstruct_root.unwrap_or_else(|| self.paths.assets_dir()))
    }

    fn init_log_buffer(&self, instance_id: &str, max_lines: usize) {
        if let Ok(mut guard) = self.logs.lock() {
            guard.insert(instance_id.to_string(), LogRingBuffer::new(max_lines));
        }
    }

    fn emit_launcher_log(
        &self,
        instance_id: &str,
        level: LogLevel,
        step: &str,
        message: impl Into<String>,
        observer: &Arc<dyn LaunchObserver>,
    ) {
        let msg = message.into();
        let entry = if let Ok(mut guard) = self.logs.lock()
            && let Some(buf) = guard.get_mut(instance_id)
        {
            buf.push(level, Some("Onyx".to_string()), Some(step.to_string()), msg)
        } else {
            LogEntry {
                seq: 0,
                timestamp_utc: Utc::now().to_rfc3339(),
                level,
                thread: Some("Onyx".to_string()),
                logger: Some(step.to_string()),
                message: msg,
            }
        };
        observer.on_logs(vec![entry]);
    }

    fn set_state(
        &self,
        instance_id: &str,
        state: InstanceRunState,
        crash: Option<CrashReportSummary>,
        observer: &Arc<dyn LaunchObserver>,
    ) {
        self.instances.set_run_state(instance_id, state);
        observer.on_state_changed(InstanceStateChangedEvent {
            instance_id: instance_id.to_string(),
            state,
            crash,
        });
    }
}

fn resolve_library_artifact(
    lib: &Library,
    spec: &GradleSpecifier,
) -> Option<(String, String, Option<String>)> {
    if let Some(art) = lib.downloads.as_ref().and_then(|d| d.artifact.as_ref()) {
        let rel = art.path.clone().unwrap_or_else(|| spec.relative_path());
        return Some((art.url.clone(), rel, art.sha1.clone()));
    }
    if let Some(abs) = &lib.mmc_absolute_url {
        return Some((abs.clone(), spec.relative_path(), None));
    }
    if lib.mmc_hint.as_deref() == Some("local") {
        return None;
    }
    let rel = spec.relative_path();
    let base = lib.url.as_deref().unwrap_or(MOJANG_LIBRARIES_URL);
    let url = format!("{}/{rel}", base.trim_end_matches('/'));
    Some((url, rel, None))
}

fn detect_crash_report(game_root: &Path, exit_code: Option<i32>) -> CrashReportSummary {
    let crash_dir = game_root.join("crash-reports");
    let newest = std::fs::read_dir(&crash_dir)
        .ok()
        .and_then(|entries| {
            entries
                .flatten()
                .filter(|e| e.path().is_file())
                .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
        })
        .map(|e| e.path());

    let summary_line = newest.as_ref().and_then(|p| {
        std::fs::read_to_string(p).ok().and_then(|txt| {
            txt.lines()
                .find(|l| l.starts_with("Description:"))
                .map(|l| l.trim().to_string())
        })
    });

    CrashReportSummary {
        exit_code,
        latest_crash_report_path: newest.map(|p| p.to_string_lossy().to_string()),
        summary_line,
    }
}

async fn run_hook_command(command: &str, cwd: &Path, step: &str) -> CoreResult<()> {
    let status = tokio::process::Command::new("cmd")
        .args(["/C", command])
        .current_dir(cwd)
        .status()
        .await
        .map_err(|err| CoreError::Launch {
            step: step.to_string(),
            exit_code: None,
            message: format!("failed to execute hook command: {err}"),
        })?;
    if !status.success() {
        return Err(CoreError::Launch {
            step: step.to_string(),
            exit_code: status.code(),
            message: format!("hook command exited with status {:?}", status.code()),
        });
    }
    Ok(())
}

struct ProgressThrottle {
    task_id: String,
    kind: String,
    observer: Arc<dyn LaunchObserver>,
    last_emit: Option<Instant>,
    last_step: String,
}

impl ProgressThrottle {
    fn new(task_id: String, kind: String, observer: Arc<dyn LaunchObserver>) -> Self {
        Self {
            task_id,
            kind,
            observer,
            last_emit: None,
            last_step: String::new(),
        }
    }

    fn emit(&mut self, step: &str, current: u64, total: u64, message: &str, state: TaskState) {
        let now = Instant::now();
        let step_changed = self.last_step != step;
        let elapsed_ok = self
            .last_emit
            .map(|t| now.duration_since(t) >= Duration::from_millis(60))
            .unwrap_or(true);
        if step_changed || elapsed_ok || state != TaskState::Running {
            self.emit_force(step, current, total, message, state);
        }
    }

    fn emit_force(
        &mut self,
        step: &str,
        current: u64,
        total: u64,
        message: &str,
        state: TaskState,
    ) {
        self.last_emit = Some(Instant::now());
        self.last_step = step.to_string();
        self.observer.on_progress(TaskProgressEvent {
            task_id: self.task_id.clone(),
            kind: self.kind.clone(),
            step: step.to_string(),
            current,
            total,
            bytes_per_sec: None,
            message: message.to_string(),
            state,
        });
    }
}

/// Reconstructs a single legacy asset (`virtual: true` or `map_to_resources: true`) from
/// `assets/objects/<prefix>/<hash>` into `<target_root>/<rel_path>` using a hardlink with
/// automatic fallback to copy. Guards against path traversal and repairs size mismatches.
/// Returns `Ok(true)` if the file was created/repaired, `Ok(false)` if already valid or skipped.
pub fn reconstruct_legacy_asset(
    obj_path: &Path,
    target_root: &Path,
    rel_path: &str,
    expected_size: u64,
) -> CoreResult<bool> {
    let mut target = target_root.to_path_buf();
    let mut has_component = false;
    for comp in Path::new(rel_path).components() {
        match comp {
            std::path::Component::Normal(seg) => {
                target.push(seg);
                has_component = true;
            }
            std::path::Component::CurDir => {}
            _ => return Ok(false),
        }
    }
    if !has_component {
        return Ok(false);
    }

    if let Ok(meta) = std::fs::metadata(&target) {
        if meta.is_file() && meta.len() == expected_size {
            return Ok(false);
        }
        let _ = std::fs::remove_file(&target);
    }

    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }

    if std::fs::hard_link(obj_path, &target).is_err() {
        std::fs::copy(obj_path, &target)?;
    }
    Ok(true)
}

/// Minimum OS headroom (in MB) kept free when evaluating `lowMemWarning`.
const LOW_MEM_OS_RESERVE_MB: u64 = 1024;

/// Pure evaluator for low-memory warning so it can be unit-tested deterministically.
pub fn evaluate_memory_warning(
    configured_min_mb: u32,
    configured_max_mb: u32,
    total_system_mb: u64,
    available_system_mb: u64,
    warning_enabled: bool,
) -> SystemMemoryCheck {
    let max_u64 = configured_max_mb as u64;
    let safe_budget = available_system_mb.saturating_sub(LOW_MEM_OS_RESERVE_MB);
    let low_memory = total_system_mb > 0 && (max_u64 > available_system_mb || max_u64 > safe_budget);
    let message = if low_memory {
        Some(format!(
            "Configured max memory ({configured_max_mb} MB) is high relative to available system RAM ({available_system_mb} MB free of {total_system_mb} MB total)."
        ))
    } else {
        None
    };
    SystemMemoryCheck {
        configured_min_mb,
        configured_max_mb,
        available_system_mb,
        total_system_mb,
        warning_enabled,
        low_memory,
        message,
    }
}

/// Queries physical RAM `(total_mb, available_mb)` from Windows `GlobalMemoryStatusEx`.
pub fn query_system_memory_mb() -> (u64, u64) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::{
            GlobalMemoryStatusEx, MEMORYSTATUSEX,
        };
        let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
        if ok != 0 {
            let total_mb = status.ullTotalPhys / (1024 * 1024);
            let avail_mb = status.ullAvailPhys / (1024 * 1024);
            return (total_mb, avail_mb);
        }
    }
    (0, 0)
}

/// Extracts the domain eligible for `_minecraft._tcp.<host>` SRV lookup, returning `None`
/// if the address is an IP literal, localhost, or specifies a non-default port.
pub fn parse_srv_lookup_host(server_addr: &str) -> Option<String> {
    let trimmed = server_addr.trim();
    if trimmed.is_empty() || trimmed.starts_with('[') {
        return None;
    }
    let host = match trimmed.rsplit_once(':') {
        Some((h, port_str)) => {
            if port_str != "25565" {
                return None;
            }
            h
        }
        None => trimmed,
    };
    let host = host.trim().trim_end_matches('.');
    if host.is_empty()
        || host.eq_ignore_ascii_case("localhost")
        || host.parse::<std::net::IpAddr>().is_ok()
    {
        return None;
    }
    Some(host.to_string())
}

/// Resolves `_minecraft._tcp.<host>` DNS SRV records (non-blocking, 2s timeout) when connecting
/// to a server on the default port `25565`. Returns the original address on any failure or timeout.
pub async fn resolve_minecraft_srv(server_addr: &str) -> String {
    let trimmed = server_addr.trim().to_string();
    let Some(host) = parse_srv_lookup_host(&trimmed) else {
        return trimmed;
    };

    let query_name = format!("_minecraft._tcp.{host}");
    let lookup = tokio::task::spawn_blocking(move || query_windows_srv_record(&query_name));
    match tokio::time::timeout(Duration::from_secs(2), lookup).await {
        Ok(Ok(Some((target, port)))) => format!("{target}:{port}"),
        _ => trimmed,
    }
}

#[cfg(windows)]
fn query_windows_srv_record(query_name: &str) -> Option<(String, u16)> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::NetworkManagement::Dns::{
        DNS_QUERY_STANDARD, DNS_RECORDA, DNS_RECORDW, DNS_TYPE_SRV, DnsFree, DnsFreeRecordList,
        DnsQuery_W,
    };

    let wide_name: Vec<u16> = OsStr::new(query_name).encode_wide().chain(Some(0)).collect();
    let mut raw_results: *mut DNS_RECORDA = std::ptr::null_mut();

    let status = unsafe {
        DnsQuery_W(
            wide_name.as_ptr(),
            DNS_TYPE_SRV,
            DNS_QUERY_STANDARD,
            std::ptr::null_mut(),
            &mut raw_results,
            std::ptr::null_mut(),
        )
    };
    if status != 0 || raw_results.is_null() {
        return None;
    }

    let mut records: Vec<(u16, u16, String, u16)> = Vec::new();
    let mut cur = raw_results as *mut DNS_RECORDW;
    while !cur.is_null() {
        let rec = unsafe { &*cur };
        if rec.wType == DNS_TYPE_SRV {
            let srv = unsafe { &rec.Data.SRV };
            if !srv.pNameTarget.is_null() {
                let target = wide_ptr_to_string(srv.pNameTarget);
                let target = target.trim_end_matches('.').to_string();
                if !target.is_empty() && srv.wPort > 0 {
                    records.push((srv.wPriority, srv.wWeight, target, srv.wPort));
                }
            }
        }
        cur = rec.pNext;
    }

    unsafe {
        DnsFree(raw_results as *const std::ffi::c_void, DnsFreeRecordList);
    }

    // RFC 2782: lowest priority first, then highest weight.
    records.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));
    records.into_iter().next().map(|(_, _, host, port)| (host, port))
}

#[cfg(windows)]
fn wide_ptr_to_string(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    unsafe {
        while *ptr.add(len) != 0 && len < 512 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(ptr, len);
        String::from_utf16_lossy(slice)
    }
}

#[cfg(not(windows))]
fn query_windows_srv_record(_query_name: &str) -> Option<(String, u16)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OnyxCore;
    use crate::instance::CreateInstanceInput;
    use crate::meta::LoaderKind;
    use tempfile::TempDir;

    #[tokio::test]
    async fn recover_running_sessions_cleans_up_stale_dead_session() {
        let tmp = TempDir::new().expect("tempdir");
        let core = OnyxCore::from_paths(
            DataPaths::from_root(tmp.path().to_path_buf()).expect("paths"),
        )
        .expect("core init");
        let inst = core
            .instances
            .create(CreateInstanceInput {
                name: "StaleTest".to_string(),
                minecraft_version: "1.21.4".to_string(),
                loader: LoaderKind::Vanilla,
                loader_version: None,
                icon_key: None,
                group_id: None,
                notes: None,
            })
            .expect("create instance");

        let inst_dir = core.paths.instance_dir(&inst.id);
        let session_path = inst_dir.join(RUNNING_SESSION_FILE);
        let session = PersistedRunningSession {
            instance_id: inst.id.clone(),
            pid: 999_999,
            process_creation_time: Some(12345),
            started_at: Utc::now().timestamp() - 60,
            natives_dir: inst_dir.join("natives").join("999999").to_string_lossy().to_string(),
            argfile_path: inst_dir.join("launch-args-999999.txt").to_string_lossy().to_string(),
            log_file_path: inst_dir.join(SESSION_CONSOLE_LOG_FILE).to_string_lossy().to_string(),
        };
        write_json_atomic(&session_path, &session).expect("write session");

        let recovered = core.launch.recover_running_sessions(
            500,
            Arc::new(|_, _| {}),
            Arc::new(|_| {}),
        );
        assert!(recovered.is_empty());
        assert_eq!(core.instances.get_run_state(&inst.id), InstanceRunState::Idle);
        assert!(!session_path.exists());
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn recover_running_sessions_restores_state_logs_and_kill_for_live_process() {
        let tmp = TempDir::new().expect("tempdir");
        let core = OnyxCore::from_paths(
            DataPaths::from_root(tmp.path().to_path_buf()).expect("paths"),
        )
        .expect("core init");
        let inst = core
            .instances
            .create(CreateInstanceInput {
                name: "LiveRecover".to_string(),
                minecraft_version: "1.21.4".to_string(),
                loader: LoaderKind::Vanilla,
                loader_version: None,
                icon_key: None,
                group_id: None,
                notes: None,
            })
            .expect("create instance");

        // Spawn a real short-lived Windows child process to simulate a surviving Minecraft JVM
        let mut child = std::process::Command::new("cmd")
            .args(["/C", "ping -n 30 127.0.0.1 >nul"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn dummy process");
        let pid = child.id();
        let creation_time = query_process_creation_time(pid);

        let inst_dir = core.paths.instance_dir(&inst.id);
        let log_path = inst_dir.join(SESSION_CONSOLE_LOG_FILE);
        std::fs::write(
            &log_path,
            "[12:00:00] [Render thread/INFO]: Setting user: Player1\n[12:00:01] [Render thread/INFO]: LWJGL Version: 3.3.3\n",
        )
        .expect("write console log");

        let session_path = inst_dir.join(RUNNING_SESSION_FILE);
        let session = PersistedRunningSession {
            instance_id: inst.id.clone(),
            pid,
            process_creation_time: creation_time,
            started_at: Utc::now().timestamp() - 10,
            natives_dir: inst_dir.join("natives").join(pid.to_string()).to_string_lossy().to_string(),
            argfile_path: inst_dir.join(format!("launch-args-{pid}.txt")).to_string_lossy().to_string(),
            log_file_path: log_path.to_string_lossy().to_string(),
        };
        write_json_atomic(&session_path, &session).expect("write session");

        let recovered = core.launch.recover_running_sessions(
            500,
            Arc::new(|_, _| {}),
            Arc::new(|_| {}),
        );
        assert_eq!(recovered, vec![inst.id.clone()]);
        assert_eq!(core.instances.get_run_state(&inst.id), InstanceRunState::Running);

        let recent = core.launch.get_recent_logs(&inst.id, 100).expect("recent logs");
        assert!(recent.len() >= 2);
        assert!(recent.iter().any(|l| l.message.contains("LWJGL Version")));

        // Killing the recovered instance should terminate the process and return to Idle
        core.launch.kill_instance(&inst.id).expect("kill recovered instance");
        let _ = child.wait();
        for _ in 0..30 {
            if core.instances.get_run_state(&inst.id) == InstanceRunState::Idle {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(core.instances.get_run_state(&inst.id), InstanceRunState::Idle);
        assert!(!session_path.exists());
    }
}
