use std::path::Path;
use std::sync::Arc;

use onyx_core::auth::{
    Account, AccountProfileVisuals, DeviceCodeChallenge, LocalSkinEntry, OnlineSkinApplyResult,
    OnlineSkinDetail, OnlineSkinSearchQuery, OnlineSkinSearchResponse, PlayerSkinLookupResult,
    SkinPreview, SkinVariant,
};
use onyx_core::cli::CliAction;
use onyx_core::content::{
    ContentInstallTarget, ContentKind, ContentQueueItem, ContentQueueObserver,
    ContentQueueUpdatedEvent, CurseforgeApiKeyStatus, CurseforgeBlockedFile,
    CurseforgeContentKind, CurseforgeExportModpackInput, CurseforgeExportModpackResult,
    CurseforgeFileSummary, CurseforgeImportModpackInput, CurseforgeImportModpackResult,
    CurseforgeInstallFileResult, CurseforgeProjectDetail, CurseforgeSearchQuery,
    CurseforgeSearchResponse, CurseforgeWatchResult, DataPackCopyResult, DataPackItem,
    DataPackScope, InstallModResult, InstalledMod, InstalledModVersionsResponse,
    InstanceArchiveInspectResult, InstanceDependencyReport, InstanceExportZipInput,
    InstanceExportZipResult, InstanceImportArchiveInput, InstanceImportArchiveResult,
    LocalPackItem, LocalPackVersionsResponse, ModCategory, ModDependentsImpact, ModImpactAction,
    ModInstallAnalysis, ModProjectDetail, ModSearchQuery, ModSearchResponse, ModUpdateApplyInput,
    ModUpdateCheckResponse, ModVersionSummary, ModpackSearchQuery, MrpackExportInput,
    MrpackExportResult, MrpackImportInput, MrpackImportResult, MrpackInspectResult,
    MrpackUpdateCheckResult, MrpackUpdateInput, MrpackUpdateResult, PackUpdateApplyInput,
    PackUpdateCheckResponse, ReleaseChannel, ShaderLoaderFilter, SwitchPackVersionResult,
};
use onyx_core::instance::{
    CloneInstanceInput, CloneInstanceResult, CreateInstanceBackupInput, CreateInstanceInput,
    InstanceBackupEntry, InstanceBackupReason, InstanceGroup, InstanceLogFile, InstanceManifest,
    InstanceOverview, InstanceSummary, LogFileKind, PruneBackupsResult,
    RestoreInstanceBackupInput, RestoreInstanceBackupResult, SavedServer, SavedServerInput,
    ScreenshotEntry, UpdateInstanceInput, WorldBackupEntry, WorldBackupResult, WorldExportResult,
    WorldImportResult, WorldRestoreInput, WorldRestoreResult, WorldSummary,
};
use onyx_core::java::{
    JavaInstallation, JavaSource, detect_all_java, install_managed_runtime, validate_java_path,
};
use onyx_core::launch::{
    InstanceStateChangedEvent, LaunchObserver, LaunchRequest, LogEntry, SystemMemoryCheck,
    TaskProgressEvent, TaskState,
};
use onyx_core::meta::{LoaderKind, LoaderVersionSummary, MinecraftVersionSummary};
use onyx_core::storage::{
    GlobalSettings, StorageCleanupResult, StorageCleanupTarget, StorageUsageReport,
};
use onyx_core::updater::{DownloadedUpdate, UpdateCheckResult, UpdateReleaseInfo};
use onyx_core::{CoreResult, OnyxCore};
use serde::Serialize;
use specta::Type;
use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub name: String,
    pub core_version: String,
}

struct TauriLaunchObserver {
    app: AppHandle,
    on_progress: Channel<TaskProgressEvent>,
    on_logs: Channel<Vec<LogEntry>>,
}

impl LaunchObserver for TauriLaunchObserver {
    fn on_progress(&self, event: TaskProgressEvent) {
        let _ = self.on_progress.send(event);
    }

    fn on_logs(&self, entries: Vec<LogEntry>) {
        let _ = self.on_logs.send(entries);
    }

    fn on_state_changed(&self, event: InstanceStateChangedEvent) {
        let _ = self.app.emit("instance:state-changed", event);
    }
}

struct TauriContentQueueObserver {
    app: AppHandle,
}

impl ContentQueueObserver for TauriContentQueueObserver {
    fn on_queue_updated(&self, event: ContentQueueUpdatedEvent) {
        let _ = self.app.emit("content:queue-updated", event);
    }
}

#[tauri::command]
#[specta::specta]
pub fn get_app_info() -> CoreResult<AppInfo> {
    Ok(AppInfo {
        name: "Onyx Launcher".to_string(),
        core_version: onyx_core::core_version().to_string(),
    })
}

#[tauri::command]
#[specta::specta]
pub fn open_external_url(url: String) -> CoreResult<()> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err(onyx_core::CoreError::validation(
            Some("url".to_string()),
            "only http:// and https:// URLs are allowed",
        ));
    }
    #[cfg(windows)]
    {
        std::process::Command::new("explorer")
            .arg(trimmed)
            .spawn()
            .map_err(|err| onyx_core::CoreError::storage(format!("failed to open URL: {err}")))?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(trimmed)
            .spawn()
            .map_err(|err| onyx_core::CoreError::storage(format!("failed to open URL: {err}")))?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(trimmed)
            .spawn()
            .map_err(|err| onyx_core::CoreError::storage(format!("failed to open URL: {err}")))?;
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn cli_take_pending_action(
    pending: State<'_, crate::single_instance::PendingCliAction>,
) -> CoreResult<Option<CliAction>> {
    Ok(pending.take())
}

#[tauri::command]
#[specta::specta]
pub fn settings_get(core: State<'_, OnyxCore>) -> CoreResult<GlobalSettings> {
    core.get_settings()
}

#[tauri::command]
#[specta::specta]
pub fn settings_update(
    core: State<'_, OnyxCore>,
    settings: GlobalSettings,
) -> CoreResult<GlobalSettings> {
    core.update_settings(settings)
}

#[tauri::command]
#[specta::specta]
pub fn settings_set_proxy_password(
    core: State<'_, OnyxCore>,
    password: Option<String>,
) -> CoreResult<GlobalSettings> {
    core.set_proxy_password(password)
}

#[tauri::command]
#[specta::specta]
pub async fn storage_get_usage(core: State<'_, OnyxCore>) -> CoreResult<StorageUsageReport> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || core.storage_get_usage())
        .await
        .map_err(|err| onyx_core::CoreError::storage(format!("storage usage task failed: {err}")))?
}

#[tauri::command]
#[specta::specta]
pub async fn storage_cleanup(
    core: State<'_, OnyxCore>,
    target: StorageCleanupTarget,
) -> CoreResult<StorageCleanupResult> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || core.storage_cleanup(target))
        .await
        .map_err(|err| onyx_core::CoreError::storage(format!("storage cleanup task failed: {err}")))?
}

#[tauri::command]
#[specta::specta]
pub fn auth_list_accounts(core: State<'_, OnyxCore>) -> CoreResult<Vec<Account>> {
    core.auth.list_accounts()
}

#[tauri::command]
#[specta::specta]
pub fn auth_set_active_account(
    core: State<'_, OnyxCore>,
    account_id: String,
) -> CoreResult<Account> {
    core.auth.set_active_account(&account_id)
}

#[tauri::command]
#[specta::specta]
pub fn auth_remove_account(core: State<'_, OnyxCore>, account_id: String) -> CoreResult<()> {
    core.auth.remove_account(&account_id)
}

