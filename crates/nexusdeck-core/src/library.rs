//! Biblioteca de jocuri: modelul `Game` și fișierul games.json din directorul de configurare.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

// `default`: un câmp lipsă (ex. dintr-o versiune mai veche a fișierului) nu mai invalidează
// toată biblioteca. `extra` păstrează câmpurile pe care le setează doar UI-ul (ex. `is_installed`),
// care altfel s-ar pierde la fiecare salvare.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct Game {
    pub id: String,
    pub title: String,
    pub exe_path: String,
    pub runner_path: String,
    pub wine_prefix: Option<String>,
    #[serde(default)]
    pub save_path: Option<String>,
    pub launch_args: Option<String>,
    pub env_vars: Option<HashMap<String, String>>,
    pub use_gamemode: bool,
    pub use_mangohud: bool,
    pub cover_url: Option<String>,
    pub banner_url: Option<String>,
    pub genre: Option<String>,
    pub source: Option<String>,
    pub favorite: Option<bool>,
    pub hidden: Option<bool>,
    pub tags: Option<Vec<String>>,
    pub playtime_minutes: Option<u64>,
    pub steam_app_id: Option<String>,
    pub protondb_tier: Option<String>,
    pub protondb_updated_at: Option<u64>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// ~/.config/nexusdeck (creat dacă lipsește)
pub fn config_dir() -> PathBuf {
    let mut path = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    path.push("nexusdeck");
    let _ = std::fs::create_dir_all(&path);
    path
}

pub fn games_file_path() -> PathBuf {
    let mut path = config_dir();
    path.push("games.json");
    path
}

/// Serializează scrierile games.json: două salvări simultane foloseau același fișier .tmp
/// și puteau lăsa pe disc un JSON amestecat.
pub static GAMES_FILE_LOCK: Mutex<()> = Mutex::new(());

/// Scrie toată biblioteca (atomic: fișier temporar, apoi rename).
pub fn save_games(games: &[Game]) -> Result<(), String> {
    let _guard = GAMES_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let file_path = games_file_path();
    let temp_path = file_path.with_extension("json.tmp");

    // Compact (nu indentat): fișier mai mic, serializare și scriere mai rapide
    let json = serde_json::to_vec(&games).map_err(|e| e.to_string())?;
    std::fs::write(&temp_path, json).map_err(|e| e.to_string())?;
    std::fs::rename(temp_path, file_path).map_err(|e| e.to_string())?;

    Ok(())
}

/// Citește biblioteca. O intrare invalidă e sărită (originalul e păstrat ca .corrupt-<timp>).
pub fn load_games() -> Result<Vec<Game>, String> {
    let file_path = games_file_path();
    if !file_path.exists() {
        return Ok(Vec::new());
    }

    let _guard = GAMES_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let content = std::fs::read_to_string(&file_path).map_err(|e| e.to_string())?;

    // Fiecare joc separat: o singură intrare invalidă nu mai golește toată biblioteca
    // (înainte, orice eroare de parsare întorcea listă goală, iar prima salvare
    // de după suprascria definitiv games.json).
    let parsed: Result<Vec<serde_json::Value>, _> = serde_json::from_str(&content);
    let (games, lossy) = match parsed {
        Ok(values) => {
            let total = values.len();
            let games: Vec<Game> = values
                .into_iter()
                .filter_map(|v| serde_json::from_value(v).ok())
                .collect();
            let lossy = games.len() != total;
            (games, lossy)
        }
        Err(_) => (Vec::new(), true),
    };

    if lossy {
        // Păstrăm originalul, ca biblioteca să poată fi recuperată manual
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let backup = file_path.with_extension(format!("json.corrupt-{}", ts));
        let _ = std::fs::copy(&file_path, &backup);
        eprintln!("games.json conținea intrări invalide; copie salvată în {:?}", backup);
    }

    Ok(games)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_ui_fields_and_tolerates_missing_ones() {
        let json = r#"{"id":"steam_620","title":"Portal 2","exe_path":"steam://rungameid/620",
            "runner_path":"steam","is_installed":true,"last_played":1733300000000,
            "play_sessions":[[1733290000,3600]]}"#;
        let g: Game = serde_json::from_str(json).unwrap();
        assert_eq!(g.title, "Portal 2");
        assert!(!g.use_gamemode);
        assert_eq!(g.playtime_minutes, None);
        let back: serde_json::Value = serde_json::to_value(&g).unwrap();
        assert_eq!(back["is_installed"], true);
        assert_eq!(back["last_played"], 1733300000000u64);
        assert_eq!(back["play_sessions"][0][1], 3600);
    }
}
