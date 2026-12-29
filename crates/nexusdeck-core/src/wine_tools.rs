//! Unelte Wine/Proton: instalatoare, .exe în prefix, winecfg/winetricks, folderul jocului.

use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::launch::{command_exists, resolve_tilde};
use crate::fsutil::prefix_base_dir;

#[derive(Serialize)]
pub struct InstallResult {
    pub success: bool,
    pub detected_exe: Option<String>,
    pub wine_prefix: String,
    pub message: String,
}

/// Pornește un proces pe care nu-l mai urmărim și îl „culege" (wait) pe un thread separat.
/// Un `Child` abandonat fără wait() rămâne proces zombie după ce se închide, până la ieșirea din aplicație.
/// Pornește o unealtă și așteaptă puțin: dacă iese imediat cu eroare, întoarce ultimele rânduri
/// din stderr (altfel nu se vedea nimic). Altfel o lasă să ruleze și o culege în fundal.
pub fn spawn_checked(cmd: &mut Command) -> Result<(), String> {
    use std::io::Read;
    use std::process::Stdio;
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let mut stderr = child.stderr.take();
    // stderr citit într-un fir, ca procesul să nu se blocheze cu buffer-ul plin
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        let mut buf = String::new();
        if let Some(e) = stderr.as_mut() {
            let _ = e.read_to_string(&mut buf);
        }
        let _ = tx.send(buf);
    });
    for _ in 0..30 {
        match child.try_wait() {
            Ok(Some(status)) if !status.success() => {
                let err = rx.recv_timeout(std::time::Duration::from_secs(1)).unwrap_or_default();
                let tail: Vec<&str> = err.lines().filter(|l| !l.trim().is_empty() && !l.contains("fixme:")).collect();
                let tail = tail[tail.len().saturating_sub(2)..].join(" · ");
                #[cfg(unix)]
                let code = {
                    use std::os::unix::process::ExitStatusExt;
                    status.code().map(|c| format!("exit {c}")).or_else(|| status.signal().map(|s| format!("signal {s}"))).unwrap_or_default()
                };
                #[cfg(not(unix))]
                let code = format!("exit {}", status.code().unwrap_or(-1));
                return Err(if tail.is_empty() { code } else { format!("{tail} ({code})") });
            }
            Ok(Some(_)) => return Ok(()),
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(100)),
            Err(e) => return Err(e.to_string()),
        }
    }
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

