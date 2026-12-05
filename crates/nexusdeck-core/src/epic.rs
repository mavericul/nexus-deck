//! Epic Games: sesiunea NexusDeck, legendary (propriu sau al lui Heroic) și ID-urile umu.
#[cfg(not(target_os = "windows"))]
use crate::launch::resolve_tilde;
use crate::library::config_dir as get_config_dir;
use serde::{Deserialize, Serialize};
#[cfg(not(target_os = "windows"))]
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(not(target_os = "windows"))]
use std::process::Command;

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct EpicSession {
    pub access_token: String,
    pub refresh_token: String,
    pub account_id: String,
    pub display_name: String,
}

/// Scrie un fișier cu token-uri vizibil doar utilizatorului curent (0600). Cu `fs::write`
/// simplu ar fi primit permisiunile implicite (de obicei 0644, citibil de orice cont local).
pub fn write_private_file(path: &Path, contents: &str) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?;
        // Fișierele existente își păstrează vechile permisiuni la `open`: le reparăm explicit
        f.set_permissions(fs::Permissions::from_mode(0o600))?;
        f.write_all(contents.as_bytes())
    }
    #[cfg(not(unix))]
    {
        fs::write(path, contents)
    }
}

pub fn get_epic_session_path() -> PathBuf {
    get_config_dir().join("epic_session.json")
}

/// Configurațiile legendary folosite de Heroic (instalare nativă și Flatpak).
pub fn heroic_legendary_dirs() -> Vec<PathBuf> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    vec![
        home.join(".config/heroic/legendaryConfig/legendary"),
        home.join(".var/app/com.heroicgameslauncher.hgl/config/heroic/legendaryConfig/legendary"),
    ]
}

pub fn legendary_dir_has_app(dir: &Path, app_name: &str) -> bool {
    fs::read_to_string(dir.join("installed.json"))
        .ok()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        .map(|json| json.get(app_name).is_some())
        .unwrap_or(false)
}

/// Jocurile instalate prin Heroic sunt înregistrate doar în legendary-ul lui Heroic.
/// Pentru ele, legendary trebuie rulat cu configurația Heroic (jocul instalat + login-ul Epic),
/// altfel `legendary launch` nu le găsește, iar pornirea directă a exe-ului eșuează
/// (ex. RDR2: „Unable to launch game, please try reinstalling the game”).
pub fn heroic_legendary_config_for(app_name: &str) -> Option<PathBuf> {
    if let Some(own) = get_legendary_config_dir() {
        if legendary_dir_has_app(&own, app_name) {
            return None;
        }
    }
    heroic_legendary_dirs()
        .into_iter()
        .find(|dir| legendary_dir_has_app(dir, app_name))
}

#[cfg(not(target_os = "windows"))]
/// Runner-ul și prefixul setate în Heroic pentru un joc (din heroic/GamesConfig/<app>.json).
/// Returnează (prefix, cale runner, tip runner: "wine" | "proton").
pub fn heroic_game_settings(
    heroic_legendary_dir: &Path,
    app_name: &str,
) -> Option<(Option<String>, Option<String>, String)> {
    // .../heroic/legendaryConfig/legendary -> .../heroic
    let heroic_root = heroic_legendary_dir.parent()?.parent()?;
    let raw = fs::read_to_string(heroic_root.join("GamesConfig").join(format!("{}.json", app_name))).ok()?;
    let json: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let cfg = json.get(app_name).unwrap_or(&json);
    let prefix = cfg["winePrefix"].as_str().map(str::trim).filter(|p| !p.is_empty()).map(resolve_tilde);
    let bin = cfg["wineVersion"]["bin"].as_str().map(str::trim).filter(|b| !b.is_empty()).map(resolve_tilde);
    let kind = cfg["wineVersion"]["type"].as_str().unwrap_or("wine").to_lowercase();
    Some((prefix, bin, kind))
}

