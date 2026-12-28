//! Lightweight, static system tray for IndusMukta.
//!
//! Chat lifecycle events must never mutate native menus or enqueue work on the
//! Windows UI thread. History and running sessions are already shown in the
//! webview. Keep only explicit window/navigation actions in the native tray.

use crate::state::AppState;
use std::sync::{Arc, Mutex, PoisonError};
use tauri::menu::{Menu, MenuBuilder, MenuItemBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Wry};

pub const TRAY_ID: &str = "monolith-tray";
pub const TRAY_NAVIGATE_EVENT: &str = "monolith://tray-navigate";
const OPEN: &str = "tray-open";
const NEW_CHAT: &str = "tray-new-chat";
const HISTORY: &str = "tray-history";
const EXIT: &str = "tray-exit";

// Keep the native menu resident for the life of the process. In particular,
// don't destroy or replace an HMENU while Windows is showing its popup.
static TRAY_MENU: Mutex<Option<Menu<Wry>>> = Mutex::new(None);

/// Only explicit user actions bring a hidden/minimized window to the front.
pub fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn handle_menu_event(app: &AppHandle, id: &str) {
    match id {
        EXIT => app.exit(0),
        OPEN => show_main_window(app),
        NEW_CHAT | HISTORY => {
            show_main_window(app);
            let action = if id == NEW_CHAT { "new_chat" } else { "show_sessions" };
            let _ = app.emit(TRAY_NAVIGATE_EVENT, serde_json::json!({ "action": action }));
        }
        _ => {}
    }
}

/// Called once during setup on the main thread. No runtime menu mutations.
pub async fn init_tray(app: &AppHandle, _state: &Arc<AppState>) -> tauri::Result<()> {
    let open = MenuItemBuilder::with_id(OPEN, "Open IndusMukta").build(app)?;
    let new_chat = MenuItemBuilder::with_id(NEW_CHAT, "New Chat").build(app)?;
    let history = MenuItemBuilder::with_id(HISTORY, "Conversation History").build(app)?;
    let exit = MenuItemBuilder::with_id(EXIT, "Exit").build(app)?;
    let menu = MenuBuilder::new(app)
        .item(&open)
        .item(&new_chat)
        .item(&history)
        .separator()
        .item(&exit)
        .build()?;
    let icon = app.default_window_icon().cloned()
        .ok_or_else(|| tauri::Error::AssetNotFound("default window icon".to_string()))?;

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .tooltip("IndusMukta")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| handle_menu_event(app, event.id().as_ref()))
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event {
                show_main_window(tray.app_handle());
            }
        })
        .build(app)?;

    *TRAY_MENU.lock().unwrap_or_else(PoisonError::into_inner) = Some(menu);
    Ok(())
}

// Preserve internal/IPC compatibility with older callers without dispatching
// any native menu operations during chat, session creation, or navigation.
pub async fn refresh_tray_menu(_app: &AppHandle, _state: &Arc<AppState>) -> Result<(), String> {
    Ok(())
}

pub fn is_tray_refresh_event(_event: &monolith_protocol::SessionEvent) -> bool {
    false
}

pub fn schedule_tray_refresh(_app: &AppHandle) {}

#[cfg(test)]
mod tests {
    use super::is_tray_refresh_event;
    use monolith_protocol::SessionEvent;

    #[test]
    fn chat_lifecycle_never_refreshes_native_menu() {
        assert!(!is_tray_refresh_event(&SessionEvent::TurnStarted {
            session_id: "s".into(), thread_id: "t".into(), turn_id: "turn".into(),
        }));
        assert!(!is_tray_refresh_event(&SessionEvent::TurnCompleted {
            session_id: "s".into(), thread_id: "t".into(), turn_id: "turn".into(), usage: None,
        }));
        assert!(!is_tray_refresh_event(&SessionEvent::TextDelta {
            session_id: "s".into(), thread_id: "t".into(), turn_id: "turn".into(),
            item_id: "item".into(), text: "delta".into(),
        }));
    }
}
