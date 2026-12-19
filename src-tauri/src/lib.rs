mod commands;
mod instance_windows;
mod single_instance;

use onyx_core::OnyxCore;
use onyx_core::storage::DataPaths;
use tauri::{Emitter, Manager};
use tauri_specta::{Builder, collect_commands};
use tokio_util::sync::CancellationToken;

pub fn specta_builder() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new().commands(collect_commands![
        commands::get_app_info,
        commands::open_external_url,
        commands::cli_take_pending_action,
        commands::settings_get,
        commands::settings_update,
        commands::settings_set_proxy_password,
        commands::storage_get_usage,
        commands::storage_cleanup,
        commands::auth_list_accounts,
        commands::auth_set_active_account,
        commands::auth_remove_account,
        commands::auth_add_offline_account,
        commands::auth_login_msa_loopback,
        commands::auth_login_msa_device_code,
        commands::auth_refresh_account,
        commands::skin_library_list,
        commands::skin_library_add,
        commands::skin_library_update,
        commands::skin_library_remove,
        commands::skin_preview_file,
        commands::account_get_visuals,
        commands::account_upload_skin,
        commands::account_reset_skin,
        commands::account_set_cape,
        commands::account_set_offline_skin,
        commands::account_set_skin_variant,
        commands::skin_online_search,
        commands::skin_online_get_detail,
        commands::skin_online_lookup_player,
        commands::skin_online_preview_url,
        commands::skin_online_import_to_library,
        commands::skin_online_apply_to_account,
        commands::meta_list_minecraft_versions,
        commands::meta_list_loader_versions,
        commands::java_detect_all,
        commands::java_validate_path,
        commands::java_install_runtime,
        commands::instance_list,
        commands::instance_get,
        commands::instance_get_overview,
        commands::instance_create,
        commands::instance_update,
        commands::instance_delete,
        commands::instance_open_folder,
        commands::instance_window_open,
        commands::instance_window_close,
        commands::instance_window_focus,
        commands::instance_window_list,
        commands::instance_clone,
        commands::instance_backup_create,
        commands::instance_backup_list,
        commands::instance_backup_delete,
        commands::instance_backup_restore,
        commands::instance_backup_prune,
        commands::instance_inspect_archive,
        commands::instance_import_archive,
        commands::instance_export_zip,
        commands::group_list,
        commands::group_upsert,
        commands::group_delete,
        commands::launch_check_memory,
        commands::launch_instance,
        commands::launch_kill_instance,
        commands::launch_get_recent_logs,
        commands::launch_export_anonymized_log,
        commands::launch_list_log_files,
        commands::launch_read_log_file,
        commands::task_cancel,
        commands::world_list,
        commands::world_open_folder,
        commands::world_backup,
        commands::world_list_backups,
        commands::world_delete_backup,
        commands::world_restore_backup,
        commands::world_import_zip,
        commands::world_export_zip,
        commands::world_rename,
        commands::world_duplicate,
        commands::world_delete,
        commands::server_list,
        commands::server_upsert,
        commands::server_delete,
        commands::server_reorder,
        commands::screenshot_list,
        commands::screenshot_rename,
        commands::screenshot_delete,
        commands::screenshot_open_folder,
        commands::screenshot_open_file,
        commands::screenshot_copy_to_clipboard,
        commands::content_search_mods,
        commands::content_list_mod_versions,
        commands::content_list_versions_for_kind,
        commands::content_install_mod,
        commands::content_list_installed_mods,
        commands::content_toggle_mod,
        commands::content_remove_mod,
        commands::content_batch_toggle_mods,
        commands::content_batch_remove_mods,
        commands::content_list_installed_mod_versions,
        commands::content_switch_mod_version,
        commands::content_check_mod_updates,
        commands::content_enqueue_mod_updates,
        commands::content_list_categories,
        commands::content_list_categories_for_kind,
        commands::content_get_project,
        commands::content_install_latest,
        commands::content_enqueue_install,
        commands::content_list_install_queue,
        commands::content_clear_finished_queue,
        commands::content_list_local_packs,
        commands::content_toggle_local_pack,
        commands::content_remove_local_pack,
        commands::content_import_local_pack,
        commands::content_open_folder,
        commands::content_list_local_pack_versions,
        commands::content_check_pack_updates,
        commands::content_switch_pack_version,
        commands::content_enqueue_pack_updates,
        commands::content_analyze_mod_install,
        commands::content_check_instance_conflicts,
        commands::content_check_mod_dependents,
        commands::datapack_list,
        commands::datapack_toggle,
        commands::datapack_remove,
        commands::datapack_import,
        commands::datapack_open_folder,
        commands::datapack_install_version,
        commands::datapack_enqueue_install,
        commands::datapack_copy_global_to_world,
        commands::mrpack_inspect_file,
        commands::mrpack_search_modpacks,
        commands::mrpack_list_modpack_versions,
        commands::mrpack_import_file,
        commands::mrpack_install_from_modrinth,
        commands::mrpack_check_update,
        commands::mrpack_update_instance,
        commands::mrpack_export_instance,
        commands::curseforge_set_api_key,
        commands::curseforge_get_api_key_status,
        commands::curseforge_search,
        commands::curseforge_get_project,
        commands::curseforge_list_files,
        commands::curseforge_install_file,
        commands::curseforge_import_modpack,
        commands::curseforge_watch_manual_downloads,
        commands::curseforge_export_modpack,
        commands::updater_check,
        commands::updater_download,
        commands::updater_install,
        commands::updater_skip_version,
    ])
}

