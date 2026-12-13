use tauri::image::Image;
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};
use tauri_plugin_positioner::{Position, WindowExt};

fn icon(state: &str) -> Image<'static> {
    // Template images: shape (not colour) shows state.
    let bytes: &[u8] = match state {
        "allowed" => include_bytes!("../icons/tray-allowed@2x.png"),
        "blocked" => include_bytes!("../icons/tray-blocked@2x.png"),
        _ => include_bytes!("../icons/tray-disabled@2x.png"),
    };
    Image::from_bytes(bytes).expect("embedded tray icon is a valid PNG")
}

pub fn build(app: &AppHandle) -> tauri::Result<TrayIcon> {
    TrayIconBuilder::with_id("main")
        .icon_templated(icon("disabled"))
        .on_tray_icon_event(|tray, event| {
            tauri_plugin_positioner::on_tray_event(tray.app_handle(), &event);
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                if let Some(w) = tray.app_handle().get_webview_window("main") {
                    if w.is_visible().unwrap_or(false) {
                        let _ = w.hide();
                    } else {
                        let _ = w.move_window(Position::TrayBottomCenter);
                        let _ = w.show();
                        let _ = w.set_focus();
                    }
                }
            }
        })
        .build(app)
}

pub fn set_state(tray: &TrayIcon, state: &str) {
    let _ = tray.set_icon_templated(Some(icon(state)));
}
