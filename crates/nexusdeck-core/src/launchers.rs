//! EA app și Ubisoft Connect prin aplicațiile oficiale: pe Linux NexusDeck instalează aplicația într-un
//! prefix Wine/Proton propriu, tu te conectezi și instalezi jocurile acolo, iar NexusDeck găsește
//! jocurile instalate și le pornește. Pe Windows se citesc direct jocurile instalate de aplicații.

use crate::launch::{command_exists, resolve_tilde};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

pub const STORES: [&str; 2] = ["ea", "ubisoft"];

const UBI_URL: &str = "https://ubistatic3-a.akamaihd.net/orbit/launcher_installer/UbisoftConnectInstaller.exe";
const EA_URL: &str = "https://origin-a.akamaihd.net/EA-Desktop-Client-Download/installer-releases/EAappInstaller.exe";

/// Executabilul aplicației, relativ la drive_c
fn launcher_rel(store: &str) -> &'static [&'static str] {
    match store {
        "ea" => &["Program Files/Electronic Arts/EA Desktop/EA Desktop/EADesktop.exe"],
        _ => &[
            "Program Files (x86)/Ubisoft/Ubisoft Game Launcher/UbisoftConnect.exe",
            "Program Files (x86)/Ubisoft/Ubisoft Game Launcher/upc.exe",
        ],
    }
}

pub fn display_name(store: &str) -> &'static str {
    if store == "ea" { "EA app" } else { "Ubisoft Connect" }
}

/// ID-ul intrării din bibliotecă pentru aplicația însăși
pub fn launcher_id(store: &str) -> String {
    format!("{store}_launcher")
}

/// <prefixe>/Launchers/EA sau /Ubisoft
pub fn prefix_for(store: &str, prefix_base: Option<&str>) -> PathBuf {
    crate::fsutil::prefix_base_dir(prefix_base).join("Launchers").join(if store == "ea" { "EA" } else { "Ubisoft" })
}

/// drive_c al prefixului (Proton îl ține în <prefix>/pfx)
pub fn drive_c(prefix: &Path) -> PathBuf {
    let pfx = prefix.join("pfx/drive_c");
    if pfx.is_dir() { pfx } else { prefix.join("drive_c") }
}

fn system_reg(prefix: &Path) -> PathBuf {
    drive_c(prefix).parent().map(|p| p.join("system.reg")).unwrap_or_default()
}

/// Executabilul aplicației instalate în prefix
pub fn launcher_exe(store: &str, prefix: &Path) -> Option<PathBuf> {
    let c = drive_c(prefix);
    launcher_rel(store).iter().map(|r| c.join(r)).find(|p| p.is_file())
}

/// Cel mai bun runner instalat: GE-Proton, apoi NexusDeck GE, Lutris, primul găsit, altfel Wine din sistem
pub fn best_runner() -> String {
    let runners = crate::runners::collect_available_runners();
    runners
        .iter()
        .find(|r| r.name.starts_with("Proton GE"))
        .or_else(|| runners.iter().find(|r| r.name.starts_with("NexusDeck GE")))
        .or_else(|| runners.iter().find(|r| r.name.starts_with("Lutris")))
        .or_else(|| runners.first())
        .map(|r| r.path.clone())
        .unwrap_or_else(|| "/usr/bin/wine".into())
}

/// Comanda care rulează un .exe în prefix: `proton run` pentru Proton, altfel Wine cu WINEPREFIX
pub fn command_in_prefix(exe: &Path, args: &[&str], prefix: &Path, runner: &str) -> Command {
    let runner = resolve_tilde(runner.trim());
    let proton = Path::new(&runner).ancestors().nth(3).map(|r| r.join("proton")).filter(|p| p.is_file());
    let home = std::env::var("HOME").unwrap_or_default();
    let mut cmd = match proton {
        Some(script) => {
            let mut c = Command::new(script);
            c.arg("run").env("STEAM_COMPAT_DATA_PATH", prefix).env("STEAM_COMPAT_CLIENT_INSTALL_PATH", format!("{home}/.local/share/Steam"));
            c
        }
        None => {
            let wine = if !runner.is_empty() && command_exists(&runner) { runner } else { "wine".to_string() };
            let mut c = Command::new(wine);
            c.env("WINEPREFIX", prefix);
            c
        }
    };
    cmd.arg(exe).args(args);
    if let Some(dir) = exe.parent() {
        cmd.current_dir(dir);
    }
    cmd
}