#[tauri::command]
#[specta::specta]
pub fn auth_add_offline_account(
    core: State<'_, OnyxCore>,
    username: String,
) -> CoreResult<Account> {
    core.auth.add_offline_account(&username)
}

#[tauri::command]
#[specta::specta]
pub async fn auth_login_msa_loopback(
    core: State<'_, OnyxCore>,
    task_id: String,
) -> CoreResult<Account> {
    let cancel = core.tasks.register(&task_id);
    let res = core.auth.login_msa_loopback(None, &cancel).await;
    core.tasks.finish(&task_id);
    res
}

#[tauri::command]
#[specta::specta]
pub async fn auth_login_msa_device_code(
    core: State<'_, OnyxCore>,
    task_id: String,
    on_code: Channel<DeviceCodeChallenge>,
) -> CoreResult<Account> {
    let cancel = core.tasks.register(&task_id);
    let res = core
        .auth
        .login_msa_device_code(
            move |challenge| {
                let _ = on_code.send(challenge);
            },
            &cancel,
        )
        .await;
    core.tasks.finish(&task_id);
    res
}

#[tauri::command]
#[specta::specta]
pub async fn auth_refresh_account(
    core: State<'_, OnyxCore>,
    account_id: String,
) -> CoreResult<Account> {
    let cancel = CancellationToken::new();
    core.auth.refresh_account(&account_id, &cancel).await
}

#[tauri::command]
#[specta::specta]
pub async fn meta_list_minecraft_versions(
    core: State<'_, OnyxCore>,
    include_snapshots: bool,
) -> CoreResult<Vec<MinecraftVersionSummary>> {
    let cancel = CancellationToken::new();
    core.meta
        .list_minecraft_versions(include_snapshots, &cancel)
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn meta_list_loader_versions(
    core: State<'_, OnyxCore>,
    loader: LoaderKind,
    minecraft_version: String,
) -> CoreResult<Vec<LoaderVersionSummary>> {
    let cancel = CancellationToken::new();
    core.meta
        .list_loader_versions(loader, &minecraft_version, &cancel)
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn java_detect_all(core: State<'_, OnyxCore>) -> CoreResult<Vec<JavaInstallation>> {
    Ok(detect_all_java(&core.paths).await)
}

#[tauri::command]
#[specta::specta]
pub async fn java_validate_path(path: String) -> CoreResult<JavaInstallation> {
    validate_java_path(Path::new(&path), JavaSource::Custom).await
}

#[tauri::command]
#[specta::specta]
pub async fn java_install_runtime(
    core: State<'_, OnyxCore>,
    major: u32,
    task_id: String,
    on_progress: Channel<TaskProgressEvent>,
) -> CoreResult<JavaInstallation> {
    let cancel = core.tasks.register(&task_id);
    let tid = task_id.clone();
    let res = install_managed_runtime(
        major,
        &core.net,
        &core.paths,
        core.meta.base_url(),
        move |current, total, msg| {
            let _ = on_progress.send(TaskProgressEvent {
                task_id: tid.clone(),
                kind: "java_install".to_string(),
                step: "install".to_string(),
                current,
                total,
                bytes_per_sec: None,
                message: msg.to_string(),
                state: if current >= total {
                    TaskState::Succeeded
                } else {
                    TaskState::Running
                },
            });
        },
        &cancel,
    )
    .await;
    core.tasks.finish(&task_id);
    res
}

#[tauri::command]
#[specta::specta]
pub fn instance_list(core: State<'_, OnyxCore>) -> CoreResult<Vec<InstanceSummary>> {
    core.instances.list()
}

#[tauri::command]
#[specta::specta]
pub fn instance_get(core: State<'_, OnyxCore>, id: String) -> CoreResult<InstanceManifest> {
    core.instances.get(&id)
}

#[tauri::command]
#[specta::specta]
pub fn instance_create(
    core: State<'_, OnyxCore>,
    input: CreateInstanceInput,
) -> CoreResult<InstanceManifest> {
    core.instances.create(input)
}

#[tauri::command]
#[specta::specta]
pub fn instance_update(
    app: AppHandle,
    core: State<'_, OnyxCore>,
    windows: State<'_, crate::instance_windows::OpenInstanceWindowsRegistry>,
    id: String,
    patch: UpdateInstanceInput,
) -> CoreResult<InstanceManifest> {
    let updated = core.instances.update(&id, patch)?;
    crate::instance_windows::update_instance_window_title(&app, &windows, &id, &updated.name);
    Ok(updated)
}

#[tauri::command]
#[specta::specta]
pub async fn instance_delete(
    app: AppHandle,
    core: State<'_, OnyxCore>,
    windows: State<'_, crate::instance_windows::OpenInstanceWindowsRegistry>,
    id: String,
    move_to_trash: bool,
) -> CoreResult<()> {
    let instances = core.instances.clone();
    let id_for_delete = id.clone();
    tauri::async_runtime::spawn_blocking(move || instances.delete(&id_for_delete, move_to_trash))
        .await
        .map_err(|err| onyx_core::CoreError::storage(format!("instance delete task failed: {err}")))??;
    crate::instance_windows::close_instance_window(&app, &windows, &id);
    let _ = app.emit("instance:list-changed", serde_json::json!({ "deletedId": id }));
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn instance_window_open(
    app: AppHandle,
    core: State<'_, OnyxCore>,
    windows: State<'_, crate::instance_windows::OpenInstanceWindowsRegistry>,
    instance_id: String,
    tab: Option<String>,
) -> CoreResult<crate::instance_windows::InstanceWindowResult> {
    let manifest = core.instances.get(&instance_id)?;
    crate::instance_windows::open_or_focus_instance_window(
        &app,
        &windows,
        &manifest.id,
        &manifest.name,
        tab.as_deref(),
    )
}

#[tauri::command]
#[specta::specta]
pub fn instance_window_close(
    app: AppHandle,
    windows: State<'_, crate::instance_windows::OpenInstanceWindowsRegistry>,
    instance_id: String,
) -> CoreResult<bool> {
    Ok(crate::instance_windows::close_instance_window(
        &app,
        &windows,
        &instance_id,
    ))
}

#[tauri::command]
#[specta::specta]
pub fn instance_window_focus(
    app: AppHandle,
    windows: State<'_, crate::instance_windows::OpenInstanceWindowsRegistry>,
    instance_id: String,
) -> CoreResult<bool> {
    if let Some(label) = windows.label_for_instance(&instance_id)
        && let Some(window) = app.get_webview_window(&label)
    {
        crate::instance_windows::focus_window(&window);
        return Ok(true);
    }
    Ok(false)
}

#[tauri::command]
#[specta::specta]
pub fn instance_window_list(
    windows: State<'_, crate::instance_windows::OpenInstanceWindowsRegistry>,
) -> CoreResult<Vec<String>> {
    Ok(windows.list_open_instance_ids())
}

#[tauri::command]
#[specta::specta]
pub fn instance_open_folder(core: State<'_, OnyxCore>, id: String) -> CoreResult<()> {
    core.instances.open_folder(&id)
}

#[tauri::command]
#[specta::specta]
pub async fn instance_clone(
    core: State<'_, OnyxCore>,
    source_id: String,
    input: CloneInstanceInput,
    task_id: String,
    on_progress: Channel<TaskProgressEvent>,
) -> CoreResult<CloneInstanceResult> {
    let cancel = core.tasks.register(&task_id);
    let instances = core.instances.clone();
    let tid = task_id.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        instances.clone_instance(&source_id, input, &tid, &cancel, |ev| {
            let _ = on_progress.send(ev);
        })
    })
    .await
    .map_err(|err| onyx_core::CoreError::storage(format!("instance clone task failed: {err}")))?;
    core.tasks.finish(&task_id);
    res
}

#[tauri::command]
#[specta::specta]
pub async fn instance_backup_create(
    core: State<'_, OnyxCore>,
    instance_id: String,
    input: CreateInstanceBackupInput,
    task_id: String,
    on_progress: Channel<TaskProgressEvent>,
) -> CoreResult<InstanceBackupEntry> {
    let cancel = core.tasks.register(&task_id);
    let instances = core.instances.clone();
    let tid = task_id.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        instances.create_instance_backup(
            &instance_id,
            input,
            InstanceBackupReason::Manual,
            &tid,
            &cancel,
            |ev| {
                let _ = on_progress.send(ev);
            },
        )
    })
    .await
    .map_err(|err| onyx_core::CoreError::storage(format!("instance backup task failed: {err}")))?;
    core.tasks.finish(&task_id);
    res
}

