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

/// Câte sesiuni de joc păstrăm per joc (la fel ca interfața web)
pub const MAX_SESSIONS_PER_GAME: usize = 500;

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl Game {
    /// Instalat, după aceleași reguli ca interfața: `is_installed` / `installed` dacă există,
    /// altfel un exe_path care nu e un link de instalare Steam
    pub fn is_installed(&self) -> bool {
        for key in ["is_installed", "installed"] {
            if let Some(v) = self.extra.get(key).and_then(|v| v.as_bool()) {
                return v;
            }
        }
        !self.exe_path.trim().is_empty() && !self.exe_path.contains("steam://install/")
    }

    /// Ultima rulare în ms: `last_played` sau sfârșitul ultimei sesiuni înregistrate
    pub fn last_played_ms(&self) -> u64 {
        let mut ms = self.extra.get("last_played").and_then(|v| v.as_f64()).unwrap_or(0.0).max(0.0) as u64;
        if let Some(last) = self.extra.get("play_sessions").and_then(|v| v.as_array()).and_then(|a| a.last()) {
            let start = last.get(0).and_then(|v| v.as_f64()).unwrap_or(0.0);
            let dur = last.get(1).and_then(|v| v.as_f64()).unwrap_or(0.0);
            ms = ms.max(((start + dur) * 1000.0) as u64);
        }
        ms
    }

    /// Jocul tocmai a pornit: îl mută primul în „Continue”
    pub fn mark_played_now(&mut self) {
        self.extra.insert("last_played".into(), serde_json::json!(now_ms()));
    }

    /// O sesiune încheiată: adaugă timpul de joc (minim un minut) și sesiunea pentru statistici.
    /// Sesiunile sub 3 secunde (lansare eșuată, instalare Steam) nu contează.
    pub fn record_session(&mut self, seconds: u64) {
        if seconds <= 2 {
            return;
        }
        let added = ((seconds as f64) / 60.0).round().max(1.0) as u64;
        self.playtime_minutes = Some(self.playtime_minutes.unwrap_or(0) + added);
        let end = now_ms() / 1000;
        let mut list = self.extra.get("play_sessions").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        list.push(serde_json::json!([end.saturating_sub(seconds), seconds]));
        if list.len() > MAX_SESSIONS_PER_GAME {
            let extra = list.len() - MAX_SESSIONS_PER_GAME;
            list.drain(0..extra);
        }
        self.extra.insert("play_sessions".into(), serde_json::Value::Array(list));
    }

    /// Istoricul din Steam (ultima rulare în ms, minute jucate): păstrează valorile mai mari
    pub fn merge_steam_history(&mut self, last_played_ms: u64, playtime_minutes: u64) -> bool {
        let mut changed = false;
        if playtime_minutes > self.playtime_minutes.unwrap_or(0) {
            self.playtime_minutes = Some(playtime_minutes);
            changed = true;
        }
        let current = self.extra.get("last_played").and_then(|v| v.as_f64()).unwrap_or(0.0) as u64;
        if last_played_ms > current {
            self.extra.insert("last_played".into(), serde_json::json!(last_played_ms));
            changed = true;
        }
        changed
    }

    /// Steam App ID: câmpul salvat sau ID-ul unui joc `steam_<id>`
    pub fn steam_id(&self) -> Option<String> {
        self.steam_app_id
            .clone()
            .filter(|s| !s.is_empty())
            .or_else(|| self.id.strip_prefix("steam_").map(String::from))
    }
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

    #[test]
    fn sessions_and_history_bookkeeping() {
        let mut g: Game = serde_json::from_str(r#"{"id":"steam_620","title":"Portal 2","exe_path":"steam://rungameid/620","playtime_minutes":10}"#).unwrap();
        assert!(g.is_installed());
        assert_eq!(g.steam_id().as_deref(), Some("620"));
        assert_eq!(g.last_played_ms(), 0);
        g.record_session(1);
        assert_eq!(g.playtime_minutes, Some(10));
        g.record_session(20);
        assert_eq!(g.playtime_minutes, Some(11)); // minim un minut
        g.record_session(3600);
        assert_eq!(g.playtime_minutes, Some(71));
        assert_eq!(g.extra["play_sessions"].as_array().unwrap().len(), 2);
        assert!(g.last_played_ms() > 0);
        g.mark_played_now();
        assert!(!g.merge_steam_history(1, 5));
        assert!(g.merge_steam_history(u64::MAX / 4, 500));
        assert_eq!(g.playtime_minutes, Some(500));
        let mut ni: Game = serde_json::from_str(r#"{"id":"x","title":"T","exe_path":"/g/x.exe","is_installed":false}"#).unwrap();
        assert!(!ni.is_installed());
        ni.mark_played_now();
        assert!(ni.last_played_ms() > 0);
    }
}
