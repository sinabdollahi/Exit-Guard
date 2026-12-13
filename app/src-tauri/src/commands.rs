use crate::client::request;
use exitguard_core::{parse_custom_list, Request, Response, Service, Status};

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
        Response::Status(s) => Ok(s),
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
        .map(|(code, name)| (code.to_string(), name.to_string(), exitguard_core::flag(code)))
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
