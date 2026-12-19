use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use onyx_core::CoreResult;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

pub const MAIN_WINDOW_LABEL: &str = "main";
pub const INSTANCE_WINDOW_PREFIX: &str = "instance-";
pub const INSTANCE_WINDOWS_CHANGED_EVENT: &str = "instance:windows-changed";
pub const INSTANCE_WINDOW_NAVIGATE_EVENT: &str = "instance-window:navigate";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InstanceWindowResult {
    pub label: String,
    pub instance_id: String,
    pub already_open: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InstanceWindowNavigateEvent {
    pub instance_id: String,
    pub tab: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InstanceWindowsChangedEvent {
    pub open_instance_ids: Vec<String>,
}

/// Deterministic, Tauri-safe window label for an instance ID.
pub fn instance_window_label(instance_id: &str) -> String {
    let sanitized: String = instance_id
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    format!("{INSTANCE_WINDOW_PREFIX}{sanitized}")
}

pub fn format_instance_window_title(instance_name: &str) -> String {
    let trimmed = instance_name.trim();
    if trimmed.is_empty() {
        "Instancia - Onyx Launcher".to_string()
    } else {
        format!("{trimmed} - Onyx Launcher")
    }
}

fn percent_encode_query_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => {
                out.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    out
}

/// Builds the app-relative URL loaded inside an instance child window.
pub fn instance_window_url(instance_id: &str, tab: Option<&str>) -> String {
    let mut url = format!(
        "index.html?window=instance&instanceId={}",
        percent_encode_query_value(instance_id.trim())
    );
    if let Some(t) = tab.map(str::trim).filter(|s| !s.is_empty()) {
        url.push_str("&tab=");
        url.push_str(&percent_encode_query_value(t));
    }
    url
}

/// Tracks open instance child windows atomically so concurrent open requests
/// can never spawn two windows for the same instance ID.
#[derive(Clone, Default)]
pub struct OpenInstanceWindowsRegistry {
    /// Maps window label -> instance_id.
    open: Arc<Mutex<HashMap<String, String>>>,
}

impl OpenInstanceWindowsRegistry {
    /// Attempts to reserve a window slot for `instance_id`.
    /// Returns `Some(label)` if reserved, or `None` if a window for this instance is already open/opening.
    pub fn try_reserve(&self, instance_id: &str) -> Option<String> {
        let label = instance_window_label(instance_id);
        let mut guard = self.open.lock().ok()?;
        if guard.contains_key(&label) {
            return None;
        }
        guard.insert(label.clone(), instance_id.to_string());
        Some(label)
    }

    pub fn release_by_label(&self, label: &str) -> Option<String> {
        self.open.lock().ok()?.remove(label)
    }

    pub fn release_by_instance(&self, instance_id: &str) -> Option<String> {
        let label = instance_window_label(instance_id);
        self.open.lock().ok()?.remove(&label)
    }

    pub fn label_for_instance(&self, instance_id: &str) -> Option<String> {
        let label = instance_window_label(instance_id);
        let guard = self.open.lock().ok()?;
        if guard.contains_key(&label) {
            Some(label)
        } else {
            None
        }
    }

    pub fn list_open_instance_ids(&self) -> Vec<String> {
        let Ok(guard) = self.open.lock() else {
            return Vec::new();
        };
        let mut ids: Vec<String> = guard.values().cloned().collect();
        ids.sort();
        ids
    }

    pub fn list_open_labels(&self) -> Vec<String> {
        let Ok(guard) = self.open.lock() else {
            return Vec::new();
        };
        guard.keys().cloned().collect()
    }
}

/// Computes the extended window style so an owned child window still appears
/// in the Windows taskbar and minimizes to it instead of a desktop corner stub.
#[cfg(any(windows, test))]
pub(crate) fn with_appwindow_ex_style(ex_style: isize, ws_ex_appwindow: isize, ws_ex_toolwindow: isize) -> isize {
    (ex_style | ws_ex_appwindow) & !ws_ex_toolwindow
}

#[cfg(windows)]
fn ensure_windows_taskbar_button(window: &WebviewWindow) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongPtrW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
    };

    if let Ok(hwnd) = window.hwnd() {
        let raw_hwnd = hwnd.0;
        // Safety: `raw_hwnd` comes directly from Tauri's live WebviewWindow handle.
        unsafe {
            let current = GetWindowLongPtrW(raw_hwnd, GWL_EXSTYLE);
            let next = with_appwindow_ex_style(
                current,
                WS_EX_APPWINDOW as isize,
                WS_EX_TOOLWINDOW as isize,
            );
            if next != current {
                SetWindowLongPtrW(raw_hwnd, GWL_EXSTYLE, next);
                SetWindowPos(
                    raw_hwnd,
                    std::ptr::null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }
    }
}

pub fn focus_window(window: &WebviewWindow) {
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
}

pub fn emit_windows_changed(app: &AppHandle, registry: &OpenInstanceWindowsRegistry) {
    let payload = InstanceWindowsChangedEvent {
        open_instance_ids: registry.list_open_instance_ids(),
    };
    let _ = app.emit(INSTANCE_WINDOWS_CHANGED_EVENT, payload);
}

pub fn open_or_focus_instance_window(
    app: &AppHandle,
    registry: &OpenInstanceWindowsRegistry,
    instance_id: &str,
    instance_name: &str,
    tab: Option<&str>,
) -> CoreResult<InstanceWindowResult> {
    let label = instance_window_label(instance_id);

    // Reserve atomically; if already reserved, focus existing live window (or clear stale entry).
    let reserved = match registry.try_reserve(instance_id) {
        Some(lbl) => lbl,
        None => {
            if let Some(existing) = app.get_webview_window(&label) {
                focus_window(&existing);
                if let Some(t) = tab.map(str::trim).filter(|s| !s.is_empty()) {
                    let _ = existing.emit(
                        INSTANCE_WINDOW_NAVIGATE_EVENT,
                        InstanceWindowNavigateEvent {
                            instance_id: instance_id.to_string(),
                            tab: t.to_string(),
                        },
                    );
                }
                return Ok(InstanceWindowResult {
                    label,
                    instance_id: instance_id.to_string(),
                    already_open: true,
                });
            }
            // Stale entry (window was already gone before Destroyed ran); reclaim and continue.
            registry.release_by_label(&label);
            match registry.try_reserve(instance_id) {
                Some(lbl) => lbl,
                None => {
                    return Ok(InstanceWindowResult {
                        label,
                        instance_id: instance_id.to_string(),
                        already_open: true,
                    });
                }
            }
        }
    };

    let url = WebviewUrl::App(PathBuf::from(instance_window_url(instance_id, tab)));
    let title = format_instance_window_title(instance_name);

    let mut builder = WebviewWindowBuilder::new(app, &reserved, url)
        .title(title)
        .inner_size(1120.0, 720.0)
        .min_inner_size(820.0, 560.0)
        .skip_taskbar(false)
        .visible(false);

    if let Some(main_win) = app.get_webview_window(MAIN_WINDOW_LABEL) {
        // Native owned window: stays parented to `main` and closes/minimizes with it on Windows.
        builder = builder
            .parent(&main_win)
            .map_err(|err| onyx_core::CoreError::storage(format!("failed to attach parent window: {err}")))?;
    }

    let window = match builder.build() {
        Ok(win) => win,
        Err(err) => {
            registry.release_by_label(&reserved);
            return Err(onyx_core::CoreError::storage(format!(
                "failed to open instance window: {err}"
            )));
        }
    };

    #[cfg(windows)]
    ensure_windows_taskbar_button(&window);

    focus_window(&window);

    emit_windows_changed(app, registry);

    Ok(InstanceWindowResult {
        label: reserved,
        instance_id: instance_id.to_string(),
        already_open: false,
    })
}

pub fn close_instance_window(
    app: &AppHandle,
    registry: &OpenInstanceWindowsRegistry,
    instance_id: &str,
) -> bool {
    let label = instance_window_label(instance_id);
    if let Some(window) = app.get_webview_window(&label) {
        let _ = window.close();
        return true;
    }
    registry.release_by_instance(instance_id).is_some()
}

pub fn close_all_instance_windows(app: &AppHandle, registry: &OpenInstanceWindowsRegistry) {
    let labels = registry.list_open_labels();
    for label in labels {
        if let Some(window) = app.get_webview_window(&label) {
            let _ = window.close();
        } else {
            registry.release_by_label(&label);
        }
    }
}

pub fn update_instance_window_title(
    app: &AppHandle,
    registry: &OpenInstanceWindowsRegistry,
    instance_id: &str,
    new_name: &str,
) {
    if let Some(label) = registry.label_for_instance(instance_id)
        && let Some(window) = app.get_webview_window(&label)
    {
        let _ = window.set_title(&format_instance_window_title(new_name));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_is_deterministic_and_lowercase() {
        let a = instance_window_label("01M98HM1HQVD2Z1ZT89NE5JTHQ");
        let b = instance_window_label("01m98hm1hqvd2z1zt89ne5jthq");
        assert_eq!(a, "instance-01m98hm1hqvd2z1zt89ne5jthq");
        assert_eq!(a, b);
    }

    #[test]
    fn url_encodes_instance_id_and_optional_tab() {
        assert_eq!(
            instance_window_url("01ABC", None),
            "index.html?window=instance&instanceId=01ABC"
        );
        assert_eq!(
            instance_window_url("01ABC", Some("mods")),
            "index.html?window=instance&instanceId=01ABC&tab=mods"
        );
        assert_eq!(
            instance_window_url("01ABC", Some("a&b=c")),
            "index.html?window=instance&instanceId=01ABC&tab=a%26b%3Dc"
        );
    }

    #[test]
    fn title_formats_without_em_dash() {
        assert_eq!(
            format_instance_window_title("Survival 1.21.4"),
            "Survival 1.21.4 - Onyx Launcher"
        );
    }

    #[test]
    fn ex_style_enables_appwindow_and_clears_toolwindow() {
        const APPWINDOW: isize = 0x0004_0000;
        const TOOLWINDOW: isize = 0x0000_0080;
        const OTHER: isize = 0x0000_0100;
        let next = with_appwindow_ex_style(OTHER | TOOLWINDOW, APPWINDOW, TOOLWINDOW);
        assert_ne!(next & APPWINDOW, 0);
        assert_eq!(next & TOOLWINDOW, 0);
        assert_ne!(next & OTHER, 0);
    }

    #[test]
    fn registry_prevents_duplicates_and_allows_multiple_distinct_instances() {
        let reg = OpenInstanceWindowsRegistry::default();

        // First open succeeds.
        let l1 = reg.try_reserve("INST_A").expect("first reserve should succeed");
        // Duplicate open for same instance (even different casing) is rejected.
        assert!(reg.try_reserve("INST_A").is_none());
        assert!(reg.try_reserve("inst_a").is_none());

        // Different instance can open concurrently.
        let l2 = reg.try_reserve("INST_B").expect("distinct instance should succeed");
        assert_ne!(l1, l2);

        assert_eq!(
            reg.list_open_instance_ids(),
            vec!["INST_A".to_string(), "INST_B".to_string()]
        );

        // Releasing one allows re-opening it while keeping the other tracked.
        assert_eq!(reg.release_by_label(&l1), Some("INST_A".to_string()));
        assert_eq!(reg.list_open_instance_ids(), vec!["INST_B".to_string()]);
        assert!(reg.try_reserve("INST_A").is_some());

        // Releasing by instance id works cleanly.
        assert_eq!(reg.release_by_instance("INST_B"), Some("INST_B".to_string()));
        assert_eq!(reg.list_open_instance_ids(), vec!["INST_A".to_string()]);
    }
}