#[tauri::command]
#[specta::specta]
pub fn instance_backup_list(
    core: State<'_, OnyxCore>,
    instance_id: Option<String>,
) -> CoreResult<Vec<InstanceBackupEntry>> {
    core.instances.list_instance_backups(instance_id.as_deref())
}

#[tauri::command]
#[specta::specta]
pub fn instance_backup_delete(
    core: State<'_, OnyxCore>,
    instance_id: String,
    backup_id: String,
    move_to_trash: bool,
) -> CoreResult<()> {
    core.instances
        .delete_instance_backup(&instance_id, &backup_id, move_to_trash)
}

#[tauri::command]
#[specta::specta]
pub async fn instance_backup_restore(
    core: State<'_, OnyxCore>,
    instance_id: String,
    input: RestoreInstanceBackupInput,
    task_id: String,
    on_progress: Channel<TaskProgressEvent>,
) -> CoreResult<RestoreInstanceBackupResult> {
    let cancel = core.tasks.register(&task_id);
    let instances = core.instances.clone();
    let tid = task_id.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        instances.restore_instance_backup(&instance_id, input, &tid, &cancel, |ev| {
            let _ = on_progress.send(ev);
        })
    })
    .await
    .map_err(|err| onyx_core::CoreError::storage(format!("instance restore task failed: {err}")))?;
    core.tasks.finish(&task_id);
    res
}

#[tauri::command]
#[specta::specta]
pub fn instance_backup_prune(
    core: State<'_, OnyxCore>,
    instance_id: Option<String>,
) -> CoreResult<PruneBackupsResult> {
    core.instances
        .prune_instance_backups(instance_id.as_deref())
}

#[tauri::command]
#[specta::specta]
pub fn group_list(core: State<'_, OnyxCore>) -> CoreResult<Vec<InstanceGroup>> {
    core.instances.list_groups()
}

#[tauri::command]
#[specta::specta]
pub fn group_upsert(
    core: State<'_, OnyxCore>,
    group: InstanceGroup,
) -> CoreResult<InstanceGroup> {
    core.instances.upsert_group(group)
}

#[tauri::command]
#[specta::specta]
pub fn group_delete(core: State<'_, OnyxCore>, id: String) -> CoreResult<()> {
    core.instances.delete_group(&id)
}

#[tauri::command]
#[specta::specta]
pub fn launch_check_memory(
    core: State<'_, OnyxCore>,
    instance_id: String,
) -> CoreResult<SystemMemoryCheck> {
    let settings = core.get_settings()?;
    core.launch.check_system_memory(&instance_id, &settings)
}

#[tauri::command]
#[specta::specta]
pub fn world_rename(
    core: State<'_, OnyxCore>,
    instance_id: String,
    folder_name: String,
    new_name: String,
    rename_folder: bool,
) -> CoreResult<WorldSummary> {
    core.instances
        .rename_world(&instance_id, &folder_name, &new_name, rename_folder)
}

#[tauri::command]
#[specta::specta]
pub async fn launch_instance(
    app: AppHandle,
    core: State<'_, OnyxCore>,
    req: LaunchRequest,
    task_id: String,
    on_progress: Channel<TaskProgressEvent>,
    on_logs: Channel<Vec<LogEntry>>,
) -> CoreResult<()> {
    let settings = core.get_settings()?;
    let cancel = core.tasks.register(&task_id);
    let observer = Arc::new(TauriLaunchObserver {
        app,
        on_progress,
        on_logs,
    });
    let res = core
        .launch
        .launch_instance(req, task_id.clone(), settings, observer, cancel)
        .await;
    core.tasks.finish(&task_id);
    res
}

#[tauri::command]
#[specta::specta]
pub fn launch_kill_instance(core: State<'_, OnyxCore>, instance_id: String) -> CoreResult<()> {
    core.launch.kill_instance(&instance_id)
}

#[tauri::command]
#[specta::specta]
pub fn launch_get_recent_logs(
    core: State<'_, OnyxCore>,
    instance_id: String,
    limit: u32,
) -> CoreResult<Vec<LogEntry>> {
    core.launch.get_recent_logs(&instance_id, limit)
}

#[tauri::command]
#[specta::specta]
pub fn launch_export_anonymized_log(
    core: State<'_, OnyxCore>,
    instance_id: String,
) -> CoreResult<String> {
    core.launch.export_anonymized_log(&instance_id)
}

#[tauri::command]
#[specta::specta]
pub fn task_cancel(core: State<'_, OnyxCore>, task_id: String) -> CoreResult<()> {
    core.tasks.cancel(&task_id)
}

#[tauri::command]
#[specta::specta]
pub async fn content_search_mods(
    core: State<'_, OnyxCore>,
    query: ModSearchQuery,
) -> CoreResult<ModSearchResponse> {
    let cancel = CancellationToken::new();
    core.content.search_mods(query, &cancel).await
}

