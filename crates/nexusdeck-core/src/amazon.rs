//! Amazon Games / Prime Gaming prin nile (github.com/imLinguin/nile, același backend ca în Heroic):
//! login în browser, biblioteca, instalarea cu progres, dezinstalarea. Jocul pornește apoi prin
//! lansatorul obișnuit (Wine / Proton), cu comanda și variabilele date de `nile launch --json`.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

static CANCEL: AtomicBool = AtomicBool::new(false);
static RUNNING: AtomicBool = AtomicBool::new(false);
static PID: AtomicU32 = AtomicU32::new(0);

/// Binarul nile: din PATH, ~/.local/bin sau cel adus de Heroic
pub fn nile_bin() -> Option<PathBuf> {
    let exe = if cfg!(windows) { "nile.exe" } else { "nile" };
    if let Some(p) = std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(exe)).find(|p| p.is_file())) {
        return Some(p);
    }
    let home = dirs::home_dir().unwrap_or_default();
    let mut c = vec![home.join(".local/bin").join(exe), home.join(".nexusdeck/tools").join(exe)];
    if cfg!(target_os = "linux") {
        for root in ["/opt/Heroic", "/usr/lib/heroic", "/usr/lib/heroic-games-launcher", "/opt/heroic"] {
            c.push(PathBuf::from(root).join("resources/app.asar.unpacked/build/bin/x64/linux/nile"));
        }
    }
    if cfg!(windows) {
        if let Some(local) = dirs::data_local_dir() {
            c.push(local.join("Programs/heroic/resources/app.asar.unpacked/build/bin/x64/win32/nile.exe"));
        }
    }
    c.into_iter().find(|p| p.is_file())
}

pub fn available() -> bool {
    nile_bin().is_some()
}

fn cmd() -> Result<Command, String> {
    let bin = nile_bin().ok_or("nile nu este instalat. Instalează-l (vezi documentația NexusDeck › Amazon) sau instalează Heroic.")?;
    let mut c = Command::new(bin);
    c.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    Ok(c)
}

fn run(args: &[&str]) -> Result<(String, String), String> {
    let out = cmd()?.args(args).output().map_err(|e| format!("nile nu a putut fi pornit: {}", e))?;
    let (so, se) = (String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned());
    if !out.status.success() {
        return Err(last_error(&se).unwrap_or_else(|| format!("nile a eșuat ({})", out.status)));
    }
    Ok((so, se))
}

/// Ultimul mesaj de eroare din jurnalul nile („[AUTH] ERROR: …”)
fn last_error(stderr: &str) -> Option<String> {
    stderr.lines().rev().find(|l| l.contains("ERROR") || l.contains("Error")).map(|l| l.split_once(": ").map(|(_, m)| m).unwrap_or(l).trim().to_string())
}

/// Ultimul obiect / tablou JSON scris pe stdout
fn last_json(stdout: &str) -> Option<Value> {
    stdout.lines().rev().map(str::trim).filter(|l| l.starts_with('{') || l.starts_with('[')).find_map(|l| serde_json::from_str(l).ok())
}

/// Folderul de configurare al nile (NILE_CONFIG_PATH, altfel ~/.config/nile)
pub fn config_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("NILE_CONFIG_PATH").filter(|p| !p.is_empty()) {
        return PathBuf::from(p).join("nile");
    }
    dirs::config_dir().unwrap_or_default().join("nile")
}

/// Numele contului conectat
pub fn status() -> Option<String> {
    let (so, _) = run(&["auth", "--status"]).ok()?;
    let v = last_json(&so)?;
    (v["LoggedIn"].as_bool() == Some(true)).then(|| v["Username"].as_str().unwrap_or("Amazon").to_string())
}

#[derive(Clone, Debug, Default)]
pub struct LoginData {
    pub url: String,
    pub client_id: String,
    pub code_verifier: String,
    pub serial: String,
}

