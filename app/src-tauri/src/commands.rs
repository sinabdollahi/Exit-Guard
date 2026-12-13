use crate::client::request;
use crate::installer::{self, HelperInstaller, HelperState, ScriptInstaller};
use crate::tray;
use exitguard_core::{parse_custom_list, Request, Response, Service, Status};
use tauri::{AppHandle, Manager};
use tauri_plugin_autostart::ManagerExt;

async fn call(req: Request) -> Result<Response, String> {
    tauri::async_runtime::spawn_blocking(move || request(&req))
        .await
        .map_err(|e| e.to_string())?
}

async fn call_ok(req: Request) -> Result<(), String> {
    match call(req).await? {
        Response::Error { message } => Err(message),
        _ => Ok(()),
    }
}

#[tauri::command]
pub async fn status() -> Result<Status, String> {
    match call(Request::Status).await? {
        Response::Status(s) => Ok(*s),
        Response::Error { message } => Err(message),
        Response::Ok => Err("unexpected reply".into()),
    }
}

#[tauri::command]
pub async fn presets() -> Result<Vec<Service>, String> {
    Ok(exitguard_core::presets().to_vec())
}

#[tauri::command]
pub async fn countries() -> Result<Vec<(String, String, String)>, String> {
    Ok(exitguard_core::countries()
        .iter()
        .map(|(code, name)| {
            (
                code.to_string(),
                name.to_string(),
                exitguard_core::flag(code),
            )
        })
        .collect())
}

#[tauri::command]
pub async fn set_enabled(enabled: bool) -> Result<(), String> {
    call_ok(Request::SetEnabled { enabled }).await
}

#[tauri::command]
pub async fn set_services(ids: Vec<String>) -> Result<(), String> {
    call_ok(Request::SetServices { ids }).await
}

#[tauri::command]
pub async fn set_custom(lines: String) -> Result<Vec<(usize, String)>, String> {
    let (_, errors) = parse_custom_list(&lines);
    if !errors.is_empty() {
        return Ok(errors);
    }
    call_ok(Request::SetCustom { lines }).await?;
    Ok(Vec::new())
}

/// Parse-only check used while editing; never talks to the helper.
#[tauri::command]
pub fn validate_custom(lines: String) -> Vec<(usize, String)> {
    parse_custom_list(&lines).1
}

#[tauri::command]
pub async fn set_countries(codes: Vec<String>) -> Result<(), String> {
    call_ok(Request::SetCountries { codes }).await
}

#[tauri::command]
pub fn quit(app: tauri::AppHandle) {
    app.exit(0);
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn helper_state() -> Result<HelperState, String> {
    blocking(|| ScriptInstaller::from_bundle().state()).await
}

/// Installs or updates the helper (one password prompt). Err("cancelled")
/// when the user dismisses the prompt.
#[tauri::command]
pub async fn install_helper(app: AppHandle) -> Result<(), String> {
    pinned(&app, || ScriptInstaller::from_bundle().install()).await
}

#[tauri::command]
pub async fn uninstall_helper(app: AppHandle) -> Result<(), String> {
    pinned(&app, || ScriptInstaller::from_bundle().uninstall()).await?;
    // Don't leave a login item behind that relaunches (or points at a trashed) app.
    let _ = app.autolaunch().disable();
    Ok(())
}

/// Run `f` (which may show the admin password prompt) with the popover kept
/// open, then give it focus back.
async fn pinned(
    app: &AppHandle,
    f: impl FnOnce() -> Result<(), String> + Send + 'static,
) -> Result<(), String> {
    let pin = app.state::<tray::Pinned>();
    pin.set(true);
    let r = blocking(f).await;
    pin.set(false);
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.set_focus();
    }
    r?
}

#[tauri::command]
pub fn show_window(app: AppHandle) {
    tray::show(&app);
}

/// Exit country to pre-select during onboarding (only with a full VPN tunnel).
#[tauri::command]
pub async fn exit_country() -> Result<Option<String>, String> {
    blocking(installer::current_exit_country).await
}

#[tauri::command]
pub fn autostart(app: AppHandle) -> Result<bool, String> {
    app.autolaunch().is_enabled().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_autostart(app: AppHandle, on: bool) -> Result<(), String> {
    let l = app.autolaunch();
    if on { l.enable() } else { l.disable() }.map_err(|e| e.to_string())
}
