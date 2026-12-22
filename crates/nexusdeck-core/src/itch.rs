//! itch.io: biblioteca (jocurile cumpărate sau revendicate) printr-o cheie API a contului,
//! descărcarea fișierului potrivit pentru sistem, dezarhivarea și găsirea executabilului.
//! API-ul e cel folosit de aplicația itch (api.itch.io, chei snake_case).

use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

const API: &str = "https://api.itch.io";
/// Fișierul din folderul jocului după care îl recunoaștem la dezinstalare
const MARKER: &str = ".nexusdeck-itch.json";

static CANCEL: AtomicBool = AtomicBool::new(false);
static RUNNING: AtomicBool = AtomicBool::new(false);

fn key_path() -> PathBuf {
    crate::library::config_dir().join("itch.json")
}

/// Cheia API salvată și numele contului
pub fn load_key() -> Option<(String, String)> {
    let v: Value = serde_json::from_str(&fs::read_to_string(key_path()).ok()?).ok()?;
    let key = v["api_key"].as_str()?.trim().to_string();
    (!key.is_empty()).then(|| (key, v["username"].as_str().unwrap_or("").to_string()))
}

fn save_key(key: &str, username: &str) -> Result<(), String> {
    let path = key_path();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    fs::write(&path, json!({ "api_key": key, "username": username }).to_string()).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn logout() {
    let _ = fs::remove_file(key_path());
}

/// O cheie API arată ca un șir lung de litere și cifre (itch.io › Settings › API keys)
pub fn valid_key(key: &str) -> bool {
    let k = key.trim();
    (20..=128).contains(&k.len()) && k.chars().all(|c| c.is_ascii_alphanumeric())
}

async fn get(client: &reqwest::Client, key: &str, path: &str) -> Result<Value, String> {
    let resp = client
        .get(format!("{API}{path}"))
        .header("Authorization", key)
        .send()
        .await
        .map_err(|e| format!("itch.io nu răspunde: {}", e))?;
    let status = resp.status();
    let v: Value = resp.json().await.unwrap_or(Value::Null);
    if status.as_u16() == 401 || status.as_u16() == 403 {
        return Err("Cheia API itch.io nu e validă sau a fost ștearsă.".into());
    }
    if let Some(e) = v["errors"].as_array().and_then(|a| a.first()).and_then(|e| e.as_str()) {
        return Err(format!("itch.io: {}", e));
    }
    if !status.is_success() {
        return Err(format!("itch.io: HTTP {}", status));
    }
    Ok(v)
}

/// Verifică cheia, o salvează și întoarce numele contului
pub async fn login(client: &reqwest::Client, key: &str) -> Result<String, String> {
    let key = key.trim();
    if !valid_key(key) {
        return Err("Cheia API itch.io nu e validă sau a fost ștearsă.".into());
    }
    let v = get(client, key, "/profile").await?;
    let user = &v["user"];
    let name = user["display_name"].as_str().filter(|s| !s.is_empty()).or_else(|| user["username"].as_str()).unwrap_or("itch.io").to_string();
    save_key(key, &name)?;
    Ok(name)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ItchGame {
    pub id: String,
    pub game_id: u64,
    pub key_id: u64,
    pub title: String,
    pub cover_url: Option<String>,
    pub url: String,
    /// Platformele anunțate pe pagină (p_windows, p_linux, p_osx)
    pub windows: bool,
    pub linux: bool,
}

fn platforms(v: &Value) -> (bool, bool) {
    let traits: Vec<&str> = v["traits"].as_array().map(|a| a.iter().filter_map(|t| t.as_str()).collect()).unwrap_or_default();
    let has = |p: &str, t: &str| traits.contains(&t) || v["platforms"][p].is_string() || v[t].as_bool() == Some(true);
    (has("windows", "p_windows"), has("linux", "p_linux"))
}

/// Jocurile dintr-o pagină din /profile/owned-keys (fără muzică, cărți, asset-uri)
pub fn parse_owned(v: &Value) -> Vec<ItchGame> {
    let keys = v["owned_keys"].as_array().or_else(|| v["ownedKeys"].as_array());
    keys.into_iter()
        .flatten()
        .filter_map(|k| {
            let g = &k["game"];
            let game_id = g["id"].as_u64().or_else(|| k["game_id"].as_u64())?;
            let class = g["classification"].as_str().unwrap_or("game");
            if !matches!(class, "game" | "tool") {
                return None;
            }
            let title = g["title"].as_str().unwrap_or("").trim().to_string();
            if title.is_empty() {
                return None;
            }
            let cover = g["cover_url"].as_str().or_else(|| g["still_cover_url"].as_str()).filter(|s| !s.is_empty()).map(str::to_string);
            let (windows, linux) = platforms(g);
            Some(ItchGame {
                id: format!("itch_{game_id}"),
                game_id,
                key_id: k["id"].as_u64().unwrap_or(0),
                title,
                cover_url: cover,
                url: g["url"].as_str().unwrap_or("").to_string(),
                windows,
                linux,
            })
        })
        .collect()
}

/// Toată biblioteca, pagină cu pagină
pub async fn library(client: &reqwest::Client) -> Result<Vec<ItchGame>, String> {
    let (key, _) = load_key().ok_or("Conectează-te mai întâi la itch.io.")?;
    let mut out: Vec<ItchGame> = Vec::new();
    for page in 1..=100 {
        let v = get(client, &key, &format!("/profile/owned-keys?page={page}&per_page=200")).await?;
        let raw = v["owned_keys"].as_array().or_else(|| v["ownedKeys"].as_array()).map(|a| a.len()).unwrap_or(0);
        for g in parse_owned(&v) {
            if !out.iter().any(|x| x.game_id == g.game_id) {
                out.push(g);
            }
        }
        if raw < 200 {
            break;
        }
    }
    Ok(out)
}

/// Fișierul de descărcat: pe Linux, build-ul nativ dacă există, altfel cel de Windows; fără demo,
/// muzică, documentație sau surse; pe 64 de biți când sunt mai multe.
pub fn pick_upload(uploads: &Value, prefer_linux: bool) -> Option<(Value, &'static str)> {
    let list = uploads["uploads"].as_array()?;
    let usable: Vec<&Value> = list
        .iter()
        .filter(|u| matches!(u["type"].as_str().unwrap_or("default"), "default" | "unity" | "java" | "flash"))
        .filter(|u| u["demo"].as_bool() != Some(true) && u["preorder"].as_bool() != Some(true))
        .filter(|u| !u["traits"].as_array().is_some_and(|t| t.iter().any(|x| x == "demo" || x == "preorder")))
        .collect();
    let best = |linux: bool| -> Option<Value> {
        let mut c: Vec<&Value> = usable.iter().copied().filter(|u| { let (w, l) = platforms(u); if linux { l } else { w } }).collect();
        let bits32 = |u: &Value| {
            let n = u["filename"].as_str().unwrap_or("").to_lowercase();
            n.contains("32") || n.contains("x86.") || n.contains("i386") || n.contains("i686")
        };
        c.sort_by_key(|u| bits32(u));
        c.first().map(|u| (*u).clone())
    };
    if prefer_linux {
        if let Some(u) = best(true) {
            return Some((u, "linux"));
        }
    }
    best(false).map(|u| (u, "windows"))
}

pub fn request_cancel() {
    CANCEL.store(true, Ordering::SeqCst);
}

pub fn is_running() -> bool {
    RUNNING.load(Ordering::SeqCst)
}

fn safe_folder_name(title: &str, game_id: u64) -> String {
    let name: String = title.chars().map(|c| if c.is_alphanumeric() || " -_.".contains(c) { c } else { '_' }).collect();
    let name = name.trim().trim_start_matches('.').to_string();
    if name.trim_matches(['_', ' ', '.']).is_empty() {
        format!("itch_{game_id}")
    } else {
        name
    }
}

fn lower_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Dezarhivează `file` în `dest`. Fișierele care nu sunt arhive (setup.exe, .AppImage, binar Linux)
/// sunt mutate în `dest`.
fn unpack(file: &Path, dest: &Path) -> Result<(), String> {
    let name = lower_name(file);
    fs::create_dir_all(dest).map_err(|e| format!("{}: {}", dest.display(), e))?;
    if name.ends_with(".zip") {
        let f = fs::File::open(file).map_err(|e| e.to_string())?;
        let mut zip = zip::ZipArchive::new(std::io::BufReader::new(f)).map_err(|e| format!("Arhiva nu poate fi citită: {}", e))?;
        for i in 0..zip.len() {
            if CANCEL.load(Ordering::SeqCst) {
                return Err("cancelled".into());
            }
            let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
            // enclosed_name: fără căi absolute sau „..” (zip slip)
            let Some(rel) = entry.enclosed_name() else { continue };
            let out = dest.join(rel);
            if entry.is_dir() {
                fs::create_dir_all(&out).map_err(|e| e.to_string())?;
                continue;
            }
            if let Some(p) = out.parent() {
                fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            let mut w = fs::File::create(&out).map_err(|e| format!("{}: {}", out.display(), e))?;
            std::io::copy(&mut entry, &mut w).map_err(|e| format!("Eroare la dezarhivare: {}", e))?;
            #[cfg(unix)]
            if let Some(mode) = entry.unix_mode() {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&out, fs::Permissions::from_mode(mode & 0o755 | 0o600));
            }
        }
        return Ok(());
    }
    if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        let f = fs::File::open(file).map_err(|e| e.to_string())?;
        let mut ar = tar::Archive::new(flate2::read::GzDecoder::new(std::io::BufReader::new(f)));
        // unpack (nu unpack_in pe fiecare) refuză și el căile care ies din `dest`
        return ar.unpack(dest).map_err(|e| format!("Eroare la dezarhivare: {}", e));
    }
    let is_tar = [".tar.xz", ".txz", ".tar.bz2", ".tbz2", ".tar.zst", ".tar"].iter().any(|x| name.ends_with(x));
    let is_7z = [".7z", ".rar"].iter().any(|x| name.ends_with(x));
    if is_tar || is_7z {
        let mut cmd = if is_tar && crate::launch::command_exists("tar") {
            let mut c = std::process::Command::new("tar");
            c.arg("-xf").arg(file).arg("-C").arg(dest);
            c
        } else if crate::launch::command_exists("7z") {
            let mut c = std::process::Command::new("7z");
            c.arg("x").arg("-y").arg(format!("-o{}", dest.display())).arg(file);
            c
        } else if crate::launch::command_exists("bsdtar") {
            let mut c = std::process::Command::new("bsdtar");
            c.arg("-xf").arg(file).arg("-C").arg(dest);
            c
        } else {
            return Err(format!("Pentru arhiva {} e nevoie de 7z (p7zip) sau bsdtar.", name));
        };
        let out = cmd.output().map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(format!("Eroare la dezarhivare: {}", String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("")));
        }
        return Ok(());
    }
    let target = dest.join(file.file_name().ok_or("nume de fișier lipsă")?);
    if fs::rename(file, &target).is_err() {
        fs::copy(file, &target).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn is_elf(p: &Path) -> bool {
    let mut b = [0u8; 4];
    fs::File::open(p).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut b)).is_ok() && b == *b"\x7fELF"
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<(PathBuf, usize)>) {
    if depth > 6 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            walk(&e.path(), depth + 1, out);
        } else if ft.is_file() {
            out.push((e.path(), depth));
        }
    }
}

