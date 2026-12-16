mod client;
mod commands;
mod installer;
mod tray;

use std::time::Duration;
use tauri::{Emitter, Manager, WindowEvent};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_positioner::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        // macOS can kill the webview's content process while the popover sits
        // hidden (idle, sleep, memory pressure). WebKit then shows a blank
        // page until the app restarts, so load the page again instead.
        .on_web_content_process_terminate(|webview| {
            let _ = webview.reload();
        })
        .manage(tray::LastHide::default())
        .manage(tray::Pinned::default())
        .invoke_handler(tauri::generate_handler![
            commands::status,
            commands::presets,
            commands::countries,
            commands::set_enabled,
            commands::set_services,
            commands::set_custom,
            commands::validate_custom,
            commands::set_countries,
            commands::quit,
            commands::helper_state,
            commands::install_helper,
            commands::uninstall_helper,
            commands::exit_country,
            commands::autostart,
            commands::set_autostart,
            commands::show_window,
        ])
        .setup(|app| {
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            let tray = tray::build(app.handle())?;
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let mut last_state = String::new();
                loop {
                    let (payload, state) = poll().await;
                    if state != last_state {
                        tray::set_state(&tray, &state);
                        last_state = state;
                    }
                    if let Some(w) = handle.get_webview_window("main") {
                        let _ = w.emit("status", payload);
                    }
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::Focused(false) = event {
                if window.state::<tray::Pinned>().get() {
                    return;
                }
                window.state::<tray::LastHide>().mark();
                let _ = window.hide();
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

/// One poll: (event payload, tray state key).
async fn poll() -> (serde_json::Value, String) {
    match tauri::async_runtime::spawn_blocking(|| client::request(&exitguard_core::Request::Status))
        .await
    {
        Ok(Ok(exitguard_core::Response::Status(s))) => {
            let state = s.state.clone();
            (serde_json::to_value(&s).unwrap_or_default(), state)
        }
        Ok(Err(e)) if e == "helper_not_running" => (
            serde_json::json!({ "helper": "missing" }),
            "disabled".into(),
        ),
        // Helper exists but did not answer properly: we can't vouch for protection.
        _ => (serde_json::json!({ "helper": "error" }), "blocked".into()),
    }
}
