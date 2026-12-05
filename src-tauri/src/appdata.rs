// Export / import al bibliotecii și al setărilor NexusDeck într-un singur fișier JSON.
// Conține biblioteca (games.json, cu timpul de joc și sesiunile), configurarea emulării,
// setările tray-ului și setările interfeței (trimise de frontend din localStorage).
// NU conține sesiunile Epic / GOG (login-uri) și nici backup-urile salvărilor.

use serde::Serialize;
use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::AppHandle;

const FORMAT: &str = "nexusdeck-export";
const FORMAT_VERSION: u64 = 1;

/// (cheia din export, fișierul din ~/.config/nexusdeck)
const FILES: &[(&str, &str)] = &[
    ("games", "games.json"),
    ("emulation", "emulation.json"),
    ("tray", "tray_settings.json"),
];

#[derive(Serialize)]
pub struct ImportSummary {
    pub path: String,
    pub games: usize,
    pub exported_at: u64,
    pub app_version: String,
}

fn config_dir() -> PathBuf {
    let mut dir = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    dir.push("nexusdeck");
    dir
}

fn now_unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// AAAA-LL-ZZ (UTC) din secunde Unix, fără o dependență de dată în plus.
fn ymd(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    // Algoritmul "civil_from_days" (H. Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{:04}-{:02}-{:02}", y, m, d)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("json.import-tmp");
    fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

fn build_export(app_version: &str, ui: Value) -> Value {
    let dir = config_dir();
    let mut files = Map::new();
    for (key, file) in FILES {
        let value = fs::read_to_string(dir.join(file))
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .unwrap_or(Value::Null);
        files.insert((*key).to_string(), value);
    }
    let ui = if ui.is_object() { ui } else { Value::Object(Map::new()) };
    json!({
        "format": FORMAT,
        "version": FORMAT_VERSION,
        "app_version": app_version,
        "exported_at": now_unix(),
        "files": files,
        "ui": ui,
    })
}

/// Citește și verifică un fișier de export. Erorile sunt coduri pentru interfață.
fn read_export(path: &Path) -> Result<Value, String> {
    let raw = fs::read_to_string(path).map_err(|_| "ERR_IMPORT_READ".to_string())?;
    let doc: Value = serde_json::from_str(&raw).map_err(|_| "ERR_IMPORT_INVALID".to_string())?;
    if doc.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err("ERR_IMPORT_INVALID".into());
    }
    if doc.get("version").and_then(Value::as_u64).unwrap_or(0) > FORMAT_VERSION {
        return Err("ERR_IMPORT_NEWER".into());
    }
    let games = doc.pointer("/files/games").cloned().unwrap_or(Value::Null);
    if !games.is_null() && serde_json::from_value::<Vec<crate::Game>>(games).is_err() {
        return Err("ERR_IMPORT_INVALID".into());
    }
    Ok(doc)
}

fn summary(path: &Path, doc: &Value) -> ImportSummary {
    ImportSummary {
        path: path.to_string_lossy().to_string(),
        games: doc.pointer("/files/games").and_then(Value::as_array).map(Vec::len).unwrap_or(0),
        exported_at: doc.get("exported_at").and_then(Value::as_u64).unwrap_or(0),
        app_version: doc.get("app_version").and_then(Value::as_str).unwrap_or("").to_string(),
    }
}

