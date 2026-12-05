//! Export / import al bibliotecii și al setărilor: dialogurile de fișiere.
//! Logica e în `nexusdeck_core::appdata`.

use nexusdeck_core::appdata::{self, ImportSummary};
use serde_json::Value;
use std::path::Path;
use tauri::AppHandle;

/// Exportă într-un fișier ales de utilizator. `None` dacă a anulat dialogul.
#[tauri::command]
pub async fn export_app_data(app: AppHandle, ui: Value) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let version = app.package_info().version.to_string();
    let default_name = appdata::default_export_name();
    let dialog_app = app.clone();
    let picked = tauri::async_runtime::spawn_blocking(move || {
        dialog_app
            .dialog()
            .file()
            .set_file_name(&default_name)
            .add_filter("NexusDeck backup", &["json"])
            .blocking_save_file()
    })
    .await
    .map_err(|e| e.to_string())?;
    let Some(picked) = picked else { return Ok(None) };
    let path = picked.into_path().map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        appdata::export_to(&path, &version, ui)?;
        Ok(Some(path.to_string_lossy().to_string()))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Alege un fișier de export și întoarce un rezumat, fără să schimbe nimic.
#[tauri::command]
pub async fn pick_app_data_import(app: AppHandle) -> Result<Option<ImportSummary>, String> {
    use tauri_plugin_dialog::DialogExt;
    let picked = tauri::async_runtime::spawn_blocking(move || {
        app.dialog().file().add_filter("NexusDeck backup", &["json"]).blocking_pick_file()
    })
    .await
    .map_err(|e| e.to_string())?;
    let Some(picked) = picked else { return Ok(None) };
    let path = picked.into_path().map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || appdata::read_summary(&path).map(Some))
        .await
        .map_err(|e| e.to_string())?
}

/// Aplică fișierul ales (după confirmarea din interfață). Întoarce setările interfeței.
#[tauri::command]
pub async fn apply_app_data_import(path: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || appdata::apply_import(Path::new(&path)))
        .await
        .map_err(|e| e.to_string())?
}