/// Executabilul jocului din folderul dezarhivat: cel mai apropiat de rădăcină și cu numele cel mai
/// apropiat de titlu, fără dezinstalatoare, crash reportere sau redistribuibile.
pub fn find_executable(dest: &Path, title: &str, platform: &str) -> Option<PathBuf> {
    let mut files = Vec::new();
    walk(dest, 0, &mut files);
    let words: Vec<String> = title.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 1).map(str::to_string).collect();
    let squashed: String = words.concat();
    let bad = ["unins", "crash", "redist", "vc_redist", "dxsetup", "dotnet", "directx", "uninstall", "helper", "launcherhelper", "notification_helper", "chrome-sandbox", "update"];
    let mut cands: Vec<(i64, PathBuf)> = files
        .into_iter()
        .filter(|(p, _)| {
            let n = lower_name(p);
            if n == MARKER || bad.iter().any(|b| n.contains(b)) {
                return false;
            }
            if platform == "windows" {
                n.ends_with(".exe")
            } else {
                !n.ends_with(".so") && !n.contains(".so.") && (n.ends_with(".x86_64") || n.ends_with(".appimage") || n.ends_with(".sh") || is_elf(p))
            }
        })
        .map(|(p, depth)| {
            let n = lower_name(&p);
            let stem: String = n.rsplit_once('.').map(|(s, _)| s).unwrap_or(&n).chars().filter(|c| c.is_alphanumeric()).collect();
            let mut score = -(depth as i64) * 10;
            if !squashed.is_empty() && (stem == squashed || stem.contains(&squashed) || squashed.contains(&stem) && stem.len() >= 3) {
                score += 50;
            }
            score += words.iter().filter(|w| stem.contains(w.as_str())).count() as i64 * 8;
            if n.ends_with(".x86_64") || n.ends_with(".appimage") {
                score += 15;
            }
            if n.ends_with(".sh") {
                score -= 5;
            }
            if n.contains("32") || n.ends_with(".x86") {
                score -= 6;
            }
            // Fișierele mari sunt de obicei jocul, nu un utilitar
            let size = fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            if size > 2_000_000 {
                score += 4;
            }
            (score, p)
        })
        .collect();
    cands.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    cands.into_iter().next().map(|(_, p)| p)
}