pub fn spawn_and_reap(cmd: &mut Command) -> std::io::Result<()> {
    let mut child = cmd.spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Prefixul în care se instalează un joc nou: `<prefixe>/<titlu cu caractere sigure>`
pub fn installer_prefix(game_title: &str, prefix_base: Option<&str>) -> PathBuf {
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
    prefix_base_dir(prefix_base).join(&sanitized_title)
}

/// Wine-ul cu care rulează instalatoarele: Proton nu se poate porni direct pe un .exe, așa că
/// pentru el se folosește Wine-ul sistemului
pub fn installer_runner(runner_path: &str) -> String {
    if runner_path.is_empty() || runner_path.contains("Proton") || runner_path.contains("compatibilitytools") {
        "/usr/bin/wine".to_string()
    } else {
        runner_path.to_string()
    }
}

fn wineserver_for(runner: &str) -> PathBuf {
    let candidate = Path::new(runner).parent().map(|p| p.join("wineserver"));
    match candidate {
        Some(c) if c.exists() => c,
        _ => PathBuf::from("wineserver"),
    }
}

/// Oprește tot ce rulează în prefix (instalatorul și procesele pornite de el)
pub fn kill_prefix(runner_path: &str, prefix: &str) {
    let runner = installer_runner(runner_path);
    let _ = Command::new(wineserver_for(&runner)).arg("-k").env("WINEPREFIX", prefix).status();
}

pub async fn run_game_installer(
    installer_path: String,
    game_title: String,
    runner_path: String,
    prefix_base: Option<String>,
) -> Result<InstallResult, String> {
    run_game_installer_logged(installer_path, game_title, runner_path, prefix_base, Vec::new(), None).await
}

/// Rulează instalatorul cu argumentele date (ex. `-DXInstalled`). Cu `log`, tot ce scriu
/// instalatorul și Wine pe stdout / stderr ajunge în fișier, ca jurnalul de instalare din Lutris.
pub async fn run_game_installer_logged(
    installer_path: String,
    game_title: String,
    runner_path: String,
    prefix_base: Option<String>,
    args: Vec<String>,
    log: Option<PathBuf>,
) -> Result<InstallResult, String> {
    tokio::task::spawn_blocking(move || {
        use std::io::Write;
        let prefix_dir = installer_prefix(&game_title, prefix_base.as_deref());

        if let Err(e) = fs::create_dir_all(&prefix_dir) {
            return Err(format!("Eroare la crearea directorului prefix: {}", e));
        }

        let prefix_str = prefix_dir.to_string_lossy().to_string();
        let runner = installer_runner(&runner_path);

        let installer_file = PathBuf::from(&installer_path);
        let mut cmd = Command::new(&runner);
        cmd.env("WINEPREFIX", &prefix_str);

        if let Some(parent) = installer_file.parent() {
            cmd.current_dir(parent);
        }

        cmd.arg(&installer_path);
        cmd.args(&args);

        // Jurnalul: antetul, apoi ieșirea procesului (stdout și stderr în același fișier)
        let mut log_file = log.as_ref().and_then(|p| {
            if let Some(dir) = p.parent() {
                let _ = fs::create_dir_all(dir);
            }
            fs::File::create(p).ok()
        });
        if let Some(f) = log_file.as_mut() {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            let quoted: Vec<String> = std::iter::once(installer_path.clone())
                .chain(args.iter().cloned())
                .map(|a| if a.contains(' ') { format!("\"{a}\"") } else { a })
                .collect();
            let _ = writeln!(f, "# NexusDeck · {}", game_title);
            let _ = writeln!(f, "# {}", crate::launch_log::format_utc(now));
            let _ = writeln!(f, "# Prefix: {}", prefix_str);
            let _ = writeln!(f, "$ WINEPREFIX=\"{}\" {} {}\n", prefix_str, runner, quoted.join(" "));
            let _ = f.flush();
            if let (Ok(a), Ok(b)) = (f.try_clone(), f.try_clone()) {
                cmd.stdout(std::process::Stdio::from(a)).stderr(std::process::Stdio::from(b));
            }
        }
        cmd.stdin(std::process::Stdio::null());

        let status = match cmd.status() {
            Ok(st) => st,
            Err(e) => {
                if let Some(f) = log_file.as_mut() {
                    let _ = writeln!(f, "\n# Eroare la rularea installer-ului: {}", e);
                }
                return Err(format!("Eroare la rularea installer-ului: {}", e));
            }
        };

        let _ = Command::new(wineserver_for(&runner))
        .arg("-w")
        .env("WINEPREFIX", &prefix_str)
        .status();

        let drive_c = prefix_dir.join("drive_c");
        let detected = scan_for_game_exe(&drive_c);

        if let Some(f) = log_file.as_mut() {
            let code = status.code().map(|c| c.to_string()).unwrap_or_else(|| "-".into());
            let _ = writeln!(f, "\n# exit {}", code);
            match &detected {
                Some(p) => { let _ = writeln!(f, "# exe: {}", p.display()); }
                None => { let _ = writeln!(f, "# exe: -"); }
            }
        }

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

pub fn scan_for_game_exe(drive_c: &Path) -> Option<PathBuf> {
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

pub fn walk_find_exes(dir: &Path, candidates: &mut Vec<PathBuf>) {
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

pub fn open_game_folder(exe_path: String, wine_prefix: Option<String>, title: Option<String>) -> Result<(), String> {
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

pub fn run_exe_in_prefix(exe_path: String, wine_prefix: Option<String>, runner_path: Option<String>) -> Result<(), String> {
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

pub fn run_wine_tool(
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
        if crate::runners::foreign_arch(&resolved_runner) {
            return Err(format!(
                "Runner-ul jocului e construit pentru alt procesor ({}). Instalează versiunea pentru {} din Runner Manager și alege-o în setările jocului.",
                resolved_runner, std::env::consts::ARCH
            ));
        }
        let is_proton = resolved_runner.contains("compatibilitytools.d")
        || resolved_runner.contains("steamapps/common/Proton")
        || resolved_runner.contains(".nexusdeck/runners");

        // Orice runner Proton (<root>/files/bin/wine cu <root>/proton), oriunde ar fi instalat
        let proton_script = Path::new(&resolved_runner).ancestors().nth(3).map(|root| root.join("proton")).filter(|p| p.is_file());
        let is_proton = is_proton || proton_script.is_some();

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
                if let Some(ref p_script) = proton_script {
                    // Proton: `runinprefix` pornește unealta direct în prefix (fără steam.exe);
                    // binarul files/bin/wine nu se poate rula singur (Exec format error)
                    let proton = |verb: &str| {
                        let mut c = Command::new(p_script);
                        c.args([verb, tool.as_str()])
                        .env("STEAM_COMPAT_DATA_PATH", &resolved_prefix)
                        .env("STEAM_COMPAT_CLIENT_INSTALL_PATH", &steam_root);
                        c
                    };
                    if let Err(first) = spawn_checked(&mut proton("runinprefix")) {
                        spawn_checked(&mut proton("run")).map_err(|e| format!("{}: {} / {}", tool, first, e))?;
                    }
                } else {
                    let mut cmd = Command::new(&wine_bin);
                    cmd.arg(tool.as_str()).env("WINEPREFIX", &effective_wineprefix);
                    spawn_checked(&mut cmd).map_err(|e| format!("{}: {}", tool, e))?;
                }
            }
            _ => return Err(format!("Tool necunoscut: {}", tool)),
        }

        Ok(())
    }
}

/// Componentele uzuale oferite în setările jocului (verbe winetricks)
pub const COMMON_VERBS: [&str; 12] = [
    "vcrun2022", "vcrun2013", "vcrun2010", "vcrun2008", "dotnet48", "dotnetdesktop6",
    "d3dcompiler_47", "d3dx9", "corefonts", "xact", "physx", "xna40",
];

/// Prefixul efectiv (Proton: <prefix>/pfx) și dacă e un prefix Proton
fn effective_prefix(prefix: &str) -> (String, String) {
    let resolved = resolve_tilde(prefix.trim());
    let pfx = Path::new(&resolved).join("pfx");
    let eff = if pfx.exists() { pfx.to_string_lossy().into_owned() } else { resolved.clone() };
    (resolved, eff)
}

/// Verbele instalate deja în prefix (winetricks le trece în winetricks.log, câte unul pe rând)
pub fn winetricks_installed(prefix: &str) -> Vec<String> {
    if prefix.trim().is_empty() {
        return Vec::new();
    }
    let (_, eff) = effective_prefix(prefix);
    fs::read_to_string(Path::new(&eff).join("winetricks.log"))
        .map(|s| s.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty() && !l.starts_with('#')).collect())
        .unwrap_or_default()
}

/// Un verb winetricks valid: litere mici, cifre, „_”, „-”, „.” și „=” (ex.: „win10”, „renderer=vulkan”)
pub fn valid_verb(v: &str) -> bool {
    !v.is_empty() && v.len() <= 64 && !v.starts_with('-') && v.chars().all(|c| c.is_ascii_alphanumeric() || "_-.=".contains(c))
}

/// Instalează verbele în prefixul jocului, fără ferestre (winetricks -q), și așteaptă să termine.
/// Ieșirea merge în `log`. Eroarea: ultimele rânduri ale ieșirii.
pub fn winetricks_install(verbs: &[String], wine_prefix: &str, runner_path: &str, log: &Path) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let _ = (verbs, wine_prefix, runner_path, log);
        return Err("Winetricks este disponibil doar pe Linux.".to_string());
    }
    #[cfg(not(target_os = "windows"))]
    {
        if !command_exists("winetricks") {
            return Err("Utilitarul 'winetricks' nu este instalat pe sistem.".to_string());
        }
        if wine_prefix.trim().is_empty() {
            return Err("Jocul nu are un Wine/Proton Prefix configurat.".to_string());
        }
        if verbs.is_empty() || !verbs.iter().all(|v| valid_verb(v)) {
            return Err(format!("Componentă necunoscută: {}", verbs.join(" ")));
        }
        let (resolved, eff) = effective_prefix(wine_prefix);
        let _ = fs::create_dir_all(&eff);
        let runner = resolve_tilde(runner_path.trim());
        let mut cmd = Command::new("winetricks");
        cmd.env("WINEPREFIX", &eff).arg("-q").args(verbs);
        // Wine-ul runner-ului ales (GE-Proton: files/bin/wine), cu wineserver-ul de lângă el
        if !runner.is_empty() && runner != "native" && runner != "wine" && command_exists(&runner) {
            cmd.env("WINE", &runner);
            if let Some(ws) = Path::new(&runner).parent().map(|d| d.join("wineserver")).filter(|p| p.exists()) {
                cmd.env("WINESERVER", ws);
            }
        }
        if Path::new(&resolved).join("pfx").exists() {
            let home = std::env::var("HOME").unwrap_or_default();
            cmd.env("STEAM_COMPAT_DATA_PATH", &resolved).env("STEAM_COMPAT_CLIENT_INSTALL_PATH", format!("{home}/.local/share/Steam"));
        }
        let out = cmd.stdin(std::process::Stdio::null()).output().map_err(|e| format!("Nu s-a putut porni Winetricks: {}", e))?;
        let text = format!("$ winetricks -q {}\n{}{}", verbs.join(" "), String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        if let Some(dir) = log.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let _ = fs::write(log, &text);
        if out.status.success() {
            return Ok(());
        }
        let tail: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).rev().take(2).collect();
        Err(tail.into_iter().rev().collect::<Vec<_>>().join(" · "))
    }
}

#[cfg(test)]
mod winetricks_tests {
    use super::*;

    #[test]
    fn verbs_are_checked() {
        assert!(valid_verb("vcrun2022") && valid_verb("d3dcompiler_47") && valid_verb("renderer=vulkan"));
        assert!(!valid_verb("--force") && !valid_verb("a;rm") && !valid_verb("") && !valid_verb("a b"));
    }

    #[test]
    fn installed_from_log() {
        let dir = std::env::temp_dir().join(format!("nd-wt-{}", std::process::id()));
        fs::create_dir_all(dir.join("pfx")).unwrap();
        fs::write(dir.join("pfx/winetricks.log"), "vcrun2022\n\ncorefonts\n").unwrap();
        assert_eq!(winetricks_installed(&dir.to_string_lossy()), vec!["vcrun2022", "corefonts"]);
        let _ = fs::remove_dir_all(&dir);
    }
}
