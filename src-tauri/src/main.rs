// Prevents additional console window on Windows in release
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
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
use nexusdeck_core::fsutil;
use nexusdeck_core::profile;
use nexusdeck_core::runner_install;
use nexusdeck_core::{covers, device, metadata, sysdeps, wine_tools};
use nexusdeck_core::device::*;
use nexusdeck_core::metadata::*;
use nexusdeck_core::sysdeps::*;
use nexusdeck_core::wine_tools::{spawn_and_reap, InstallResult};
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




#[derive(Serialize, Deserialize, Debug)]
pub struct SystemStats {
    pub cpu_usage: f32,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
}


pub struct AppSystemStats {
    pub sys: Mutex<System>,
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
    if let Some((data, ext)) = fetch_shortcut_image(&nexusdeck_core::http::api_client(), cover_url.as_deref().unwrap_or("")).await {
        if let Some(dir) = dirs::data_dir().map(|d| d.join("nexusdeck").join("icons")) {
            let path = dir.join(format!("{}.{}", game_id, ext));
            if fs::create_dir_all(&dir).is_ok() && fs::write(&path, &data).is_ok() {
                icon = Some(path);
            }
        }
    }
    #[cfg(windows)]
    let _ = &cover_url;
    tauri::async_runtime::spawn_blocking(move || shortcuts::create_desktop_shortcut(&game_id, &title, icon))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn add_game_to_steam(
    game_id: String,
    title: String,
    cover_url: Option<String>,
    banner_url: Option<String>,
) -> Result<usize, String> {
    if !shortcuts::valid_game_id(&game_id) {
        return Err("ID de joc invalid.".into());
    }
    let cover = fetch_shortcut_image(&nexusdeck_core::http::api_client(), cover_url.as_deref().unwrap_or("")).await;
    let hero = match banner_url.as_deref().filter(|b| Some(*b) != cover_url.as_deref()) {
        Some(b) => fetch_shortcut_image(&nexusdeck_core::http::api_client(), b).await,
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
async fn login_gog(code: String) -> Result<GogSyncResult, String> {
    let session = gog::login(&nexusdeck_core::http::api_client(), &code).await?;
    let games = gog::library(&nexusdeck_core::http::api_client()).await?;
    Ok(GogSyncResult { username: session.username, games })
}

#[tauri::command]
async fn sync_gog_games() -> Result<GogSyncResult, String> {
    let games = gog::library(&nexusdeck_core::http::api_client()).await?;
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
    games: Vec<(String, String)>,
) -> Result<HashMap<String, String>, String> {
    gog::installer_versions(&nexusdeck_core::http::api_client(), games).await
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

// -----------------------------------------------------------------------------
// Comenzi a căror logică e în nexusdeck-core (device, metadata, sysdeps, covers, wine_tools)
// -----------------------------------------------------------------------------

#[tauri::command]
async fn get_bp_device_status() -> BpDeviceStatus {
    device::get_bp_device_status().await
}

#[tauri::command]
async fn get_steam_app_title(
    app_id: String,
) -> Result<Option<String>, String> {
    metadata::get_steam_app_title(app_id).await
}

#[tauri::command]
async fn resolve_steam_app_id(
    title: String,
) -> Result<Option<String>, String> {
    metadata::resolve_steam_app_id(title).await
}

#[tauri::command]
async fn get_game_info(
    app_id: Option<String>,
    title: String,
    lang: String,
) -> Result<Option<gameinfo::GameInfo>, String> {
    metadata::get_game_info(app_id, title, lang).await
}

#[tauri::command]
async fn get_protondb_tier(
    app_id: String,
) -> Result<Option<String>, String> {
    metadata::get_protondb_tier(app_id).await
}

#[tauri::command]
async fn fetch_protondb_ratings(
    games: Vec<ProtonDbRatingRequest>,
) -> Result<HashMap<String, ProtonDbRatingResult>, String> {
    metadata::fetch_protondb_ratings(games).await
}

#[tauri::command]
async fn resolve_steam_titles(
    app_ids: Vec<String>,
) -> Result<HashMap<String, SteamTitleInfo>, String> {
    metadata::resolve_steam_titles(app_ids).await
}

#[tauri::command]
async fn check_system_dependencies() -> Result<DependenciesCheckResult, String> {
    sysdeps::check_system_dependencies().await
}

#[tauri::command]
async fn install_system_dependencies(
    pkg_manager: String,
    packages: Vec<String>,
) -> Result<String, String> {
    sysdeps::install_system_dependencies(pkg_manager, packages).await
}

#[tauri::command]
async fn search_cover_art(
    title: String,
) -> Result<Option<String>, String> {
    covers::search_cover_art(title).await
}

#[tauri::command]
async fn run_game_installer(
    installer_path: String,
    game_title: String,
    runner_path: String,
    prefix_base: Option<String>,
) -> Result<InstallResult, String> {
    wine_tools::run_game_installer(installer_path, game_title, runner_path, prefix_base).await
}

#[tauri::command]
fn open_game_folder(exe_path: String, wine_prefix: Option<String>, title: Option<String>) -> Result<(), String> {
    wine_tools::open_game_folder(exe_path, wine_prefix, title)
}

#[tauri::command]
fn run_exe_in_prefix(exe_path: String, wine_prefix: Option<String>, runner_path: Option<String>) -> Result<(), String> {
    wine_tools::run_exe_in_prefix(exe_path, wine_prefix, runner_path)
}

#[tauri::command]
fn run_wine_tool(
    tool: String,
    wine_prefix: Option<String>,
    runner_path: Option<String>,
) -> Result<(), String> {
    wine_tools::run_wine_tool(tool, wine_prefix, runner_path)
}

/// Sunet de navigare din Big Picture (move / tab / select / back). Nu așteaptă redarea.
#[tauri::command]
fn play_ui_sound(kind: String) {
    uisound::play(&kind);
}


// -----------------------------------------------------------------------------
// COMENZI ÎN BATCH: RATING-URI PROTONDB ȘI TITLURI STEAM
// -----------------------------------------------------------------------------

/// Câte cereri de rețea rulează simultan (mai multe = risc de rate limit de la Steam / PCGamingWiki)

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

    nexusdeck_core::http::set_app_version(env!("CARGO_PKG_VERSION"));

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