/// Scrie fișierele din export în `dir`, după ce le copiază pe cele existente în
/// `dir/pre-import-<timp>/`. Întoarce setările interfeței, pe care le aplică frontend-ul.
fn apply_export(dir: &Path, doc: &Value) -> Result<Value, String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let safety = dir.join(format!("pre-import-{}", now_unix()));
    for (_, file) in FILES {
        let current = dir.join(file);
        if current.is_file() {
            fs::create_dir_all(&safety).map_err(|e| e.to_string())?;
            fs::copy(&current, safety.join(file)).map_err(|e| e.to_string())?;
        }
    }
    for (key, file) in FILES {
        let Some(value) = doc.pointer(&format!("/files/{}", key)).filter(|v| !v.is_null()) else {
            continue; // lipsea și pe PC-ul exportat: păstrăm ce există aici
        };
        let bytes = if *key == "games" {
            let games: Vec<crate::Game> =
                serde_json::from_value(value.clone()).map_err(|_| "ERR_IMPORT_INVALID".to_string())?;
            serde_json::to_vec(&games).map_err(|e| e.to_string())?
        } else {
            serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?
        };
        if *key == "games" {
            let _guard = nexusdeck_core::library::GAMES_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            write_atomic(&dir.join(file), &bytes)?;
        } else {
            write_atomic(&dir.join(file), &bytes)?;
        }
    }
    Ok(doc.get("ui").cloned().filter(Value::is_object).unwrap_or_else(|| Value::Object(Map::new())))
}

/// Exportă într-un fișier ales de utilizator. `None` dacă a anulat dialogul.
#[tauri::command]
pub async fn export_app_data(app: AppHandle, ui: Value) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let version = app.package_info().version.to_string();
    let default_name = format!("nexusdeck-backup-{}.json", ymd(now_unix()));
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
        let doc = build_export(&version, ui);
        let bytes = serde_json::to_vec_pretty(&doc).map_err(|e| e.to_string())?;
        fs::write(&path, bytes).map_err(|e| e.to_string())?;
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
    tauri::async_runtime::spawn_blocking(move || {
        let doc = read_export(&path)?;
        Ok(Some(summary(&path, &doc)))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Aplică fișierul ales (după confirmarea din interfață). Întoarce setările interfeței.
#[tauri::command]
pub async fn apply_app_data_import(path: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let doc = read_export(Path::new(&path))?;
        apply_export(&config_dir(), &doc)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ymd_formats_dates() {
        assert_eq!(ymd(0), "1970-01-01");
        assert_eq!(ymd(951_782_400), "2000-02-29");
        assert_eq!(ymd(1_796_256_000), "2026-12-03");
    }

    #[test]
    fn import_rejects_other_files_and_applies_with_safety_copy() {
        let root = std::env::temp_dir().join(format!("nexusdeck_appdata_test_{}", now_unix()));
        fs::create_dir_all(&root).unwrap();

        let other = root.join("other.json");
        fs::write(&other, br#"{"hello":1}"#).unwrap();
        assert_eq!(read_export(&other).unwrap_err(), "ERR_IMPORT_INVALID");

        let cfg = root.join("cfg");
        fs::create_dir_all(&cfg).unwrap();
        fs::write(cfg.join("games.json"), b"[]").unwrap();
        fs::write(cfg.join("tray_settings.json"), br#"{"keep":true}"#).unwrap();

        let doc = json!({
            "format": FORMAT, "version": 1, "app_version": "1.6.0", "exported_at": 1,
            "files": { "games": [{ "id": "steam_620", "title": "Portal 2" }], "emulation": null, "tray": null },
            "ui": { "nexus_language": "ro" }
        });
        let file = root.join("export.json");
        fs::write(&file, serde_json::to_vec(&doc).unwrap()).unwrap();
        let doc = read_export(&file).unwrap();
        assert_eq!(summary(&file, &doc).games, 1);

        let ui = apply_export(&cfg, &doc).unwrap();
        assert_eq!(ui["nexus_language"], "ro");
        let games: Vec<crate::Game> = serde_json::from_slice(&fs::read(cfg.join("games.json")).unwrap()).unwrap();
        assert_eq!(games[0].title, "Portal 2");
        // tray lipsea din export: rămâne cel existent
        assert_eq!(fs::read(cfg.join("tray_settings.json")).unwrap(), br#"{"keep":true}"#);
        // copia de siguranță are vechea bibliotecă
        let safety = fs::read_dir(&cfg).unwrap().flatten().find(|e| e.file_name().to_string_lossy().starts_with("pre-import-")).unwrap();
        assert_eq!(fs::read(safety.path().join("games.json")).unwrap(), b"[]");
        let _ = fs::remove_dir_all(&root);
    }
}