fn progress(store: &str, status: &str, percent: f64, message: String, result: Option<Value>) -> Value {
    json!({ "store": store, "status": status, "percent": percent, "message": message, "result": result })
}

/// Descarcă instalatorul oficial și îl rulează în prefix. Instalatorul EA are fereastra lui, cel
/// Ubisoft rulează silențios. Progresul vine pe `launcher-install-progress`.
pub fn install_launcher(events: &crate::events::Events, store: &str, prefix_base: Option<&str>) -> Result<Value, String> {
    let ev = events.clone();
    let st = store.to_string();
    let emit = move |v: Value| {
        let _ = ev.emit("launcher-install-progress", v);
    };
    let res = install_inner(store, prefix_base, &emit);
    match &res {
        Ok(v) => emit(progress(&st, "completed", 100.0, String::new(), Some(v.clone()))),
        Err(e) => emit(progress(&st, "error", 0.0, e.clone(), None)),
    }
    res
}

fn install_inner(store: &str, prefix_base: Option<&str>, emit: &dyn Fn(Value)) -> Result<Value, String> {
    if cfg!(windows) {
        return Err("Pe Windows instalează aplicația de pe site-ul oficial; NexusDeck îi găsește apoi jocurile.".into());
    }
    let prefix = prefix_for(store, prefix_base);
    std::fs::create_dir_all(&prefix).map_err(|e| format!("{}: {}", prefix.display(), e))?;
    let runner = best_runner();
    if launcher_exe(store, &prefix).is_none() {
        let url = if store == "ea" { EA_URL } else { UBI_URL };
        let file = prefix.join(url.rsplit('/').next().unwrap_or("setup.exe"));
        emit(progress(store, "downloading", 0.0, String::new(), None));
        crate::events::block_on(download(url, &file, |pct| emit(progress(store, "downloading", pct, String::new(), None))))?;
        emit(progress(store, "installing", 99.0, String::new(), None));
        let args: &[&str] = if store == "ea" { &[] } else { &["/S"] };
        let status = command_in_prefix(&file, args, &prefix, &runner).status().map_err(|e| format!("Instalatorul nu a putut fi pornit: {}", e))?;
        let _ = std::fs::remove_file(&file);
        if launcher_exe(store, &prefix).is_none() {
            return Err(format!("Instalarea {} nu s-a încheiat ({status}). Încearcă din nou.", display_name(store)));
        }
    }
    let exe = launcher_exe(store, &prefix).unwrap_or_default();
    Ok(json!({ "exe_path": exe, "wine_prefix": prefix, "runner_path": runner }))
}

async fn download(url: &str, dest: &Path, on_pct: impl Fn(f64)) -> Result<(), String> {
    use std::io::Write;
    let mut resp = crate::http::client().get(url).send().await.map_err(|e| format!("Descărcare întreruptă: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!("Descărcare eșuată (HTTP {}).", resp.status().as_u16()));
    }
    let total = resp.content_length().unwrap_or(0);
    let mut out = std::fs::File::create(dest).map_err(|e| format!("Eroare la scrierea pe disc: {}", e))?;
    let (mut done, mut last) = (0u64, std::time::Instant::now());
    while let Some(chunk) = resp.chunk().await.map_err(|e| format!("Descărcare întreruptă: {}", e))? {
        out.write_all(&chunk).map_err(|e| format!("Eroare la scrierea pe disc: {}", e))?;
        done += chunk.len() as u64;
        if total > 0 && last.elapsed().as_millis() > 400 {
            last = std::time::Instant::now();
            on_pct((done as f64 / total as f64 * 100.0).min(98.0));
        }
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq)]
pub struct LauncherGame {
    pub id: String,
    pub title: String,
    pub install_dir: String,
    /// Executabilul pornit (la Ubisoft aplicația, cu argumentul uplay://)
    pub exe_path: String,
    pub launch_args: Option<String>,
}

/// Ubisoft: cheile Launcher\Installs\<id> din system.reg (cu InstallDir)
pub fn parse_ubisoft_reg(reg: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut current: Option<String> = None;
    for line in reg.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            let key = l.trim_start_matches('[').split(']').next().unwrap_or("").replace("\\\\", "\\").to_lowercase();
            current = key.strip_prefix("software\\wow6432node\\ubisoft\\launcher\\installs\\").or_else(|| key.strip_prefix("software\\ubisoft\\launcher\\installs\\")).filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_digit())).map(str::to_string);
        } else if let Some(id) = &current {
            if let Some(v) = l.strip_prefix("\"InstallDir\"=\"").and_then(|v| v.strip_suffix('"')) {
                let dir = v.replace("\\\\", "\\").replace('\\', "/");
                if !out.iter().any(|(i, _)| i == id) {
                    out.push((id.clone(), dir.trim_end_matches('/').to_string()));
                }
            }
        }
    }
    out
}

