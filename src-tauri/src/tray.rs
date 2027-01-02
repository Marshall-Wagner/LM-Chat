// The icon next to the clock on Windows. While it is there, closing the window only hides it.

use crate::AppState;
use tauri::menu::MenuBuilder;
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, CloseRequestApi, Emitter, Manager, Window};

const ID: &str = "main";
/// Setting, "0" if the user doesn't want the icon
const ON: &str = "tray";
/// Setting, "1" once the user knows that closing the window doesn't quit
const TOLD: &str = "tray_told";

const STILL_HERE: &str = "LM Chat keeps running, so that you can get to it quickly. Click its icon next to the clock \
    to open it again. Windows may keep the icon behind the arrow there.\n\nTo quit, right-click the icon. If you would \
    rather quit by closing the window, turn off the system tray in Settings.";

pub fn start(app: &AppHandle) -> tauri::Result<()> {
    let menu = MenuBuilder::new(app)
        .text("open", "Open LM Chat")
        .text("chat", "New chat")
        .text("translate", "Translate")
        .separator()
        .text("quit", "Quit LM Chat")
        .build()?;
    let mut icon = TrayIconBuilder::with_id(ID)
        .tooltip("LM Chat")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "quit" => app.exit(0),
            "open" => open(app),
            place => {
                open(app);
                let _ = app.emit("tray", place);
            }
        })
        .on_tray_icon_event(|icon, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                open(icon.app_handle());
            }
        });
    if let Some(image) = app.default_window_icon() {
        icon = icon.icon(image.clone());
    }
    icon.build(app)?.set_visible(is_on(app))
}

/// Brings the window to the front, wherever it is.
pub fn open(app: &AppHandle) {
    let Some(window) = app.webview_windows().into_values().next() else { return };
    let _ = window.show();
    let _ = window.unminimize();
    let _ = window.set_focus();
}

pub fn on_close(window: &Window, api: &CloseRequestApi) {
    let app = window.app_handle();
    // Without an icon there would be no way back.
    if !is_on(app) || app.tray_by_id(ID).is_none() {
        return;
    }
    api.prevent_close();
    let _ = window.hide();

    let state = app.state::<AppState>();
    let db = &state.lock().unwrap().db;
    if !matches!(db.get_setting(TOLD), Ok(None)) {
        return;
    }
    let _ = db.set_setting(TOLD, "1");
    tauri::async_runtime::spawn(rfd::AsyncMessageDialog::new().set_title("LM Chat").set_description(STILL_HERE).show());
}

fn is_on(app: &AppHandle) -> bool {
    app.state::<AppState>().lock().unwrap().db.get_setting(ON).ok().flatten().as_deref() != Some("0")
}

#[tauri::command]
pub fn tray_set_on(app: AppHandle, on: bool) -> Result<(), String> {
    app.state::<AppState>().lock().unwrap().db.set_setting(ON, if on { "1" } else { "0" })?;
    match app.tray_by_id(ID) {
        Some(icon) => icon.set_visible(on).map_err(|e| e.to_string()),
        None if on => start(&app).map_err(|e| e.to_string()),
        None => Ok(()),
    }
}
