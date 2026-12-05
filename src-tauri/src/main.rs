// Prevents additional console window on Windows in release
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use sysinfo::{CpuRefreshKind, MemoryRefreshKind, RefreshKind, System};
use tauri::{
    menu::{Menu, MenuItem, PredefinedMenuItem, Submenu},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, LogicalSize, Manager, Size, State, WindowEvent,
};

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
use nexusdeck_core::epic_install::{self, DownloadState};
use nexusdeck_core::epic_store::{self, EpicSyncResult};
use nexusdeck_core::fsutil::{self, prefix_base_dir};
use nexusdeck_core::profile;
use nexusdeck_core::runner_install;
use nexusdeck_core::epic::sync_session_to_legendary;
use nexusdeck_core::events::Events;
use nexusdeck_core::launch::{
    command_exists, kill_game_process_blocking, launch_game_blocking, resolve_tilde, GameLaunchFailedPayload,
};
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
    product_id: String,
    game_title: String,
    install_dir: Option<String>,
    prefix_base: Option<String>,
    // Actualizare: folderul jocului instalat și prefixul / runner-ul lui
    update_path: Option<String>,
    wine_prefix: Option<String>,
    runner_path: Option<String>,
) -> Result<gog::GogGame, String> {
    let params = gog::InstallParams {
        product_id,
        game_title,
        install_dir,
        prefix_base,
        update_path,
        wine_prefix,
        runner_path,
    };
    gog::install_game(&tauri_events(&app_handle), params).await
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
    tauri::async_runtime::spawn_blocking(move || gog::uninstall_blocking(install_path, wine_prefix))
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
    // remove_dir_all poate dura mult (jocuri de zeci de GB): nu pe thread-ul principal
    tauri::async_runtime::spawn_blocking(move || fsutil::uninstall_game_files_blocking(exe_path, wine_prefix))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn fetch_available_runners() -> Result<Vec<runner_install::AvailableRunnerRelease>, String> {
    runner_install::fetch_available().await
}

#[tauri::command]
async fn install_runner_release(
    app: AppHandle,
    tag_name: String,
    download_url: String,
    asset_name: String,
) -> Result<String, String> {
    runner_install::install_release(&tauri_events(&app), tag_name, download_url, asset_name).await
}

#[tauri::command]
async fn delete_custom_runner(runner_path: String) -> Result<(), String> {
    // remove_dir_all pe un runner de ~1 GB nu are ce căuta pe thread-ul principal
    tauri::async_runtime::spawn_blocking(move || runner_install::delete_custom_blocking(runner_path))
        .await
        .map_err(|e| e.to_string())?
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

// -----------------------------------------------------------------------------
// EPIC GAMES (logica e în nexusdeck-core: epic_store, epic_install)
// -----------------------------------------------------------------------------

#[tauri::command]
async fn login_epic_games(auth_code: String) -> Result<EpicSyncResult, String> {
    epic_store::login(auth_code).await
}

#[tauri::command]
async fn sync_epic_games() -> Result<EpicSyncResult, String> {
    epic_store::sync().await
}

#[tauri::command]
async fn check_legendary_status() -> epic_install::LegendaryStatus {
    // `legendary --version` pornește un interpretor Python (sute de ms)
    tauri::async_runtime::spawn_blocking(epic_install::legendary_status)
        .await
        .unwrap_or_else(|_| epic_install::LegendaryStatus {
            installed: false,
            default_dir: String::new(),
            version: String::new(),
        })
}

#[tauri::command]
async fn check_steam_install_status(app_id: String) -> nexusdeck_core::steam::SteamInstallStatus {
    // Apelat periodic din JS: citește fișiere, deci nu pe thread-ul principal
    tauri::async_runtime::spawn_blocking(move || nexusdeck_core::steam::install_status(app_id))
        .await
        .unwrap_or_else(|_| nexusdeck_core::steam::SteamInstallStatus {
            state: "not_found".into(),
            percent: 0.0,
        })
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

#[tauri::command]
async fn export_game_profile(
    app: AppHandle,
    game: Game,
    runner_name: Option<String>,
) -> Result<bool, String> {
    use tauri_plugin_dialog::DialogExt;

    let default_name = profile::default_file_name(&game.title);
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
    profile::export(game, runner_name, env!("CARGO_PKG_VERSION"), &dest_path)?;
    Ok(true)
}

#[tauri::command]
async fn import_game_profile(app: AppHandle) -> Result<Option<profile::ExportedGameData>, String> {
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
    profile::import(&src_path).map(Some)
}

#[tauri::command]
async fn get_epic_game_disk_info(
    app_name: String,
    install_dir: String,
) -> Result<epic_install::EpicDiskSpaceInfo, String> {
    epic_install::disk_info(app_name, install_dir).await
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
    epic_install::install(
        tauri_events(&app_handle),
        &state,
        app_name,
        game_title,
        install_dir,
        update,
        prefix_base,
    )
}

#[tauri::command]
fn pause_epic_install(state: State<'_, DownloadState>) -> Result<(), String> {
    epic_install::pause(&state)
}

#[tauri::command]
async fn cancel_epic_install(
    state: State<'_, DownloadState>,
    app_name: Option<String>,
    install_dir: Option<String>,
) -> Result<(), String> {
    epic_install::cancel(&state, app_name, install_dir).await
}

#[tauri::command]
async fn uninstall_epic_game(app_name: String, exe_path: String) -> Result<(), String> {
    // `legendary uninstall` (Python) + remove_dir_all: nu pe thread-ul principal
    tauri::async_runtime::spawn_blocking(move || epic_install::uninstall_blocking(app_name, exe_path))
        .await
        .map_err(|e| e.to_string())?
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
    .manage(DownloadState::default())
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
    fn game_tolerates_missing_and_unknown_fields() {
        let g: Game = serde_json::from_str(r#"{"id":"x","title":"T","is_installed":false}"#).unwrap();
        assert_eq!(g.id, "x");
        assert!(!g.use_gamemode);
        let out = serde_json::to_value(&g).unwrap();
        assert_eq!(out["is_installed"], serde_json::json!(false));
    }

}