pub struct InstallParams {
    pub game_id: u64,
    pub key_id: u64,
    pub title: String,
    pub install_dir: Option<String>,
    pub prefix_base: Option<String>,
}

fn progress(id: &str, title: &str, status: &str, percent: f64, message: String, game: Option<Value>) -> Value {
    json!({ "game_id": id, "title": title, "status": status, "percent": percent, "message": message, "game": game })
}

async fn install_inner(client: &reqwest::Client, p: &InstallParams, tmp: &Path, dest: &Path, emit: &(dyn Fn(Value) + Send + Sync)) -> Result<Value, String> {
    let id = format!("itch_{}", p.game_id);
    let (key, _) = load_key().ok_or("Conectează-te mai întâi la itch.io.")?;
    let q = if p.key_id > 0 { format!("?download_key_id={}", p.key_id) } else { String::new() };
    let uploads = get(client, &key, &format!("/games/{}/uploads{q}", p.game_id)).await?;
    let (upload, platform) = pick_upload(&uploads, cfg!(target_os = "linux")).ok_or("Jocul nu are un fișier de descărcat pentru Windows sau Linux.")?;
    let upload_id = upload["id"].as_u64().ok_or("Fișierul jocului lipsește.")?;
    let filename = upload["filename"].as_str().map(|f| f.rsplit(['/', '\\']).next().unwrap_or(f).to_string()).filter(|f| !f.is_empty() && f != "." && f != "..").unwrap_or_else(|| format!("{upload_id}.bin"));
    let total = upload["size"].as_u64().unwrap_or(0);

    fs::create_dir_all(tmp).map_err(|e| format!("{}: {}", tmp.display(), e))?;
    let dl_client = reqwest::Client::builder()
        .user_agent(concat!("NexusDeck/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(20))
        .read_timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|e| e.to_string())?;
    let url = format!("{API}/uploads/{upload_id}/download{q}");
    let mut resp = dl_client.get(&url).header("Authorization", &key).send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("Descărcare eșuată (HTTP {}).", resp.status()));
    }
    let total = resp.content_length().filter(|n| *n > 0).unwrap_or(total);
    let file = tmp.join(&filename);
    let mut out = std::io::BufWriter::with_capacity(1 << 20, fs::File::create(&file).map_err(|e| e.to_string())?);
    let (mut done, mut last_bytes) = (0u64, 0u64);
    let mut last = std::time::Instant::now();
    let mut throttle = crate::throttle::Throttle::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| format!("Descărcare întreruptă: {}", e))? {
        if CANCEL.load(Ordering::SeqCst) {
            return Err("cancelled".into());
        }
        out.write_all(&chunk).map_err(|e| format!("Eroare la scrierea pe disc: {}", e))?;
        done += chunk.len() as u64;
        throttle.after_chunk(chunk.len()).await;
        if last.elapsed().as_millis() > 500 {
            let speed = (done - last_bytes) as f64 / last.elapsed().as_secs_f64().max(0.001) / (1024.0 * 1024.0);
            last = std::time::Instant::now();
            last_bytes = done;
            let pct = if total > 0 { done as f64 * 100.0 / total as f64 } else { 0.0 };
            emit(progress(&id, &p.title, "downloading", pct.min(99.0), format!("{:.2} / {:.2} GB • {:.1} MiB/s", done as f64 / 1e9, total as f64 / 1e9, speed), None));
        }
    }
    out.flush().map_err(|e| e.to_string())?;
    drop(out);

    emit(progress(&id, &p.title, "installing", 99.0, String::new(), None));
    let (file2, dest2) = (file.clone(), dest.to_path_buf());
    tokio::task::spawn_blocking(move || unpack(&file2, &dest2)).await.map_err(|e| e.to_string())??;
    let exe = find_executable(dest, &p.title, platform).ok_or_else(|| format!("Jocul a fost descărcat în {}, dar executabilul nu a fost găsit. Alege-l în setările jocului.", dest.display()))?;
    #[cfg(unix)]
    if platform == "linux" {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(m) = fs::metadata(&exe) {
            let _ = fs::set_permissions(&exe, fs::Permissions::from_mode(m.permissions().mode() | 0o755));
        }
    }
    let _ = fs::write(dest.join(MARKER), json!({ "game_id": p.game_id, "upload_id": upload_id, "file": filename }).to_string());

    let (prefix, runner) = if platform == "windows" && cfg!(not(target_os = "windows")) {
        let runners = crate::runners::collect_available_runners();
        let best = runners
            .iter()
            .find(|r| r.name.starts_with("Proton GE"))
            .or_else(|| runners.iter().find(|r| r.name.starts_with("NexusDeck GE")))
            .or_else(|| runners.iter().find(|r| r.name.starts_with("Lutris")))
            .or_else(|| runners.first())
            .map(|r| r.path.clone())
            .unwrap_or_else(|| "/usr/bin/wine".into());
        let prefix = crate::fsutil::prefix_base_dir(p.prefix_base.as_deref()).join("itch").join(p.game_id.to_string());
        (Some(prefix.to_string_lossy().into_owned()), best)
    } else {
        (None, if platform == "linux" { "native".to_string() } else { String::new() })
    };
    Ok(json!({
        "exe_path": exe.to_string_lossy(),
        "install_path": dest.to_string_lossy(),
        "platform": platform,
        "wine_prefix": prefix,
        "runner_path": runner,
        "upload_id": upload_id,
    }))
}