/// Pasul 1: adresa de login (se deschide în browser) și datele pentru `register`
pub fn login_start() -> Result<LoginData, String> {
    let (so, se) = run(&["auth", "--login", "--non-interactive"])?;
    let v = last_json(&so).ok_or_else(|| last_error(&se).unwrap_or_else(|| "nile nu a dat adresa de login.".into()))?;
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    let d = LoginData { url: s("url"), client_id: s("client_id"), code_verifier: s("code_verifier"), serial: s("serial") };
    if d.url.is_empty() || d.client_id.is_empty() {
        return Err("nile nu a dat adresa de login.".into());
    }
    Ok(d)
}

/// Codul din adresa la care te trimite Amazon după login (…openid.oa2.authorization_code=XYZ…)
pub fn extract_code(input: &str) -> Option<String> {
    let s = input.trim();
    let raw = match s.find("openid.oa2.authorization_code=") {
        Some(i) => s[i + "openid.oa2.authorization_code=".len()..].split(['&', '#', ' ']).next().unwrap_or(""),
        None => s,
    };
    let code = urlencoding::decode(raw).unwrap_or_else(|_| raw.to_string());
    (!code.is_empty() && code.len() <= 512 && code.chars().all(|c| c.is_ascii_alphanumeric() || "-_.~".contains(c))).then_some(code)
}

/// Pasul 2: înregistrează dispozitivul cu codul, apoi sincronizează biblioteca
pub fn login_finish(data: &LoginData, redirect: &str) -> Result<String, String> {
    let code = extract_code(redirect).ok_or("Lipește adresa amazon.com la care ai ajuns după login (conține openid.oa2.authorization_code).")?;
    run(&["register", "--code", &code, "--client-id", &data.client_id, "--code-verifier", &data.code_verifier, "--serial", &data.serial])?;
    let name = status().ok_or("Login-ul Amazon nu a reușit. Încearcă din nou.")?;
    let _ = run(&["library", "sync", "--force"]);
    Ok(name)
}