#[cfg(any(debug_assertions, test))]
fn typescript_exporter() -> specta_typescript::Typescript {
    specta_typescript::Typescript::default()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = specta_builder();

    #[cfg(debug_assertions)]
    {
        builder
            .export(typescript_exporter(), "../src/lib/bindings.ts")
            .expect("failed to export TypeScript bindings");
    }

    let parsed_cli = onyx_core::cli::parse_env_args();
    let paths = DataPaths::resolve(parsed_cli.data_dir).expect("failed to resolve Onyx dataDir");

    let single_guard = match single_instance::acquire_or_forward(paths.root(), &parsed_cli.action) {
        single_instance::InstanceLockOutcome::Primary(guard) => guard,
        single_instance::InstanceLockOutcome::ForwardedToExisting => return,
    };

    let core = OnyxCore::from_paths(paths).expect("failed to initialize OnyxCore");
    let pending_cli = single_instance::PendingCliAction::new(Some(parsed_cli.action));
    let instance_windows_registry = instance_windows::OpenInstanceWindowsRegistry::default();
    let bg_cancel = CancellationToken::new();

    let ipc_pending = pending_cli.clone();
    let bg_auth = core.auth.clone();
    let bg_launch = core.launch.clone();
    let bg_settings = core.get_settings().unwrap_or_default();
    let bg_cancel_setup = bg_cancel.clone();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(core)
        .manage(pending_cli)
        .manage(instance_windows_registry)
        .manage(bg_cancel)
        .on_window_event(|window, event| {
            let label = window.label();
            match event {
                tauri::WindowEvent::CloseRequested { .. }
                    if label == instance_windows::MAIN_WINDOW_LABEL =>
                {
                    let app = window.app_handle();
                    let registry = app.state::<instance_windows::OpenInstanceWindowsRegistry>();
                    instance_windows::close_all_instance_windows(app, &registry);
                }
                tauri::WindowEvent::Destroyed
                    if label.starts_with(instance_windows::INSTANCE_WINDOW_PREFIX) =>
                {
                    let app = window.app_handle();
                    let registry = app.state::<instance_windows::OpenInstanceWindowsRegistry>();
                    if registry.release_by_label(label).is_some() {
                        instance_windows::emit_windows_changed(app, &registry);
                    }
                }
                _ => {}
            }
        })
        .invoke_handler(builder.invoke_handler())
        .setup(move |app| {
            builder.mount_events(app);

            // Reattach to any Minecraft instances still running from before a launcher restart.
            let logs_handle = app.handle().clone();
            let state_handle = app.handle().clone();
            let rt_handle = tauri::async_runtime::handle();
            let _rt_guard = rt_handle.inner().enter();
            let _ = bg_launch.recover_running_sessions(
                bg_settings.console.max_lines as usize,
                std::sync::Arc::new(move |instance_id, entries| {
                    let _ = logs_handle.emit(
                        "instance:logs-batch",
                        serde_json::json!({
                            "instanceId": instance_id,
                            "entries": entries,
                        }),
                    );
                }),
                std::sync::Arc::new(move |ev| {
                    let _ = state_handle.emit("instance:state-changed", ev);
                }),
            );
            drop(_rt_guard);

            // Listen for secondary processes on the same dataDir via Named Pipe IPC.
            let handle = app.handle().clone();
            let pending_for_ipc = ipc_pending.clone();
            single_guard.spawn_ipc_listener(move |action| {
                if let Some(window) = handle.get_webview_window("main") {
                    let _ = window.unminimize();
                    let _ = window.show();
                    let _ = window.set_focus();
                }
                if !action.is_empty() {
                    pending_for_ipc.set(action.clone());
                    let _ = handle.emit("onyx://cli-action", action);
                }
            });
            app.manage(single_guard);

            // Start proactive background MSA token refresh (< 12h expiry when not in use).
            tauri::async_runtime::spawn(async move {
                let _ = bg_auth.spawn_background_refresh_loop(bg_cancel_setup).await;
            });

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Onyx Launcher");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_typescript_bindings() {
        specta_builder()
            .export(typescript_exporter(), "../src/lib/bindings.ts")
            .expect("failed to export TypeScript bindings");
    }
}