/// C:/... (din registru) → calea din prefix
fn win_to_prefix(prefix: &Path, win: &str) -> PathBuf {
    let rest = win.get(2..).unwrap_or("").trim_start_matches(['/', '\\']);
    drive_c(prefix).join(rest.replace('\\', "/"))
}

fn folder_title(dir: &str) -> String {
    dir.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(dir).to_string()
}

/// EA: titlul din __Installer/installerdata.xml (engleză întâi)
pub fn parse_ea_title(xml: &str) -> Option<String> {
    let mut first: Option<String> = None;
    for part in xml.split("<gameTitle").skip(1) {
        let (attrs, rest) = part.split_once('>')?;
        let title = rest.split("</gameTitle>").next().unwrap_or("").trim().replace("&amp;", "&");
        if title.is_empty() {
            continue;
        }
        if attrs.contains("en_US") || attrs.contains("en_GB") {
            return Some(title);
        }
        first.get_or_insert(title);
    }
    first
}

fn id_slug(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect::<String>().trim_matches('-').to_string()
}

fn ea_roots(c: &Path) -> Vec<PathBuf> {
    vec![c.join("Program Files/EA Games"), c.join("Program Files (x86)/Origin Games"), c.join("Program Files (x86)/EA Games")]
}

fn scan_ea_dirs(roots: &[PathBuf]) -> Vec<LauncherGame> {
    let mut out = Vec::new();
    for root in roots {
        let Ok(rd) = std::fs::read_dir(root) else { continue };
        for e in rd.flatten().filter(|e| e.path().is_dir()) {
            let dir = e.path();
            let xml = std::fs::read_to_string(dir.join("__Installer/installerdata.xml")).unwrap_or_default();
            if xml.is_empty() {
                continue;
            }
            let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let title = parse_ea_title(&xml).unwrap_or_else(|| name.clone());
            let Some(exe) = crate::itch::find_executable(&dir, &title, "windows") else { continue };
            out.push(LauncherGame {
                id: format!("ea_{}", id_slug(&name)),
                title,
                install_dir: dir.to_string_lossy().into_owned(),
                exe_path: exe.to_string_lossy().into_owned(),
                launch_args: None,
            });
        }
    }
    out
}

/// Jocurile instalate de aplicație. Pe Linux în prefixul ei, pe Windows în sistem.
pub fn scan_games(store: &str, prefix: &Path) -> Vec<LauncherGame> {
    if cfg!(windows) {
        return scan_windows(store);
    }
    let c = drive_c(prefix);
    if store == "ea" {
        return scan_ea_dirs(&ea_roots(&c));
    }
    let Some(app) = launcher_exe(store, prefix) else { return Vec::new() };
    let reg = std::fs::read_to_string(system_reg(prefix)).unwrap_or_default();
    parse_ubisoft_reg(&reg)
        .into_iter()
        .filter(|(_, dir)| win_to_prefix(prefix, dir).is_dir())
        .map(|(id, dir)| LauncherGame {
            id: format!("ubisoft_{id}"),
            title: folder_title(&dir),
            install_dir: win_to_prefix(prefix, &dir).to_string_lossy().into_owned(),
            exe_path: app.to_string_lossy().into_owned(),
            launch_args: Some(format!("uplay://launch/{id}/0")),
        })
        .collect()
}