#[tauri::command]
#[specta::specta]
pub async fn content_list_mod_versions(
    core: State<'_, OnyxCore>,
    project_id: String,
    minecraft_version: String,
    loader: LoaderKind,
) -> CoreResult<Vec<ModVersionSummary>> {
    let cancel = CancellationToken::new();
    core.content
        .list_mod_versions(&project_id, &minecraft_version, loader, &cancel)
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn content_install_mod(
    core: State<'_, OnyxCore>,
    instance_id: String,
    version_id: String,
    task_id: String,
    on_progress: Channel<TaskProgressEvent>,
) -> CoreResult<InstalledMod> {
    let cancel = core.tasks.register(&task_id);
    let res = core
        .content
        .install_mod(
            &instance_id,
            &version_id,
            &task_id,
            move |evt| {
                let _ = on_progress.send(evt);
            },
            &cancel,
        )
        .await;
    core.tasks.finish(&task_id);
    res
}

#[tauri::command]
#[specta::specta]
pub fn content_list_installed_mods(
    core: State<'_, OnyxCore>,
    instance_id: String,
) -> CoreResult<Vec<InstalledMod>> {
    core.content.list_installed_mods(&instance_id)
}

#[tauri::command]
#[specta::specta]
pub fn content_toggle_mod(
    core: State<'_, OnyxCore>,
    instance_id: String,
    content_id: String,
    enabled: bool,
) -> CoreResult<InstalledMod> {
    core.content.toggle_mod(&instance_id, &content_id, enabled)
}

#[tauri::command]
#[specta::specta]
pub fn content_remove_mod(
    core: State<'_, OnyxCore>,
    instance_id: String,
    content_id: String,
) -> CoreResult<()> {
    core.content
        .remove_mod_with_options(&instance_id, &content_id, true)
}

#[tauri::command]
#[specta::specta]
pub fn content_batch_toggle_mods(
    core: State<'_, OnyxCore>,
    instance_id: String,
    content_ids: Vec<String>,
    enabled: bool,
) -> CoreResult<Vec<InstalledMod>> {
    core.content
        .batch_toggle_mods(&instance_id, &content_ids, enabled)
}

#[tauri::command]
#[specta::specta]
pub fn content_batch_remove_mods(
    core: State<'_, OnyxCore>,
    instance_id: String,
    content_ids: Vec<String>,
    move_to_trash: Option<bool>,
) -> CoreResult<u32> {
    core.content
        .batch_remove_mods(&instance_id, &content_ids, move_to_trash.unwrap_or(true))
}

#[tauri::command]
#[specta::specta]
pub async fn content_list_installed_mod_versions(
    core: State<'_, OnyxCore>,
    instance_id: String,
    content_id: String,
) -> CoreResult<InstalledModVersionsResponse> {
    let cancel = CancellationToken::new();
    core.content
        .list_installed_mod_versions(&instance_id, &content_id, &cancel)
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn content_switch_mod_version(
    core: State<'_, OnyxCore>,
    instance_id: String,
    content_id: String,
    target_version_id: String,
    task_id: String,
    on_progress: Channel<TaskProgressEvent>,
) -> CoreResult<InstallModResult> {
    let cancel = core.tasks.register(&task_id);
    let res = core
        .content
        .switch_mod_version(
            &instance_id,
            &content_id,
            &target_version_id,
            &task_id,
            move |evt| {
                let _ = on_progress.send(evt);
            },
            &cancel,
        )
        .await;
    core.tasks.finish(&task_id);
    res
}

#[tauri::command]
#[specta::specta]
pub async fn content_check_mod_updates(
    core: State<'_, OnyxCore>,
    instance_id: String,
    content_ids: Option<Vec<String>>,
    channel: Option<ReleaseChannel>,
) -> CoreResult<ModUpdateCheckResponse> {
    let cancel = CancellationToken::new();
    core.content
        .check_mod_updates(&instance_id, content_ids.as_deref(), channel, &cancel)
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn content_enqueue_mod_updates(
    app: AppHandle,
    core: State<'_, OnyxCore>,
    instance_id: String,
    updates: Vec<ModUpdateApplyInput>,
) -> CoreResult<Vec<ContentQueueItem>> {
    let observer = Arc::new(TauriContentQueueObserver { app });
    core.content_queue.enqueue_mod_updates(
        core.content.clone(),
        core.tasks.clone(),
        instance_id,
        updates,
        Some(observer),
    )
}

#[tauri::command]
#[specta::specta]
pub async fn content_list_categories(core: State<'_, OnyxCore>) -> CoreResult<Vec<ModCategory>> {
    let cancel = CancellationToken::new();
    core.content.list_categories(&cancel).await
}

#[tauri::command]
#[specta::specta]
pub async fn content_get_project(
    core: State<'_, OnyxCore>,
    project_id: String,
) -> CoreResult<ModProjectDetail> {
    let cancel = CancellationToken::new();
    core.content.get_project(&project_id, &cancel).await
}

#[tauri::command]
#[specta::specta]
pub async fn content_install_latest(
    core: State<'_, OnyxCore>,
    instance_id: String,
    project_id: String,
    preferred_channel: Option<ReleaseChannel>,
    task_id: String,
    on_progress: Channel<TaskProgressEvent>,
) -> CoreResult<InstallModResult> {
    let cancel = core.tasks.register(&task_id);
    let res = core
        .content
        .install_latest_with_deps(
            &instance_id,
            &project_id,
            preferred_channel,
            &task_id,
            move |evt| {
                let _ = on_progress.send(evt);
            },
            &cancel,
        )
        .await;
    core.tasks.finish(&task_id);
    res
}

#[tauri::command]
#[specta::specta]
pub async fn content_enqueue_install(
    app: AppHandle,
    core: State<'_, OnyxCore>,
    instance_id: String,
    title: String,
    target: ContentInstallTarget,
) -> CoreResult<ContentQueueItem> {
    let observer = Arc::new(TauriContentQueueObserver { app });
    core.content_queue.enqueue(
        core.content.clone(),
        core.tasks.clone(),
        instance_id,
        title,
        target,
        Some(observer),
    )
}

#[tauri::command]
#[specta::specta]
pub fn content_list_install_queue(
    core: State<'_, OnyxCore>,
    instance_id: Option<String>,
) -> CoreResult<Vec<ContentQueueItem>> {
    core.content_queue.list(instance_id.as_deref())
}

#[tauri::command]
#[specta::specta]
pub fn content_clear_finished_queue(
    app: AppHandle,
    core: State<'_, OnyxCore>,
    instance_id: Option<String>,
) -> CoreResult<()> {
    let observer = Arc::new(TauriContentQueueObserver { app });
    core.content_queue
        .clear_finished(instance_id.as_deref(), Some(observer))
}

#[tauri::command]
#[specta::specta]
pub async fn updater_check(
    core: State<'_, OnyxCore>,
    include_prerelease: Option<bool>,
) -> CoreResult<UpdateCheckResult> {
    let settings = core.get_settings()?;
    let allow_pre = include_prerelease.unwrap_or(settings.updates.include_prerelease);
    let cancel = CancellationToken::new();
    let result = core
        .updater
        .check_for_updates(allow_pre, settings.updates.skipped_version.as_deref(), &cancel)
        .await?;

    let mut updated_settings = settings;
    updated_settings.updates.last_checked_at_utc = Some(result.checked_at_utc.clone());
    let _ = core.update_settings(updated_settings);

    Ok(result)
}

#[tauri::command]
#[specta::specta]
pub async fn updater_download(
    core: State<'_, OnyxCore>,
    release: UpdateReleaseInfo,
    task_id: String,
    on_progress: Channel<TaskProgressEvent>,
) -> CoreResult<DownloadedUpdate> {
    let cancel = core.tasks.register(&task_id);
    let res = core
        .updater
        .download_update(
            &release,
            &task_id,
            move |evt| {
                let _ = on_progress.send(evt);
            },
            &cancel,
        )
        .await;
    core.tasks.finish(&task_id);
    res
}

#[tauri::command]
#[specta::specta]
pub fn updater_install(
    app: AppHandle,
    core: State<'_, OnyxCore>,
    installer_path: String,
) -> CoreResult<()> {
    core.updater.launch_installer(&installer_path)?;
    app.exit(0);
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn updater_skip_version(
    core: State<'_, OnyxCore>,
    version: Option<String>,
) -> CoreResult<GlobalSettings> {
    let mut settings = core.get_settings()?;
    settings.updates.skipped_version = version
        .map(|v| v.trim().trim_start_matches(['v', 'V']).to_string())
        .filter(|v| !v.is_empty());
    core.update_settings(settings)
}

#[tauri::command]
#[specta::specta]
pub async fn instance_get_overview(
    core: State<'_, OnyxCore>,
    id: String,
) -> CoreResult<InstanceOverview> {
    let settings = core.get_settings()?;
    core.instances.get_overview(&id, &settings).await
}

#[tauri::command]
#[specta::specta]
pub fn launch_list_log_files(
    core: State<'_, OnyxCore>,
    instance_id: String,
) -> CoreResult<Vec<InstanceLogFile>> {
    core.instances.list_log_files(&instance_id)
}

#[tauri::command]
#[specta::specta]
pub fn launch_read_log_file(
    core: State<'_, OnyxCore>,
    instance_id: String,
    kind: LogFileKind,
    file_name: String,
    max_bytes: Option<u32>,
) -> CoreResult<String> {
    core.instances
        .read_log_file(&instance_id, kind, &file_name, max_bytes)
}

#[tauri::command]
#[specta::specta]
pub fn world_list(core: State<'_, OnyxCore>, instance_id: String) -> CoreResult<Vec<WorldSummary>> {
    core.instances.list_worlds(&instance_id)
}

#[tauri::command]
#[specta::specta]
pub fn world_open_folder(
    core: State<'_, OnyxCore>,
    instance_id: String,
    folder_name: String,
) -> CoreResult<()> {
    core.instances.open_world_folder(&instance_id, &folder_name)
}

#[tauri::command]
#[specta::specta]
pub fn world_backup(
    core: State<'_, OnyxCore>,
    instance_id: String,
    folder_name: String,
) -> CoreResult<WorldBackupResult> {
    core.instances.backup_world(&instance_id, &folder_name)
}

#[tauri::command]
#[specta::specta]
pub fn world_list_backups(
    core: State<'_, OnyxCore>,
    instance_id: String,
    folder_name: Option<String>,
) -> CoreResult<Vec<WorldBackupEntry>> {
    core.instances
        .list_world_backups(&instance_id, folder_name.as_deref())
}

#[tauri::command]
#[specta::specta]
pub fn world_delete_backup(
    core: State<'_, OnyxCore>,
    instance_id: String,
    backup_file_name: String,
    move_to_trash: bool,
) -> CoreResult<()> {
    core.instances
        .delete_world_backup(&instance_id, &backup_file_name, move_to_trash)
}

#[tauri::command]
#[specta::specta]
pub fn world_restore_backup(
    core: State<'_, OnyxCore>,
    instance_id: String,
    input: WorldRestoreInput,
) -> CoreResult<WorldRestoreResult> {
    core.instances.restore_world_backup(&instance_id, input)
}

#[tauri::command]
#[specta::specta]
pub async fn world_import_zip(
    core: State<'_, OnyxCore>,
    instance_id: String,
    zip_path: String,
    target_folder_name: Option<String>,
) -> CoreResult<WorldImportResult> {
    let instances = core.instances.clone();
    tauri::async_runtime::spawn_blocking(move || {
        instances.import_world_zip(&instance_id, &zip_path, target_folder_name.as_deref())
    })
    .await
    .map_err(|err| onyx_core::CoreError::storage(format!("world import task failed: {err}")))?
}

#[tauri::command]
#[specta::specta]
pub async fn world_export_zip(
    core: State<'_, OnyxCore>,
    instance_id: String,
    folder_name: String,
    output_path: String,
) -> CoreResult<WorldExportResult> {
    let instances = core.instances.clone();
    tauri::async_runtime::spawn_blocking(move || {
        instances.export_world_zip(&instance_id, &folder_name, &output_path)
    })
    .await
    .map_err(|err| onyx_core::CoreError::storage(format!("world export task failed: {err}")))?
}

#[tauri::command]
#[specta::specta]
pub fn world_duplicate(
    core: State<'_, OnyxCore>,
    instance_id: String,
    folder_name: String,
    new_folder_name: String,
) -> CoreResult<WorldSummary> {
    core.instances
        .duplicate_world(&instance_id, &folder_name, &new_folder_name)
}

#[tauri::command]
#[specta::specta]
pub fn world_delete(
    core: State<'_, OnyxCore>,
    instance_id: String,
    folder_name: String,
    move_to_trash: bool,
) -> CoreResult<()> {
    core.instances
        .delete_world(&instance_id, &folder_name, move_to_trash)
}

#[tauri::command]
#[specta::specta]
pub fn server_list(core: State<'_, OnyxCore>, instance_id: String) -> CoreResult<Vec<SavedServer>> {
    core.instances.list_servers(&instance_id)
}

#[tauri::command]
#[specta::specta]
pub fn server_upsert(
    core: State<'_, OnyxCore>,
    instance_id: String,
    index: Option<u32>,
    input: SavedServerInput,
) -> CoreResult<Vec<SavedServer>> {
    core.instances.upsert_server(&instance_id, index, input)
}

#[tauri::command]
#[specta::specta]
pub fn server_delete(
    core: State<'_, OnyxCore>,
    instance_id: String,
    index: u32,
) -> CoreResult<Vec<SavedServer>> {
    core.instances.delete_server(&instance_id, index)
}

#[tauri::command]
#[specta::specta]
pub fn server_reorder(
    core: State<'_, OnyxCore>,
    instance_id: String,
    from_index: u32,
    to_index: u32,
) -> CoreResult<Vec<SavedServer>> {
    core.instances
        .reorder_server(&instance_id, from_index, to_index)
}

#[tauri::command]
#[specta::specta]
pub fn screenshot_list(
    core: State<'_, OnyxCore>,
    instance_id: String,
) -> CoreResult<Vec<ScreenshotEntry>> {
    core.instances.list_screenshots(&instance_id)
}

#[tauri::command]
#[specta::specta]
pub fn screenshot_rename(
    core: State<'_, OnyxCore>,
    instance_id: String,
    file_name: String,
    new_name: String,
) -> CoreResult<ScreenshotEntry> {
    core.instances
        .rename_screenshot(&instance_id, &file_name, &new_name)
}

#[tauri::command]
#[specta::specta]
pub fn screenshot_delete(
    core: State<'_, OnyxCore>,
    instance_id: String,
    file_name: String,
    move_to_trash: bool,
) -> CoreResult<()> {
    core.instances
        .delete_screenshot(&instance_id, &file_name, move_to_trash)
}

#[tauri::command]
#[specta::specta]
pub fn screenshot_open_folder(core: State<'_, OnyxCore>, instance_id: String) -> CoreResult<()> {
    core.instances.open_screenshots_folder(&instance_id)
}

#[tauri::command]
#[specta::specta]
pub fn screenshot_open_file(
    core: State<'_, OnyxCore>,
    instance_id: String,
    file_name: String,
) -> CoreResult<()> {
    core.instances
        .open_screenshot_file(&instance_id, &file_name)
}

#[tauri::command]
#[specta::specta]
pub fn screenshot_copy_to_clipboard(
    core: State<'_, OnyxCore>,
    instance_id: String,
    file_name: String,
) -> CoreResult<()> {
    core.instances
        .copy_screenshot_to_clipboard(&instance_id, &file_name)
}

#[tauri::command]
#[specta::specta]
pub async fn content_list_categories_for_kind(
    core: State<'_, OnyxCore>,
    kind: ContentKind,
) -> CoreResult<Vec<ModCategory>> {
    let cancel = CancellationToken::new();
    core.content.list_categories_for_kind(kind, &cancel).await
}

#[tauri::command]
#[specta::specta]
pub async fn content_list_versions_for_kind(
    core: State<'_, OnyxCore>,
    project_id: String,
    minecraft_version: String,
    loader: LoaderKind,
    kind: ContentKind,
) -> CoreResult<Vec<ModVersionSummary>> {
    let cancel = CancellationToken::new();
    core.content
        .list_versions_for_kind(&project_id, &minecraft_version, loader, kind, &cancel)
        .await
}

#[tauri::command]
#[specta::specta]
pub fn content_list_local_packs(
    core: State<'_, OnyxCore>,
    instance_id: String,
    kind: ContentKind,
) -> CoreResult<Vec<LocalPackItem>> {
    core.content.list_local_packs(&instance_id, kind)
}

#[tauri::command]
#[specta::specta]
pub fn content_toggle_local_pack(
    core: State<'_, OnyxCore>,
    instance_id: String,
    kind: ContentKind,
    file_name: String,
    enabled: bool,
) -> CoreResult<LocalPackItem> {
    core.content
        .toggle_local_pack(&instance_id, kind, &file_name, enabled)
}

#[tauri::command]
#[specta::specta]
pub fn content_remove_local_pack(
    core: State<'_, OnyxCore>,
    instance_id: String,
    kind: ContentKind,
    file_name: String,
    move_to_trash: bool,
) -> CoreResult<()> {
    core.content
        .remove_local_pack(&instance_id, kind, &file_name, move_to_trash)
}

#[tauri::command]
#[specta::specta]
pub fn content_import_local_pack(
    core: State<'_, OnyxCore>,
    instance_id: String,
    kind: ContentKind,
    source_path: String,
) -> CoreResult<LocalPackItem> {
    core.content
        .import_local_pack(&instance_id, kind, Path::new(&source_path))
}

#[tauri::command]
#[specta::specta]
pub fn content_open_folder(
    core: State<'_, OnyxCore>,
    instance_id: String,
    kind: ContentKind,
) -> CoreResult<()> {
    core.content.open_content_folder(&instance_id, kind)
}

#[tauri::command]
#[specta::specta]
pub async fn content_list_local_pack_versions(
    core: State<'_, OnyxCore>,
    instance_id: String,
    kind: ContentKind,
    file_name: String,
) -> CoreResult<LocalPackVersionsResponse> {
    core.content
        .list_local_pack_versions(&instance_id, kind, &file_name, &CancellationToken::new())
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn content_check_pack_updates(
    core: State<'_, OnyxCore>,
    instance_id: String,
    kind: ContentKind,
    file_names: Option<Vec<String>>,
    channel: Option<ReleaseChannel>,
    shader_loader: Option<ShaderLoaderFilter>,
) -> CoreResult<PackUpdateCheckResponse> {
    core.content
        .check_pack_updates(
            &instance_id,
            kind,
            file_names.as_deref(),
            channel,
            shader_loader,
            &CancellationToken::new(),
        )
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn content_switch_pack_version(
    core: State<'_, OnyxCore>,
    instance_id: String,
    kind: ContentKind,
    file_name: String,
    target_version_id: String,
    task_id: String,
    on_progress: Channel<TaskProgressEvent>,
) -> CoreResult<SwitchPackVersionResult> {
    let cancel = core.tasks.register(&task_id);
    let res = core
        .content
        .switch_pack_version(
            &instance_id,
            kind,
            &file_name,
            &target_version_id,
            &task_id,
            move |ev| {
                let _ = on_progress.send(ev);
            },
            &cancel,
        )
        .await;
    core.tasks.finish(&task_id);
    res
}

#[tauri::command]
#[specta::specta]
pub async fn content_enqueue_pack_updates(
    app: AppHandle,
    core: State<'_, OnyxCore>,
    instance_id: String,
    kind: ContentKind,
    updates: Vec<PackUpdateApplyInput>,
) -> CoreResult<Vec<ContentQueueItem>> {
    let observer = Arc::new(TauriContentQueueObserver { app });
    core.content_queue.enqueue_pack_updates(
        core.content.clone(),
        core.tasks.clone(),
        instance_id,
        kind,
        updates,
        Some(observer),
    )
}

#[tauri::command]
#[specta::specta]
pub async fn content_analyze_mod_install(
    core: State<'_, OnyxCore>,
    instance_id: String,
    project_id: Option<String>,
    version_id: Option<String>,
    preferred_channel: Option<ReleaseChannel>,
    include_disabled: Option<bool>,
) -> CoreResult<ModInstallAnalysis> {
    core.content
        .analyze_mod_install(
            &instance_id,
            project_id.as_deref(),
            version_id.as_deref(),
            preferred_channel,
            include_disabled.unwrap_or(false),
            &CancellationToken::new(),
        )
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn content_check_instance_conflicts(
    core: State<'_, OnyxCore>,
    instance_id: String,
    include_disabled: Option<bool>,
) -> CoreResult<InstanceDependencyReport> {
    core.content
        .check_instance_conflicts(
            &instance_id,
            include_disabled.unwrap_or(false),
            &CancellationToken::new(),
        )
        .await
}

#[tauri::command]
#[specta::specta]
pub fn datapack_list(
    core: State<'_, OnyxCore>,
    instance_id: String,
    scope: DataPackScope,
) -> CoreResult<Vec<DataPackItem>> {
    core.content.list_datapacks(&instance_id, &scope)
}

#[tauri::command]
#[specta::specta]
pub fn datapack_toggle(
    core: State<'_, OnyxCore>,
    instance_id: String,
    scope: DataPackScope,
    file_name: String,
    enabled: bool,
) -> CoreResult<DataPackItem> {
    core.content
        .toggle_datapack(&instance_id, &scope, &file_name, enabled)
}

#[tauri::command]
#[specta::specta]
pub fn datapack_remove(
    core: State<'_, OnyxCore>,
    instance_id: String,
    scope: DataPackScope,
    file_name: String,
    move_to_trash: bool,
) -> CoreResult<()> {
    core.content
        .remove_datapack(&instance_id, &scope, &file_name, move_to_trash)
}

#[tauri::command]
#[specta::specta]
pub fn datapack_import(
    core: State<'_, OnyxCore>,
    instance_id: String,
    scope: DataPackScope,
    source_path: String,
) -> CoreResult<DataPackItem> {
    core.content
        .import_datapack(&instance_id, &scope, Path::new(&source_path))
}

#[tauri::command]
#[specta::specta]
pub fn datapack_open_folder(
    core: State<'_, OnyxCore>,
    instance_id: String,
    scope: DataPackScope,
) -> CoreResult<()> {
    core.content.open_datapack_folder(&instance_id, &scope)
}

#[tauri::command]
#[specta::specta]
pub async fn datapack_install_version(
    core: State<'_, OnyxCore>,
    instance_id: String,
    scope: DataPackScope,
    version_id: String,
    task_id: String,
    on_progress: Channel<TaskProgressEvent>,
) -> CoreResult<DataPackItem> {
    let cancel = core.tasks.register(&task_id);
    let res = core
        .content
        .install_datapack_version(&instance_id, &scope, &version_id, &task_id, move |ev| {
            let _ = on_progress.send(ev);
        }, &cancel)
        .await;
    core.tasks.finish(&task_id);
    res
}

#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)]
pub async fn datapack_enqueue_install(
    app: AppHandle,
    core: State<'_, OnyxCore>,
    instance_id: String,
    scope: DataPackScope,
    title: String,
    project_id: Option<String>,
    version_id: Option<String>,
    preferred_channel: Option<ReleaseChannel>,
) -> CoreResult<ContentQueueItem> {
    let observer = Arc::new(TauriContentQueueObserver { app });
    core.content_queue.enqueue_datapack(
        core.content.clone(),
        core.tasks.clone(),
        instance_id,
        scope,
        title,
        project_id,
        version_id,
        preferred_channel,
        Some(observer),
    )
}

#[tauri::command]
#[specta::specta]
pub fn datapack_copy_global_to_world(
    core: State<'_, OnyxCore>,
    instance_id: String,
    world_folder: String,
    file_names: Option<Vec<String>>,
) -> CoreResult<DataPackCopyResult> {
    core.content
        .copy_global_datapacks_to_world(&instance_id, &world_folder, file_names.as_deref())
}

#[tauri::command]
#[specta::specta]
pub fn instance_inspect_archive(
    core: State<'_, OnyxCore>,
    archive_path: String,
) -> CoreResult<InstanceArchiveInspectResult> {
    core.content.inspect_instance_archive(&archive_path)
}

#[tauri::command]
#[specta::specta]
pub async fn instance_import_archive(
    core: State<'_, OnyxCore>,
    archive_path: String,
    input: InstanceImportArchiveInput,
    task_id: String,
    on_progress: Channel<TaskProgressEvent>,
) -> CoreResult<InstanceImportArchiveResult> {
    let cancel = core.tasks.register(&task_id);
    let res = core
        .content
        .import_instance_archive(&archive_path, input, &task_id, &cancel, move |ev| {
            let _ = on_progress.send(ev);
        })
        .await;
    core.tasks.finish(&task_id);
    res
}

#[tauri::command]
#[specta::specta]
pub async fn instance_export_zip(
    core: State<'_, OnyxCore>,
    instance_id: String,
    input: InstanceExportZipInput,
    task_id: String,
    on_progress: Channel<TaskProgressEvent>,
) -> CoreResult<InstanceExportZipResult> {
    let cancel = core.tasks.register(&task_id);
    let res = core
        .content
        .export_instance_zip(&instance_id, input, &task_id, &cancel, move |ev| {
            let _ = on_progress.send(ev);
        });
    core.tasks.finish(&task_id);
    res
}

#[tauri::command]
#[specta::specta]
pub fn curseforge_set_api_key(
    core: State<'_, OnyxCore>,
    api_key: Option<String>,
) -> CoreResult<CurseforgeApiKeyStatus> {
    core.content.curseforge_set_api_key(api_key.as_deref())
}

#[tauri::command]
#[specta::specta]
pub fn curseforge_get_api_key_status(
    core: State<'_, OnyxCore>,
) -> CoreResult<CurseforgeApiKeyStatus> {
    core.content.curseforge_get_api_key_status()
}

#[tauri::command]
#[specta::specta]
pub async fn curseforge_search(
    core: State<'_, OnyxCore>,
    query: CurseforgeSearchQuery,
) -> CoreResult<CurseforgeSearchResponse> {
    core.content
        .curseforge_search(&query, &CancellationToken::new())
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn curseforge_get_project(
    core: State<'_, OnyxCore>,
    mod_id: u32,
) -> CoreResult<CurseforgeProjectDetail> {
    core.content
        .curseforge_get_project(mod_id, &CancellationToken::new())
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn curseforge_list_files(
    core: State<'_, OnyxCore>,
    mod_id: u32,
    minecraft_version: Option<String>,
    loader: Option<LoaderKind>,
) -> CoreResult<Vec<CurseforgeFileSummary>> {
    core.content
        .curseforge_list_files(
            mod_id,
            minecraft_version.as_deref(),
            loader,
            &CancellationToken::new(),
        )
        .await
}

#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)]
pub async fn curseforge_install_file(
    core: State<'_, OnyxCore>,
    instance_id: String,
    mod_id: u32,
    file_id: u32,
    kind: CurseforgeContentKind,
    task_id: String,
    on_progress: Channel<TaskProgressEvent>,
) -> CoreResult<CurseforgeInstallFileResult> {
    let cancel = core.tasks.register(&task_id);
    let res = core
        .content
        .curseforge_install_file(
            &instance_id,
            mod_id,
            file_id,
            kind,
            &task_id,
            &cancel,
            move |ev| {
                let _ = on_progress.send(ev);
            },
        )
        .await;
    core.tasks.finish(&task_id);
    res
}

#[tauri::command]
#[specta::specta]
pub async fn curseforge_import_modpack(
    core: State<'_, OnyxCore>,
    zip_path: String,
    input: CurseforgeImportModpackInput,
    task_id: String,
    on_progress: Channel<TaskProgressEvent>,
) -> CoreResult<CurseforgeImportModpackResult> {
    let cancel = core.tasks.register(&task_id);
    let res = core
        .content
        .curseforge_import_modpack(&zip_path, input, &task_id, &cancel, move |ev| {
            let _ = on_progress.send(ev);
        })
        .await;
    core.tasks.finish(&task_id);
    res
}

#[tauri::command]
#[specta::specta]
pub async fn curseforge_watch_manual_downloads(
    core: State<'_, OnyxCore>,
    instance_id: String,
    blocked_files: Vec<CurseforgeBlockedFile>,
    downloads_dir: Option<String>,
    task_id: String,
    on_progress: Channel<TaskProgressEvent>,
) -> CoreResult<CurseforgeWatchResult> {
    let cancel = core.tasks.register(&task_id);
    let res = core
        .content
        .curseforge_watch_manual_downloads(
            &instance_id,
            blocked_files,
            downloads_dir.as_deref().map(Path::new),
            &task_id,
            &cancel,
            move |ev| {
                let _ = on_progress.send(ev);
            },
        )
        .await;
    core.tasks.finish(&task_id);
    res
}

#[tauri::command]
#[specta::specta]
pub async fn curseforge_export_modpack(
    core: State<'_, OnyxCore>,
    instance_id: String,
    input: CurseforgeExportModpackInput,
    task_id: String,
    on_progress: Channel<TaskProgressEvent>,
) -> CoreResult<CurseforgeExportModpackResult> {
    let cancel = core.tasks.register(&task_id);
    let res = core
        .content
        .curseforge_export_modpack(&instance_id, input, &task_id, &cancel, move |ev| {
            let _ = on_progress.send(ev);
        })
        .await;
    core.tasks.finish(&task_id);
    res
}

#[tauri::command]
#[specta::specta]
pub async fn content_check_mod_dependents(
    core: State<'_, OnyxCore>,
    instance_id: String,
    target_content_ids: Vec<String>,
    action: ModImpactAction,
) -> CoreResult<ModDependentsImpact> {
    core.content
        .check_mod_dependents_impact(
            &instance_id,
            &target_content_ids,
            action,
            &CancellationToken::new(),
        )
        .await
}

#[tauri::command]
#[specta::specta]
pub fn mrpack_inspect_file(
    core: State<'_, OnyxCore>,
    mrpack_path: String,
) -> CoreResult<MrpackInspectResult> {
    core.content.mrpack_inspect_file(&mrpack_path)
}

#[tauri::command]
#[specta::specta]
pub async fn mrpack_search_modpacks(
    core: State<'_, OnyxCore>,
    query: ModpackSearchQuery,
) -> CoreResult<ModSearchResponse> {
    core.content
        .mrpack_search_modpacks(&query, &CancellationToken::new())
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn mrpack_list_modpack_versions(
    core: State<'_, OnyxCore>,
    project_id: String,
    minecraft_version: Option<String>,
    loader: Option<LoaderKind>,
) -> CoreResult<Vec<ModVersionSummary>> {
    core.content
        .mrpack_list_modpack_versions(
            &project_id,
            minecraft_version.as_deref(),
            loader,
            &CancellationToken::new(),
        )
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn mrpack_import_file(
    core: State<'_, OnyxCore>,
    mrpack_path: String,
    input: MrpackImportInput,
    task_id: String,
    on_progress: Channel<TaskProgressEvent>,
) -> CoreResult<MrpackImportResult> {
    let cancel = core.tasks.register(&task_id);
    let res = core
        .content
        .mrpack_import_file(&mrpack_path, input, &task_id, &cancel, move |ev| {
            let _ = on_progress.send(ev);
        })
        .await;
    core.tasks.finish(&task_id);
    res
}

#[tauri::command]
#[specta::specta]
pub async fn mrpack_install_from_modrinth(
    core: State<'_, OnyxCore>,
    project_id: String,
    version_id: Option<String>,
    input: MrpackImportInput,
    task_id: String,
    on_progress: Channel<TaskProgressEvent>,
) -> CoreResult<MrpackImportResult> {
    let cancel = core.tasks.register(&task_id);
    let res = core
        .content
        .mrpack_install_from_modrinth(
            &project_id,
            version_id.as_deref(),
            input,
            &task_id,
            &cancel,
            move |ev| {
                let _ = on_progress.send(ev);
            },
        )
        .await;
    core.tasks.finish(&task_id);
    res
}

#[tauri::command]
#[specta::specta]
pub async fn mrpack_check_update(
    core: State<'_, OnyxCore>,
    instance_id: String,
    channel: Option<ReleaseChannel>,
) -> CoreResult<MrpackUpdateCheckResult> {
    core.content
        .mrpack_check_update(&instance_id, channel, &CancellationToken::new())
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn mrpack_update_instance(
    core: State<'_, OnyxCore>,
    instance_id: String,
    input: MrpackUpdateInput,
    task_id: String,
    on_progress: Channel<TaskProgressEvent>,
) -> CoreResult<MrpackUpdateResult> {
    let cancel = core.tasks.register(&task_id);
    let res = core
        .content
        .mrpack_update_instance(&instance_id, input, &task_id, &cancel, move |ev| {
            let _ = on_progress.send(ev);
        })
        .await;
    core.tasks.finish(&task_id);
    res
}

#[tauri::command]
#[specta::specta]
pub async fn mrpack_export_instance(
    core: State<'_, OnyxCore>,
    instance_id: String,
    input: MrpackExportInput,
    task_id: String,
    on_progress: Channel<TaskProgressEvent>,
) -> CoreResult<MrpackExportResult> {
    let cancel = core.tasks.register(&task_id);
    let res = core
        .content
        .mrpack_export_instance(&instance_id, input, &task_id, &cancel, move |ev| {
            let _ = on_progress.send(ev);
        })
        .await;
    core.tasks.finish(&task_id);
    res
}

#[tauri::command]
#[specta::specta]
pub fn skin_library_list(core: State<'_, OnyxCore>) -> CoreResult<Vec<LocalSkinEntry>> {
    core.auth.list_local_skins()
}

#[tauri::command]
#[specta::specta]
pub fn skin_library_add(
    core: State<'_, OnyxCore>,
    name: String,
    source_path: String,
    variant: SkinVariant,
) -> CoreResult<LocalSkinEntry> {
    core.auth
        .add_local_skin(&name, Path::new(&source_path), variant)
}

#[tauri::command]
#[specta::specta]
pub fn skin_library_update(
    core: State<'_, OnyxCore>,
    skin_id: String,
    name: Option<String>,
    variant: Option<SkinVariant>,
) -> CoreResult<LocalSkinEntry> {
    core.auth
        .update_local_skin(&skin_id, name.as_deref(), variant)
}

#[tauri::command]
#[specta::specta]
pub fn skin_library_remove(core: State<'_, OnyxCore>, skin_id: String) -> CoreResult<()> {
    core.auth.remove_local_skin(&skin_id)
}

#[tauri::command]
#[specta::specta]
pub fn skin_preview_file(
    core: State<'_, OnyxCore>,
    source_path: String,
    variant: SkinVariant,
) -> CoreResult<SkinPreview> {
    core.auth
        .preview_skin_file(Path::new(&source_path), variant)
}

#[tauri::command]
#[specta::specta]
pub async fn account_get_visuals(
    core: State<'_, OnyxCore>,
    account_id: String,
) -> CoreResult<AccountProfileVisuals> {
    core.auth
        .get_account_visuals(&account_id, &CancellationToken::new())
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn account_upload_skin(
    core: State<'_, OnyxCore>,
    account_id: String,
    source_path: String,
    variant: SkinVariant,
) -> CoreResult<Account> {
    core.auth
        .upload_skin(
            &account_id,
            Path::new(&source_path),
            variant,
            &CancellationToken::new(),
        )
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn account_reset_skin(
    core: State<'_, OnyxCore>,
    account_id: String,
) -> CoreResult<Account> {
    core.auth
        .reset_skin(&account_id, &CancellationToken::new())
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn account_set_cape(
    core: State<'_, OnyxCore>,
    account_id: String,
    cape_id: Option<String>,
) -> CoreResult<Account> {
    core.auth
        .set_cape(&account_id, cape_id.as_deref(), &CancellationToken::new())
        .await
}

#[tauri::command]
#[specta::specta]
pub fn account_set_offline_skin(
    core: State<'_, OnyxCore>,
    account_id: String,
    source_path: Option<String>,
    variant: SkinVariant,
) -> CoreResult<Account> {
    core.auth.set_offline_account_skin(
        &account_id,
        source_path.as_deref().map(Path::new),
        variant,
    )
}

#[tauri::command]
#[specta::specta]
pub async fn account_set_skin_variant(
    core: State<'_, OnyxCore>,
    account_id: String,
    variant: SkinVariant,
) -> CoreResult<Account> {
    core.auth
        .set_account_skin_variant(&account_id, variant, &CancellationToken::new())
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn skin_online_search(
    core: State<'_, OnyxCore>,
    query: OnlineSkinSearchQuery,
) -> CoreResult<OnlineSkinSearchResponse> {
    core.auth
        .search_online_skins(&query, &CancellationToken::new())
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn skin_online_get_detail(
    core: State<'_, OnyxCore>,
    uuid: String,
) -> CoreResult<OnlineSkinDetail> {
    core.auth
        .get_online_skin_detail(&uuid, &CancellationToken::new())
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn skin_online_lookup_player(
    core: State<'_, OnyxCore>,
    username_or_uuid: String,
) -> CoreResult<PlayerSkinLookupResult> {
    core.auth
        .lookup_player_skin(&username_or_uuid, &CancellationToken::new())
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn skin_online_preview_url(
    core: State<'_, OnyxCore>,
    texture_url: String,
    variant: SkinVariant,
) -> CoreResult<SkinPreview> {
    core.auth
        .preview_online_skin_url(&texture_url, variant, &CancellationToken::new())
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn skin_online_import_to_library(
    core: State<'_, OnyxCore>,
    name: String,
    texture_url: String,
    variant: SkinVariant,
) -> CoreResult<LocalSkinEntry> {
    core.auth
        .import_online_skin_to_library(&name, &texture_url, variant, &CancellationToken::new())
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn skin_online_apply_to_account(
    core: State<'_, OnyxCore>,
    account_id: String,
    texture_url: String,
    variant: SkinVariant,
    save_to_library: bool,
    name: Option<String>,
) -> CoreResult<OnlineSkinApplyResult> {
    core.auth
        .apply_online_skin_to_account(
            &account_id,
            &texture_url,
            variant,
            save_to_library,
            name.as_deref(),
            &CancellationToken::new(),
        )
        .await
}
