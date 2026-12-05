// Prevents additional console window on Windows in release
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use sysinfo::{CpuRefreshKind, MemoryRefreshKind, RefreshKind, System};
use tauri::{
    menu::{Menu, MenuItem, PredefinedMenuItem, Submenu},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, LogicalSize, Manager, Size, State, WindowEvent,
};

use flate2::read::GzDecoder;
use tar::Archive;
mod appdata;
mod backup;
use nexusdeck_core::dashboard;
use nexusdeck_core::library::{config_dir as get_config_dir, games_file_path as get_games_file_path, Game};
use nexusdeck_core::gameinfo;
use nexusdeck_core::uisound;
use nexusdeck_core::throttle;
use nexusdeck_core::shortcuts;
use nexusdeck_core::emulation;
use nexusdeck_core::epic_cloud;
use nexusdeck_core::gog;
use nexusdeck_core::launch_log;
use nexusdeck_core::epic::{
    get_epic_session_path, get_legendary_config_dir, sync_session_to_legendary, write_private_file, EpicSession,
};
#[cfg(not(target_os = "windows"))]
use nexusdeck_core::epic::heroic_legendary_dirs;
use nexusdeck_core::events::Events;
use nexusdeck_core::launch::{
    command_exists, kill_game_process_blocking, launch_game_blocking, resolve_tilde, GameLaunchFailedPayload,
};
#[cfg(not(target_os = "windows"))]
use nexusdeck_core::launch::{install_egl_stub, is_rockstar_epic_game};
use nexusdeck_core::runners::{collect_available_runners, RunnerInfo};
#[cfg(target_os = "linux")]
mod refresh_rate;
mod quick_settings;



/// Evenimentele din core (stare joc, sincronizări cloud...) trimise la WebView cu aceleași nume.
fn tauri_events(app: &AppHandle) -> Events {
    let app = app.clone();
    Events::new(move |name, payload| {
        let _ = app.emit(name, payload);
    })
}

// Registrul global pentru PID-urile jocurilor
pub struct RunningProcesses(pub Arc<Mutex<HashMap<String, u32>>>);



