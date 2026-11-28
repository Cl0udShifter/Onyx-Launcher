use onyx_core::CoreResult;
use serde::Serialize;
use specta::Type;

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub name: String,
    pub core_version: String,
}

#[tauri::command]
#[specta::specta]
pub fn get_app_info() -> CoreResult<AppInfo> {
    Ok(AppInfo {
        name: "Onyx Launcher".to_string(),
        core_version: onyx_core::core_version().to_string(),
    })
}
