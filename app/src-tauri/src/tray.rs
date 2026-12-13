use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::image::Image;
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};
use tauri_plugin_positioner::{Position, WindowExt};

/// A blur-hide this recent means the tray click itself caused it (mouse-down
/// on the status item steals focus before the click arrives), so the click
/// should leave the popover closed rather than reopen it.
const RECENT_HIDE: Duration = Duration::from_millis(300);

/// When the popover was last hidden by losing focus.
#[derive(Default)]
pub struct LastHide(Mutex<Option<Instant>>);

impl LastHide {
    pub fn mark(&self) {
        if let Ok(mut t) = self.0.lock() {
            *t = Some(Instant::now());
        }
    }

    fn since(&self) -> Option<Duration> {
        self.0.lock().ok().and_then(|t| t.map(|i| i.elapsed()))
    }
}

/// Whether a tray click on a hidden popover should open it.
fn click_opens(since_hide: Option<Duration>) -> bool {
    since_hide.is_none_or(|d| d > RECENT_HIDE)
}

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
                let app = tray.app_handle();
                if let Some(w) = app.get_webview_window("main") {
                    if w.is_visible().unwrap_or(false) {
                        let _ = w.hide();
                    } else if click_opens(app.state::<LastHide>().since()) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn click_right_after_blur_hide_keeps_popover_closed() {
        assert!(!click_opens(Some(Duration::from_millis(80))));
    }

    #[test]
    fn click_long_after_hide_or_never_hidden_opens() {
        assert!(click_opens(None));
        assert!(click_opens(Some(Duration::from_secs(2))));
    }
}
