use std::path::Path;
use std::sync::Arc;

use onyx_core::auth::{Account, DeviceCodeChallenge};
use onyx_core::content::{
    ContentInstallTarget, ContentQueueItem, ContentQueueObserver, ContentQueueUpdatedEvent,
    InstallModResult, InstalledMod, ModCategory, ModProjectDetail, ModSearchQuery,
    ModSearchResponse, ModVersionSummary, ReleaseChannel,
};
use onyx_core::instance::{
    CreateInstanceInput, InstanceGroup, InstanceManifest, InstanceSummary, UpdateInstanceInput,
};
use onyx_core::java::{
    JavaInstallation, JavaSource, detect_all_java, install_managed_runtime, validate_java_path,
};
use onyx_core::launch::{
    InstanceStateChangedEvent, LaunchObserver, LaunchRequest, LogEntry, TaskProgressEvent,
    TaskState,
};
use onyx_core::meta::{LoaderKind, LoaderVersionSummary, MinecraftVersionSummary};
use onyx_core::storage::GlobalSettings;
use onyx_core::updater::{DownloadedUpdate, UpdateCheckResult, UpdateReleaseInfo};
use onyx_core::{CoreResult, OnyxCore};
use serde::Serialize;
use specta::Type;
use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter, State};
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
    core: State<'_, OnyxCore>,
    id: String,
    patch: UpdateInstanceInput,
) -> CoreResult<InstanceManifest> {
    core.instances.update(&id, patch)
}

#[tauri::command]
#[specta::specta]
pub fn instance_delete(
    core: State<'_, OnyxCore>,
    id: String,
    move_to_trash: bool,
) -> CoreResult<()> {
    core.instances.delete(&id, move_to_trash)
}

#[tauri::command]
#[specta::specta]
pub fn instance_open_folder(core: State<'_, OnyxCore>, id: String) -> CoreResult<()> {
    core.instances.open_folder(&id)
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
    core.content.remove_mod(&instance_id, &content_id)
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