#[cfg(not(target_os = "windows"))]
/// ID-ul umu al unui joc Epic (ca Heroic: din baza de date umu, după codename-ul Epic).
/// Permite aplicarea corecturilor automate (protonfixes) pentru joc. Rezultatul se memorează
/// în ~/.config/nexusdeck/umu_ids.json; fără rețea sau fără intrare: „umu-0”.
pub fn umu_id_for_epic(codename: &str) -> String {
    let cache_path = get_config_dir().join("umu_ids.json");
    let mut cache: HashMap<String, String> = fs::read_to_string(&cache_path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    if let Some(id) = cache.get(codename) {
        return id.clone();
    }

    let url = format!(
        "https://umu.openwinecomponents.org/umu_api.php?store=egs&codename={}",
        urlencoding::encode(codename)
    );
    let found = Command::new("curl")
        .args(["-s", "--max-time", "4", &url])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| serde_json::from_slice::<serde_json::Value>(&o.stdout).ok())
        .and_then(|json| {
            json.as_array()?
                .iter()
                .find_map(|e| e["umu_id"].as_str().map(str::to_string))
        })
        .filter(|id| id.starts_with("umu-"));

    match found {
        Some(id) => {
            cache.insert(codename.to_string(), id.clone());
            if let Ok(json) = serde_json::to_string_pretty(&cache) {
                let _ = fs::write(&cache_path, json);
            }
            id
        }
        None => "umu-0".to_string(),
    }
}

pub fn get_legendary_config_dir() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".config").join("legendary"))
}

/// Sincronizează sesiunea din ~/.config/nexusdeck/epic_session.json în ~/.config/legendary/user.json
pub fn sync_session_to_legendary() -> Result<(), String> {
    let session_file = get_epic_session_path();
    if !session_file.exists() {
        return Err("Nu există o sesiune Epic activă. Conectează-te mai întâi la Epic Games.".into());
    }

    let raw = fs::read_to_string(&session_file)
    .map_err(|e| format!("Eroare la citirea epic_session.json: {}", e))?;
    let session: EpicSession = serde_json::from_str(&raw)
    .map_err(|e| format!("Fișierul epic_session.json este invalid: {}", e))?;

    let leg_dir = get_legendary_config_dir()
    .ok_or_else(|| "Nu s-a putut determina folderul HOME.".to_string())?;
    fs::create_dir_all(&leg_dir)
    .map_err(|e| format!("Nu s-a putut crea ~/.config/legendary: {}", e))?;

    let user_json_path = leg_dir.join("user.json");

    // Dacă legendary are deja un user.json valid pentru același cont (cu token reînnoit), nu îl suprascriem
    if let Ok(existing_raw) = fs::read_to_string(&user_json_path) {
        if let Ok(existing_json) = serde_json::from_str::<serde_json::Value>(&existing_raw) {
            if existing_json["account_id"].as_str() == Some(session.account_id.as_str())
                && existing_json["expires_at"].as_str().is_some()
                {
                    return Ok(());
                }
        }
    }

    // Formatul OAuth complet așteptat de legendary (expires_at în trecut forțează auto-refresh)
    let legendary_user = serde_json::json!({
        "access_token": session.access_token,
        "refresh_token": session.refresh_token,
        "account_id": session.account_id,
        "displayName": session.display_name,
        "token_type": "eg1",
        "client_id": "34a02cf8f4414e29b15921876da36f9a",
        "expires_in": 0,
        "expires_at": "2000-01-01T00:00:00.000Z",
        "refresh_expires": 115200,
        "refresh_expires_at": "2099-01-01T00:00:00.000Z",
        "internal_client": true,
        "client_service": "launcher",
        "app": "launcher",
        "in_app_id": session.account_id
    });

    let serialized = serde_json::to_string_pretty(&legendary_user)
    .map_err(|e| format!("Eroare la serializarea user.json: {}", e))?;

    write_private_file(&user_json_path, &serialized)
    .map_err(|e| format!("Nu s-a putut scrie user.json pentru legendary: {}", e))?;

    Ok(())
}