#[derive(Serialize)]
pub struct InstallResult {
    pub success: bool,
    pub detected_exe: Option<String>,
    pub wine_prefix: String,
    pub message: String,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct SystemStats {
    pub cpu_usage: f32,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
}


pub struct AppSystemStats {
    pub sys: Mutex<System>,
}

pub struct AppHttpClient {
    pub client: reqwest::Client,
}


// -----------------------------------------------------------------------------
// COMMANDS
// -----------------------------------------------------------------------------


/// Nume de foldere care adună MAI MULTE jocuri/prefixe (sau sunt foldere de sistem/utilizator).
/// Nu le ștergem niciodată ca întreg, chiar dacă o cale salvată greșit (ex. exe direct în ~/Games)
/// ar indica spre ele.
const PROTECTED_DIR_NAMES: &[&str] = &[
    "games", "prefixes", "epic", "gog", "heroic", "lutris", "steam", ".steam", "steamapps",
    "common", "compatdata", "shadercache", "wine", ".wine", "bottles", "runners", ".nexusdeck",
    "drive_c", "pfx", "program files", "program files (x86)", "users", "windows",
    "desktop", "documents", "downloads", ".local", "share", ".config", ".var",
];

/// true dacă ștergerea recursivă a lui `dir` ar putea lua cu ea mai mult decât un singur joc:
/// rădăcina, home-ul sau un strămoș al lui, un folder direct din home, un punct de montare
/// tipic sau un folder-colecție (vezi PROTECTED_DIR_NAMES).
fn is_unsafe_delete_target(dir: &Path) -> bool {
    let canon = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    if !canon.is_absolute() {
        return true;
    }
    let depth = canon.components().count(); // `/` numără ca o componentă
    if depth <= 3 {
        return true; // /, /home, /mnt/disk, /opt/x ...
    }
    if let Some(home) = dirs::home_dir() {
        let home = fs::canonicalize(&home).unwrap_or(home);
        if home.starts_with(&canon) || canon.parent() == Some(home.as_path()) {
            return true;
        }
        // /run/media/<user>/<disc>, /media/<user>/<disc>: rădăcina unui disc montat
        if !canon.starts_with(&home)
            && (canon.starts_with("/run/media") || canon.starts_with("/media"))
            && depth <= 5
        {
            return true;
        }
    }
    let name = canon
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    PROTECTED_DIR_NAMES.contains(&name.as_str())
}

/// remove_dir_all doar dacă ținta trece de verificările de mai sus.
fn remove_dir_if_safe(dir: &Path) {
    if dir.is_dir() && !is_unsafe_delete_target(dir) {
        let _ = fs::remove_dir_all(dir);
    }
}

// -----------------------------------------------------------------------------
// DASHBOARD / INFORMAȚII DE SISTEM
// -----------------------------------------------------------------------------

// -----------------------------------------------------------------------------
// SCURTĂTURI (desktop / meniu de aplicații / Steam) ȘI `--launch <id>`
// -----------------------------------------------------------------------------

/// Jocul cerut prin `--launch <id>` la pornirea aplicației; interfața îl preia după ce încarcă biblioteca.
struct PendingLaunch(Mutex<Option<String>>);

#[tauri::command]
fn take_pending_launch(state: tauri::State<'_, PendingLaunch>) -> Option<String> {
    state.0.lock().ok().and_then(|mut g| g.take())
}

/// Descarcă o imagine (copertă / banner) pentru scurtături; doar PNG / JPG, cel mult 15 MB.
async fn fetch_shortcut_image(client: &reqwest::Client, url: &str) -> Option<(Vec<u8>, String)> {
    let url = url.trim();
    if url.is_empty() {
        return None;
    }
    let data = if url.starts_with("https://") || url.starts_with("http://") {
        let resp = client.get(url).send().await.ok()?;
        if !resp.status().is_success() || resp.content_length().unwrap_or(0) > 15 * 1024 * 1024 {
            return None;
        }
        resp.bytes().await.ok()?.to_vec()
    } else {
        let p = PathBuf::from(resolve_tilde(url.trim_start_matches("file://")));
        if fs::metadata(&p).ok()?.len() > 15 * 1024 * 1024 {
            return None;
        }
        fs::read(p).ok()?
    };
    let ext = shortcuts::image_ext(&data)?;
    Some((data, ext.to_string()))
}

#[tauri::command]
async fn create_game_shortcut(
    state: tauri::State<'_, AppHttpClient>,
    game_id: String,
    title: String,
    cover_url: Option<String>,
) -> Result<Vec<String>, String> {
    if !shortcuts::valid_game_id(&game_id) {
        return Err("ID de joc invalid.".into());
    }
    // Iconița: coperta jocului, salvată local (fișierul .desktop are nevoie de o cale)
    #[allow(unused_mut)]
    let mut icon: Option<PathBuf> = None;
    #[cfg(not(windows))]
    if let Some((data, ext)) = fetch_shortcut_image(&state.client, cover_url.as_deref().unwrap_or("")).await {
        if let Some(dir) = dirs::data_dir().map(|d| d.join("nexusdeck").join("icons")) {
            let path = dir.join(format!("{}.{}", game_id, ext));
            if fs::create_dir_all(&dir).is_ok() && fs::write(&path, &data).is_ok() {
                icon = Some(path);
            }
        }
    }
    #[cfg(windows)]
    let _ = (&state, &cover_url);
    tauri::async_runtime::spawn_blocking(move || shortcuts::create_desktop_shortcut(&game_id, &title, icon))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn add_game_to_steam(
    state: tauri::State<'_, AppHttpClient>,
    game_id: String,
    title: String,
    cover_url: Option<String>,
    banner_url: Option<String>,
) -> Result<usize, String> {
    if !shortcuts::valid_game_id(&game_id) {
        return Err("ID de joc invalid.".into());
    }
    let cover = fetch_shortcut_image(&state.client, cover_url.as_deref().unwrap_or("")).await;
    let hero = match banner_url.as_deref().filter(|b| Some(*b) != cover_url.as_deref()) {
        Some(b) => fetch_shortcut_image(&state.client, b).await,
        None => None,
    };
    tauri::async_runtime::spawn_blocking(move || {
        shortcuts::add_to_steam(&game_id, &title, shortcuts::SteamArtwork { cover, hero })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Limita de viteză pentru descărcările GOG / GE-Proton, în KiB/s (0 = nelimitat).
#[tauri::command]
fn set_download_speed_limit(kib_per_sec: u64) {
    throttle::set_limit(kib_per_sec.saturating_mul(1024));
}

#[tauri::command]
async fn get_system_info() -> Result<dashboard::SystemInfo, String> {
    tauri::async_runtime::spawn_blocking(dashboard::system_info)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_disk_report(
    games: Vec<dashboard::DiskGameRequest>,
    prefix_base: Option<String>,
) -> Result<dashboard::DiskReport, String> {
    tauri::async_runtime::spawn_blocking(move || dashboard::disk_report(games, prefix_base))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn delete_cleanup_item(path: String, kind: String, prefix_base: Option<String>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || dashboard::delete_item(&path, &kind, prefix_base))
        .await
        .map_err(|e| e.to_string())?
}

// -----------------------------------------------------------------------------
// EMULARE
// -----------------------------------------------------------------------------

#[tauri::command]
async fn get_emulation_overview() -> Result<emulation::EmulationOverview, String> {
    tauri::async_runtime::spawn_blocking(emulation::overview)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn save_emulation_config(config: emulation::EmulationConfig) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || emulation::save_config(&config))
        .await
        .map_err(|e| e.to_string())?
}

/// Instalează un emulator prin Flatpak (Flathub, --user) și raportează progresul prin
/// evenimentul `emulator-install-progress` ({ id, line }).
#[tauri::command]
async fn install_emulator(app: AppHandle, emulator_id: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let id = emulator_id.clone();
        emulation::install_emulator_flatpak(&emulator_id, |line| {
            let _ = app.emit(
                "emulator-install-progress",
                serde_json::json!({ "id": id, "line": line }),
            );
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Deschide (și creează, dacă e nevoie) folderul de ROM-uri al unui sistem.
#[tauri::command]
fn open_rom_folder(system_id: String) -> Result<(), String> {
    let folder = emulation::ensure_system_folder(&system_id)?;
    #[cfg(target_os = "windows")]
    let mut cmd = Command::new("explorer");
    #[cfg(not(target_os = "windows"))]
    let mut cmd = Command::new("xdg-open");
    spawn_and_reap(cmd.arg(&folder)).map_err(|e| format!("Nu s-a putut deschide folderul: {}", e))?;
    Ok(())
}

/// Alege un fișier BIOS și îl copiază în folderul emulatorului folosit pentru sistem.
/// Întoarce None dacă utilizatorul a închis dialogul.
#[tauri::command]
async fn import_bios(app: tauri::AppHandle, system_id: String) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    tauri::async_runtime::spawn_blocking(move || {
        // Verificăm înainte de dialog că există un folder-țintă (emulator instalat)
        emulation::bios_target_dir(&system_id)?;
        let Some(picked) = app.dialog().file().blocking_pick_file() else {
            return Ok(None);
        };
        let src = picked.into_path().map_err(|e| e.to_string())?;
        emulation::import_bios(&system_id, &src).map(|p| Some(p.to_string_lossy().to_string()))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Interfața la rata nativă a monitorului (true) sau limitată la ~60 FPS (false), pe Linux.
/// Întoarce false dacă WebKitGTK-ul instalat nu permite (versiuni mai vechi de 2.42); pe Windows,
/// WebView2 urmează oricum rata monitorului.
#[tauri::command]
async fn set_high_refresh_rate(app: AppHandle, enabled: bool) -> Result<bool, String> {
    #[cfg(target_os = "linux")]
    {
        use tauri::Manager;
        let (tx, rx) = std::sync::mpsc::channel::<bool>();
        let mut pending = 0;
        for (_, window) in app.webview_windows() {
            let tx = tx.clone();
            window
                .with_webview(move |wv| {
                    use webkit2gtk::glib::object::ObjectType;
                    use webkit2gtk::WebViewExt;
                    let ok = wv
                        .inner()
                        .settings()
                        .map(|s| unsafe { refresh_rate::set_unlimited(s.as_ptr() as *mut std::ffi::c_void, enabled) })
                        .unwrap_or(false);
                    let _ = tx.send(ok);
                })
                .map_err(|e| e.to_string())?;
            pending += 1;
        }
        drop(tx);
        // Callback-urile rulează pe thread-ul GTK: așteptăm rezultatul în afara runtime-ului async
        return tauri::async_runtime::spawn_blocking(move || {
            let mut all_ok = pending > 0;
            for _ in 0..pending {
                all_ok &= rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap_or(false);
            }
            all_ok
        })
        .await
        .map_err(|e| e.to_string());
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (app, enabled);
        Ok(true)
    }
}

/// „Minimize on Game Launch”: minimizează fereastra cât rulează un joc și o readuce în față după
#[tauri::command]
fn set_main_window_minimized(app: AppHandle, minimized: bool) -> Result<(), String> {
    if minimized {
        if let Some(window) = app.get_webview_window("main") {
            window.minimize().map_err(|e| e.to_string())?;
        }
    } else {
        show_main_window(&app);
    }
    Ok(())
}

/// Folderul de bază pentru prefixurile noi: cel ales în Launcher Config sau `~/Games/Prefixes`
fn prefix_base_dir(custom: Option<&str>) -> PathBuf {
    match custom.map(str::trim).filter(|c| !c.is_empty()) {
        Some(c) => PathBuf::from(resolve_tilde(c)),
        None => dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")).join("Games").join("Prefixes"),
    }
}

// -----------------------------------------------------------------------------
// GOG
// -----------------------------------------------------------------------------

#[derive(Serialize)]
struct GogSyncResult {
    username: String,
    games: Vec<gog::GogGame>,
}

#[tauri::command]
fn gog_status() -> Option<String> {
    gog::load_session().map(|s| s.username)
}

#[tauri::command]
async fn login_gog(state: tauri::State<'_, AppHttpClient>, code: String) -> Result<GogSyncResult, String> {
    let session = gog::login(&state.client, &code).await?;
    let games = gog::library(&state.client).await?;
    Ok(GogSyncResult { username: session.username, games })
}

#[tauri::command]
async fn sync_gog_games(state: tauri::State<'_, AppHttpClient>) -> Result<GogSyncResult, String> {
    let games = gog::library(&state.client).await?;
    let username = gog::load_session().map(|s| s.username).unwrap_or_default();
    Ok(GogSyncResult { username, games })
}

#[tauri::command]
fn logout_gog() {
    gog::logout();
}

/// Descarcă instalatorul oficial GOG și îl rulează silențios. Progresul: evenimentul `gog-install-progress`.
#[tauri::command]
async fn install_gog_game(
    app_handle: AppHandle,
    state: tauri::State<'_, AppHttpClient>,
    product_id: String,
    game_title: String,
    install_dir: Option<String>,
    prefix_base: Option<String>,
    // Actualizare: folderul jocului instalat și prefixul / runner-ul lui
    update_path: Option<String>,
    wine_prefix: Option<String>,
    runner_path: Option<String>,
) -> Result<gog::GogGame, String> {
    if product_id.is_empty() || !product_id.chars().all(|c| c.is_ascii_digit()) {
        return Err("ID GOG invalid.".into());
    }
    let base_dir = match install_dir.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
        Some(d) => PathBuf::from(resolve_tilde(d)),
        None => dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")).join("Games").join("GOG"),
    };
    #[cfg(target_os = "windows")]
    let (wine_prefix, wine_bin): (Option<PathBuf>, Option<String>) = {
        let _ = (&prefix_base, &wine_prefix, &runner_path);
        (None, None)
    };
    #[cfg(not(target_os = "windows"))]
    let (wine_prefix, wine_bin) = {
        let runners = collect_available_runners();
        let best = runners
            .iter()
            .find(|r| r.name.starts_with("Proton GE"))
            .or_else(|| runners.iter().find(|r| r.name.starts_with("NexusDeck GE")))
            .or_else(|| runners.iter().find(|r| r.name.starts_with("Lutris")))
            .or_else(|| runners.first())
            .map(|r| r.path.clone());
        let prefix = wine_prefix
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(|p| PathBuf::from(resolve_tilde(p)))
            .unwrap_or_else(|| prefix_base_dir(prefix_base.as_deref()).join("GOG").join(&product_id));
        let runner = runner_path
            .filter(|r| !r.is_empty() && r != "native" && r != "/usr/bin/wine" && Path::new(r).is_file())
            .or(best);
        (Some(prefix), runner)
    };
    let dest_override = update_path
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_dir());
    let req = gog::InstallRequest {
        product_id: product_id.clone(),
        title: game_title.clone(),
        base_dir,
        wine_prefix,
        wine_bin,
        dest_override,
    };
    let handle = app_handle.clone();
    let emit = move |p: gog::GogInstallProgress| {
        let _ = handle.emit("gog-install-progress", p);
    };
    let result = gog::install(&state.client, req, emit.clone()).await;
    let base = gog::GogInstallProgress {
        product_id,
        title: game_title,
        status: String::new(),
        percent: 0.0,
        message: String::new(),
        game: None,
    };
    match &result {
        Ok(game) => emit(gog::GogInstallProgress { status: "completed".into(), percent: 100.0, game: Some(game.clone()), ..base }),
        Err(e) if e == "cancelled" => emit(gog::GogInstallProgress { status: "cancelled".into(), ..base }),
        Err(e) => emit(gog::GogInstallProgress { status: "error".into(), message: e.clone(), ..base }),
    }
    result
}

/// Versiunile instalatoarelor GOG disponibile acum (pentru actualizări): `games` = [(product id, platformă)]
#[tauri::command]
async fn gog_installer_versions(
    state: tauri::State<'_, AppHttpClient>,
    games: Vec<(String, String)>,
) -> Result<HashMap<String, String>, String> {
    gog::installer_versions(&state.client, games).await
}

#[tauri::command]
fn cancel_gog_install() {
    gog::request_cancel();
}

/// Șterge un joc GOG instalat prin NexusDeck (folderul jocului și prefixul lui)
#[tauri::command]
async fn uninstall_gog_game(install_path: String, wine_prefix: Option<String>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = PathBuf::from(&install_path);
        if !dir.is_dir() {
            return Err("Folderul jocului nu există.".to_string());
        }
        let is_gog_dir = fs::read_dir(&dir)
            .map(|rd| rd.flatten().any(|e| {
                let n = e.file_name().to_string_lossy().to_string();
                (n.starts_with("goggame-") && n.ends_with(".info")) || n == "start.sh" || n == "gameinfo"
            }))
            .unwrap_or(false);
        if !is_gog_dir {
            return Err("Folderul nu pare a fi un joc GOG; nu a fost șters.".to_string());
        }
        remove_dir_if_safe(&dir);
        if let Some(prefix) = wine_prefix.filter(|p| p.contains("/GOG/")) {
            remove_dir_if_safe(Path::new(&prefix));
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Jocurile Epic instalate prin NexusDeck care au o actualizare disponibilă
#[tauri::command]
async fn check_epic_updates() -> Result<Vec<epic_cloud::EpicUpdate>, String> {
    if !command_exists("legendary") {
        return Ok(Vec::new());
    }
    tauri::async_runtime::spawn_blocking(|| {
        let _ = sync_session_to_legendary();
        epic_cloud::check_updates()
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Jurnalul ultimei lansări a unui joc (finalul lui, cu datele de autentificare mascate)
#[tauri::command]
async fn get_launch_log(game_id: String) -> Result<Option<launch_log::LaunchLogView>, String> {
    tauri::async_runtime::spawn_blocking(move || launch_log::read(&game_id))
        .await
        .map_err(|e| e.to_string())
}

/// Deschide jurnalul complet în editorul de text implicit
#[tauri::command]
fn open_launch_log(game_id: String) -> Result<(), String> {
    let path = launch_log::path_for(&game_id).ok_or("Jocul nu a fost încă lansat din NexusDeck.")?;
    #[cfg(target_os = "windows")]
    let mut cmd = Command::new("notepad");
    #[cfg(not(target_os = "windows"))]
    let mut cmd = Command::new("xdg-open");
    spawn_and_reap(cmd.arg(&path)).map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
async fn create_rom_folders() -> Result<usize, String> {
    tauri::async_runtime::spawn_blocking(emulation::create_missing_rom_folders)
        .await
        .map_err(|e| e.to_string())?
}

/// Descarcă și instalează core-ul RetroArch recomandat pentru un sistem (de pe buildbot-ul
/// oficial libretro). Dacă primul core nu e disponibil, îl încearcă pe următorul. Întoarce numele lui.
#[tauri::command]
async fn install_retroarch_core(system_id: String) -> Result<String, String> {
    let cores_dir = tauri::async_runtime::spawn_blocking(emulation::retroarch_cores_dir)
        .await
        .map_err(|e| e.to_string())??;
    let candidates = emulation::core_candidates(&system_id);
    if candidates.is_empty() {
        return Err("Sistemul nu folosește core-uri RetroArch.".into());
    }

    // Client propriu: cel comun are timeout de 10 s, prea puțin pentru core-urile mari
    let client = reqwest::Client::builder()
        .user_agent("NexusDeck-Launcher/1.0")
        .connect_timeout(std::time::Duration::from_secs(15))
        .timeout(std::time::Duration::from_secs(300))
        .build()
        .map_err(|e| e.to_string())?;

    let mut last_err = String::new();
    for core in candidates {
        let url = emulation::core_download_url(&core);
        let resp = match client.get(&url).send().await {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                last_err = format!("{}: HTTP {}", core, r.status());
                continue;
            }
            Err(e) => {
                last_err = format!("{}: {}", core, e);
                continue;
            }
        };
        let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
        let dir = cores_dir.clone();
        let core_name = core.clone();
        let result = tauri::async_runtime::spawn_blocking(move || {
            emulation::install_core_from_zip(&bytes, &core_name, &dir)
        })
        .await
        .map_err(|e| e.to_string())?;
        match result {
            Ok(_) => return Ok(core),
            Err(e) => last_err = e,
        }
    }
    Err(format!("Nu s-a putut instala niciun core: {}", last_err))
}

/// Scanează folderele de ROM-uri și întoarce jocurile găsite (ca intrări de bibliotecă).
#[tauri::command]
async fn scan_roms() -> Result<Vec<Game>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        emulation::scan_all()
            .into_iter()
            .map(|rom| {
                let mut extra = serde_json::Map::new();
                extra.insert("system".into(), serde_json::Value::String(rom.system.clone()));
                extra.insert("is_installed".into(), serde_json::Value::Bool(true));
                Game {
                    id: rom.id,
                    title: rom.title,
                    exe_path: rom.path,
                    source: Some("emulator".to_string()),
                    cover_url: Some(rom.cover_url),
                    favorite: Some(false),
                    hidden: Some(false),
                    tags: Some(vec![]),
                    playtime_minutes: Some(0),
                    extra,
                    ..Default::default()
                }
            })
            .collect()
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn uninstall_game_files(exe_path: String, wine_prefix: Option<String>) -> Result<(), String> {
    // remove_dir_all poate dura mult (jocuri de zeci de GB). Într-un `fn` simplu ar rula
    // pe thread-ul principal și ar îngheța fereastra.
    tauri::async_runtime::spawn_blocking(move || uninstall_game_files_blocking(exe_path, wine_prefix))
        .await
        .map_err(|e| e.to_string())?
}

fn uninstall_game_files_blocking(exe_path: String, wine_prefix: Option<String>) -> Result<(), String> {
    if !exe_path.is_empty() && !exe_path.starts_with("steam://") {
        let path = std::path::Path::new(&exe_path);
        if let Some(parent) = path.parent() {
            let path_str = parent.to_string_lossy();
            if path_str.len() > 10 && (path_str.contains("Games") || path_str.contains("wine") || path_str.contains("prefix") || path_str.contains("lutris")) {
                remove_dir_if_safe(parent);
            }
        }
    }

    if let Some(prefix) = wine_prefix {
        let prefix = resolve_tilde(prefix.trim());
        if !prefix.is_empty() && prefix.len() > 5 {
            remove_dir_if_safe(std::path::Path::new(&prefix));
        }
    }

    Ok(())
}


#[derive(Serialize, Deserialize, Clone)]
pub struct GitHubReleaseAsset {
    pub name: String,
    pub browser_download_url: String,
    pub size: u64,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct GitHubRelease {
    pub tag_name: String,
    pub published_at: String,
    pub assets: Vec<GitHubReleaseAsset>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct AvailableRunnerRelease {
    pub tag_name: String,
    pub published_at: String,
    pub download_url: String,
    pub asset_name: String,
    pub size_mb: u64,
    pub installed: bool,
}

#[tauri::command]
async fn fetch_available_runners() -> Result<Vec<AvailableRunnerRelease>, String> {
    let client = reqwest::Client::builder()
    .user_agent("NexusDeck-Launcher/1.0")
    .build()
    .map_err(|e| e.to_string())?;

    let resp = client
    .get("https://api.github.com/repos/GloriousEggroll/proton-ge-custom/releases?per_page=12")
    .send()
    .await
    .map_err(|e| format!("Eroare rețea GitHub: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!("GitHub API a returnat status: {}", resp.status()));
    }

    let releases: Vec<GitHubRelease> = resp
    .json()
    .await
    .map_err(|e| format!("Eroare parsare JSON: {}", e))?;

    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
    let custom_dir = PathBuf::from(&home).join(".nexusdeck").join("runners");

    let mut results = Vec::new();
    for rel in releases {
        if let Some(asset) = rel.assets.iter().find(|a| a.name.ends_with(".tar.gz")) {
            let folder_name = asset.name.trim_end_matches(".tar.gz");
            // Instalat prin NexusDeck sau deja prezent în folderul de tool-uri al Steam
            let installed = custom_dir.join(folder_name).exists()
                || PathBuf::from(&home).join(".steam/root/compatibilitytools.d").join(folder_name).exists();

            results.push(AvailableRunnerRelease {
                tag_name: rel.tag_name,
                published_at: rel.published_at.split('T').next().unwrap_or("").to_string(),
                         download_url: asset.browser_download_url.clone(),
                         asset_name: asset.name.clone(),
                         size_mb: asset.size / (1024 * 1024),
                         installed,
            });
        }
    }

    Ok(results)
}

/// Acceptăm arhive de runner doar de pe pagina de release-uri a proiectului GE-Proton.
/// (GitHub redirecționează apoi spre CDN-ul lui; verificăm doar URL-ul inițial.)
fn is_allowed_runner_url(url: &str) -> bool {
    match reqwest::Url::parse(url) {
        Ok(u) => {
            u.scheme() == "https"
                && u.host_str() == Some("github.com")
                && u.path().starts_with("/GloriousEggroll/proton-ge-custom/releases/download/")
        }
        Err(_) => false,
    }
}

/// Descarcă arhiva direct pe disc (nu o ține în memorie) și raportează progresul real.
async fn download_runner_archive(
    app: &AppHandle,
    tag_name: &str,
    asset_name: &str,
    url: &str,
    dest: &Path,
) -> Result<(), String> {
    use std::io::Write;

    let client = reqwest::Client::builder()
        .user_agent("NexusDeck-Launcher/1.0")
        .connect_timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;

    let mut resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Eroare descărcare: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!("Descărcare eșuată (HTTP {})", resp.status()));
    }

    let total = resp.content_length().unwrap_or(0);
    let file = fs::File::create(dest).map_err(|e| format!("Nu s-a putut crea fișierul temporar: {}", e))?;
    // Buffer mare: scrierile pe disc au loc o dată pe ~1 MiB, nu la fiecare pachet de rețea
    let mut writer = std::io::BufWriter::with_capacity(1 << 20, file);

    let mut downloaded: u64 = 0;
    let mut last_percent: i64 = -1;
    let mut throttle = throttle::Throttle::new();

    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Eroare citire arhivă: {}", e))?
    {
        writer
            .write_all(&chunk)
            .map_err(|e| format!("Eroare scriere pe disc: {}", e))?;
        downloaded += chunk.len() as u64;
        throttle.after_chunk(chunk.len()).await;

        if total > 0 {
            let percent = (downloaded * 100 / total) as i64;
            if percent != last_percent {
                last_percent = percent;
                let _ = app.emit(
                    "runner-install-progress",
                    serde_json::json!({
                        "tag": tag_name,
                        "stage": "downloading",
                        "percent": percent,
                        "message": format!("Se descarcă {}... {}%", asset_name, percent)
                    }),
                );
            }
        }
    }

    writer
        .flush()
        .map_err(|e| format!("Eroare scriere pe disc: {}", e))?;

    if total > 0 && downloaded != total {
        return Err("Descărcare incompletă. Încearcă din nou.".to_string());
    }
    Ok(())
}

/// Dezarhivează într-un folder temporar și abia apoi mută rezultatul în `runners/`:
/// o eroare la jumătate nu mai lasă un runner pe jumătate instalat, care ar apărea ca „instalat".
fn extract_runner_archive(
    archive_path: &Path,
    extract_dir: &Path,
    runners_dir: &Path,
) -> Result<(), String> {
    let _ = fs::remove_dir_all(extract_dir);
    fs::create_dir_all(extract_dir).map_err(|e| e.to_string())?;

    let file = fs::File::open(archive_path).map_err(|e| format!("Eroare citire arhivă: {}", e))?;
    let tar = GzDecoder::new(std::io::BufReader::new(file));
    let mut archive = Archive::new(tar);
    archive
        .unpack(extract_dir)
        .map_err(|e| format!("Eroare dezarhivare: {}", e))?;

    let mut moved = 0usize;
    for entry in fs::read_dir(extract_dir).map_err(|e| e.to_string())?.flatten() {
        let dest = runners_dir.join(entry.file_name());
        // Reinstalare: o înlocuim pe cea veche abia acum, după ce noua versiune s-a extras cu succes
        if dest.is_dir() {
            fs::remove_dir_all(&dest).map_err(|e| format!("Nu s-a putut înlocui versiunea veche: {}", e))?;
        } else if dest.exists() {
            fs::remove_file(&dest).map_err(|e| e.to_string())?;
        }
        fs::rename(entry.path(), &dest)
            .map_err(|e| format!("Nu s-a putut finaliza instalarea: {}", e))?;
        moved += 1;
    }

    if moved == 0 {
        return Err("Arhiva descărcată este goală.".to_string());
    }
    Ok(())
}

#[tauri::command]
async fn install_runner_release(
    app: AppHandle,
    tag_name: String,
    download_url: String,
    asset_name: String,
) -> Result<String, String> {
    if !is_allowed_runner_url(&download_url) {
        return Err("URL de descărcare nepermis.".to_string());
    }

    // Tag-ul intră în numele fișierelor temporare: păstrăm doar caractere sigure
    let safe_tag: String = tag_name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-' || *c == '_')
        .collect();
    if safe_tag.is_empty() {
        return Err("Tag invalid.".to_string());
    }

    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
    let runners_dir = PathBuf::from(&home).join(".nexusdeck").join("runners");
    fs::create_dir_all(&runners_dir).map_err(|e| e.to_string())?;

    let archive_path = runners_dir.join(format!(".download-{}.tar.gz", safe_tag));
    let extract_dir = runners_dir.join(format!(".extract-{}", safe_tag));

    let _ = app.emit(
        "runner-install-progress",
        serde_json::json!({
            "tag": tag_name,
            "stage": "downloading",
            "percent": 0,
            "message": format!("Se descarcă {}...", asset_name)
        }),
    );

    if let Err(e) =
        download_runner_archive(&app, &tag_name, &asset_name, &download_url, &archive_path).await
    {
        let _ = fs::remove_file(&archive_path);
        return Err(e);
    }

    let _ = app.emit(
        "runner-install-progress",
        serde_json::json!({
            "tag": tag_name,
            "stage": "extracting",
            "message": "Se dezarhivează în ~/.nexusdeck/runners..."
        }),
    );

    let (archive_for_task, extract_for_task, runners_for_task) =
        (archive_path.clone(), extract_dir.clone(), runners_dir.clone());
    let result = tauri::async_runtime::spawn_blocking(move || {
        extract_runner_archive(&archive_for_task, &extract_for_task, &runners_for_task)
    })
    .await
    .map_err(|e| e.to_string());

    // Curățenie, indiferent de rezultat
    let _ = fs::remove_file(&archive_path);
    let _ = fs::remove_dir_all(&extract_dir);

    result??;

    Ok(format!("{} a fost instalat cu succes!", tag_name))
}

#[tauri::command]
async fn delete_custom_runner(runner_path: String) -> Result<(), String> {
    // remove_dir_all pe un runner de ~1 GB nu are ce căuta pe thread-ul principal
    tauri::async_runtime::spawn_blocking(move || delete_custom_runner_blocking(runner_path))
        .await
        .map_err(|e| e.to_string())?
}

fn delete_custom_runner_blocking(runner_path: String) -> Result<(), String> {
    let not_allowed = || "Poți șterge doar runner-ii instalați în ~/.nexusdeck/runners.".to_string();

    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
    let allowed_base = PathBuf::from(&home).join(".nexusdeck").join("runners");
    let raw_target = PathBuf::from(&runner_path);

    // `starts_with` compară lexical: `~/.nexusdeck/runners/..` ar trece de verificare de mai jos
    // și ar șterge tot `~/.nexusdeck`. Refuzăm orice cale cu componente `..`.
    if raw_target
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(not_allowed());
    }

    // Dacă primim .../GE-Proton9-20/files/bin/wine, urcăm la folderul GE-Proton9-20
    let target = raw_target
    .ancestors()
    .find(|p| p.parent() == Some(allowed_base.as_path()))
    .map(|p| p.to_path_buf())
    .unwrap_or(raw_target);

    if !target.starts_with(&allowed_base) || target == allowed_base {
        return Err(not_allowed());
    }

    if target.exists() {
        // A doua verificare, pe calea reală: un symlink din runners/ nu trebuie să ne scoată din folder
        if let (Ok(canon_target), Ok(canon_base)) =
            (fs::canonicalize(&target), fs::canonicalize(&allowed_base))
        {
            if !canon_target.starts_with(&canon_base) || canon_target == canon_base {
                return Err(not_allowed());
            }
        }
        fs::remove_dir_all(&target).map_err(|e| format!("Nu s-a putut șterge: {}", e))?;
    }
    Ok(())
}

#[derive(Serialize)]
pub struct BpDeviceStatus {
    pub network_type: String, // "wifi" | "ethernet" | "offline"
    pub network_name: String, // SSID-ul Wi-Fi, "Ethernet" sau "Offline"
    pub wifi_signal: u8,
    pub has_battery: bool,
    pub battery_percent: u8,
    pub is_charging: bool,
    /// Bateria controllerului, dacă driverul o raportează (interfața o arată doar cu un controller conectat)
    pub controller_battery: Option<u8>,
    pub controller_charging: bool,
}

/// Bateria primului controller găsit: (procent, se încarcă).
#[cfg(target_os = "linux")]
fn controller_battery() -> (Option<u8>, bool) {
    // Driverele de controller își numesc bateria după ele: ps-controller-battery-* (DualSense / DS4),
    // sony_controller_battery_*, nintendo_switch_controller_battery_*, xpadneo / xone, hid-*-battery (Bluetooth).
    // Mouse-urile Logitech (hidpp_battery_*) au și ele scope=Device, așa că le sărim.
    const NAMES: &[&str] = &["controller", "gamepad", "xpadneo", "xbox", "gip", "dualsense", "wiimote", "hid-"];
    let Ok(entries) = std::fs::read_dir("/sys/class/power_supply") else { return (None, false) };
    let mut found: Vec<(String, u8, bool)> = Vec::new();
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_lowercase();
        if name.starts_with("bat") || name.contains("hidpp") || !NAMES.iter().any(|n| name.contains(n)) {
            continue;
        }
        let base = e.path();
        let read = |f: &str| std::fs::read_to_string(base.join(f)).map(|s| s.trim().to_string()).unwrap_or_default();
        if read("scope") != "Device" {
            continue;
        }
        let pct = read("capacity").parse::<u8>().ok().or_else(|| match read("capacity_level").as_str() {
            "Full" => Some(100),
            "High" => Some(80),
            "Normal" => Some(55),
            "Low" => Some(20),
            "Critical" => Some(5),
            _ => None,
        });
        if let Some(pct) = pct {
            let status = read("status").to_lowercase();
            found.push((name, pct.min(100), status == "charging" || status == "full"));
        }
    }
    found.sort();
    found.into_iter().next().map_or((None, false), |(_, p, c)| (Some(p), c))
}

#[cfg(target_os = "windows")]
fn controller_battery() -> (Option<u8>, bool) {
    // XInput (controllerele Xbox), încărcat dinamic: fără dependențe noi la link
    #[repr(C)]
    struct BatteryInfo {
        battery_type: u8,
        battery_level: u8,
    }
    type GetBattery = unsafe extern "system" fn(u32, u8, *mut BatteryInfo) -> u32;
    extern "system" {
        fn LoadLibraryW(name: *const u16) -> *mut std::ffi::c_void;
        fn GetProcAddress(module: *mut std::ffi::c_void, name: *const u8) -> *mut std::ffi::c_void;
    }
    unsafe {
        let dll: Vec<u16> = "xinput1_4.dll\0".encode_utf16().collect();
        let module = LoadLibraryW(dll.as_ptr());
        if module.is_null() {
            return (None, false);
        }
        let proc = GetProcAddress(module, b"XInputGetBatteryInformation\0".as_ptr());
        if proc.is_null() {
            return (None, false);
        }
        let get: GetBattery = std::mem::transmute(proc);
        for user in 0..4u32 {
            let mut info = BatteryInfo { battery_type: 0, battery_level: 0 };
            // 0 = ERROR_SUCCESS; tipul 0 = deconectat, 1 = cu fir (fără baterie de arătat)
            if get(user, 0, &mut info) == 0 && info.battery_type >= 2 {
                let pct = match info.battery_level {
                    0 => 5,
                    1 => 30,
                    2 => 65,
                    _ => 100,
                };
                return (Some(pct), false);
            }
        }
        (None, false)
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn controller_battery() -> (Option<u8>, bool) {
    (None, false)
}

#[tauri::command]
async fn get_bp_device_status() -> BpDeviceStatus {
    tauri::async_runtime::spawn_blocking(move || {
        // Pe Windows nu citim încă starea reală a rețelei/bateriei (valori neutre)
        #[cfg(target_os = "windows")]
        let (network_type, network_name, wifi_signal, has_battery, battery_percent, is_charging) =
            ("ethernet".to_string(), "Online".to_string(), 0u8, false, 0u8, false);

        #[cfg(not(target_os = "windows"))]
        let mut network_type = "offline".to_string();
        #[cfg(not(target_os = "windows"))]
        let mut network_name = "Offline".to_string();
        #[cfg(not(target_os = "windows"))]
        let mut wifi_signal: u8 = 0;
        #[cfg(not(target_os = "windows"))]
        let mut has_battery = false;
        #[cfg(not(target_os = "windows"))]
        let mut battery_percent: u8 = 0;
        #[cfg(not(target_os = "windows"))]
        let mut is_charging = false;

        #[cfg(target_os = "linux")]
        {
            if let Ok(entries) = std::fs::read_dir("/sys/class/net") {
                for entry in entries.flatten() {
                    let iface = entry.file_name().to_string_lossy().to_string();
                    if iface == "lo"
                        || iface.starts_with("docker")
                        || iface.starts_with("br-")
                        || iface.starts_with("veth")
                        || iface.starts_with("virbr")
                        || iface.starts_with("tun")
                        || iface.starts_with("wg")
                        {
                            continue;
                        }

                        let operstate = std::fs::read_to_string(format!("/sys/class/net/{}/operstate", iface))
                        .unwrap_or_default()
                        .trim()
                        .to_string();

                        if operstate == "up" {
                            let is_wireless = std::path::Path::new(&format!("/sys/class/net/{}/wireless", iface)).exists();
                            if is_wireless {
                                network_type = "wifi".to_string();

                                // 1. Citire instantă a semnalului din /proc/net/wireless (< 0.1ms)
                                if let Ok(wireless_info) = std::fs::read_to_string("/proc/net/wireless") {
                                    for line in wireless_info.lines().skip(2) {
                                        let trimmed = line.trim();
                                        if let Some(rest) = trimmed.strip_prefix(&format!("{}:", iface)) {
                                            let cols: Vec<&str> = rest.split_whitespace().collect();
                                            if let Some(link_str) = cols.get(1) {
                                                let link_val = link_str.trim_end_matches('.').parse::<f32>().unwrap_or(0.0);
                                                wifi_signal = ((link_val / 70.0) * 100.0).round().clamp(0.0, 100.0) as u8;
                                            }
                                            break;
                                        }
                                    }
                                }

                                // 2. Citire instantă SSID cu `iw dev <iface> link` (fără D-Bus / nmcli)
                                let ssid = std::process::Command::new("iw")
                                .args(["dev", &iface, "link"])
                                .output()
                                .ok()
                                .and_then(|o| String::from_utf8(o.stdout).ok())
                                .and_then(|out| {
                                    out.lines()
                                    .find_map(|l| l.trim().strip_prefix("SSID:").map(|s| s.trim().to_string()))
                                })
                                .filter(|s| !s.is_empty())
                                .or_else(|| {
                                    std::process::Command::new("iwgetid")
                                    .args(["-r", &iface])
                                    .output()
                                    .ok()
                                    .and_then(|o| String::from_utf8(o.stdout).ok())
                                    .map(|s| s.trim().to_string())
                                    .filter(|s| !s.is_empty())
                                })
                                .unwrap_or_else(|| "Wi-Fi".to_string());

                                network_name = ssid;
                                break;
                            } else {
                                network_type = "ethernet".to_string();
                                network_name = "Ethernet".to_string();
                            }
                        }
                }
            }

            if let Ok(entries) = std::fs::read_dir("/sys/class/power_supply") {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if name.starts_with("BAT") {
                        let base = format!("/sys/class/power_supply/{}", name);
                        if let Ok(cap_str) = std::fs::read_to_string(format!("{}/capacity", base)) {
                            if let Ok(cap) = cap_str.trim().parse::<u8>() {
                                has_battery = true;
                                battery_percent = cap.min(100);
                                let status = std::fs::read_to_string(format!("{}/status", base))
                                .unwrap_or_default()
                                .trim()
                                .to_lowercase();
                                is_charging = status == "charging" || status == "full";
                                break;
                            }
                        }
                    }
                }
            }
        }


        let (controller_battery, controller_charging) = controller_battery();
        BpDeviceStatus {
            network_type,
            network_name,
            wifi_signal,
            has_battery,
            battery_percent,
            is_charging,
            controller_battery,
            controller_charging,
        }
    })
    .await
    .unwrap_or(BpDeviceStatus {
        network_type: "offline".to_string(),
               network_name: "Offline".to_string(),
               wifi_signal: 0,
               has_battery: false,
               battery_percent: 0,
               is_charging: false,
               controller_battery: None,
               controller_charging: false,
    })
}
#[tauri::command]
async fn get_steam_app_title(
    state: tauri::State<'_, AppHttpClient>,
    app_id: String,
) -> Result<Option<String>, String> {
    match app_id.as_str() {
        "7" => return Ok(Some("Steamworks Common Redistributables".to_string())),
        "218" => return Ok(Some("Source SDK Base 2007".to_string())),
        "480" => return Ok(Some("Spacewar".to_string())),
        "760" => return Ok(Some("Steam Community".to_string())),
        "1007" => return Ok(Some("Steam Client".to_string())),
        _ => {}
    }

    let store_url = format!(
        "https://store.steampowered.com/api/appdetails?appids={}&filters=basic",
        app_id
    );

    if let Ok(res) = state.client.get(&store_url).send().await {
        if let Ok(json) = res.json::<serde_json::Value>().await {
            if let Some(app_data) = json.get(&app_id) {
                let success = app_data.get("success").and_then(|s| s.as_bool()).unwrap_or(false);
                if success {
                    if let Some(data) = app_data.get("data") {
                        if let Some(name) = data.get("name").and_then(|n| n.as_str()) {
                            return Ok(Some(name.to_string()));
                        }
                    }
                }
            }
        }
    }

    let community_url = format!("https://steamcommunity.com/actions/SearchApps/{}", app_id);
    if let Ok(res) = state.client.get(&community_url).send().await {
        if let Ok(json) = res.json::<serde_json::Value>().await {
            if let Some(arr) = json.as_array() {
                for item in arr {
                    let id_match = item.get("appid").and_then(|i| i.as_str()).unwrap_or("");
                    if id_match == app_id {
                        if let Some(name) = item.get("name").and_then(|n| n.as_str()) {
                            return Ok(Some(name.to_string()));
                        }
                    }
                }
            }
        }
    }

    Ok(None)
}

fn normalize_game_title(s: &str) -> String {
    s.to_lowercase()
    .replace('™', "")
    .replace('®', "")
    .replace('©', "")
    .chars()
    .map(|c| if c.is_alphanumeric() || c.is_whitespace() { c } else { ' ' })
    .collect::<String>()
    .split_whitespace()
    .collect::<Vec<_>>()
    .join(" ")
}

fn strip_edition_suffix(norm: &str) -> String {
    let suffixes = [
        " premium edition",
        " standard edition",
        " definitive edition",
        " game of the year edition",
        " game of the year",
        " goty edition",
        " goty",
        " complete edition",
        " deluxe edition",
        " gold edition",
        " director s cut",
        " directors cut",
        " enhanced edition",
        " enhanced",
        " ultimate edition",
    ];
    let mut cleaned = norm.to_string();
    for suffix in suffixes {
        if let Some(stripped) = cleaned.strip_suffix(suffix) {
            cleaned = stripped.trim().to_string();
        }
    }
    cleaned
}

fn titles_match(candidate: &str, target_norm: &str, target_base: &str) -> bool {
    let cand_norm = normalize_game_title(candidate);
    if cand_norm.is_empty() {
        return false;
    }
    let cand_base = strip_edition_suffix(&cand_norm);
    cand_norm == target_norm
    || cand_norm == target_base
    || cand_base == target_norm
    || cand_base == target_base
}

fn extract_pcgw_steam_appid(wikitext: &str) -> Option<String> {
    let lower = wikitext.to_lowercase();
    let idx = lower.find("steam appid")?;
    let after_key = &wikitext[idx + "steam appid".len()..];
    let eq_idx = after_key.find('=')?;
    let after_eq = &after_key[eq_idx + 1..];
    let line_end = after_eq.find(['\n', '|', '}']).unwrap_or(after_eq.len());
    let val_str = after_eq[..line_end].trim();

    for part in val_str.split(',') {
        let digits: String = part
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
        if !digits.is_empty() {
            return Some(digits);
        }
    }
    None
}

#[tauri::command]
async fn resolve_steam_app_id(
    state: tauri::State<'_, AppHttpClient>,
    title: String,
) -> Result<Option<String>, String> {
    let norm = normalize_game_title(&title);
    if norm.is_empty() {
        return Ok(None);
    }
    let base_title = strip_edition_suffix(&norm);

    // 1. Mapări instant pentru jocuri delistate de pe Steam sau ediții speciale Epic
    let known_id: Option<&str> = match base_title.as_str() {
        "fall guys" | "fall guys ultimate knockout" => Some("1097150"),
        "rocket league" => Some("252950"),
        "grand theft auto v" | "gta v" | "gta 5" => Some("271590"),
        "grand theft auto v enhanced" => Some("3240220"),
        _ => None,
    };

    if let Some(id) = known_id {
        return Ok(Some(id.to_string()));
    }

    // 2. Steam Store Search (jocuri active pe Steam)
    let mut search_terms = vec![base_title.clone()];
    if norm != base_title {
        search_terms.push(norm.clone());
    }

    for term in &search_terms {
        let store_url = format!(
            "https://store.steampowered.com/api/storesearch/?term={}&l=english&cc=US",
            urlencoding::encode(term)
        );
        if let Ok(res) = state.client.get(&store_url).send().await {
            if let Ok(json) = res.json::<serde_json::Value>().await {
                if let Some(items) = json["items"].as_array() {
                    for item in items {
                        let name = item["name"].as_str().unwrap_or("");
                        if titles_match(name, &norm, &base_title) {
                            if let Some(id) = item["id"].as_i64() {
                                return Ok(Some(id.to_string()));
                            }
                        }
                    }
                }
            }
        }
    }

    // 3. PCGamingWiki MediaWiki API cu redirects=1 (rezolvă orice joc PC, inclusiv delisted)
    let clean_wiki_title = title
    .replace('™', "")
    .replace('®', "")
    .replace('©', "")
    .trim()
    .to_string();

    let pcgw_url = format!(
        "https://www.pcgamingwiki.com/w/api.php?action=query&titles={}&redirects=1&prop=revisions&rvprop=content&rvsection=0&format=json",
        urlencoding::encode(&clean_wiki_title)
    );

    if let Ok(res) = state.client.get(&pcgw_url).send().await {
        if let Ok(json) = res.json::<serde_json::Value>().await {
            if let Some(pages) = json["query"]["pages"].as_object() {
                for (page_id, page_val) in pages {
                    if page_id == "-1" {
                        continue;
                    }
                    if let Some(revs) = page_val["revisions"].as_array() {
                        if let Some(first_rev) = revs.first() {
                            if let Some(wikitext) = first_rev["*"].as_str() {
                                if let Some(app_id) = extract_pcgw_steam_appid(wikitext) {
                                    return Ok(Some(app_id));
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    Ok(None)
}

/// Sunet de navigare din Big Picture (move / tab / select / back). Nu așteaptă redarea.
#[tauri::command]
fn play_ui_sound(kind: String) {
    uisound::play(&kind);
}

/// Descrierea și datele unui joc pentru pagina lui (Steam, apoi PCGamingWiki).
#[tauri::command]
async fn get_game_info(
    state: tauri::State<'_, AppHttpClient>,
    app_id: Option<String>,
    title: String,
    lang: String,
) -> Result<Option<gameinfo::GameInfo>, String> {
    Ok(gameinfo::fetch(&state.client, app_id, title, lang).await)
}

#[tauri::command]
async fn get_protondb_tier(
    state: tauri::State<'_, AppHttpClient>,
    app_id: String,
) -> Result<Option<String>, String> {
    let clean_id = app_id.trim();
    if clean_id.is_empty() {
        return Ok(None);
    }

    let pdb_url = format!(
        "https://www.protondb.com/api/v1/reports/summaries/{}.json",
        clean_id
    );

    if let Ok(res) = state.client.get(&pdb_url).send().await {
        if res.status().is_success() {
            if let Ok(json) = res.json::<serde_json::Value>().await {
                for key in ["tier", "trendingTier", "bestReportedTier"] {
                    if let Some(t) = json[key].as_str() {
                        let lower = t.to_lowercase();
                        if matches!(
                            lower.as_str(),
                                    "platinum" | "gold" | "silver" | "bronze" | "borked"
                        ) {
                            return Ok(Some(lower));
                        }
                    }
                }
            }
        }
    }

    let store_url = format!(
        "https://store.steampowered.com/api/appdetails?appids={}&filters=platforms",
        clean_id
    );

    if let Ok(res) = state.client.get(&store_url).send().await {
        if let Ok(json) = res.json::<serde_json::Value>().await {
            if json[clean_id]["data"]["platforms"]["linux"]
                .as_bool()
                .unwrap_or(false)
                {
                    return Ok(Some("native".to_string()));
                }
        }
    }

    Ok(None)
}


#[derive(Serialize)]
pub struct SystemDependency {
    pub id: String,
    pub name: String,
    pub installed: bool,
    pub required_for: String,
    pub packages: HashMap<String, String>, // distro_family -> package_name
}

#[derive(Serialize)]
pub struct DependenciesCheckResult {
    pub is_linux: bool,
    pub distro_id: String,
    pub distro_name: String,
    pub pkg_manager: String, // "pacman" | "apt" | "dnf" | "zypper" | "unknown"
    pub all_installed: bool,
    pub dependencies: Vec<SystemDependency>,
}

#[cfg(target_os = "linux")]
fn detect_linux_distro() -> (String, String, String) {
    let content = fs::read_to_string("/etc/os-release").unwrap_or_default();
    let mut id = String::new();
    let mut id_like = String::new();
    let mut pretty_name = String::from("Linux");

    for line in content.lines() {
        if let Some(val) = line.strip_prefix("ID=") {
            id = val.trim_matches('"').to_lowercase();
        } else if let Some(val) = line.strip_prefix("ID_LIKE=") {
            id_like = val.trim_matches('"').to_lowercase();
        } else if let Some(val) = line.strip_prefix("PRETTY_NAME=") {
            pretty_name = val.trim_matches('"').to_string();
        }
    }

    let combined = format!("{} {}", id, id_like);
    let pkg_manager = if combined.contains("arch")
    || combined.contains("cachyos")
    || combined.contains("endeavouros")
    || combined.contains("manjaro")
    || combined.contains("steamos")
    {
        "pacman"
    } else if combined.contains("debian")
        || combined.contains("ubuntu")
        || combined.contains("mint")
        || combined.contains("pop")
        {
            "apt"
        } else if combined.contains("fedora") || combined.contains("rhel") || combined.contains("nobara") {
            "dnf"
        } else if combined.contains("suse") || combined.contains("opensuse") {
            "zypper"
        } else if command_exists("pacman") {
            "pacman"
        } else if command_exists("apt-get") {
            "apt"
        } else if command_exists("dnf") {
            "dnf"
        } else if command_exists("zypper") {
            "zypper"
        } else {
            "unknown"
        };

        (id, pretty_name, pkg_manager.to_string())
}

#[tauri::command]
async fn check_system_dependencies() -> Result<DependenciesCheckResult, String> {
    #[cfg(not(target_os = "linux"))]
    {
        return Ok(DependenciesCheckResult {
            is_linux: false,
            distro_id: "windows".to_string(),
                  distro_name: "Windows".to_string(),
                  pkg_manager: "none".to_string(),
                  all_installed: true,
                  dependencies: Vec::new(),
        });
    }

    #[cfg(target_os = "linux")]
    {
        tauri::async_runtime::spawn_blocking(|| {
            let (distro_id, distro_name, pkg_manager) = detect_linux_distro();

            let deps_spec = vec![
                (
                    "wine",
                 "Wine",
                 command_exists("wine") || Path::new("/usr/bin/wine").exists(),
                 "Windows Games & Installers",
                 [("pacman", "wine"), ("apt", "wine"), ("dnf", "wine"), ("zypper", "wine")],
                ),
                (
                    "winetricks",
                 "Winetricks",
                 command_exists("winetricks"),
                 "Prefix DLLs & Dependencies",
                 [("pacman", "winetricks"), ("apt", "winetricks"), ("dnf", "winetricks"), ("zypper", "winetricks")],
                ),
                (
                    "gamemode",
                 "Feral GameMode",
                 command_exists("gamemoderun"),
                 "CPU & GPU Performance Boost",
                 [("pacman", "gamemode"), ("apt", "gamemode"), ("dnf", "gamemode"), ("zypper", "gamemode")],
                ),
                (
                    "mangohud",
                 "MangoHud",
                 command_exists("mangohud"),
                 "In-Game FPS & Hardware Overlay",
                 [("pacman", "mangohud"), ("apt", "mangohud"), ("dnf", "mangohud"), ("zypper", "mangohud")],
                ),
                (
                    "legendary",
                 "Legendary CLI",
                 command_exists("legendary"),
                 "Epic Games Downloads & Launch",
                 [("pacman", "legendary"), ("apt", "legendary"), ("dnf", "legendary"), ("zypper", "legendary")],
                ),
            ];

            let mut dependencies = Vec::new();
            let mut all_installed = true;

            for (id, name, installed, required_for, pkg_pairs) in deps_spec {
                if !installed {
                    all_installed = false;
                }
                let mut packages = HashMap::new();
                for (mgr, pkg) in pkg_pairs {
                    packages.insert(mgr.to_string(), pkg.to_string());
                }

                dependencies.push(SystemDependency {
                    id: id.to_string(),
                                  name: name.to_string(),
                                  installed,
                                  required_for: required_for.to_string(),
                                  packages,
                });
            }

            Ok(DependenciesCheckResult {
                is_linux: true,
                distro_id,
                distro_name,
                pkg_manager,
                all_installed,
                dependencies,
            })
        })
        .await
        .map_err(|e| e.to_string())?
    }
}

// Scriptul rulat sub pkexec: instalează fiecare pachet separat și raportează ce a eșuat pe ultima
// linie de stdout (`NEXUS_FAILED:pkg1 pkg2`). Numele de pachete sunt deja validate (doar
// litere, cifre, `-`, `_`, `.`), deci pot intra în script fără ghilimele suplimentare.
#[cfg(target_os = "linux")]
fn build_dependency_install_script(pkg_manager: &str, packages: &[String]) -> Option<String> {
    let (pre, install_cmd) = match pkg_manager {
        "pacman" => ("", "pacman -S --noconfirm --needed"),
        "apt" => ("apt-get update >&2 || true\n", "DEBIAN_FRONTEND=noninteractive apt-get install -y"),
        "dnf" => ("", "dnf install -y"),
        "zypper" => ("", "zypper --non-interactive install"),
        _ => return None,
    };
    Some(format!(
        "{pre}failed=\"\"\nfor p in {pkgs}; do\n  {cmd} \"$p\" >&2 || failed=\"$failed $p\"\ndone\nprintf 'NEXUS_FAILED:%s\\n' \"$failed\"\n",
        pre = pre,
        pkgs = packages.join(" "),
        cmd = install_cmd
    ))
}

#[cfg(target_os = "linux")]
fn parse_failed_packages(stdout: &str) -> Option<Vec<String>> {
    stdout
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix("NEXUS_FAILED:"))
        .map(|rest| rest.split_whitespace().map(String::from).collect())
}

#[tauri::command]
async fn install_system_dependencies(
    pkg_manager: String,
    packages: Vec<String>,
) -> Result<String, String> {
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (pkg_manager, packages);
        return Err("Această funcție este disponibilă doar pe Linux.".to_string());
    }

    #[cfg(target_os = "linux")]
    {
        if packages.is_empty() {
            return Ok("Nu există pachete selectate pentru instalare.".to_string());
        }

        // Validare strictă a numelor de pachete (prevenim injectarea de comenzi)
        let safe_packages: Vec<String> = packages
        .into_iter()
        .filter(|p| {
            // primul caracter alfanumeric: un nume de tip `-R` ar fi interpretat de managerul de pachete ca opțiune
            p.chars().next().map_or(false, |c| c.is_ascii_alphanumeric())
                && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        })
        .collect();

        if safe_packages.is_empty() {
            return Err("Lista de pachete este invalidă.".to_string());
        }

        if !command_exists("pkexec") {
            return Err("Utilitarul 'pkexec' (Polkit) nu este instalat. Rulează comanda manual în terminal.".to_string());
        }

        let Some(script) = build_dependency_install_script(&pkg_manager, &safe_packages) else {
            return Err("Manager de pachete nesuportat pentru instalare automată.".to_string());
        };

        tauri::async_runtime::spawn_blocking(move || {
            // Un singur pkexec (o singură parolă), dar fiecare pachet se instalează separat:
            // un pachet care nu există în depozitele distribuției nu mai anulează restul.
            let output = Command::new("pkexec")
                .args(["sh", "-c", &script])
                .output()
                .map_err(|e| format!("Eroare la lansarea pkexec: {}", e))?;

            let stderr = String::from_utf8_lossy(&output.stderr);

            if !output.status.success() {
                if output.status.code() == Some(126) || output.status.code() == Some(127) || stderr.contains("dismissed") {
                    return Err("Autentificarea a fost anulată de utilizator.".to_string());
                }
                let detail = stderr.lines().last().unwrap_or("Eroare necunoscută");
                return Err(format!("Instalarea a eșuat: {}", detail));
            }

            let stdout = String::from_utf8_lossy(&output.stdout);
            match parse_failed_packages(&stdout) {
                Some(failed) if failed.is_empty() => {
                    Ok("Toate dependențele selectate au fost instalate cu succes!".to_string())
                }
                Some(failed) => {
                    let mut msg = format!(
                        "Nu s-au putut instala: {}. Restul pachetelor selectate au fost instalate.",
                        failed.join(", ")
                    );
                    if failed.iter().any(|p| p == "legendary") {
                        msg.push_str(" legendary nu există în toate depozitele; instalează-l cu `pipx install legendary-gl`.");
                    }
                    Err(msg)
                }
                None => {
                    let detail = stderr.lines().last().unwrap_or("Eroare necunoscută");
                    Err(format!("Instalarea a eșuat: {}", detail))
                }
            }
        })
        .await
        .map_err(|e| e.to_string())?
    }
}

// -----------------------------------------------------------------------------
// COMENZI ÎN BATCH: RATING-URI PROTONDB ȘI TITLURI STEAM
// -----------------------------------------------------------------------------

/// Câte cereri de rețea rulează simultan (mai multe = risc de rate limit de la Steam / PCGamingWiki)
const NETWORK_CONCURRENCY: usize = 4;

#[derive(Deserialize)]
pub struct ProtonDbRatingRequest {
    pub id: String,
    pub title: String,
    pub app_id: Option<String>,
}

#[derive(Serialize)]
pub struct ProtonDbRatingResult {
    pub tier: Option<String>,
    pub app_id: Option<String>,
}

async fn rate_one_game(
    http: &tauri::State<'_, AppHttpClient>,
    game: &ProtonDbRatingRequest,
) -> ProtonDbRatingResult {
    let mut app_id = game
        .app_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);

    // Joc fără Steam App ID (Epic, GOG, Lutris): îl căutăm după titlu
    if app_id.is_none() {
        app_id = resolve_steam_app_id(http.clone(), game.title.clone())
            .await
            .ok()
            .flatten();
    }

    let tier = match app_id.clone() {
        Some(id) => get_protondb_tier(http.clone(), id).await.ok().flatten(),
        None => None,
    };

    ProtonDbRatingResult { tier, app_id }
}

/// Rezolvă rating-ul ProtonDB pentru mai multe jocuri deodată, cu concurență limitată.
/// Întoarce o intrare pentru FIECARE joc procesat; `tier: None` înseamnă "nu s-au găsit date".
/// Dacă nu există conexiune la internet, întoarce eroare (nu marchează nimic ca "fără date").
#[tauri::command]
async fn fetch_protondb_ratings(
    app: AppHandle,
    state: tauri::State<'_, AppHttpClient>,
    games: Vec<ProtonDbRatingRequest>,
) -> Result<HashMap<String, ProtonDbRatingResult>, String> {
    if games.is_empty() {
        return Ok(HashMap::new());
    }

    // O singură cerere de verificare: dacă picăm aici suntem offline, iar rezultatele
    // "negative" de mai jos ar fi false.
    state
        .client
        .get("https://store.steampowered.com/api/appdetails?appids=480&filters=basic")
        .send()
        .await
        .map_err(|e| format!("Fără conexiune la Steam/ProtonDB: {}", e))?;

    let total = games.len();
    let queue = Arc::new(games);
    let next_index = Arc::new(AtomicUsize::new(0));
    let results: Arc<Mutex<HashMap<String, ProtonDbRatingResult>>> =
        Arc::new(Mutex::new(HashMap::with_capacity(total)));

    let mut workers = Vec::new();
    for _ in 0..NETWORK_CONCURRENCY.min(total) {
        let app = app.clone();
        let queue = Arc::clone(&queue);
        let next_index = Arc::clone(&next_index);
        let results = Arc::clone(&results);

        workers.push(tauri::async_runtime::spawn(async move {
            let http = app.state::<AppHttpClient>();
            loop {
                let i = next_index.fetch_add(1, Ordering::Relaxed);
                let Some(game) = queue.get(i) else {
                    break;
                };
                let rating = rate_one_game(&http, game).await;
                if let Ok(mut map) = results.lock() {
                    map.insert(game.id.clone(), rating);
                }
            }
        }));
    }

    for worker in workers {
        let _ = worker.await;
    }

    let map = match results.lock() {
        Ok(mut guard) => std::mem::take(&mut *guard),
        Err(_) => HashMap::new(),
    };
    Ok(map)
}

#[derive(Serialize)]
pub struct SteamTitleInfo {
    pub name: String,
    pub cover_url: Option<String>,
}

/// Rezolvă numele (și coperta) pentru mai multe Steam App ID-uri deodată.
/// Întoarce doar ID-urile pentru care s-a găsit un nume.
#[tauri::command]
async fn resolve_steam_titles(
    app: AppHandle,
    app_ids: Vec<String>,
) -> Result<HashMap<String, SteamTitleInfo>, String> {
    let mut ids: Vec<String> = app_ids
        .into_iter()
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()))
        .collect();
    ids.sort();
    ids.dedup();

    if ids.is_empty() {
        return Ok(HashMap::new());
    }

    let total = ids.len();
    let queue = Arc::new(ids);
    let next_index = Arc::new(AtomicUsize::new(0));
    let results: Arc<Mutex<HashMap<String, SteamTitleInfo>>> =
        Arc::new(Mutex::new(HashMap::with_capacity(total)));

    let mut workers = Vec::new();
    for _ in 0..NETWORK_CONCURRENCY.min(total) {
        let app = app.clone();
        let queue = Arc::clone(&queue);
        let next_index = Arc::clone(&next_index);
        let results = Arc::clone(&results);

        workers.push(tauri::async_runtime::spawn(async move {
            let http = app.state::<AppHttpClient>();
            loop {
                let i = next_index.fetch_add(1, Ordering::Relaxed);
                let Some(id) = queue.get(i) else {
                    break;
                };
                let name = get_steam_app_title(http.clone(), id.clone())
                    .await
                    .ok()
                    .flatten();
                if let Some(name) = name {
                    let info = SteamTitleInfo {
                        name,
                        cover_url: Some(format!(
                            "https://cdn.cloudflare.steamstatic.com/steam/apps/{}/library_600x900.jpg",
                            id
                        )),
                    };
                    if let Ok(mut map) = results.lock() {
                        map.insert(id.clone(), info);
                    }
                }
            }
        }));
    }

    for worker in workers {
        let _ = worker.await;
    }

    let map = match results.lock() {
        Ok(mut guard) => std::mem::take(&mut *guard),
        Err(_) => HashMap::new(),
    };
    Ok(map)
}

/// Pornește un proces pe care nu-l mai urmărim și îl „culege" (wait) pe un thread separat.
/// Un `Child` abandonat fără wait() rămâne proces zombie după ce se închide, până la ieșirea din aplicație.
fn spawn_and_reap(cmd: &mut Command) -> std::io::Result<()> {
    let mut child = cmd.spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[tauri::command]
fn open_external_url(url: String) -> Result<(), String> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err("URL invalid.".to_string());
    }

    #[cfg(target_os = "windows")]
    {
        spawn_and_reap(Command::new("cmd").args(["/C", "start", "", &url]))
        .map_err(|e| e.to_string())?;
    }

    #[cfg(not(target_os = "windows"))]
    {
        spawn_and_reap(Command::new("xdg-open").arg(&url))
        .map_err(|e| e.to_string())?;
    }

    Ok(())
}

#[tauri::command]
async fn get_system_stats(state: tauri::State<'_, AppSystemStats>) -> Result<SystemStats, String> {
    let mut sys = state.sys.lock().map_err(|e| e.to_string())?;
    sys.refresh_cpu_usage();
    sys.refresh_memory();

    let cpu_usage = sys.global_cpu_usage();
    let ram_used = sys.used_memory() as f32 / 1024.0 / 1024.0 / 1024.0;
    let ram_total = sys.total_memory() as f32 / 1024.0 / 1024.0 / 1024.0;

    Ok(SystemStats {
        cpu_usage: (cpu_usage * 10.0).round() / 10.0,
       ram_used_gb: (ram_used * 10.0).round() / 10.0,
       ram_total_gb: (ram_total * 10.0).round() / 10.0,
    })
}


#[tauri::command]
async fn get_available_runners() -> Result<Vec<RunnerInfo>, String> {
    tauri::async_runtime::spawn_blocking(collect_available_runners)
    .await
    .map_err(|e| e.to_string())
}

/// Doar istoricul din Steam (ultima rulare în ms, minute jucate), pe ID-ul aplicației. Citit la
/// fiecare pornire, ca jocurile pornite direct din Steam să apară și ele în „Continuă”.
#[tauri::command]
async fn get_steam_play_history() -> Result<HashMap<String, (u64, u64)>, String> {
    tauri::async_runtime::spawn_blocking(nexusdeck_core::steam::play_history)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn scan_external_launchers() -> Result<Vec<Game>, String> {
    tauri::async_runtime::spawn_blocking(nexusdeck_core::steam::scan_launchers)
        .await
        .map_err(|e| e.to_string())
}


#[tauri::command]
async fn save_games(app: AppHandle, games: Vec<Game>) -> Result<(), String> {
    // Doar intrările meniului de tray (max. 6 perechi id/titlu), nu o clonă a întregii biblioteci
    let tray_entries = tray_quick_launch_entries(&games);
    tauri::async_runtime::spawn_blocking(move || nexusdeck_core::library::save_games(&games))
        .await
        .map_err(|e| e.to_string())??;

    apply_tray_entries(&app, tray_entries);

    Ok(())
}

#[tauri::command]
async fn load_saved_games() -> Result<Vec<Game>, String> {
    tauri::async_runtime::spawn_blocking(nexusdeck_core::library::load_games)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn search_cover_art(
    state: tauri::State<'_, AppHttpClient>,
    title: String,
) -> Result<Option<String>, String> {
    let clean_title = title
    .split("v0.")
    .next().unwrap_or(&title)
    .split("v1.")
    .next().unwrap_or(&title)
    .trim();

    // Poți folosi o cheie publică sau poți introduce propria cheie de SteamGridDB
    // Notă: SteamGridDB oferă o cheie de test/publică sau utilizatorii își pot genera una gratuit.
    // Cheia de mai jos era un placeholder: fiecare căutare făcea o cerere sortită eșecului (401)
    // înainte de fallback-ul Steam. SteamGridDB se folosește doar cu o cheie reală.
    let api_key = std::env::var("STEAMGRIDDB_API_KEY").unwrap_or_default();

    // 1. Căutăm ID-ul jocului după titlu pe SteamGridDB
    let search_url = format!(
        "https://www.steamgriddb.com/api/v2/search/autocomplete/{}",
        urlencoding::encode(clean_title)
    );

    let client = &state.client;

    let req = if api_key.trim().is_empty() {
        Err(())
    } else {
        client.get(&search_url)
    .header("Authorization", format!("Bearer {}", api_key))
    .send()
    .await
    .map_err(|_| ())
    };

    if let Ok(res) = req {
        if let Ok(json) = res.json::<serde_json::Value>().await {
            if let Some(data) = json.get("data").and_then(|d| d.as_array()) {
                if let Some(first_game) = data.first() {
                    if let Some(game_id) = first_game.get("id").and_then(|id| id.as_i64()) {

                        // 2. Dacă am găsit jocul, cerem cea mai bună posteră/ocopertă (Grid 600x900)
                        let grids_url = format!(
                            "https://www.steamgriddb.com/api/v2/grids/game/{}?dimensions=600x900",
                            game_id
                        );

                        if let Ok(grid_res) = client.get(&grids_url)
                            .header("Authorization", format!("Bearer {}", api_key))
                            .send()
                            .await
                            {
                                if let Ok(grid_json) = grid_res.json::<serde_json::Value>().await {
                                    if let Some(grids_data) = grid_json.get("data").and_then(|d| d.as_array()) {
                                        if let Some(first_grid) = grids_data.first() {
                                            if let Some(url) = first_grid.get("url").and_then(|u| u.as_str()) {
                                                return Ok(Some(url.to_string()));
                                            }
                                        }
                                    }
                                }
                            }
                    }
                }
            }
        }
    }

    // Fallback: Dacă SteamGridDB nu întoarce nimic, încercăm vechea metodă prin Steam Store API
    let fallback_url = format!(
        "https://store.steampowered.com/api/storesearch/?term={}&l=english&cc=US",
        urlencoding::encode(clean_title)
    );

    if let Ok(res) = client.get(&fallback_url).send().await {
        if let Ok(json) = res.json::<serde_json::Value>().await {
            if let Some(items) = json.get("items").and_then(|i| i.as_array()) {
                if let Some(first) = items.first() {
                    if let Some(id) = first.get("id").and_then(|id| id.as_i64()) {
                        return Ok(Some(format!(
                            "https://cdn.cloudflare.steamstatic.com/steam/apps/{}/library_600x900.jpg",
                            id
                        )));
                    }
                }
            }
        }
    }

    Ok(None)
}

#[tauri::command]
async fn select_file_dialog(app: tauri::AppHandle) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;

    // Dialogul blochează thread-ul apelant până îl închide utilizatorul: îl ținem în pool-ul
    // de thread-uri blocante, nu pe un worker al runtime-ului async.
    tauri::async_runtime::spawn_blocking(move || {
        let file_path = app
        .dialog()
        .file()
        .add_filter("Executables", &["exe", "sh", "bin", "AppImage", "EXE", "SH"])
        .blocking_pick_file();

        file_path.map(|p| p.to_string())
    })
    .await
    .map_err(|e| e.to_string())
}

/// Alegerea executabilului unui emulator: fără filtru de extensie (pe Linux, `pcsx2-qt` sau
/// `duckstation-qt` n-au extensie, iar un filtru le-ar ascunde)
#[tauri::command]
async fn select_emulator_executable(app: tauri::AppHandle) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    tauri::async_runtime::spawn_blocking(move || app.dialog().file().blocking_pick_file().map(|p| p.to_string()))
        .await
        .map_err(|e| e.to_string())
}

const EPIC_BASIC_AUTH: &str =
"Basic MzRhMDJjZjhmNDQxNGUyOWIxNTkyMTg3NmRhMzZmOWE6ZGFhZmJjY2M3Mzc3NDUwMzlkZmZlNTNkOTRmYzc2Y2Y=";


    #[derive(Serialize, Debug)]
    pub struct EpicSyncResult {
        pub display_name: String,
        pub games: Vec<Game>,
    }



    fn detect_local_epic_installs() -> HashMap<String, (String, Option<String>)> {
        // Map: app_name -> (exe_path, wine_prefix)
        let mut installed = HashMap::new();

        #[cfg(target_os = "windows")]
        {
            let manifests_dir = PathBuf::from(r"C:\ProgramData\Epic\EpicGamesLauncher\Data\Manifests");
            if let Ok(entries) = fs::read_dir(manifests_dir) {
                for entry in entries.flatten() {
                    if entry.path().extension().and_then(|e| e.to_str()) == Some("item") {
                        if let Ok(content) = fs::read_to_string(entry.path()) {
                            if let Ok(json) = serde_json::from_str::<serde_json::Value>(&content) {
                                let app_name = json["AppName"].as_str().unwrap_or_default();
                                let install_loc = json["InstallLocation"].as_str().unwrap_or_default();
                                let launch_exe = json["LaunchExecutable"].as_str().unwrap_or_default();
                                if !app_name.is_empty() && !install_loc.is_empty() && !launch_exe.is_empty() {
                                    let full_exe = PathBuf::from(install_loc).join(launch_exe);
                                    if full_exe.exists() {
                                        installed.insert(
                                            app_name.to_string(),
                                                         (full_exe.to_string_lossy().to_string(), None),
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        #[cfg(not(target_os = "windows"))]
        {
            let home = std::env::var("HOME").unwrap_or_default();
            let mut candidate_files = vec![PathBuf::from(format!("{}/.config/legendary/installed.json", home))];
            candidate_files.extend(heroic_legendary_dirs().into_iter().map(|d| d.join("installed.json")));

            for file in candidate_files {
                if let Ok(content) = fs::read_to_string(&file) {
                    if let Ok(serde_json::Value::Object(map)) =
                        serde_json::from_str::<serde_json::Value>(&content)
                        {
                            for (app_name, info) in map {
                                let install_path = info["install_path"].as_str().unwrap_or_default();
                                let executable = info["executable"].as_str().unwrap_or_default();
                                if !install_path.is_empty() && !executable.is_empty() {
                                    let full_exe = PathBuf::from(install_path).join(executable);
                                    if full_exe.exists() {
                                        installed.insert(
                                            app_name,
                                            (full_exe.to_string_lossy().to_string(), None),
                                        );
                                    }
                                }
                            }
                        }
                }
            }
        }

        installed
    }

    async fn fetch_epic_library_with_token(
        client: &reqwest::Client,
        access_token: &str,
    ) -> Result<Vec<Game>, String> {
        let local_installs = tauri::async_runtime::spawn_blocking(detect_local_epic_installs)
            .await
            .unwrap_or_default();
        let mut raw_records: Vec<serde_json::Value> = Vec::new();
        let mut seen_apps = std::collections::HashSet::new();
        let mut cursor: Option<String> = None;

        // 1. Preluăm toate item-urile din librăria contului Epic.
        // Plafon de pagini: un cursor care se repetă (răspuns greșit de la API) nu mai buclează la infinit.
        let mut pages = 0usize;
        loop {
            pages += 1;
            if pages > 500 {
                break;
            }
            let mut url =
            "https://library-service.live.use1a.on.epicgames.com/library/api/public/items?includeMetadata=true"
            .to_string();
            if let Some(ref c) = cursor {
                url.push_str(&format!("&cursor={}", urlencoding::encode(c)));
            }

            let res = client
            .get(&url)
            .bearer_auth(access_token)
            .send()
            .await
            .map_err(|e| format!("Eroare la descărcarea librăriei Epic: {}", e))?;

            if !res.status().is_success() {
                let status = res.status();
                let body = res.text().await.unwrap_or_default();
                return Err(format!("Epic Library API a returnat {}: {}", status, body));
            }

            let json: serde_json::Value = res
            .json()
            .await
            .map_err(|e| format!("Răspuns JSON invalid de la Epic: {}", e))?;

            if let Some(records) = json["records"].as_array() {
                for rec in records {
                    let namespace = rec["namespace"].as_str().unwrap_or_default();
                    let app_name = rec["appName"].as_str().unwrap_or_default();
                    if namespace.is_empty()
                        || namespace == "ue"
                        || app_name.is_empty()
                        || !seen_apps.insert(app_name.to_string())
                        {
                            continue;
                        }
                        raw_records.push(rec.clone());
                }
            }

            match json["responseMetadata"]["nextCursor"].as_str() {
                Some(next) if !next.is_empty() => cursor = Some(next.to_string()),
                _ => break,
            }
        }

        // 2. Grupăm ID-urile pe namespace pentru a prelua titlurile și coperțile din Catalog API
        let mut ns_to_ids: HashMap<String, Vec<String>> = HashMap::new();
        for rec in &raw_records {
            let ns = rec["namespace"].as_str().unwrap_or_default();
            let cat_id = rec["catalogItemId"].as_str().unwrap_or_default();
            if !ns.is_empty() && !cat_id.is_empty() {
                ns_to_ids
                .entry(ns.to_string())
                .or_default()
                .push(cat_id.to_string());
            }
        }

        let mut catalog_items: HashMap<String, serde_json::Value> = HashMap::new();
        for (ns, ids) in ns_to_ids {
            for chunk in ids.chunks(50) {
                let query_ids: Vec<String> = chunk
                .iter()
                .map(|id| format!("id={}", urlencoding::encode(id)))
                .collect();
                let catalog_url = format!(
                    "https://catalog-public-service-prod06.ol.epicgames.com/catalog/api/shared/namespace/{}/bulk/items?{}&includeDLCDetails=true&includeMainGameDetails=true&country=US&locale=en",
                    urlencoding::encode(&ns),
                                          query_ids.join("&")
                );

                if let Ok(res) = client
                    .get(&catalog_url)
                    .bearer_auth(access_token)
                    .send()
                    .await
                    {
                        if let Ok(serde_json::Value::Object(map)) = res.json::<serde_json::Value>().await {
                            for (item_id, item_val) in map {
                                catalog_items.insert(item_id, item_val);
                            }
                        }
                    }
            }
        }

        // 3. Construim lista finală de jocuri
        let mut games = Vec::new();
        for rec in raw_records {
            let app_name = rec["appName"].as_str().unwrap_or_default();
            let cat_id = rec["catalogItemId"].as_str().unwrap_or_default();
            let cat_meta = catalog_items.get(cat_id);
            let rec_meta = &rec["metadata"];

            // Excludem DLC-urile care aparțin unui joc principal
            if let Some(cm) = cat_meta {
                if cm.get("mainGameItem").map_or(false, |v| v.is_object()) {
                    continue;
                }
            }

            let categories = cat_meta
            .and_then(|cm| cm["categories"].as_array())
            .or_else(|| rec_meta["categories"].as_array());

            if let Some(cats) = categories {
                if !cats.is_empty() {
                    let is_non_game = cats.iter().any(|c| {
                        let p = c["path"].as_str().unwrap_or_default();
                        p == "addons" || p == "mods" || p == "engines" || p == "plugins"
                    });
                    let has_game_cat = cats.iter().any(|c| {
                        let p = c["path"].as_str().unwrap_or_default();
                        p == "games" || p.starts_with("games/") || p == "applications" || p == "freegames"
                    });
                    if is_non_game && !has_game_cat {
                        continue;
                    }
                }
            }

            let title = cat_meta
            .and_then(|cm| cm["title"].as_str())
            .or_else(|| rec_meta["title"].as_str())
            .or_else(|| rec["sandboxName"].as_str())
            .unwrap_or(app_name)
            .trim();

            if title.is_empty() {
                continue;
            }

            let mut cover_url: Option<String> = None;
            let mut banner_url: Option<String> = None;

            let images = cat_meta
            .and_then(|cm| cm["keyImages"].as_array())
            .or_else(|| rec_meta["keyImages"].as_array());

            if let Some(imgs) = images {
                for img in imgs {
                    let img_type = img["type"].as_str().unwrap_or_default();
                    let img_url = img["url"].as_str().unwrap_or_default();
                    if img_url.is_empty() {
                        continue;
                    }
                    if img_type == "DieselGameBoxTall" || img_type == "OfferImageTall" {
                        cover_url = Some(img_url.to_string());
                    } else if img_type == "DieselGameBox" || img_type == "DieselGameBoxWide" {
                        banner_url = Some(img_url.to_string());
                    }
                }
                if cover_url.is_none() {
                    cover_url = banner_url.clone();
                }
            }

            let (exe_path, wine_prefix) = local_installs
            .get(app_name)
            .cloned()
            .unwrap_or_else(|| (String::new(), None));

            games.push(Game {
                id: format!("epic_{}", app_name),
                       title: title.to_string(),
                       exe_path,
                       runner_path: if cfg!(target_os = "windows") {
                           "native".to_string()
                       } else {
                           "/usr/bin/wine".to_string()
                       },
                       wine_prefix,
                       launch_args: None,
                       env_vars: None,
                       use_gamemode: true,
                       save_path: None,
                       use_mangohud: false,
                       cover_url,
                       banner_url,
                       genre: Some("Action".to_string()),
                       source: Some("epic".to_string()),
                       favorite: Some(false),
                       hidden: Some(false),
                       tags: Some(vec![]),
                       playtime_minutes: Some(0),
                       steam_app_id: None,
                       protondb_tier: None,
                       protondb_updated_at: None,
 extra: Default::default(),
            });
        }

        Ok(games)
    }

    #[tauri::command]
    async fn login_epic_games(
        state: tauri::State<'_, AppHttpClient>,
        auth_code: String,
    ) -> Result<EpicSyncResult, String> {
        let trimmed = auth_code.trim();
        // Permite utilizatorului să lipească fie codul brut, fie întregul JSON returnat de Epic
        let clean_code = if trimmed.starts_with('{') {
        let parsed: serde_json::Value = serde_json::from_str(trimmed)
        .map_err(|_| "JSON-ul lipit nu este valid.".to_string())?;
        parsed["authorizationCode"]
        .as_str()
        .or_else(|| parsed["sid"].as_str())
        .ok_or("Nu s-a găsit câmpul 'authorizationCode' în JSON.")?
        .to_string()
        } else {
            trimmed.trim_matches('"').to_string()
        };

        if clean_code.is_empty() {
            return Err("Codul de autorizare este gol.".to_string());
        }

        let params = [
            ("grant_type", "authorization_code"),
            ("code", clean_code.as_str()),
            ("token_type", "eg1"),
        ];

        let res = state
        .client
        .post("https://account-public-service-prod.ol.epicgames.com/account/api/oauth/token")
        .header("Authorization", EPIC_BASIC_AUTH)
        .form(&params)
        .send()
        .await
        .map_err(|e| format!("Eroare de conectare la Epic Games: {}", e))?;

        let token_json: serde_json::Value = res
        .json()
        .await
        .map_err(|e| format!("Eroare la citirea răspunsului OAuth: {}", e))?;

        if let Some(err_msg) = token_json["errorMessage"].as_str() {
            return Err(format!("Autentificare Epic eșuată: {}", err_msg));
        }

        let access_token = token_json["access_token"]
        .as_str()
        .ok_or("Lipsește access_token din răspunsul Epic.")?
        .to_string();
        let refresh_token = token_json["refresh_token"]
        .as_str()
        .unwrap_or_default()
        .to_string();
        let account_id = token_json["account_id"]
        .as_str()
        .unwrap_or_default()
        .to_string();
        let display_name = token_json["displayName"]
        .as_str()
        .unwrap_or("Epic User")
        .to_string();

        let session = EpicSession {
            access_token: access_token.clone(),
            refresh_token,
            account_id,
            display_name: display_name.clone(),
        };

        if let Ok(serialized) = serde_json::to_string_pretty(&session) {
            let _ = write_private_file(&get_epic_session_path(), &serialized);
        }

        let games = fetch_epic_library_with_token(&state.client, &access_token).await?;

        Ok(EpicSyncResult {
            display_name,
            games,
        })
    }

    #[tauri::command]
    async fn sync_epic_games(
        state: tauri::State<'_, AppHttpClient>,
    ) -> Result<EpicSyncResult, String> {
        let session_path = get_epic_session_path();
        let content = fs::read_to_string(&session_path)
        .map_err(|_| "Nu ești autentificat în Epic Games. Te rugăm să te loghezi mai întâi.".to_string())?;
        let mut session: EpicSession = serde_json::from_str(&content)
        .map_err(|_| "Fișierul de sesiune Epic este corupt.".to_string())?;

        // Reînnoim token-ul folosind refresh_token
        let params = [
            ("grant_type", "refresh_token"),
            ("refresh_token", session.refresh_token.as_str()),
            ("token_type", "eg1"),
        ];

        let res = state
        .client
        .post("https://account-public-service-prod.ol.epicgames.com/account/api/oauth/token")
        .header("Authorization", EPIC_BASIC_AUTH)
        .form(&params)
        .send()
        .await
        .map_err(|e| format!("Eroare la reînnoirea sesiunii Epic: {}", e))?;

        let token_json: serde_json::Value = res
        .json()
        .await
        .map_err(|e| format!("Răspuns invalid la refresh token: {}", e))?;

        if let Some(new_access) = token_json["access_token"].as_str() {
            session.access_token = new_access.to_string();
            if let Some(new_refresh) = token_json["refresh_token"].as_str() {
                session.refresh_token = new_refresh.to_string();
            }
            if let Ok(serialized) = serde_json::to_string_pretty(&session) {
                let _ = write_private_file(&session_path, &serialized);
            }
        } else {
            return Err("Sesiunea Epic a expirat. Te rugăm să te autentifici din nou.".to_string());
        }

        let games = fetch_epic_library_with_token(&state.client, &session.access_token).await?;

        Ok(EpicSyncResult {
            display_name: session.display_name,
            games,
        })
    }

    pub struct DownloadState {
        pub active_pid: Arc<Mutex<Option<u32>>>,
        pub is_paused: Arc<Mutex<bool>>,
        pub active_game_subdir: Arc<Mutex<Option<PathBuf>>>,
        /// true din momentul în care install_epic_game acceptă cererea până la finalul thread-ului.
        /// `active_pid` devine Some abia după spawn: fără rezervarea asta, un dublu-click pornea
        /// două instalări simultane.
        pub install_running: Arc<AtomicBool>,
        /// Pauză/anulare cerută înainte să existe PID-ul lui legendary (în fereastra de pornire).
        pub stop_requested: Arc<AtomicBool>,
    }

    /// Eliberează rezervarea instalării la ieșirea din thread, pe orice ramură (inclusiv panic).
    struct InstallSlotGuard(Arc<AtomicBool>);
    impl Drop for InstallSlotGuard {
        fn drop(&mut self) {
            self.0.store(false, Ordering::SeqCst);
        }
    }

    #[derive(Serialize, Clone)]
    struct EpicInstallProgress {
        status: String, // "starting" | "downloading" | "paused" | "completed" | "error" | "cancelled"
        app_name: String,
        title: String,
        percent: f32,
        speed: String,
        eta: String,
        message: String,
        exe_path: Option<String>,
        wine_prefix: Option<String>,
        runner_path: Option<String>,
    }

    #[derive(Serialize)]
    struct EpicDiskSpaceInfo {
        required_bytes: u64,
        available_bytes: u64,
        has_enough_space: bool,
    }

    #[derive(Serialize)]
    struct LegendaryStatus {
        installed: bool,
        default_dir: String,
            version: String,
    }









    #[tauri::command]
    async fn check_legendary_status() -> LegendaryStatus {
        // `legendary --version` pornește un interpretor Python (sute de ms)
        tauri::async_runtime::spawn_blocking(check_legendary_status_blocking)
            .await
            .unwrap_or_else(|_| LegendaryStatus {
                installed: false,
                default_dir: String::new(),
                version: String::new(),
            })
    }

    fn check_legendary_status_blocking() -> LegendaryStatus {
        let default_dir = dirs::home_dir()
        .map(|h| h.join("Games").join("Epic").to_string_lossy().to_string())
        .unwrap_or_else(|| "C:\\Games\\Epic".to_string());

        match Command::new("legendary").arg("--version").output() {
            Ok(out) if out.status.success() => LegendaryStatus {
                installed: true,
                default_dir,
                version: String::from_utf8_lossy(&out.stdout).trim().to_string(),
            },
            _ => LegendaryStatus {
                installed: false,
                default_dir,
                version: String::new(),
            },
        }
    }

    #[derive(Serialize)]
    struct SteamInstallStatus {
        state: String, // "installed" | "downloading" | "not_found"
        percent: f32,
    }

    #[tauri::command]
    async fn check_steam_install_status(app_id: String) -> SteamInstallStatus {
        // Apelat periodic din JS: citește fișiere, deci nu pe thread-ul principal
        tauri::async_runtime::spawn_blocking(move || check_steam_install_status_blocking(app_id))
            .await
            .unwrap_or_else(|_| SteamInstallStatus {
                state: "not_found".into(),
                percent: 0.0,
            })
    }

    fn check_steam_install_status_blocking(app_id: String) -> SteamInstallStatus {
        let home = std::env::var("HOME").unwrap_or_default();
        let base_roots = [
            PathBuf::from(format!("{}/.local/share/Steam", home)),
            PathBuf::from(format!("{}/.steam/root", home)),
            PathBuf::from(format!("{}/.steam/steam", home)),
            PathBuf::from(format!(
                "{}/.var/app/com.valvesoftware.Steam/.local/share/Steam",
                home
            )),
        ];

        let mut steamapps_dirs: Vec<PathBuf> = Vec::new();
        for root in &base_roots {
            let main_sa = root.join("steamapps");
            if main_sa.exists() {
                steamapps_dirs.push(main_sa.clone());
                if let Ok(content) = fs::read_to_string(main_sa.join("libraryfolders.vdf")) {
                    for line in content.lines() {
                        if line.contains("\"path\"") {
                            let parts: Vec<&str> = line.split('"').collect();
                            if parts.len() >= 4 {
                                let lib_sa = PathBuf::from(parts[3]).join("steamapps");
                                if lib_sa.exists() {
                                    steamapps_dirs.push(lib_sa);
                                }
                            }
                        }
                    }
                }
            }
        }

        let manifest_name = format!("appmanifest_{}.acf", app_id);
        for sa_dir in steamapps_dirs {
            let acf_path = sa_dir.join(&manifest_name);
            if let Ok(content) = fs::read_to_string(&acf_path) {
                let mut state_flags = String::new();
                let mut bytes_downloaded: u64 = 0;
                let mut bytes_to_download: u64 = 0;

                for line in content.lines() {
                    let parts: Vec<&str> = line.split('"').collect();
                    if parts.len() >= 4 {
                        match parts[1] {
                            "StateFlags" => state_flags = parts[3].to_string(),
                            "BytesDownloaded" => bytes_downloaded = parts[3].parse().unwrap_or(0),
                            "BytesToDownload" => bytes_to_download = parts[3].parse().unwrap_or(0),
                            _ => {}
                        }
                    }
                }

                // StateFlags e un câmp de biți: 4 = complet instalat; 2/256/512/1024 = update necesar
                // / în curs / pe pauză / pornit. Un joc instalat și pornit imediat are 4|64 = "68",
                // iar comparația exactă cu "4" îl raporta „în descărcare” la nesfârșit.
                let flags: u32 = state_flags.trim().parse().unwrap_or(0);
                let fully_installed = flags & 4 != 0 && flags & (2 | 256 | 512 | 1024) == 0;
                if fully_installed {
                    return SteamInstallStatus {
                        state: "installed".into(),
                        percent: 100.0,
                    };
                }

                let percent = if bytes_to_download > 0 {
                    (bytes_downloaded as f32 / bytes_to_download as f32) * 100.0
                } else {
                    0.0
                };

                return SteamInstallStatus {
                    state: "downloading".into(),
                    percent,
                };
            }
        }

        SteamInstallStatus {
            state: "not_found".into(),
            percent: 0.0,
        }
    }

    #[tauri::command]
    async fn select_folder_dialog(app: AppHandle) -> Result<Option<String>, String> {
        use tauri_plugin_dialog::DialogExt;

        tauri::async_runtime::spawn_blocking(move || {
            let folder_path = app.dialog().file().blocking_pick_folder();
            folder_path.map(|p| p.to_string())
        })
        .await
        .map_err(|e| e.to_string())
    }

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

    #[tauri::command]
    async fn export_game_profile(
        app: AppHandle,
        game: Game,
        runner_name: Option<String>,
    ) -> Result<bool, String> {
        use tauri_plugin_dialog::DialogExt;

        let safe_filename: String = game
        .title
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
        let default_name = format!(
            "{}.nexusprofile.json",
            if safe_filename.is_empty() { "game" } else { &safe_filename }
        );

        let file_path = tauri::async_runtime::spawn_blocking(move || {
            app.dialog()
            .file()
            .set_file_name(&default_name)
            .add_filter("NexusDeck Game Profile", &["nexusprofile.json", "json"])
            .blocking_save_file()
        })
        .await
        .map_err(|e| e.to_string())?;

        let Some(path) = file_path else {
            return Ok(false); // Utilizatorul a anulat dialogul
        };

        let dest_path = path
        .into_path()
        .map_err(|_| "Cale de salvare invalidă.".to_string())?;

        let exported_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

        let payload = GameProfileFile {
            schema: "nexusdeck-game-profile-v1".to_string(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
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
        fs::write(&dest_path, json).map_err(|e| format!("Nu s-a putut scrie fișierul: {}", e))?;

        Ok(true)
    }

    #[tauri::command]
    async fn import_game_profile(app: AppHandle) -> Result<Option<ExportedGameData>, String> {
        use tauri_plugin_dialog::DialogExt;

        let file_path = tauri::async_runtime::spawn_blocking(move || {
            app.dialog()
            .file()
            .add_filter("NexusDeck Game Profile", &["json"])
            .blocking_pick_file()
        })
        .await
        .map_err(|e| e.to_string())?;

        let Some(path) = file_path else {
            return Ok(None); // Utilizatorul a anulat dialogul
        };

        let src_path = path
        .into_path()
        .map_err(|_| "Cale fișier invalidă.".to_string())?;

        let content = fs::read_to_string(&src_path)
        .map_err(|e| format!("Nu s-a putut citi fișierul: {}", e))?;

        let parsed: GameProfileFile = serde_json::from_str(&content)
        .map_err(|_| "Fișierul selectat nu este un profil NexusDeck valid.".to_string())?;

        if parsed.schema != "nexusdeck-game-profile-v1" {
            return Err("Versiune de profil nesuportată.".to_string());
        }

        Ok(Some(parsed.profile))
    }

    fn get_available_disk_bytes(target_dir: &str) -> u64 {
        let resolved = resolve_tilde(target_dir);
        let mut check_path = PathBuf::from(&resolved);
        while !check_path.exists() {
            if let Some(parent) = check_path.parent() {
                check_path = parent.to_path_buf();
            } else {
                break;
            }
        }
        let canon = fs::canonicalize(&check_path).unwrap_or(check_path);

        let disks = sysinfo::Disks::new_with_refreshed_list();
        let mut best_match: Option<(usize, u64)> = None;

        for disk in disks.list() {
            let mount = disk.mount_point();
            if canon.starts_with(mount) {
                let len = mount.as_os_str().len();
                if best_match.map_or(true, |(best_len, _)| len > best_len) {
                    best_match = Some((len, disk.available_space()));
                }
            }
        }

        best_match.map(|(_, space)| space).unwrap_or(0)
    }

    #[tauri::command]
    async fn get_epic_game_disk_info(
        app_name: String,
        install_dir: String,
    ) -> Result<EpicDiskSpaceInfo, String> {
        let clean_app_name = app_name.trim_start_matches("epic_").to_string();
        // Interogarea mount-urilor (statvfs) poate agăța pe un mount de rețea căzut:
        // o pornim în pool-ul blocant, în paralel cu `legendary info`.
        let disk_task = tauri::async_runtime::spawn_blocking(move || get_available_disk_bytes(&install_dir));

        let required_bytes = tauri::async_runtime::spawn_blocking(move || {
            let _ = sync_session_to_legendary();
            let output = Command::new("legendary")
            .args(["info", &clean_app_name, "--json"])
            .output();

            if let Ok(out) = output {
                if out.status.success() {
                    if let Ok(json) = serde_json::from_slice::<serde_json::Value>(&out.stdout) {
                        return json["manifest"]["disk_size"]
                        .as_u64()
                        .or_else(|| json["game"]["disk_size"].as_u64())
                        .or_else(|| json["disk_size"].as_u64())
                        .unwrap_or(0);
                    }
                }
            }
            0
        })
        .await
        .unwrap_or(0);

        let available_bytes = disk_task.await.unwrap_or(0);

        let has_enough_space = required_bytes == 0 || available_bytes >= required_bytes;

        Ok(EpicDiskSpaceInfo {
            required_bytes,
            available_bytes,
            has_enough_space,
        })
    }

    /// Numele de folder pe care legendary le poate folosi pentru un joc (în minuscule):
    /// FolderName din metadate, titlul și app_name-ul.
    fn epic_expected_folder_names(clean_app_name: &str) -> Vec<String> {
        let mut names = vec![clean_app_name.to_lowercase()];
        if let Some(leg_dir) = get_legendary_config_dir() {
            let meta_path = leg_dir.join("metadata").join(format!("{}.json", clean_app_name));
            if let Ok(raw) = fs::read_to_string(meta_path) {
                if let Ok(json) = serde_json::from_str::<serde_json::Value>(&raw) {
                    let candidates = [
                        json["metadata"]["customAttributes"]["FolderName"]["value"].as_str(),
                        json["app_title"].as_str(),
                        json["metadata"]["title"].as_str(),
                    ];
                    for c in candidates.into_iter().flatten() {
                        let c = c.trim().to_lowercase();
                        if !c.is_empty() && !names.contains(&c) {
                            names.push(c);
                        }
                    }
                }
            }
        }
        names
    }

    /// Căile jocurilor Epic încă înregistrate ca instalate în legendary (nu se șterg niciodată la curățenie).
    fn legendary_installed_paths() -> std::collections::HashSet<PathBuf> {
        let mut set = std::collections::HashSet::new();
        if let Some(leg_dir) = get_legendary_config_dir() {
            if let Ok(raw) = fs::read_to_string(leg_dir.join("installed.json")) {
                if let Ok(json) = serde_json::from_str::<serde_json::Value>(&raw) {
                    if let Some(obj) = json.as_object() {
                        for rec in obj.values() {
                            if let Some(path) = rec["install_path"].as_str() {
                                let p = PathBuf::from(path);
                                set.insert(fs::canonicalize(&p).unwrap_or(p));
                            }
                        }
                    }
                }
            }
        }
        set
    }

    fn cleanup_epic_partial_files(
        clean_app_name: &str,
        install_dir: Option<&str>,
        known_subdir: Option<PathBuf>,
    ) {
        let _ = Command::new("legendary")
        .args(["uninstall", clean_app_name, "-y"])
        .output();

        // 1. Șterge subfolderul exact detectat în timpul descărcării
        if let Some(subdir) = known_subdir {
            let canon = fs::canonicalize(&subdir).unwrap_or_else(|_| subdir.clone());
            // „Folderul nou” detectat în timpul descărcării poate fi, în cazuri rare, al altui joc
            // instalat între timp în același loc: pe acela nu-l atingem.
            if subdir.is_dir() && !legendary_installed_paths().contains(&canon) {
                remove_dir_if_safe(&subdir);
            }
        }

        // 2. Fallback: subfolderul ACESTUI joc din install_dir, dacă a rămas o descărcare neterminată.
        // Înainte se ștergea orice subfolder cu `.egstore` — dar legendary pune `.egstore` în fiecare
        // joc instalat, deci anularea unei descărcări ștergea și celelalte jocuri Epic din același folder.
        if let Some(dir) = install_dir {
            let resolved = resolve_tilde(dir);
            let expected_names = epic_expected_folder_names(clean_app_name);
            let protected = legendary_installed_paths();
            if let Ok(entries) = fs::read_dir(&resolved) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    let name = entry.file_name().to_string_lossy().to_lowercase();
                    let canon = fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
                    if p.is_dir()
                        && p.join(".egstore").exists()
                        && expected_names.contains(&name)
                        && !protected.contains(&canon)
                    {
                        let _ = fs::remove_dir_all(&p);
                    }
                }
            }
        }

        // 3. Curăță fișierele temporare și resume din ~/.config/legendary/tmp
        if let Some(config_dir) = dirs::config_dir() {
            let tmp_dir = config_dir.join("legendary").join("tmp");
            if let Ok(entries) = fs::read_dir(&tmp_dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(|s| s.contains(clean_app_name))
                        .unwrap_or(false)
                        {
                            if path.is_dir() {
                                let _ = fs::remove_dir_all(&path);
                            } else {
                                let _ = fs::remove_file(&path);
                            }
                        }
                }
            }
        }
    }

    #[tauri::command]
    fn install_epic_game(
        app_handle: AppHandle,
        state: State<'_, DownloadState>,
        app_name: String,
        game_title: String,
        install_dir: String,
        update: Option<bool>,
        prefix_base: Option<String>,
    ) -> Result<(), String> {
        // Actualizarea unui joc deja instalat: `--update-only`, fără dezinstalare înainte și FĂRĂ
        // curățare la anulare (curățarea rulează `legendary uninstall`, care ar șterge jocul).
        let is_update = update.unwrap_or(false);
        // Rezervare atomică: verificarea și marcarea se fac într-un singur pas
        if state
            .install_running
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
            || state.active_pid.lock().unwrap_or_else(|e| e.into_inner()).is_some()
        {
            return Err("Există deja o descărcare în desfășurare.".into());
        }
        let slot = InstallSlotGuard(state.install_running.clone());
        state.stop_requested.store(false, Ordering::SeqCst);

        {
            let mut paused_guard = state.is_paused.lock().unwrap_or_else(|e| e.into_inner());
            *paused_guard = false;
        }

        // La o eroare aici, `slot` iese din scope și eliberează rezervarea
        sync_session_to_legendary()?;

        let clean_app_name = app_name.trim_start_matches("epic_").to_string();
        let resolved_dir = resolve_tilde(&install_dir);
        if !is_update {
            fs::create_dir_all(&resolved_dir)
            .map_err(|e| format!("Nu s-a putut crea folderul de instalare: {}", e))?;
        }

        let pid_arc = state.active_pid.clone();
        let paused_arc = state.is_paused.clone();
        let subdir_arc = state.active_game_subdir.clone();
        let stop_arc = state.stop_requested.clone();

        std::thread::spawn(move || {
            let _slot = slot;
            let _ = app_handle.emit(
                "epic-install-progress",
                EpicInstallProgress {
                    status: "starting".into(),
                                    app_name: clean_app_name.clone(),
                                    title: game_title.clone(),
                                    percent: 0.0,
                                    speed: "Preparing...".into(),
                                    message: "Se inițializează descărcarea...".into(),
                                    exe_path: None,
                                    wine_prefix: None,
                                    runner_path: None,
                                    eta: String::new(),
                },
            );

            let local_before = detect_local_epic_installs();
            if let Some((existing_exe, _)) = local_before.get(&clean_app_name).filter(|_| !is_update) {
                if !std::path::Path::new(existing_exe).exists() {
                    let _ = Command::new("legendary")
                    .args(["uninstall", &clean_app_name, "--keep-files", "-y"])
                    .output();
                }
            }

            #[cfg(unix)]
            use std::os::unix::process::CommandExt;

            let existing_subdirs: std::collections::HashSet<PathBuf> = fs::read_dir(&resolved_dir)
            .map(|entries| {
                entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect()
            })
            .unwrap_or_default();

            let mut cmd = Command::new("legendary");
            if is_update {
                cmd.args(["install", &clean_app_name, "--update-only", "-y"]);
            } else {
                cmd.args([
                    "install",
                    &clean_app_name,
                    "--base-path",
                    &resolved_dir,
                    "-y",
                ]);
            }
            cmd.stdout(Stdio::null())
            .stderr(Stdio::piped());

            #[cfg(unix)]
            cmd.process_group(0);

            let mut child = match cmd.spawn() {
                Ok(c) => c,
                           Err(e) => {
                               let _ = app_handle.emit(
                                   "epic-install-progress",
                                   EpicInstallProgress {
                                       status: "error".into(),
                                                       app_name: clean_app_name,
                                                       title: game_title,
                                                       percent: 0.0,
                                                       speed: String::new(),
                                                       message: format!("Nu s-a putut porni legendary: {}", e),
                                                       exe_path: None,
                                                       wine_prefix: None,
                                                       runner_path: None,
                                                       eta: String::new(),
                                   },
                               );
                               return;
                           }
            };

            {
                let mut guard = pid_arc.lock().unwrap();
                *guard = Some(child.id());
            }

            // Pauză/anulare apăsată cât timp legendary încă pornea: o aplicăm acum
            if stop_arc.swap(false, Ordering::SeqCst) {
                let pid = pid_arc.lock().unwrap().take();
                if let Some(pid) = pid {
                    terminate_download_pid(pid);
                }
            }

            let mut recent_logs: Vec<String> = Vec::new();
            let mut last_percent: f32 = 0.0;

            if let Some(stderr) = child.stderr.take() {
                let reader = BufReader::new(stderr);
                let mut current_speed = String::from("0.0 MiB/s");
                let mut current_eta = String::from("--:--");

                for line in reader.lines().map_while(Result::ok) {
                    if pid_arc.lock().unwrap().is_none() {
                        break;
                    }

                    // Detectăm și salvăm subfolderul nou creat de legendary în resolved_dir
                    if subdir_arc.lock().unwrap().is_none() {
                        if let Ok(entries) = fs::read_dir(&resolved_dir) {
                            for entry in entries.flatten() {
                                let p = entry.path();
                                if p.is_dir() && !existing_subdirs.contains(&p) {
                                    *subdir_arc.lock().unwrap() = Some(p);
                                    break;
                                }
                            }
                        }
                    }

                    let trimmed = line.trim().to_string();
                    if !trimmed.is_empty() {
                        recent_logs.push(trimmed);
                        if recent_logs.len() > 6 {
                            recent_logs.remove(0);
                        }
                    }

                    if let Some(idx) = line.find("Progress:") {
                        let rest = &line[idx + 9..];
                        if let Some(pct_end) = rest.find('%') {
                            if let Ok(pct) = rest[..pct_end].trim().parse::<f32>() {
                                last_percent = pct;
                            }
                        }
                        if let Some(eta_idx) = rest.find("ETA:") {
                            let eta_part = rest[eta_idx + 4..].trim();
                            let eta_token = eta_part
                            .split(|c: char| c.is_whitespace() || c == ',' || c == ')')
                            .next()
                            .unwrap_or("--:--")
                            .trim();
                            if !eta_token.is_empty() {
                                current_eta = eta_token.to_string();
                            }
                        }
                    } else if line.contains("+ Download") {
                        if let Some(dash) = line.find('-') {
                            let speed_part = line[dash + 1..].trim();
                            if let Some(raw_idx) = speed_part.find("(raw)") {
                                current_speed = speed_part[..raw_idx].trim().to_string();
                            }
                        }
                    }

                    if line.contains("Progress:") || line.contains("+ Download") {
                        let _ = app_handle.emit(
                            "epic-install-progress",
                            EpicInstallProgress {
                                status: "downloading".into(),
                                                app_name: clean_app_name.clone(),
                                                title: game_title.clone(),
                                                percent: last_percent,
                                                speed: current_speed.clone(),
                                                eta: current_eta.clone(),
                                                message: line.clone(),
                                                exe_path: None,
                                                wine_prefix: None,
                                                runner_path: None,
                            },
                        );
                    }
                }
            }

            let exit_status = child.wait();
            let was_stopped = {
                let mut guard = pid_arc.lock().unwrap();
                let stopped = guard.is_none();
                *guard = None;
                stopped
            };
            let was_paused = {
                let mut p_guard = paused_arc.lock().unwrap();
                let p = *p_guard;
                *p_guard = false;
                p
            };

            if was_stopped && was_paused {
                let _ = app_handle.emit(
                    "epic-install-progress",
                    EpicInstallProgress {
                        status: "paused".into(),
                                        app_name: clean_app_name,
                                        title: game_title,
                                        percent: last_percent,
                                        speed: "Paused".into(),
                                        message: "Descărcare pusă pe pauză.".into(),
                                        exe_path: None,
                                        wine_prefix: None,
                                        runner_path: None,
                                        eta: String::new(),
                    },
                );
                return;
            }

            if was_stopped {
                let known_subdir = subdir_arc.lock().unwrap().take();
                if !is_update {
                    cleanup_epic_partial_files(&clean_app_name, Some(&resolved_dir), known_subdir);
                }

                let _ = app_handle.emit(
                    "epic-install-progress",
                    EpicInstallProgress {
                        status: "cancelled".into(),
                                        app_name: clean_app_name,
                                        title: game_title,
                                        percent: 0.0,
                                        speed: String::new(),
                                        message: if is_update {
                                            "Actualizare anulată; jocul rămâne la versiunea instalată.".into()
                                        } else {
                                            "Descărcare anulată și fișierele parțiale au fost șterse.".into()
                                        },
                                        exe_path: None,
                                        wine_prefix: None,
                                        runner_path: None,
                                        eta: String::new(),
                    },
                );
                return;
            }

            // S-a terminat normal: resetăm active_game_subdir
            *subdir_arc.lock().unwrap() = None;

            match exit_status {
                Ok(s) if s.success() => {
                    let local_installs = detect_local_epic_installs();
                    let detected_exe = local_installs
                    .get(&clean_app_name)
                    .map(|(exe, _)| exe.clone())
                    .filter(|exe| std::path::Path::new(exe).exists());

                    if let Some(ref exe_str) = detected_exe {
                        // Prefixul Wine/Proton se pregătește doar pe Linux; pe Windows jocul rulează nativ
                        #[cfg(target_os = "windows")]
                        let (completed_prefix, best_runner): (Option<String>, String) = {
                            let _ = (exe_str, &prefix_base);
                            (None, "native".to_string())
                        };
                        #[cfg(not(target_os = "windows"))]
                        let (completed_prefix, best_runner): (Option<String>, String) = {
                            let home_dir = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
                            let prefix_dir = prefix_base_dir(prefix_base.as_deref())
                            .join("Epic")
                            .join(&clean_app_name);
                            let _ = fs::create_dir_all(&prefix_dir);
                            let prefix_str = prefix_dir.to_string_lossy().to_string();

                            let runners = collect_available_runners();
                            let best_runner = runners
                            .iter()
                            .find(|r| r.name.starts_with("Proton GE"))
                            .or_else(|| runners.iter().find(|r| r.name.starts_with("Lutris")))
                            .or_else(|| runners.first())
                            .map(|r| r.path.clone())
                            .unwrap_or_else(|| "/usr/bin/wine".to_string());

                            let _ = app_handle.emit(
                                "epic-install-progress",
                                EpicInstallProgress {
                                    status: "downloading".into(),
                                                    app_name: clean_app_name.clone(),
                                                    title: game_title.clone(),
                                                    percent: 99.0,
                                                    speed: "Setup...".into(),
                                                    eta: String::new(),
                                                    message: "Se creează și se inițializează prefixul Wine/Proton...".into(),
                                                    exe_path: None,
                                                    wine_prefix: None,
                                                    runner_path: None,
                                },
                            );

                            if best_runner.contains("compatibilitytools.d") {
                                if let Some(proton_root) = Path::new(&best_runner)
                                    .parent()
                                    .and_then(|p| p.parent())
                                    .and_then(|p| p.parent())
                                    {
                                        let proton_script = proton_root.join("proton");
                                        if proton_script.exists() {
                                            let steam_root = home_dir.join(".local/share/Steam");
                                            let _ = Command::new(&proton_script)
                                            .args(["run", "wineboot", "-u"])
                                            .env("STEAM_COMPAT_DATA_PATH", &prefix_str)
                                            .env("STEAM_COMPAT_CLIENT_INSTALL_PATH", &steam_root)
                                            .status();
                                            // Dacă e joc Rockstar (RDR2, GTA V), instalăm automat Epic Games Launcher în prefix
                                            let install_folder = Path::new(exe_str).parent();
                                            if is_rockstar_epic_game(&clean_app_name, install_folder) {
                                                let _ = app_handle.emit(
                                                    "epic-install-progress",
                                                    EpicInstallProgress {
                                                        status: "downloading".into(),
                                                                        app_name: clean_app_name.clone(),
                                                                        title: game_title.clone(),
                                                                        percent: 99.5,
                                                                        speed: "Setup...".into(),
                                                                        eta: String::new(),
                                                                        message: "Preparing Epic launcher stub inside prefix (required for Rockstar games)...".into(),
                                                                        exe_path: None,
                                                                        wine_prefix: None,
                                                                        runner_path: None,
                                                    },
                                                );

                                                if !install_egl_stub(&Path::new(&prefix_str).join("pfx")) {
                                                    eprintln!("Warning: nu s-a putut pune EpicGamesLauncher.exe (stub) în prefix");
                                                }
                                            }
                                        }
                                    }
                            } else {
                                let _ = Command::new(&best_runner)
                                .arg("wineboot")
                                .arg("-u")
                                .env("WINEPREFIX", &prefix_str)
                                .status();
                            }

                            (Some(prefix_str), best_runner)
                        };

                        let _ = app_handle.emit(
                            "epic-install-progress",
                            EpicInstallProgress {
                                status: "completed".into(),
                                                app_name: clean_app_name,
                                                title: game_title,
                                                percent: 100.0,
                                                speed: "Done".into(),
                                                message: "Instalare și configurare prefix finalizate!".into(),
                                                exe_path: detected_exe,
                                                wine_prefix: completed_prefix,
                                                runner_path: Some(best_runner),
                                                eta: String::new(),
                            },
                        );
                    } else {
                        let _ = app_handle.emit(
                            "epic-install-progress",
                            EpicInstallProgress {
                                status: "error".into(),
                                                app_name: clean_app_name,
                                                title: game_title,
                                                percent: 0.0,
                                                speed: String::new(),
                                                eta: String::new(),
                                                message: "Instalarea nu a putut fi verificată pe disc. Dezinstalează și reîncearcă.".into(),
                                                exe_path: None,
                                                wine_prefix: None,
                                                runner_path: None,
                            },
                        );
                    }
                }
                _ => {
                    let detail = recent_logs
                    .into_iter()
                    .rev()
                    .take(2)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect::<Vec<_>>()
                    .join(" | ");

                    let err_msg = if detail.is_empty() {
                        "Instalarea a eșuat (cod ieșire non-zero).".to_string()
                    } else {
                        format!("Eroare legendary: {}", detail)
                    };

                    let _ = app_handle.emit(
                        "epic-install-progress",
                        EpicInstallProgress {
                            status: "error".into(),
                                            app_name: clean_app_name,
                                            title: game_title,
                                            percent: 0.0,
                                            speed: String::new(),
                                            message: err_msg,
                                            exe_path: None,
                                            wine_prefix: None,
                                            runner_path: None,
                                            eta: String::new(),
                        },
                    );
                }
            }
        });
        Ok(())
    }

    fn terminate_download_pid(pid: u32) {
        #[cfg(target_os = "windows")]
        let _ = Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .status();

        #[cfg(not(target_os = "windows"))]
        {
            let pgid = format!("-{}", pid);
            let _ = Command::new("kill").args(["-9", &pgid]).status();
            let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
        }
    }

    #[tauri::command]
    fn pause_epic_install(state: State<'_, DownloadState>) -> Result<(), String> {
        {
            let mut p_guard = state.is_paused.lock().unwrap();
            *p_guard = true;
        }
        let pid = {
            let mut guard = state.active_pid.lock().unwrap();
            guard.take()
        };
        if let Some(pid) = pid {
            terminate_download_pid(pid);
        } else if state.install_running.load(Ordering::SeqCst) {
            // legendary nu are încă PID: thread-ul de instalare îl oprește imediat după spawn
            state.stop_requested.store(true, Ordering::SeqCst);
        }
        Ok(())
    }

#[tauri::command]
    async fn cancel_epic_install(
        state: State<'_, DownloadState>,
        app_name: Option<String>,
        install_dir: Option<String>,
    ) -> Result<(), String> {
        {
            let mut p_guard = state.is_paused.lock().unwrap();
            *p_guard = false;
        }
        let pid = {
            let mut guard = state.active_pid.lock().unwrap();
            guard.take()
        };
        if pid.is_none() && state.install_running.load(Ordering::SeqCst) {
            // Instalarea e încă în faza de pornire: thread-ul ei va opri legendary și va curăța
            state.stop_requested.store(true, Ordering::SeqCst);
            return Ok(());
        }
        let subdir_arc = state.active_game_subdir.clone();

        // `legendary uninstall` + remove_dir_all (descărcări de GB) pot dura mult:
        // nu pe thread-ul principal.
        tauri::async_runtime::spawn_blocking(move || {
            if let Some(pid) = pid {
                terminate_download_pid(pid);
            } else if let Some(raw_app) = app_name {
                let clean_app_name = raw_app.trim_start_matches("epic_").to_string();
                let known_subdir = subdir_arc.lock().unwrap().take();
                cleanup_epic_partial_files(&clean_app_name, install_dir.as_deref(), known_subdir);
            }
            Ok::<(), String>(())
        })
        .await
        .map_err(|e| e.to_string())?
    }
    #[tauri::command]
    async fn uninstall_epic_game(app_name: String, exe_path: String) -> Result<(), String> {
        // `legendary uninstall` (Python) + remove_dir_all: nu pe thread-ul principal
        tauri::async_runtime::spawn_blocking(move || uninstall_epic_game_blocking(app_name, exe_path))
            .await
            .map_err(|e| e.to_string())?
    }

    fn uninstall_epic_game_blocking(app_name: String, exe_path: String) -> Result<(), String> {
        let clean_app_name = app_name.trim_start_matches("epic_").to_string();

        // 1. Citim calea de instalare din ~/.config/legendary/installed.json înainte de ștergere
        let mut legendary_install_path: Option<String> = None;
        if let Some(leg_dir) = get_legendary_config_dir() {
            let installed_json = leg_dir.join("installed.json");
            if let Ok(raw) = fs::read_to_string(&installed_json) {
                if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&raw) {
                    if let Some(path) = parsed[&clean_app_name]["install_path"].as_str() {
                        legendary_install_path = Some(path.to_string());
                    }
                }
            }
        }

        // 2. Rulăm legendary uninstall pentru a curăța metadata și fișierele oficiale
        let _ = Command::new("legendary")
        .args(["uninstall", &clean_app_name, "-y"])
        .output();

        // 3. Curățăm manual folderul dacă au rămas fișiere dintr-o descărcare întreruptă
        let home_dir = std::env::var("HOME").unwrap_or_default();
        let exe_parent = if exe_path.is_empty() {
            None
        } else {
            std::path::Path::new(&exe_path)
            .parent()
            .map(|p| p.to_string_lossy().to_string())
        };

        for candidate in [legendary_install_path, exe_parent].into_iter().flatten() {
            let p = std::path::Path::new(&candidate);
            if candidate != home_dir {
                remove_dir_if_safe(p);
            }
        }

        Ok(())
    }

#[tauri::command]
async fn launch_game(
    app_handle: AppHandle,
    game: serde_json::Value,
    state: State<'_, RunningProcesses>,
) -> Result<String, String> {
    // Pregătirea lansării face I/O și rulează procese (legendary, curl, msiexec la prima
    // lansare Epic): nu are ce căuta pe un worker al runtime-ului async.
    let running = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || launch_game_blocking(tauri_events(&app_handle), game, running))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn kill_game_process(
    app_handle: AppHandle,
    game_id: String,
    state: State<'_, RunningProcesses>,
) -> Result<String, String> {
    // Rulează `kill`, citește games.json și scanează /proc: nu pe thread-ul principal.
    let running = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || kill_game_process_blocking(tauri_events(&app_handle), game_id, running))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn run_game_installer(
    installer_path: String,
    game_title: String,
    runner_path: String,
    prefix_base: Option<String>,
) -> Result<InstallResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        // Doar caractere sigure: un titlu ca ".." sau gol dădea ~/Games sau ~/Games/Prefixes
        // (folderul comun al TUTUROR prefixelor) ca prefix al jocului.
        let mut sanitized_title: String = game_title
            .trim()
            .chars()
            .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' || c == '.' { c } else { '_' })
            .collect();
        sanitized_title = sanitized_title.trim_start_matches('.').to_string();
        if sanitized_title.trim_matches('_').is_empty() {
            let ts = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            sanitized_title = format!("game_{}", ts);
        }
        let prefix_dir = prefix_base_dir(prefix_base.as_deref()).join(&sanitized_title);

        if let Err(e) = fs::create_dir_all(&prefix_dir) {
            return Err(format!("Eroare la crearea directorului prefix: {}", e));
        }

        let prefix_str = prefix_dir.to_string_lossy().to_string();

        let runner = if runner_path.is_empty() || runner_path.contains("Proton") || runner_path.contains("compatibilitytools") {
            "/usr/bin/wine".to_string()
        } else {
            runner_path
        };

        let installer_file = PathBuf::from(&installer_path);
        let mut cmd = Command::new(&runner);
        cmd.env("WINEPREFIX", &prefix_str);

        if let Some(parent) = installer_file.parent() {
            cmd.current_dir(parent);
        }

        cmd.arg(&installer_path);

        let _ = cmd.status().map_err(|e| format!("Eroare la rularea installer-ului: {}", e))?;

        let runner_path_buf = PathBuf::from(&runner);
        let wineserver_bin = if let Some(parent) = runner_path_buf.parent() {
            let candidate = parent.join("wineserver");
            if candidate.exists() { candidate } else { PathBuf::from("wineserver") }
        } else {
            PathBuf::from("wineserver")
        };

        let _ = Command::new(wineserver_bin)
        .arg("-w")
        .env("WINEPREFIX", &prefix_str)
        .status();

        let drive_c = prefix_dir.join("drive_c");
        let detected = scan_for_game_exe(&drive_c);

        match detected {
            Some(exe_path) => Ok(InstallResult {
                success: true,
                detected_exe: Some(exe_path.to_string_lossy().to_string()),
                                 wine_prefix: prefix_str,
                                 message: "Instalare finalizată cu succes!".into(),
            }),
            None => Ok(InstallResult {
                success: false,
                detected_exe: None,
                wine_prefix: prefix_str,
                message: "Instalarea a fost anulată sau nu s-a găsit niciun executabil nou.".into(),
            }),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

fn scan_for_game_exe(drive_c: &Path) -> Option<PathBuf> {
    let program_files = vec![
        drive_c.join("Program Files"),
        drive_c.join("Program Files (x86)"),
        drive_c.join("GOG Games"),
        drive_c.join("Games"),
    ];

    let mut candidates = Vec::new();

    for pf in program_files {
        if pf.exists() {
            walk_find_exes(&pf, &mut candidates);
        }
    }

    candidates.retain(|path| {
        let path_str = path.to_string_lossy().to_lowercase();
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();

        !path_str.contains("windows nt")
        && !path_str.contains("common files")
        && !path_str.contains("internet explorer")
        && !path_str.contains("windows media player")
        && !path_str.contains("system32")
        && !path_str.contains("syswow64")
        && !name.contains("unins")
        && !name.contains("setup")
        && !name.contains("dxsetup")
        && !name.contains("vc_redist")
        && !name.contains("crash")
        && !name.contains("iexplore")
        && !name.contains("wordpad")
        && !name.contains("notepad")
        && !name.contains("wmplayer")
        && !name.contains("winebrowser")
        && !name.contains("rundll32")
    });

    candidates.sort_by(|a, b| {
        let meta_a = fs::metadata(a).and_then(|m| m.modified()).ok();
        let meta_b = fs::metadata(b).and_then(|m| m.modified()).ok();
        meta_b.cmp(&meta_a)
    });

    candidates.into_iter().next()
}

fn walk_find_exes(dir: &Path, candidates: &mut Vec<PathBuf>) {
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            // file_type() nu urmează symlink-urile: o buclă de linkuri nu mai poate bloca scanarea
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_dir() {
                walk_find_exes(&path, candidates);
            } else if ft.is_file()
                && path
                    .extension()
                    .map_or(false, |ext| ext.to_string_lossy().eq_ignore_ascii_case("exe"))
            {
                // `GAME.EXE` (frecvent la jocurile vechi) era ignorat
                candidates.push(path);
            }
        }
    }
}

#[tauri::command]
fn open_game_folder(exe_path: String, wine_prefix: Option<String>, title: Option<String>) -> Result<(), String> {
    let home_dir = std::env::var("HOME").unwrap_or_default();
    let mut path_to_open: Option<PathBuf> = None;

    if let Some(ref prefix) = wine_prefix {
        if !prefix.is_empty() {
            let resolved = if prefix.starts_with("~") {
                prefix.replacen("~", &home_dir, 1)
            } else {
                prefix.clone()
            };
            let p = PathBuf::from(&resolved);
            if p.exists() {
                path_to_open = Some(p);
            }
        }
    }

    if path_to_open.is_none() && !exe_path.starts_with("steam://") && !exe_path.starts_with("lutris:") {
        let resolved = if exe_path.starts_with("~") {
            exe_path.replacen("~", &home_dir, 1)
        } else {
            exe_path.clone()
        };
        let p = PathBuf::from(&resolved);
        if p.exists() {
            path_to_open = Some(if p.is_file() {
                p.parent().unwrap_or(&p).to_path_buf()
            } else {
                p
            });
        }
    }

    if path_to_open.is_none() {
        if let Some(ref game_title) = title {
            let clean_title = game_title.trim().to_lowercase();

            let common_dirs = vec![
                PathBuf::from(format!("{}/.local/share/Steam/steamapps/common", home_dir)),
                PathBuf::from(format!("{}/.steam/steam/steamapps/common", home_dir)),
                PathBuf::from(format!("{}/.steam/root/steam/steamapps/common", home_dir)),
                PathBuf::from(format!("{}/.local/share/lutris/games", home_dir)),
                PathBuf::from(format!("{}/Games", home_dir)),
            ];

            'outer: for common_dir in common_dirs {
                // Titlu gol: `contains("")` e mereu adevărat și se deschidea primul folder găsit
                if clean_title.is_empty() {
                    break;
                }
                if common_dir.exists() {
                    if let Ok(entries) = fs::read_dir(&common_dir) {
                        for entry in entries.flatten() {
                            let folder_name = entry.file_name().to_string_lossy().to_lowercase();
                            // Foldere cu nume foarte scurte ("x", "ai") se potriveau cu aproape orice titlu
                            if folder_name == clean_title
                                || (clean_title.len() >= 3 && folder_name.contains(&clean_title))
                                || (folder_name.len() >= 4 && clean_title.contains(&folder_name))
                            {
                                path_to_open = Some(entry.path());
                                break 'outer;
                            }
                        }
                    }
                }
            }
        }
    }

    let target = path_to_open.ok_or_else(|| "Directorul jocului nu a putut fi găsit pe disc.".to_string())?;

    if cfg!(target_os = "windows") {
        spawn_and_reap(Command::new("explorer").arg(&target))
        .map_err(|e| format!("Nu s-a putut deschide folderul pe Windows: {}", e))?;
    } else {
        spawn_and_reap(Command::new("xdg-open").arg(&target))
        .map_err(|e| format!("Nu s-a putut deschide folderul pe Linux: {}", e))?;
    }

    Ok(())
}

#[tauri::command]
fn run_exe_in_prefix(exe_path: String, wine_prefix: Option<String>, runner_path: Option<String>) -> Result<(), String> {
    let runner = resolve_tilde(runner_path.unwrap_or_default().trim());
    let runner = if runner.is_empty() || runner == "native" || runner.starts_with("lutris_") || !command_exists(&runner) {
        "/usr/bin/wine".to_string()
    } else {
        runner
    };
    let mut cmd = Command::new(&runner);

    if let Some(prefix) = wine_prefix {
        let prefix = resolve_tilde(prefix.trim());
        if !prefix.is_empty() {
            // Prefixele Proton țin Wine-ul efectiv în <prefix>/pfx (ca la run_wine_tool);
            // altfel `~` neexpandat sau folderul greșit creau un prefix nou, gol
            let pfx_sub = Path::new(&prefix).join("pfx");
            let effective = if pfx_sub.join("drive_c").exists() {
                pfx_sub.to_string_lossy().to_string()
            } else {
                prefix
            };
            cmd.env("WINEPREFIX", effective);
        }
    }

    cmd.arg(resolve_tilde(exe_path.trim()));
    spawn_and_reap(&mut cmd).map_err(|e| format!("Eroare la rularea executabilului în prefix: {}", e))?;

    Ok(())
}

#[tauri::command]
fn run_wine_tool(
    tool: String,
    wine_prefix: Option<String>,
    runner_path: Option<String>,
) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let _ = (tool, wine_prefix, runner_path);
        return Err("Wine Tools sunt disponibile doar pe Linux.".to_string());
    }

    #[cfg(not(target_os = "windows"))]
    {
        let home = std::env::var("HOME").unwrap_or_default();
        let raw_prefix = wine_prefix.unwrap_or_default();
        let resolved_prefix = resolve_tilde(raw_prefix.trim());

        if resolved_prefix.is_empty() {
            return Err("Jocul nu are un Wine/Proton Prefix configurat.".to_string());
        }

        // Proton ține prefixul efectiv în <prefix>/pfx, iar Wine clasic direct în <prefix>
        let pfx_sub = Path::new(&resolved_prefix).join("pfx");
        let effective_wineprefix = if pfx_sub.exists() {
            pfx_sub.to_string_lossy().to_string()
        } else {
            resolved_prefix.clone()
        };
        let _ = fs::create_dir_all(&effective_wineprefix);

        let raw_runner = runner_path.unwrap_or_default();
        let resolved_runner = resolve_tilde(raw_runner.trim());
        let is_proton = resolved_runner.contains("compatibilitytools.d")
        || resolved_runner.contains("steamapps/common/Proton")
        || resolved_runner.contains(".nexusdeck/runners");

        let proton_script = if is_proton {
            Path::new(&resolved_runner)
            .parent()
            .and_then(|p| p.parent())
            .and_then(|p| p.parent())
            .map(|root| root.join("proton"))
            .filter(|p| p.exists())
        } else {
            None
        };

        let wine_bin = if !resolved_runner.is_empty()
        && resolved_runner != "native"
        && !resolved_runner.starts_with("lutris_")
        && command_exists(&resolved_runner)
        {
            resolved_runner.clone()
        } else if command_exists("wine") {
            "wine".to_string()
        } else {
            "/usr/bin/wine".to_string()
        };

        let steam_root = format!("{}/.local/share/Steam", home);

        match tool.as_str() {
            "winetricks" => {
                if !command_exists("winetricks") {
                    return Err("Utilitarul 'winetricks' nu este instalat pe sistem.".to_string());
                }
                let mut cmd = Command::new("winetricks");
                cmd.env("WINEPREFIX", &effective_wineprefix)
                .env("WINE", &wine_bin)
                .arg("--gui");
                if is_proton {
                    cmd.env("STEAM_COMPAT_DATA_PATH", &resolved_prefix)
                    .env("STEAM_COMPAT_CLIENT_INSTALL_PATH", &steam_root);
                }
                spawn_and_reap(&mut cmd)
                .map_err(|e| format!("Nu s-a putut porni Winetricks: {}", e))?;
            }
            "bash" => {
                let terminals = [
                    ("konsole", vec!["--workdir", &effective_wineprefix]),
                    ("gnome-terminal", vec!["--working-directory", &effective_wineprefix]),
                    ("xfce4-terminal", vec!["--working-directory", &effective_wineprefix]),
                    ("kitty", vec!["--directory", &effective_wineprefix]),
                    ("alacritty", vec!["--working-directory", &effective_wineprefix]),
                    ("xterm", vec![]),
                ];

                let found = terminals
                .iter()
                .find(|(bin, _)| command_exists(bin))
                .ok_or_else(|| "Nu s-a găsit niciun emulator de terminal (konsole, gnome-terminal, kitty, alacritty, xterm).".to_string())?;

                let mut cmd = Command::new(found.0);
                cmd.args(&found.1)
                .current_dir(&effective_wineprefix)
                .env("WINEPREFIX", &effective_wineprefix)
                .env("WINE", &wine_bin);
                if is_proton {
                    cmd.env("STEAM_COMPAT_DATA_PATH", &resolved_prefix)
                    .env("STEAM_COMPAT_CLIENT_INSTALL_PATH", &steam_root);
                }
                spawn_and_reap(&mut cmd)
                .map_err(|e| format!("Nu s-a putut deschide terminalul: {}", e))?;
            }
            "taskmgr" | "control" | "regedit" | "winecfg" | "wineconsole" => {
                let mut cmd = if let Some(ref p_script) = proton_script {
                    let mut c = Command::new(p_script);
                    c.args(["run", tool.as_str()])
                    .env("STEAM_COMPAT_DATA_PATH", &resolved_prefix)
                    .env("STEAM_COMPAT_CLIENT_INSTALL_PATH", &steam_root);
                    c
                } else {
                    let mut c = Command::new(&wine_bin);
                    c.arg(tool.as_str())
                    .env("WINEPREFIX", &effective_wineprefix);
                    c
                };
                spawn_and_reap(&mut cmd)
                .map_err(|e| format!("Eroare la lansarea {}: {}", tool, e))?;
            }
            _ => return Err(format!("Tool necunoscut: {}", tool)),
        }

        Ok(())
    }
}

#[tauri::command]
fn set_fullscreen(window: tauri::Window, fullscreen: bool) {
    let _ = window.set_fullscreen(fullscreen);
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct TraySettings {
    pub close_to_tray: bool,
    pub start_in_background: bool,
}

impl Default for TraySettings {
    fn default() -> Self {
        Self {
            close_to_tray: true,
            start_in_background: false,
        }
    }
}

pub struct AppTrayState {
    pub settings: Mutex<TraySettings>,
    /// False dacă tray-ul n-a putut fi creat (ex. lipsește biblioteca appindicator):
    /// atunci nu mai ascundem fereastra la închidere, fiindcă n-ar mai putea fi redeschisă.
    pub tray_available: AtomicBool,
    /// Ultimele intrări "Quick Launch" aplicate; meniul se reconstruiește doar când se schimbă.
    pub last_quick_entries: Mutex<Vec<(String, String)>>,
}

fn get_tray_settings_path() -> PathBuf {
    get_config_dir().join("tray_settings.json")
}

fn load_tray_settings_from_disk() -> TraySettings {
    fs::read_to_string(get_tray_settings_path())
    .ok()
    .and_then(|s| serde_json::from_str(&s).ok())
    .unwrap_or_default()
}

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Primele 6 jocuri instalate, ordonate după timp de joc (descrescător), apoi alfabetic: (id, titlu).
fn tray_quick_launch_entries(games: &[Game]) -> Vec<(String, String)> {
    let mut installed: Vec<&Game> = games
        .iter()
        .filter(|g| {
            let exe = g.exe_path.trim();
            // Jocurile Steam dezinstalate au `steam://install/<id>`: din tray ar porni o instalare
            !g.hidden.unwrap_or(false)
                && !exe.is_empty()
                && !exe.starts_with("steam://install/")
                && g.extra.get("is_installed").and_then(|v| v.as_bool()) != Some(false)
        })
        .collect();

    // Cheia (inclusiv titlul în minuscule) se calculează o singură dată per joc,
    // nu la fiecare comparație din sortare.
    installed.sort_by_cached_key(|g| {
        (
            std::cmp::Reverse(g.playtime_minutes.unwrap_or(0)),
            g.title.to_lowercase(),
        )
    });

    installed
        .into_iter()
        .take(6)
        .map(|g| (g.id.clone(), g.title.clone()))
        .collect()
}

fn build_tray_menu_from_entries(
    app: &AppHandle,
    entries: &[(String, String)],
) -> tauri::Result<Menu<tauri::Wry>> {
    let show_item = MenuItem::with_id(app, "tray_show", "Open NexusDeck", true, None::<&str>)?;

    let quick_submenu = if entries.is_empty() {
        let empty_item = MenuItem::with_id(app, "tray_empty", "No installed games", false, None::<&str>)?;
        Submenu::with_items(app, "Quick Launch", true, &[&empty_item])?
    } else {
        let mut game_items: Vec<MenuItem<tauri::Wry>> = Vec::new();
        for (id, title) in entries {
            let item = MenuItem::with_id(
                app,
                format!("quick_launch:{}", id),
                title,
                true,
                None::<&str>,
            )?;
            game_items.push(item);
        }
        let refs: Vec<&dyn tauri::menu::IsMenuItem<tauri::Wry>> = game_items
        .iter()
        .map(|i| i as &dyn tauri::menu::IsMenuItem<tauri::Wry>)
        .collect();
        Submenu::with_items(app, "Quick Launch", true, &refs)?
    };

    let sep = PredefinedMenuItem::separator(app)?;
    let quit_item = MenuItem::with_id(app, "tray_quit", "Quit NexusDeck", true, None::<&str>)?;

    Menu::with_items(app, &[&show_item, &quick_submenu, &sep, &quit_item])
}

/// Aplică meniul de tray doar dacă intrările s-au schimbat față de ultima aplicare
/// (save_games e apelat des, iar reconstruirea meniului e scumpă).
fn apply_tray_entries(app: &AppHandle, entries: Vec<(String, String)>) {
    let state = app.state::<AppTrayState>();
    {
        let Ok(mut last) = state.last_quick_entries.lock() else {
            return;
        };
        if *last == entries {
            return;
        }
        *last = entries.clone();
    }

    if let Some(tray) = app.tray_by_id("main-tray") {
        if let Ok(menu) = build_tray_menu_from_entries(app, &entries) {
            let _ = tray.set_menu(Some(menu));
        }
    }
}

fn create_tray(app: &AppHandle, games: &[Game]) -> tauri::Result<()> {
    let entries = tray_quick_launch_entries(games);
    let tray_menu = build_tray_menu_from_entries(app, &entries)?;

    let mut tray_builder = TrayIconBuilder::with_id("main-tray")
        .menu(&tray_menu)
        .tooltip("NexusDeck Game Launcher")
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            if id == "tray_show" {
                show_main_window(app);
            } else if id == "tray_quit" {
                app.exit(0);
            } else if let Some(game_id) = id.strip_prefix("quick_launch:") {
                let target_id = game_id.to_string();
                let app_clone = app.clone();
                std::thread::spawn(move || {
                    let state = app_clone.state::<RunningProcesses>();

                    // Același joc nu se pornește a doua oară
                    let already_running = state
                        .0
                        .lock()
                        .map(|running| running.contains_key(&target_id))
                        .unwrap_or(false);
                    if already_running {
                        return;
                    }

                    let Ok(content) = fs::read_to_string(get_games_file_path()) else {
                        return;
                    };
                    let Ok(games) = serde_json::from_str::<Vec<Game>>(&content) else {
                        return;
                    };
                    let Some(game) = games.into_iter().find(|g| g.id == target_id) else {
                        return;
                    };
                    let Ok(game_val) = serde_json::to_value(&game) else {
                        return;
                    };

                    if let Err(e) =
                        launch_game_blocking(tauri_events(&app_clone), game_val, state.0.clone())
                    {
                        eprintln!("Quick launch eșuat: {}", e);
                        // Din tray nu există un invoke() care să primească eroarea:
                        // o trimitem frontend-ului ca eveniment (apare ca toast).
                        let _ = app_clone.emit(
                            "game-launch-failed",
                            GameLaunchFailedPayload {
                                game_id: target_id.clone(),
                                message: e,
                            },
                        );
                    }
                });
            }
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon() {
        tray_builder = tray_builder.icon(icon.clone());
    }

    tray_builder.build(app)?;

    if let Ok(mut last) = app.state::<AppTrayState>().last_quick_entries.lock() {
        *last = entries;
    }
    Ok(())
}

#[tauri::command]
fn get_tray_settings(state: State<'_, AppTrayState>) -> Result<TraySettings, String> {
    let guard = state.settings.lock().map_err(|e| e.to_string())?;
    Ok(guard.clone())
}

#[tauri::command]
fn update_tray_settings(
    state: State<'_, AppTrayState>,
    close_to_tray: bool,
    start_in_background: bool,
) -> Result<(), String> {
    let new_settings = TraySettings {
        close_to_tray,
        start_in_background,
    };
    if let Ok(mut guard) = state.settings.lock() {
        *guard = new_settings.clone();
    }
    let json = serde_json::to_string_pretty(&new_settings).map_err(|e| e.to_string())?;
    fs::write(get_tray_settings_path(), json).map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn refresh_tray_menu(app: AppHandle, games: Vec<Game>) -> Result<(), String> {
    apply_tray_entries(&app, tray_quick_launch_entries(&games));
    Ok(())
}

// -----------------------------------------------------------------------------
// MAIN ENTRY
// -----------------------------------------------------------------------------
fn main() {
    let sys = System::new_with_specifics(
        RefreshKind::new()
        .with_cpu(CpuRefreshKind::new().with_cpu_usage())
        .with_memory(MemoryRefreshKind::new().with_ram()),
    );

    let client = reqwest::Client::builder()
    .user_agent(&format!("NexusDeck/{} (Linux Game Launcher)", env!("CARGO_PKG_VERSION")))
    .timeout(std::time::Duration::from_secs(10))
    .build()
    .unwrap_or_default();

    let initial_tray_settings = load_tray_settings_from_disk();

    tauri::Builder::default()
    .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
        // O scurtătură (desktop / Steam) pornită cât NexusDeck rulează deja: lansăm doar jocul
        match shortcuts::launch_id_from_args(args) {
            Some(id) => {
                let _ = app.emit("launch-game-request", id);
            }
            None => show_main_window(app),
        }
    }))
    .manage(PendingLaunch(Mutex::new(shortcuts::launch_id_from_args(std::env::args()))))
    .manage(AppSystemStats {
        sys: Mutex::new(sys),
    })
    .manage(AppHttpClient { client })
    .manage(RunningProcesses(Arc::new(Mutex::new(HashMap::new()))))
    .manage(DownloadState {
        active_pid: Arc::new(Mutex::new(None)),
            is_paused: Arc::new(Mutex::new(false)),
            install_running: Arc::new(AtomicBool::new(false)),
            stop_requested: Arc::new(AtomicBool::new(false)),
            active_game_subdir: Arc::new(Mutex::new(None)),
    })
    .manage(AppTrayState {
        settings: Mutex::new(initial_tray_settings.clone()),
        tray_available: AtomicBool::new(true),
        last_quick_entries: Mutex::new(Vec::new()),
    })
    .plugin(tauri_plugin_dialog::init())
    .plugin(tauri_plugin_opener::init())
    .plugin(tauri_plugin_updater::Builder::new().build())
    .plugin(tauri_plugin_process::init())
    .setup(move |app| {
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.set_min_size(Some(Size::Logical(LogicalSize {
                width: 1380.0,
                height: 800.0,
            })));

            let start_hidden = initial_tray_settings.start_in_background
            || std::env::args().any(|a| a == "--minimized" || a == "--background");
            if start_hidden {
                let _ = window.hide();
            }
        }

        let saved_games: Vec<Game> = fs::read_to_string(get_games_file_path())
        .ok()
        .and_then(|c| serde_json::from_str(&c).ok())
        .unwrap_or_default();

        // Tray-ul e opțional: dacă nu se poate crea (de ex. lipsește appindicator), aplicația
        // pornește oricum, iar fereastra nu mai e ascunsă la închidere.
        let tray_created = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            create_tray(app.handle(), &saved_games)
        })) {
            Ok(Ok(())) => true,
            Ok(Err(e)) => {
                eprintln!("Tray indisponibil: {}", e);
                false
            }
            Err(_) => {
                eprintln!("Tray indisponibil: inițializarea a eșuat (lipsește biblioteca appindicator?).");
                false
            }
        };

        if !tray_created {
            app.state::<AppTrayState>()
                .tray_available
                .store(false, Ordering::Relaxed);
            // Fereastra a putut fi ascunsă mai sus (start în fundal): o arătăm, altfel n-ar mai exista cale de acces
            show_main_window(app.handle());
        }

        Ok(())
    })
    .on_window_event(|window, event| {
        if window.label() == "main" {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let tray_state = window.app_handle().state::<AppTrayState>();
                let keep_running = tray_state.tray_available.load(Ordering::Relaxed)
                    && tray_state
                        .settings
                        .lock()
                        .map(|s| s.close_to_tray)
                        .unwrap_or(true);

                if keep_running {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        }
    })
    .invoke_handler(tauri::generate_handler![
        get_system_stats,
        get_available_runners,
        scan_external_launchers,
        get_steam_play_history,
        kill_game_process,
        save_games,
        load_saved_games,
        select_file_dialog,
        select_folder_dialog,
        launch_game,
        uninstall_game_files,
        search_cover_art,
        run_game_installer,
        open_game_folder,
        run_exe_in_prefix,
        run_wine_tool,
        set_fullscreen,
        get_steam_app_title,
        login_epic_games,
        sync_epic_games,
        gog_status,
        login_gog,
        sync_gog_games,
        logout_gog,
        install_gog_game,
        cancel_gog_install,
        gog_installer_versions,
        uninstall_gog_game,
        check_legendary_status,
        install_epic_game,
        get_epic_game_disk_info,
        pause_epic_install,
        cancel_epic_install,
        check_steam_install_status,
        uninstall_epic_game,
        resolve_steam_app_id,
        get_protondb_tier,
        get_game_info,
        play_ui_sound,
        fetch_protondb_ratings,
        resolve_steam_titles,
        open_external_url,
        get_tray_settings,
        update_tray_settings,
        refresh_tray_menu,
        fetch_available_runners,
        install_runner_release,
        delete_custom_runner,
        get_bp_device_status,
        export_game_profile,
        import_game_profile,
        check_system_dependencies,
        install_system_dependencies,
        backup::create_game_backup,
        backup::auto_backup_before_launch,
        get_system_info,
        set_download_speed_limit,
        take_pending_launch,
        create_game_shortcut,
        add_game_to_steam,
        get_disk_report,
        delete_cleanup_item,
        get_emulation_overview,
        save_emulation_config,
        scan_roms,
        install_emulator,
        create_rom_folders,
        open_rom_folder,
        get_launch_log,
        select_emulator_executable,
        set_main_window_minimized,
        check_epic_updates,
        set_high_refresh_rate,
        open_launch_log,
        import_bios,
        install_retroarch_core,
        backup::list_game_backups,
        backup::restore_game_backup,
        backup::delete_game_backup,
        backup::get_backup_folder,
        backup::set_backup_folder,
        appdata::export_app_data,
        appdata::pick_app_data_import,
        appdata::apply_app_data_import,
        backup::detect_game_save_path,
        quick_settings::get_quick_system_settings,
        quick_settings::set_system_volume,
        quick_settings::toggle_system_mute,
        quick_settings::set_screen_brightness,
        quick_settings::toggle_wifi,
        quick_settings::toggle_bluetooth,
        quick_settings::system_power_action,
    ])
    .run(tauri::generate_context!())
    .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsafe_delete_targets_are_refused() {
        let home = dirs::home_dir().unwrap();
        for p in ["/", "/home", "/mnt/disk", "/run/media/u/disk"] {
            assert!(is_unsafe_delete_target(Path::new(p)), "{}", p);
        }
        assert!(is_unsafe_delete_target(&home));
        assert!(is_unsafe_delete_target(&home.join("Games")));
        assert!(is_unsafe_delete_target(&home.join("Downloads")));
        assert!(is_unsafe_delete_target(&home.join("Games/Prefixes")));
        assert!(is_unsafe_delete_target(&home.join(".local/share/Steam/steamapps/common")));
        assert!(!is_unsafe_delete_target(&home.join("Games/Prefixes/Epic/Fortnite")));
        assert!(!is_unsafe_delete_target(&home.join(".local/share/Steam/steamapps/common/Portal 2")));
        assert!(!is_unsafe_delete_target(Path::new("/mnt/disk/Games/Witcher3")));
    }

    #[test]
    fn game_tolerates_missing_and_unknown_fields() {
        let g: Game = serde_json::from_str(r#"{"id":"x","title":"T","is_installed":false}"#).unwrap();
        assert_eq!(g.id, "x");
        assert!(!g.use_gamemode);
        let out = serde_json::to_value(&g).unwrap();
        assert_eq!(out["is_installed"], serde_json::json!(false));
    }

}