/// Descarcă și instalează jocul; progresul și rezultatul vin pe `itch-install-progress`
pub async fn install_game(events: &crate::events::Events, p: InstallParams) -> Result<(), String> {
    let id = format!("itch_{}", p.game_id);
    let ev = events.clone();
    let emit = move |v: Value| {
        let _ = ev.emit("itch-install-progress", v);
    };
    if RUNNING.swap(true, Ordering::SeqCst) {
        emit(progress(&id, &p.title, "error", 0.0, "Se instalează deja un joc itch.io.".into(), None));
        return Err("busy".into());
    }
    CANCEL.store(false, Ordering::SeqCst);
    let base = match p.install_dir.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
        Some(d) => PathBuf::from(crate::launch::resolve_tilde(d)),
        None => dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")).join("Games").join("itch"),
    };
    let dest = base.join(safe_folder_name(&p.title, p.game_id));
    let tmp = base.join(format!(".nexusdeck-itch-{}", p.game_id));
    let existed = dest.exists();
    let res = install_inner(&crate::http::client(), &p, &tmp, &dest, &emit).await;
    let _ = fs::remove_dir_all(&tmp);
    if res.is_err() && !existed {
        let _ = fs::remove_dir_all(&dest);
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

/// Șterge un joc itch.io instalat prin NexusDeck (doar folderele cu marcajul nostru) și prefixul lui
pub fn uninstall_blocking(install_path: &str, wine_prefix: Option<&str>) -> Result<(), String> {
    let dir = PathBuf::from(install_path);
    if !dir.join(MARKER).is_file() {
        return Err("Folderul nu pare a fi un joc itch.io instalat de NexusDeck; nu a fost șters.".into());
    }
    crate::fsutil::remove_dir_if_safe(&dir);
    if let Some(p) = wine_prefix.filter(|p| p.contains("/itch/")) {
        crate::fsutil::remove_dir_if_safe(Path::new(p));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owned_keys_skip_soundtracks() {
        let v = json!({"owned_keys": [
            {"id": 11, "game_id": 1, "game": {"id": 1, "title": "Celeste Classic", "classification": "game", "cover_url": "https://img/1.png", "traits": ["p_windows", "p_linux"], "url": "https://x.itch.io/c"}},
            {"id": 12, "game_id": 2, "game": {"id": 2, "title": "OST", "classification": "soundtrack"}},
            {"id": 13, "game_id": 3, "game": {"id": 3, "title": "Tool", "classification": "tool", "p_windows": true}}
        ]});
        let g = parse_owned(&v);
        assert_eq!(g.len(), 2);
        assert_eq!((g[0].id.as_str(), g[0].key_id, g[0].windows, g[0].linux), ("itch_1", 11, true, true));
        assert!(g[1].windows && !g[1].linux);
    }

    #[test]
    fn picks_native_64_bit_build() {
        let v = json!({"uploads": [
            {"id": 1, "filename": "game-win.zip", "type": "default", "traits": ["p_windows"]},
            {"id": 2, "filename": "game-linux32.tar.gz", "type": "default", "traits": ["p_linux"]},
            {"id": 3, "filename": "game-linux64.tar.gz", "type": "default", "traits": ["p_linux"]},
            {"id": 4, "filename": "demo-linux.zip", "type": "default", "traits": ["p_linux", "demo"]},
            {"id": 5, "filename": "ost.zip", "type": "soundtrack", "traits": ["p_linux"]}
        ]});
        assert_eq!(pick_upload(&v, true).map(|(u, p)| (u["id"].as_u64().unwrap(), p)), Some((3, "linux")));
        assert_eq!(pick_upload(&v, false).map(|(u, p)| (u["id"].as_u64().unwrap(), p)), Some((1, "windows")));
        let platforms_obj = json!({"uploads": [{"id": 9, "filename": "a.zip", "platforms": {"windows": "all"}}]});
        assert_eq!(pick_upload(&platforms_obj, true).map(|(_, p)| p), Some("windows"));
    }

    #[test]
    fn finds_the_game_executable() {
        let d = std::env::temp_dir().join(format!("nd_itch_{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("Hollow Pines/data")).unwrap();
        fs::write(d.join("Hollow Pines/UnityCrashHandler64.exe"), b"x").unwrap();
        fs::write(d.join("Hollow Pines/unins000.exe"), b"x").unwrap();
        fs::write(d.join("Hollow Pines/HollowPines.exe"), b"x").unwrap();
        fs::write(d.join("Hollow Pines/data/tool.exe"), b"x").unwrap();
        fs::write(d.join("Hollow Pines/HollowPines.x86_64"), b"\x7fELFxx").unwrap();
        fs::write(d.join("Hollow Pines/libfoo.so"), b"\x7fELFxx").unwrap();
        assert!(find_executable(&d, "Hollow Pines", "windows").unwrap().ends_with("HollowPines.exe"));
        assert!(find_executable(&d, "Hollow Pines", "linux").unwrap().ends_with("HollowPines.x86_64"));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn zip_is_unpacked_safely() {
        let d = std::env::temp_dir().join(format!("nd_itchzip_{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let zp = d.join("g.zip");
        {
            let mut w = zip::ZipWriter::new(fs::File::create(&zp).unwrap());
            let o: zip::write::SimpleFileOptions = Default::default();
            w.start_file("game/run.exe", o).unwrap();
            w.write_all(b"MZ").unwrap();
            w.start_file("../evil.txt", o).unwrap();
            w.write_all(b"no").unwrap();
            w.finish().unwrap();
        }
        unpack(&zp, &d.join("out")).unwrap();
        assert!(d.join("out/game/run.exe").is_file());
        assert!(!d.join("evil.txt").exists());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn keys_are_checked() {
        assert!(valid_key("aB3dE5gH7jK9mN1pQ3sT5vW7yZ9bD1fH"));
        assert!(!valid_key("short") && !valid_key("has space in the middle of the key xx"));
    }
}
