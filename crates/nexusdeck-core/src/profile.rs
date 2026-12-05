//! Profilul unui joc (setările lui, fără căi locale) exportat într-un fișier `.nexusprofile.json`.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

use crate::library::Game;

pub const PROFILE_SCHEMA: &str = "nexusdeck-game-profile-v1";

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct ExportedGameData {
    pub title: String,
    pub runner_name: Option<String>,
    pub launch_args: Option<String>,
    pub env_vars: Option<HashMap<String, String>>,
    pub use_gamemode: bool,
    pub use_mangohud: bool,
    pub cover_url: Option<String>,
    pub banner_url: Option<String>,
    pub genre: Option<String>,
    pub source: Option<String>,
    pub tags: Option<Vec<String>>,
    pub steam_app_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gamescope: Option<serde_json::Value>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct GameProfileFile {
    pub schema: String,
    pub app_version: String,
    pub exported_at: u64,
    pub profile: ExportedGameData,
}

/// Numele de fișier propus la export
pub fn default_file_name(title: &str) -> String {
    let safe: String = title
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    format!("{}.nexusprofile.json", if safe.is_empty() { "game" } else { &safe })
}

/// Scrie profilul jocului în `dest`. `app_version`: versiunea aplicației care exportă.
pub fn export(game: Game, runner_name: Option<String>, app_version: &str, dest: &Path) -> Result<(), String> {
    let exported_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let payload = GameProfileFile {
        schema: PROFILE_SCHEMA.to_string(),
        app_version: app_version.to_string(),
        exported_at,
        profile: ExportedGameData {
            title: game.title,
            runner_name,
            launch_args: game.launch_args,
            env_vars: game.env_vars,
            use_gamemode: game.use_gamemode,
            use_mangohud: game.use_mangohud,
            cover_url: game.cover_url,
            banner_url: game.banner_url,
            genre: game.genre,
            source: game.source,
            tags: game.tags,
            steam_app_id: game.steam_app_id,
            gamescope: game.extra.get("gamescope").cloned(),
        },
    };
    let json = serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?;
    fs::write(dest, json).map_err(|e| format!("Nu s-a putut scrie fișierul: {}", e))
}

/// Citește un profil exportat
pub fn import(src: &Path) -> Result<ExportedGameData, String> {
    let content = fs::read_to_string(src).map_err(|e| format!("Nu s-a putut citi fișierul: {}", e))?;
    let parsed: GameProfileFile = serde_json::from_str(&content)
        .map_err(|_| "Fișierul selectat nu este un profil NexusDeck valid.".to_string())?;
    if parsed.schema != PROFILE_SCHEMA {
        return Err("Versiune de profil nesuportată.".to_string());
    }
    Ok(parsed.profile)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_then_import_keeps_settings() {
        let game: Game = serde_json::from_str(
            r#"{"id":"x","title":"Hollow Knight","exe_path":"/g/hk.exe","runner_path":"/r/wine","launch_args":"-fast","use_gamemode":true,"use_mangohud":false,"gamescope":{"enabled":true}}"#,
        )
        .unwrap();
        let dir = std::env::temp_dir().join(format!("nd-profile-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(default_file_name(&game.title));
        assert!(path.to_string_lossy().ends_with("Hollow_Knight.nexusprofile.json"));
        export(game, Some("GE-Proton10".into()), "1.0", &path).unwrap();
        let p = import(&path).unwrap();
        assert_eq!(p.title, "Hollow Knight");
        assert_eq!(p.launch_args.as_deref(), Some("-fast"));
        assert_eq!(p.runner_name.as_deref(), Some("GE-Proton10"));
        assert_eq!(p.gamescope, Some(serde_json::json!({"enabled": true})));
        let _ = fs::remove_dir_all(&dir);
    }
}