pub fn logout() -> Result<(), String> {
    run(&["auth", "--logout"]).map(|_| ())
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AmazonGame {
    pub id: String,
    pub product_id: String,
    pub title: String,
    pub banner_url: Option<String>,
    pub genres: Vec<String>,
    /// Folderul jocului, dacă e instalat prin nile
    pub install_path: Option<String>,
}

fn read_json(name: &str) -> Value {
    std::fs::read_to_string(config_dir().join(name)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null)
}

/// library.json + installed.json din configurarea nile
pub fn parse_library(library: &Value, installed: &Value) -> Vec<AmazonGame> {
    let inst: Vec<(&str, &str)> = installed.as_array().into_iter().flatten().filter_map(|g| Some((g["id"].as_str()?, g["path"].as_str()?))).collect();
    let mut out: Vec<AmazonGame> = Vec::new();
    for e in library.as_array().into_iter().flatten() {
        let p = &e["product"];
        let Some(pid) = p["id"].as_str().filter(|s| !s.is_empty()) else { continue };
        let title = p["title"].as_str().unwrap_or("").trim().to_string();
        if title.is_empty() || out.iter().any(|g| g.product_id == pid) {
            continue;
        }
        let det = &p["productDetail"]["details"];
        let banner = ["backgroundUrl2", "backgroundUrl1"].iter().find_map(|k| det[k].as_str().filter(|s| s.starts_with("http"))).map(str::to_string);
        let genres = det["genres"].as_array().map(|a| a.iter().filter_map(|g| g.as_str().map(str::to_string)).collect()).unwrap_or_default();
        out.push(AmazonGame {
            id: format!("amazon_{pid}"),
            product_id: pid.to_string(),
            title,
            banner_url: banner,
            genres,
            install_path: inst.iter().find(|(id, _)| *id == pid).map(|(_, p)| p.to_string()),
        });
    }
    out
}

/// Sincronizează biblioteca prin nile și o citește
pub fn library() -> Result<Vec<AmazonGame>, String> {
    if status().is_none() {
        return Err("Conectează-te mai întâi la Amazon.".into());
    }
    run(&["library", "sync"])?;
    Ok(parse_library(&read_json("library.json"), &read_json("installed.json")))
}

/// Comanda jocului instalat: (executabilul, argumentele, variabilele de mediu) din `nile launch --json`
pub fn launch_info(product_id: &str) -> Result<(String, Vec<String>, Vec<(String, String)>), String> {
    let (so, se) = run(&["launch", product_id, "--json"])?;
    let v = last_json(&so).ok_or_else(|| last_error(&se).unwrap_or_else(|| "nile nu a găsit comanda jocului (fuel.json).".into()))?;
    let exe = v["command"]["instruction"].as_str().unwrap_or("").to_string();
    if exe.is_empty() {
        return Err("nile nu a găsit comanda jocului (fuel.json).".into());
    }
    let args = v["command"]["arguments"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
    let env = v["env"].as_object().map(|m| m.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect()).unwrap_or_default();
    Ok((exe, args, env))
}

/// Prefixul (<prefixe>/Amazon/<id>) și runner-ul unui joc nou: GE-Proton dacă există.
/// Pe Windows jocul pornește direct.
pub fn default_wine(product_id: &str, prefix_base: Option<&str>) -> (Option<String>, String) {
    if cfg!(target_os = "windows") {
        return (None, String::new());
    }
    let runners = crate::runners::collect_available_runners();
    let best = runners
        .iter()
        .find(|r| r.name.starts_with("Proton GE"))
        .or_else(|| runners.iter().find(|r| r.name.starts_with("NexusDeck GE")))
        .or_else(|| runners.iter().find(|r| r.name.starts_with("Lutris")))
        .or_else(|| runners.first())
        .map(|r| r.path.clone())
        .unwrap_or_else(|| "/usr/bin/wine".into());
    let prefix = crate::fsutil::prefix_base_dir(prefix_base).join("Amazon").join(product_id);
    (Some(prefix.to_string_lossy().into_owned()), best)
}

/// Argumentele într-un șir pe care split_launch_args îl desface la loc
pub fn join_args(args: &[String]) -> String {
    args.iter()
        .map(|a| if a.is_empty() || a.chars().any(|c| c.is_whitespace() || c == '"' || c == '\'') { format!("\"{}\"", a.replace('"', "\\\"")) } else { a.clone() })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Procentul, viteza și ETA-ul dintr-un rând de progres al nile
pub fn parse_progress(line: &str) -> (Option<f64>, Option<String>, Option<String>) {
    let after = |key: &str| line.find(key).map(|i| line[i + key.len()..].trim_start());
    let pct = after("Progress:").and_then(|s| s.split_whitespace().next()).and_then(|n| n.parse::<f64>().ok());
    let eta = after("ETA:").and_then(|s| s.split([',', ' ']).next()).map(str::to_string).filter(|s| s.len() == 8);
    let speed = if line.contains("Download") { after("- ").and_then(|s| s.split_whitespace().next()).map(|n| format!("{n} MiB/s")) } else { None };
    (pct, speed, eta)
}

pub fn request_cancel() {
    CANCEL.store(true, Ordering::SeqCst);
    let pid = PID.load(Ordering::SeqCst);
    if pid != 0 {
        #[cfg(unix)]
        {
            extern "C" {
                fn kill(pid: i32, sig: i32) -> i32;
            }
            unsafe {
                kill(-(pid as i32), 15);
            }
        }
        #[cfg(windows)]
        let _ = Command::new("taskkill").args(["/F", "/T", "/PID", &pid.to_string()]).output();
    }
}

pub fn is_running() -> bool {
    RUNNING.load(Ordering::SeqCst)
}

fn progress(id: &str, title: &str, status: &str, percent: f64, message: String, game: Option<Value>) -> Value {
    json!({ "game_id": id, "title": title, "status": status, "percent": percent, "message": message, "game": game })
}

pub struct InstallParams {
    pub product_id: String,
    pub title: String,
    pub install_dir: Option<String>,
    pub prefix_base: Option<String>,
}

fn install_inner(p: &InstallParams, base: &Path, emit: &dyn Fn(Value)) -> Result<Value, String> {
    let id = format!("amazon_{}", p.product_id);
    std::fs::create_dir_all(base).map_err(|e| format!("{}: {}", base.display(), e))?;
    let mut c = cmd()?;
    c.args(["install", &p.product_id, "--base-path"]).arg(base).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut c, 0);
    let mut child = c.spawn().map_err(|e| format!("nile nu a putut fi pornit: {}", e))?;
    PID.store(child.id(), Ordering::SeqCst);
    // stdout se golește pe alt fir, ca nile să nu se blocheze; progresul e pe stderr
    let mut so = child.stdout.take();
    let drain = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(o) = so.as_mut() {
            let _ = o.read_to_string(&mut s);
        }
        s
    });
    let mut errors: Vec<String> = Vec::new();
    let (mut pct, mut speed, mut eta) = (0.0f64, String::new(), String::new());
    let mut last = std::time::Instant::now();
    if let Some(se) = child.stderr.take() {
        for line in BufReader::new(se).lines().map_while(Result::ok) {
            let (p2, s2, e2) = parse_progress(&line);
            if let Some(x) = p2 {
                pct = x;
            }
            if let Some(x) = s2 {
                speed = x;
            }
            if let Some(x) = e2 {
                eta = x;
            }
            if line.contains("ERROR") {
                errors.push(line.split_once(": ").map(|(_, m)| m).unwrap_or(&line).trim().to_string());
            }
            if last.elapsed().as_millis() > 500 && pct > 0.0 {
                last = std::time::Instant::now();
                let msg = if eta.is_empty() || eta == "00:00:00" { speed.clone() } else { format!("{speed} • ETA {eta}") };
                emit(progress(&id, &p.title, "downloading", pct.min(99.0), msg, None));
            }
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let _ = drain.join();
    PID.store(0, Ordering::SeqCst);
    if CANCEL.load(Ordering::SeqCst) {
        return Err("cancelled".into());
    }
    let installed = read_json("installed.json");
    let path = installed.as_array().into_iter().flatten().find(|g| g["id"].as_str() == Some(p.product_id.as_str())).and_then(|g| g["path"].as_str()).map(str::to_string);
    let Some(path) = path else {
        return Err(errors.pop().unwrap_or_else(|| format!("Instalarea nile s-a încheiat ({status}), dar jocul nu apare ca instalat.")));
    };
    emit(progress(&id, &p.title, "installing", 99.0, String::new(), None));
    let (exe, args, env) = launch_info(&p.product_id)?;
    let (prefix, runner) = default_wine(&p.product_id, p.prefix_base.as_deref());
    Ok(json!({
        "exe_path": exe,
        "launch_args": join_args(&args),
        "env": env.into_iter().map(|(k, v)| (k, Value::String(v))).collect::<serde_json::Map<String, Value>>(),
        "install_path": path,
        "platform": "windows",
        "wine_prefix": prefix,
        "runner_path": runner,
    }))
}

/// Instalează jocul prin nile; progresul și rezultatul vin pe `amazon-install-progress`
pub fn install_game(events: &crate::events::Events, p: InstallParams) -> Result<(), String> {
    let id = format!("amazon_{}", p.product_id);
    let ev = events.clone();
    let emit = move |v: Value| {
        let _ = ev.emit("amazon-install-progress", v);
    };
    if RUNNING.swap(true, Ordering::SeqCst) {
        emit(progress(&id, &p.title, "error", 0.0, "Se instalează deja un joc Amazon.".into(), None));
        return Err("busy".into());
    }
    CANCEL.store(false, Ordering::SeqCst);
    let base = match p.install_dir.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
        Some(d) => PathBuf::from(crate::launch::resolve_tilde(d)),
        None => dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")).join("Games").join("Amazon"),
    };
    // Folderele noi apărute în timpul unei instalări anulate se șterg
    let before: Vec<PathBuf> = std::fs::read_dir(&base).map(|rd| rd.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    emit(progress(&id, &p.title, "starting", 0.0, String::new(), None));
    let res = install_inner(&p, &base, &emit);
    if res.is_err() {
        if let Ok(rd) = std::fs::read_dir(&base) {
            for e in rd.flatten().filter(|e| !before.contains(&e.path()) && e.path().is_dir()) {
                crate::fsutil::remove_dir_if_safe(&e.path());
            }
        }
    }
    RUNNING.store(false, Ordering::SeqCst);
    match res {
        Ok(game) => {
            emit(progress(&id, &p.title, "completed", 100.0, String::new(), Some(game)));
            Ok(())
        }
        Err(e) if e == "cancelled" => {
            emit(progress(&id, &p.title, "cancelled", 0.0, String::new(), None));
            Err(e)
        }
        Err(e) => {
            emit(progress(&id, &p.title, "error", 0.0, e.clone(), None));
            Err(e)
        }
    }
}

/// Dezinstalarea prin nile (șterge fișierele din manifestul jocului), apoi prefixul NexusDeck
pub fn uninstall_blocking(product_id: &str, wine_prefix: Option<&str>) -> Result<(), String> {
    run(&["uninstall", product_id])?;
    if let Some(p) = wine_prefix.filter(|p| p.contains("/Amazon/")) {
        crate::fsutil::remove_dir_if_safe(Path::new(p));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_from_redirect() {
        let url = "https://www.amazon.com/?openid.assoc_handle=amzn_sonic_games_launcher&openid.oa2.authorization_code=ANDxYz-123_ab&openid.mode=id_res";
        assert_eq!(extract_code(url).as_deref(), Some("ANDxYz-123_ab"));
        assert_eq!(extract_code("  ANcode42 ").as_deref(), Some("ANcode42"));
        assert_eq!(extract_code("x; rm -rf /"), None);
    }

    #[test]
    fn library_and_installed() {
        let lib = json!([
            {"id": "e1", "product": {"id": "amzn1.adg.product.aaa", "title": "Star Ledger", "productDetail": {"details": {"backgroundUrl2": "https://m/bg.jpg", "genres": ["Strategy"]}}}},
            {"id": "e2", "product": {"id": "amzn1.adg.product.bbb", "title": "", "productDetail": {"details": {}}}},
            {"id": "e3", "product": {"id": "amzn1.adg.product.aaa", "title": "Star Ledger"}}
        ]);
        let inst = json!([{"id": "amzn1.adg.product.aaa", "path": "/games/Star Ledger", "version": "v1"}]);
        let g = parse_library(&lib, &inst);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].id, "amazon_amzn1.adg.product.aaa");
        assert_eq!(g[0].banner_url.as_deref(), Some("https://m/bg.jpg"));
        assert_eq!(g[0].install_path.as_deref(), Some("/games/Star Ledger"));
        assert_eq!(g[0].genres, vec!["Strategy"]);
    }

    #[test]
    fn progress_lines() {
        assert_eq!(parse_progress("[PROGRESS] INFO: = Progress: 42.17 123/456, Running for: 00:01:02, ETA: 00:03:04").0, Some(42.17));
        assert_eq!(parse_progress("[PROGRESS] INFO: = Progress: 42.17 123/456, Running for: 00:01:02, ETA: 00:03:04").2.as_deref(), Some("00:03:04"));
        assert_eq!(parse_progress("[PROGRESS] INFO:  + Download\t- 12.50 MiB/s").1.as_deref(), Some("12.50 MiB/s"));
        assert_eq!(parse_progress("[PROGRESS] INFO:  + Disk\t- 80.00 MiB/s"), (None, None, None));
    }

    #[test]
    fn args_round_trip() {
        let a = vec!["-windowed".to_string(), "C:\\Games\\x y".to_string()];
        assert_eq!(crate::launch::split_launch_args(&join_args(&a)), a);
    }
}