#[cfg(windows)]
fn scan_windows(store: &str) -> Vec<LauncherGame> {
    if store == "ea" {
        let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| "C:\\Program Files".into());
        let pf86 = std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| "C:\\Program Files (x86)".into());
        return scan_ea_dirs(&[PathBuf::from(&pf).join("EA Games"), PathBuf::from(&pf86).join("Origin Games"), PathBuf::from(&pf86).join("EA Games")]);
    }
    use std::os::windows::process::CommandExt;
    let out = Command::new("reg").args(["query", "HKLM\\SOFTWARE\\WOW6432Node\\Ubisoft\\Launcher\\Installs", "/s"]).creation_flags(0x0800_0000).output();
    let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    let mut games = Vec::new();
    let mut id = String::new();
    for line in text.lines() {
        let l = line.trim();
        if l.to_lowercase().starts_with("hkey_local_machine") {
            id = l.rsplit('\\').next().unwrap_or("").to_string();
        } else if let Some(rest) = l.strip_prefix("InstallDir") {
            let dir = rest.trim().trim_start_matches("REG_SZ").trim().to_string();
            if !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()) && Path::new(&dir).is_dir() {
                games.push(LauncherGame { id: format!("ubisoft_{id}"), title: folder_title(&dir), install_dir: dir, exe_path: format!("uplay://launch/{id}/0"), launch_args: None });
            }
        }
    }
    games
}

#[cfg(not(windows))]
fn scan_windows(_store: &str) -> Vec<LauncherGame> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ubisoft_installs_from_registry() {
        let reg = "WINE REGISTRY Version 2\n\n[Software\\\\Wow6432Node\\\\Ubisoft\\\\Launcher\\\\Installs\\\\5595] 1700000000\n#time=1\n\"InstallDir\"=\"C:/Program Files (x86)/Ubisoft/Ubisoft Game Launcher/games/Harbor Run/\"\n\"Language\"=\"en-US\"\n\n[Software\\\\Wow6432Node\\\\Ubisoft\\\\Launcher\\\\Installs\\\\abc] 1\n\"InstallDir\"=\"C:/x\"\n";
        let v = parse_ubisoft_reg(reg);
        assert_eq!(v, vec![("5595".to_string(), "C:/Program Files (x86)/Ubisoft/Ubisoft Game Launcher/games/Harbor Run".to_string())]);
        assert_eq!(folder_title(&v[0].1), "Harbor Run");
        let p = win_to_prefix(Path::new("/pfx"), &v[0].1);
        assert_eq!(p, PathBuf::from("/pfx/drive_c/Program Files (x86)/Ubisoft/Ubisoft Game Launcher/games/Harbor Run"));
    }

    #[test]
    fn ea_title_prefers_english() {
        let xml = r#"<DiPManifest><gameTitles><gameTitle locale="de_DE">Sternenbucht</gameTitle><gameTitle locale="en_US">Star &amp; Cove</gameTitle></gameTitles></DiPManifest>"#;
        assert_eq!(parse_ea_title(xml).as_deref(), Some("Star & Cove"));
        assert_eq!(parse_ea_title("<x/>"), None);
    }

    #[test]
    fn ea_games_are_found() {
        let tmp = std::env::temp_dir().join(format!("nd-ea-{}", std::process::id()));
        let g = tmp.join("drive_c/Program Files/EA Games/Star Cove");
        std::fs::create_dir_all(g.join("__Installer")).unwrap();
        std::fs::write(g.join("__Installer/installerdata.xml"), r#"<gameTitle locale="en_US">Star Cove</gameTitle>"#).unwrap();
        std::fs::write(g.join("StarCove.exe"), vec![0u8; 2048]).unwrap();
        let v = scan_ea_dirs(&ea_roots(&drive_c(&tmp)));
        let _ = std::fs::remove_dir_all(&tmp);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].id, "ea_star-cove");
        assert!(v[0].exe_path.ends_with("StarCove.exe"));
    }
}
