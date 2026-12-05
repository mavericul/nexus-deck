//! Instalarea jocurilor Epic prin legendary: progres, pauză, anulare (cu curățarea fișierelor
//! parțiale), dezinstalare, spațiul necesar pe disc.

use serde::Serialize;
use std::fs;
use std::io::{BufRead, BufReader};
#[cfg(not(target_os = "windows"))]
use std::path::Path;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::epic::{get_legendary_config_dir, sync_session_to_legendary};
use crate::epic_store::detect_local_epic_installs;
use crate::events::Events;
use crate::fsutil::{available_disk_bytes, remove_dir_if_safe};
#[cfg(not(target_os = "windows"))]
use crate::fsutil::prefix_base_dir;
use crate::launch::resolve_tilde;
#[cfg(not(target_os = "windows"))]
use crate::launch::{install_egl_stub, is_rockstar_epic_game};
#[cfg(not(target_os = "windows"))]
use crate::runners::collect_available_runners;

#[derive(Default)]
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
pub struct EpicInstallProgress {
    pub status: String, // "starting" | "downloading" | "paused" | "completed" | "error" | "cancelled"
    pub app_name: String,
    pub title: String,
    pub percent: f32,
    pub speed: String,
    pub eta: String,
    pub message: String,
    pub exe_path: Option<String>,
    pub wine_prefix: Option<String>,
    pub runner_path: Option<String>,
}

#[derive(Serialize)]
pub struct EpicDiskSpaceInfo {
    pub required_bytes: u64,
    pub available_bytes: u64,
    pub has_enough_space: bool,
}

#[derive(Serialize)]
pub struct LegendaryStatus {
    pub installed: bool,
    pub default_dir: String,
        pub version: String,
}

/// Dacă legendary e instalat (și ce versiune). Pornește un interpretor Python: sute de ms.
pub fn legendary_status() -> LegendaryStatus {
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

/// Cât ocupă jocul (după `legendary info`) și cât spațiu e liber în folderul ales
pub async fn disk_info(app_name: String, install_dir: String) -> Result<EpicDiskSpaceInfo, String> {
    let clean_app_name = app_name.trim_start_matches("epic_").to_string();
    // Interogarea mount-urilor (statvfs) poate agăța pe un mount de rețea căzut:
    // o pornim în pool-ul blocant, în paralel cu `legendary info`.
    let disk_task = tokio::task::spawn_blocking(move || available_disk_bytes(&install_dir));

    let required_bytes = tokio::task::spawn_blocking(move || {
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

pub fn cleanup_epic_partial_files(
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

/// Pornește `legendary install` pe un thread separat. Progresul: evenimentul `epic-install-progress`
/// (starting / downloading / paused / cancelled / completed / error). La final pregătește și
/// prefixul Wine/Proton și alege runner-ul.
pub fn install(
    events: Events,
    state: &DownloadState,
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
        let _ = events.emit(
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
                           let _ = events.emit(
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
                    let _ = events.emit(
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
            let _ = events.emit(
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

            let _ = events.emit(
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

                        let _ = events.emit(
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
                                            let _ = events.emit(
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

                    let _ = events.emit(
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
                    let _ = events.emit(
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

                let _ = events.emit(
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

pub fn terminate_download_pid(pid: u32) {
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

/// Pauză: oprește legendary; o nouă instalare a aceluiași joc continuă de unde a rămas
pub fn pause(state: &DownloadState) -> Result<(), String> {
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

/// Anulare: oprește legendary și șterge fișierele parțiale
pub async fn cancel(
    state: &DownloadState,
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
    tokio::task::spawn_blocking(move || {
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
/// Dezinstalare: `legendary uninstall` și ce a mai rămas din folderul jocului
pub fn uninstall_blocking(app_name: String, exe_path: String) -> Result<(), String> {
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
