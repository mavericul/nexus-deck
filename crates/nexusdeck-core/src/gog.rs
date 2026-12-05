//! GOG: autentificarea (OAuth-ul clientului GOG Galaxy, folosit și de Heroic / lgogdownloader),
//! biblioteca de jocuri, jocurile instalate (de Heroic sau prin NexusDeck) și instalarea jocurilor
//! din instalatoarele oficiale GOG (rulate silențios: prin Wine / Proton pe Linux, direct pe Windows).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

const CLIENT_ID: &str = "46899977096215655";
const CLIENT_SECRET: &str = "9d85c43b1482497dbbce61f6e4aa173a433796eeae2ca8c5f6129f2dc4de46d9";
/// Pagina de login (deschisă din interfață) trimite aici, cu `code=` în URL
const REDIRECT_URI: &str = "https://embed.gog.com/on_login_success?origin=client";


// -----------------------------------------------------------------------------
// SESIUNE
// -----------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct GogSession {
    pub access_token: String,
    pub refresh_token: String,
    pub user_id: String,
    /// Secunde Unix la care expiră `access_token`
    pub expires_at: u64,
    #[serde(default)]
    pub username: String,
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn session_path() -> PathBuf {
    let mut p = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    p.push("nexusdeck");
    let _ = fs::create_dir_all(&p);
    p.push("gog_session.json");
    p
}

pub fn load_session() -> Option<GogSession> {
    serde_json::from_str(&fs::read_to_string(session_path()).ok()?).ok()
}

fn save_session(session: &GogSession) -> Result<(), String> {
    let path = session_path();
    let text = serde_json::to_string_pretty(session).map_err(|e| e.to_string())?;
    fs::write(&path, text).map_err(|e| e.to_string())?;
    // Token-urile dau acces la contul GOG: fișierul e citibil doar de utilizator
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn logout() {
    let _ = fs::remove_file(session_path());
}

/// Codul de autorizare: utilizatorul poate lipi tot URL-ul paginii la care a ajuns după login
/// (`...on_login_success?origin=client&code=XYZ`) sau doar codul.
pub fn extract_code(input: &str) -> Option<String> {
    let input = input.trim();
    let code = match input.find("code=") {
        Some(i) => input[i + 5..].split(['&', '#', ' ']).next().unwrap_or(""),
        None => input,
    };
    let code = code.trim();
    (!code.is_empty() && code.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)))
        .then(|| code.to_string())
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: String,
    expires_in: u64,
    user_id: String,
}

async fn token_request(client: &reqwest::Client, params: &[(&str, &str)]) -> Result<TokenResponse, String> {
    let mut query: Vec<(&str, &str)> = vec![("client_id", CLIENT_ID), ("client_secret", CLIENT_SECRET)];
    query.extend_from_slice(params);
    let resp = client
        .get("https://auth.gog.com/token")
        .query(&query)
        .send()
        .await
        .map_err(|e| format!("GOG nu a putut fi contactat: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!("GOG a refuzat autentificarea (HTTP {}). Încearcă din nou cu un cod nou.", resp.status()));
    }
    resp.json().await.map_err(|e| format!("Răspuns GOG neașteptat: {}", e))
}

pub async fn login(client: &reqwest::Client, code_or_url: &str) -> Result<GogSession, String> {
    let code = extract_code(code_or_url).ok_or("Codul de autorizare nu e valid.")?;
    let tok = token_request(
        client,
        &[("grant_type", "authorization_code"), ("code", &code), ("redirect_uri", REDIRECT_URI)],
    )
    .await?;
    let mut session = GogSession {
        access_token: tok.access_token,
        refresh_token: tok.refresh_token,
        user_id: tok.user_id,
        expires_at: now_secs() + tok.expires_in,
        username: String::new(),
    };
    if let Ok(resp) = client
        .get("https://embed.gog.com/userData.json")
        .bearer_auth(&session.access_token)
        .send()
        .await
    {
        if let Ok(data) = resp.json::<serde_json::Value>().await {
            session.username = data["username"].as_str().unwrap_or("").to_string();
        }
    }
    save_session(&session)?;
    Ok(session)
}

/// Un token valid, reîmprospătat dacă expiră în mai puțin de 5 minute
pub async fn access_token(client: &reqwest::Client) -> Result<String, String> {
    let mut session = load_session().ok_or("Nu ești conectat la GOG.")?;
    if session.expires_at > now_secs() + 300 {
        return Ok(session.access_token);
    }
    let tok = token_request(
        client,
        &[("grant_type", "refresh_token"), ("refresh_token", &session.refresh_token)],
    )
    .await
    .map_err(|_| "Sesiunea GOG a expirat. Conectează-te din nou.".to_string())?;
    session.access_token = tok.access_token;
    session.refresh_token = tok.refresh_token;
    session.expires_at = now_secs() + tok.expires_in;
    save_session(&session)?;
    Ok(session.access_token)
}

// -----------------------------------------------------------------------------
// BIBLIOTECĂ
// -----------------------------------------------------------------------------

#[derive(Serialize, Clone, Debug, Default)]
pub struct GogGame {
    /// ID-ul din NexusDeck: `gog_<product id>`
    pub id: String,
    pub product_id: String,
    pub title: String,
    pub cover_url: Option<String>,
    pub banner_url: Option<String>,
    pub installed: bool,
    pub install_path: Option<String>,
    pub exe_path: Option<String>,
    pub launch_args: Option<String>,
    /// "windows" sau "linux" (instalarea găsită)
    pub platform: Option<String>,
    pub wine_prefix: Option<String>,
    pub runner_path: Option<String>,
    /// Instalat de Heroic (și lansat cu setările lui)
    pub heroic: bool,
    /// Versiunea instalatorului folosit (pentru verificarea actualizărilor)
    pub version: Option<String>,
}

/// Jocurile deținute (doar jocuri, fără filme): (product id, titlu, imagine orizontală)
async fn owned_products(client: &reqwest::Client, token: &str) -> Result<Vec<(String, String, Option<String>)>, String> {
    let mut out = Vec::new();
    let mut page = 1;
    loop {
        let data: serde_json::Value = client
            .get("https://embed.gog.com/account/getFilteredProducts")
            .query(&[("mediaType", "1"), ("page", &page.to_string())])
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| format!("Biblioteca GOG nu a putut fi citită: {}", e))?
            .json()
            .await
            .map_err(|e| format!("Răspuns GOG neașteptat: {}", e))?;
        for p in data["products"].as_array().cloned().unwrap_or_default() {
            let id = match &p["id"] {
                serde_json::Value::Number(n) => n.to_string(),
                serde_json::Value::String(s) => s.clone(),
                _ => continue,
            };
            let title = p["title"].as_str().unwrap_or("").to_string();
            let image = p["image"]
                .as_str()
                .filter(|i| !i.is_empty())
                .map(|i| format!("https:{}_392.jpg", i));
            out.push((id, title, image));
        }
        let total = data["totalPages"].as_u64().unwrap_or(1);
        if page as u64 >= total {
            break;
        }
        page += 1;
    }
    Ok(out)
}

/// Coperta verticală din baza de date GOG Galaxy (ca în Heroic)
async fn vertical_cover(client: reqwest::Client, product_id: String) -> Option<String> {
    let data: serde_json::Value = client
        .get(format!("https://gamesdb.gog.com/platforms/gog/external_releases/{}", product_id))
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    let fmt = data["game"]["vertical_cover"]["url_format"].as_str()?;
    Some(fmt.replace("{formatter}", "").replace("{ext}", "jpg"))
}

pub async fn library(client: &reqwest::Client) -> Result<Vec<GogGame>, String> {
    let token = access_token(client).await?;
    let products = owned_products(client, &token).await?;
    let installed = heroic_installed();

    // Copertele verticale, câte 8 cereri în paralel
    let mut covers: HashMap<String, String> = HashMap::new();
    for chunk in products.chunks(8) {
        let handles: Vec<_> = chunk
            .iter()
            .map(|(id, _, _)| {
                let (c, id) = (client.clone(), id.clone());
                tokio::spawn(async move { (id.clone(), vertical_cover(c, id).await) })
            })
            .collect();
        for h in handles {
            if let Ok((id, Some(url))) = h.await {
                covers.insert(id, url);
            }
        }
    }

    Ok(products
        .into_iter()
        .map(|(product_id, title, image)| {
            let mut g = GogGame {
                id: format!("gog_{}", product_id),
                cover_url: covers.get(&product_id).cloned().or_else(|| image.clone()),
                banner_url: image,
                title,
                product_id: product_id.clone(),
                ..Default::default()
            };
            if let Some(inst) = installed.get(&product_id) {
                apply_install(&mut g, inst);
            }
            g
        })
        .collect())
}

// -----------------------------------------------------------------------------
// JOCURI INSTALATE
// -----------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct InstalledGog {
    pub path: PathBuf,
    pub platform: String,
    pub wine_prefix: Option<String>,
    pub runner_path: Option<String>,
    pub heroic: bool,
}

fn heroic_roots() -> Vec<PathBuf> {
    let Some(home) = dirs::home_dir() else { return Vec::new() };
    vec![
        home.join(".config/heroic"),
        home.join(".var/app/com.heroicgameslauncher.hgl/config/heroic"),
    ]
}

/// Jocurile GOG instalate de Heroic (`gog_store/installed.json`), cu prefixul și runner-ul din Heroic
pub fn heroic_installed() -> HashMap<String, InstalledGog> {
    let mut out = HashMap::new();
    for root in heroic_roots() {
        let Ok(text) = fs::read_to_string(root.join("gog_store/installed.json")) else { continue };
        let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
        for entry in json["installed"].as_array().cloned().unwrap_or_default() {
            let (Some(app), Some(path)) = (entry["appName"].as_str(), entry["install_path"].as_str()) else { continue };
            let path = PathBuf::from(path);
            if !path.is_dir() {
                continue;
            }
            let settings: Option<serde_json::Value> = fs::read_to_string(root.join("GamesConfig").join(format!("{}.json", app)))
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok());
            let cfg = settings.as_ref().map(|s| s.get(app).unwrap_or(s).clone()).unwrap_or_default();
            let (wine_prefix, runner_path) = heroic_wine(
                cfg["winePrefix"].as_str().filter(|p| !p.is_empty()),
                cfg["wineVersion"]["bin"].as_str().filter(|p| !p.is_empty()),
            );
            out.insert(
                app.to_string(),
                InstalledGog {
                    path,
                    platform: entry["platform"].as_str().unwrap_or("windows").to_lowercase(),
                    wine_prefix,
                    runner_path,
                    heroic: true,
                },
            );
        }
    }
    out
}

/// Heroic poate folosi Proton: `bin` e scriptul `proton`, iar prefixul Wine e `<winePrefix>/pfx`.
/// NexusDeck rulează exe-ul direct cu Wine-ul din Proton (`files/bin/wine`), în același prefix.
fn heroic_wine(prefix: Option<&str>, bin: Option<&str>) -> (Option<String>, Option<String>) {
    let Some(bin) = bin else { return (prefix.map(str::to_string), None) };
    let bin_path = Path::new(bin);
    if bin_path.file_name().and_then(|n| n.to_str()) != Some("proton") {
        return (prefix.map(str::to_string), Some(bin.to_string()));
    }
    let root = bin_path.parent().unwrap_or(Path::new("/"));
    let wine = ["files/bin/wine", "dist/bin/wine"]
        .iter()
        .map(|rel| root.join(rel))
        .find(|p| p.is_file())
        .map(|p| p.to_string_lossy().to_string());
    let prefix = prefix.map(|p| {
        let pfx = Path::new(p).join("pfx");
        if pfx.is_dir() { pfx.to_string_lossy().to_string() } else { p.to_string() }
    });
    (prefix, wine)
}

/// Executabilul principal al unui joc GOG, din `goggame-<id>.info` (playTasks); pentru instalările
/// de Linux, `start.sh`. Întoarce (executabil, argumente).
pub fn play_task(install_path: &Path, product_id: &str, platform: &str) -> Option<(PathBuf, Option<String>)> {
    if platform == "linux" {
        let start = install_path.join("start.sh");
        return start.is_file().then_some((start, None));
    }
    let info_text = fs::read_to_string(install_path.join(format!("goggame-{}.info", product_id)))
        .ok()
        .or_else(|| {
            // Unele jocuri au fișierul info sub alt ID (bundle-uri): luăm primul găsit
            fs::read_dir(install_path).ok()?.flatten().find_map(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                (name.starts_with("goggame-") && name.ends_with(".info")).then(|| fs::read_to_string(e.path()).ok())?
            })
        })?;
    let info: serde_json::Value = serde_json::from_str(&info_text).ok()?;
    let tasks = info["playTasks"].as_array()?;
    let task = tasks
        .iter()
        .find(|t| t["isPrimary"].as_bool() == Some(true) && t["type"].as_str() == Some("FileTask"))
        .or_else(|| tasks.iter().find(|t| t["type"].as_str() == Some("FileTask")))?;
    let rel = task["path"].as_str()?.replace('\\', "/");
    let exe = install_path.join(rel);
    let args = task["arguments"].as_str().map(str::trim).filter(|a| !a.is_empty()).map(str::to_string);
    exe.is_file().then_some((exe, args))
}

fn apply_install(g: &mut GogGame, inst: &InstalledGog) {
    if let Some((exe, args)) = play_task(&inst.path, &g.product_id, &inst.platform) {
        g.installed = true;
        g.install_path = Some(inst.path.to_string_lossy().to_string());
        g.exe_path = Some(exe.to_string_lossy().to_string());
        g.launch_args = args;
        g.platform = Some(inst.platform.clone());
        g.wine_prefix = inst.wine_prefix.clone();
        g.runner_path = inst.runner_path.clone();
        g.heroic = inst.heroic;
    }
}

// -----------------------------------------------------------------------------
// INSTALARE
// -----------------------------------------------------------------------------

static CANCEL: AtomicBool = AtomicBool::new(false);
static INSTALLER_PID: AtomicU32 = AtomicU32::new(0);
static RUNNING: AtomicBool = AtomicBool::new(false);
/// Linux: (wineserver, prefix) al instalatorului în curs, ca anularea să oprească și procesele Wine
static WINE_SESSION: std::sync::Mutex<Option<(String, PathBuf)>> = std::sync::Mutex::new(None);

pub fn request_cancel() {
    CANCEL.store(true, Ordering::SeqCst);
    if let Some((server, prefix)) = WINE_SESSION.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        let _ = std::process::Command::new(server).arg("-k").env("WINEPREFIX", prefix).output();
    }
    let pid = INSTALLER_PID.load(Ordering::SeqCst);
    if pid != 0 {
        // Instalatorul rulează în propriul grup de procese: oprim tot grupul (sh + mojosetup, wine)
        #[cfg(not(target_os = "windows"))]
        {
            extern "C" {
                fn kill(pid: i32, sig: i32) -> i32;
            }
            unsafe {
                kill(-(pid as i32), 15);
            }
        }
        #[cfg(target_os = "windows")]
        let _ = std::process::Command::new("taskkill").args(["/F", "/T", "/PID", &pid.to_string()]).output();
    }
}

#[derive(Serialize, Clone)]
pub struct GogInstallProgress {
    pub product_id: String,
    pub title: String,
    /// downloading | installing | completed | error | cancelled
    pub status: String,
    pub percent: f64,
    pub message: String,
    pub game: Option<GogGame>,
}

/// Instalatorul ales pentru sistem: pe Linux, cel nativ dacă există, altfel cel de Windows;
/// limba engleză, altfel prima disponibilă.
pub fn pick_installer(downloads: &serde_json::Value, prefer_linux: bool) -> Option<serde_json::Value> {
    let installers = downloads["installers"].as_array()?;
    let for_os = |os: &str| -> Option<serde_json::Value> {
        let list: Vec<&serde_json::Value> = installers.iter().filter(|i| i["os"].as_str() == Some(os)).collect();
        list.iter()
            .find(|i| i["language"].as_str() == Some("en"))
            .or_else(|| list.first())
            .map(|i| (*i).clone())
    };
    if prefer_linux {
        for_os("linux").or_else(|| for_os("windows"))
    } else {
        for_os("windows")
    }
}

fn safe_folder_name(title: &str, product_id: &str) -> String {
    let name: String = title
        .chars()
        .map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' || c == '.' { c } else { '_' })
        .collect();
    let name = name.trim().trim_start_matches('.').to_string();
    if name.trim_matches(['_', ' ', '.']).is_empty() {
        format!("gog_{}", product_id)
    } else {
        name
    }
}

pub struct InstallRequest {
    pub product_id: String,
    pub title: String,
    pub base_dir: PathBuf,
    /// Linux: prefixul în care rulează instalatorul de Windows și runner-ul (binarul wine)
    pub wine_prefix: Option<PathBuf>,
    pub wine_bin: Option<String>,
    /// Actualizare: instalatorul nou rulează peste folderul jocului deja instalat
    pub dest_override: Option<PathBuf>,
}

/// Descarcă instalatorul oficial și îl rulează silențios. `emit` primește progresul.
pub async fn install(
    client: &reqwest::Client,
    req: InstallRequest,
    emit: impl Fn(GogInstallProgress) + Send + Sync + Clone + 'static,
) -> Result<GogGame, String> {
    if RUNNING.swap(true, Ordering::SeqCst) {
        return Err("Se instalează deja un joc GOG.".into());
    }
    CANCEL.store(false, Ordering::SeqCst);
    let dest = req
        .dest_override
        .clone()
        .unwrap_or_else(|| req.base_dir.join(safe_folder_name(&req.title, &req.product_id)));
    let tmp = req.base_dir.join(format!(".nexusdeck-gog-{}", req.product_id));
    let dest_existed = dest.exists();
    let result = install_inner(client, &req, &dest, &tmp, emit.clone()).await;
    // Fișierele instalatorului se șterg mereu; jocul pe jumătate instalat, doar dacă folderul e nou
    let _ = fs::remove_dir_all(&tmp);
    if result.is_err() && !dest_existed {
        let _ = fs::remove_dir_all(&dest);
    }
    RUNNING.store(false, Ordering::SeqCst);
    INSTALLER_PID.store(0, Ordering::SeqCst);
    *WINE_SESSION.lock().unwrap_or_else(|e| e.into_inner()) = None;
    result
}

async fn install_inner(
    client: &reqwest::Client,
    req: &InstallRequest,
    dest: &Path,
    tmp: &Path,
    emit: impl Fn(GogInstallProgress) + Send + Sync + Clone + 'static,
) -> Result<GogGame, String> {
    let progress = |status: &str, percent: f64, message: String| GogInstallProgress {
        product_id: req.product_id.clone(),
        title: req.title.clone(),
        status: status.to_string(),
        percent,
        message,
        game: None,
    };
    let token = access_token(client).await?;
    let details: serde_json::Value = client
        .get(format!("https://api.gog.com/products/{}", req.product_id))
        .query(&[("expand", "downloads")])
        .bearer_auth(&token)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    let prefer_linux = cfg!(target_os = "linux");
    let installer = pick_installer(&details["downloads"], prefer_linux).ok_or("Jocul nu are un instalator disponibil.")?;
    let platform = if installer["os"].as_str() == Some("linux") { "linux" } else { "windows" };
    let version = installer["version"].as_str().map(str::to_string);
    let files = installer["files"].as_array().cloned().unwrap_or_default();
    let total: u64 = files.iter().filter_map(|f| f["size"].as_u64()).sum();

    fs::create_dir_all(tmp).map_err(|e| format!("{}: {}", tmp.display(), e))?;

    // 1. Descărcarea fișierelor instalatorului (setup .exe + .bin, sau .sh).
    // Clientul comun al aplicației are o limită de 10 s pe toată cererea, prea puțin pentru gigabytes:
    // aici limita e doar între două bucăți de date primite.
    let dl_client = reqwest::Client::builder()
        .user_agent(concat!("NexusDeck/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(20))
        .read_timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|e| e.to_string())?;
    let mut downloaded: u64 = 0;
    let mut last_emit = std::time::Instant::now();
    let mut last_emit_bytes: u64 = 0;
    let mut throttle = crate::throttle::Throttle::new();
    let mut local_files: Vec<PathBuf> = Vec::new();
    for f in &files {
        let link = f["downlink"].as_str().ok_or("Link de descărcare lipsă.")?;
        let real: serde_json::Value = client
            .get(link)
            .bearer_auth(&token)
            .send()
            .await
            .map_err(|e| e.to_string())?
            .json()
            .await
            .map_err(|e| format!("Linkul de descărcare GOG nu a putut fi obținut: {}", e))?;
        let url = real["downlink"].as_str().ok_or("Linkul de descărcare GOG lipsește.")?;
        let mut resp = dl_client.get(url).send().await.map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("Descărcare eșuată (HTTP {}).", resp.status()));
        }
        let name = resp
            .url()
            .path_segments()
            .and_then(|mut s| s.next_back())
            .map(|s| urlencoding::decode(s).unwrap_or_else(|_| s.to_string()))
            .filter(|s| !s.is_empty() && !s.contains(['/', '\\']))
            .unwrap_or_else(|| format!("{}.bin", f["id"].as_str().unwrap_or("part")));
        let path = tmp.join(&name);
        let mut out = std::io::BufWriter::with_capacity(1 << 20, fs::File::create(&path).map_err(|e| e.to_string())?);
        while let Some(chunk) = resp.chunk().await.map_err(|e| format!("Descărcare întreruptă: {}", e))? {
            if CANCEL.load(Ordering::SeqCst) {
                return Err("cancelled".into());
            }
            out.write_all(&chunk).map_err(|e| format!("Eroare la scrierea pe disc: {}", e))?;
            downloaded += chunk.len() as u64;
            throttle.after_chunk(chunk.len()).await;
            if last_emit.elapsed().as_millis() > 500 {
                let secs = last_emit.elapsed().as_secs_f64().max(0.001);
                let speed = (downloaded - last_emit_bytes) as f64 / secs / (1024.0 * 1024.0);
                last_emit = std::time::Instant::now();
                last_emit_bytes = downloaded;
                let pct = if total > 0 { downloaded as f64 * 100.0 / total as f64 } else { 0.0 };
                emit(progress(
                    "downloading",
                    pct.min(99.0),
                    format!("{:.1} / {:.1} GB • {:.1} MiB/s", downloaded as f64 / 1e9, total as f64 / 1e9, speed),
                ));
            }
        }
        out.flush().map_err(|e| e.to_string())?;
        local_files.push(path);
    }

    // 2. Rularea instalatorului, silențios
    emit(progress("installing", 99.0, "Se rulează instalatorul GOG...".into()));
    let setup = local_files
        .iter()
        .find(|p| {
            let n = p.to_string_lossy().to_lowercase();
            if platform == "linux" { n.ends_with(".sh") } else { n.ends_with(".exe") }
        })
        .cloned()
        .ok_or("Fișierul instalatorului nu a fost găsit după descărcare.")?;
    fs::create_dir_all(dest).map_err(|e| format!("{}: {}", dest.display(), e))?;
    let dest_for_cmd = dest.to_path_buf();
    let prefix = req.wine_prefix.clone();
    let wine = req.wine_bin.clone();
    if platform == "windows" && cfg!(not(target_os = "windows")) {
        if let Some(p) = &prefix {
            let wine_bin = wine.clone().filter(|w| !w.is_empty()).unwrap_or_else(|| "wine".into());
            let server = Path::new(&wine_bin)
                .parent()
                .filter(|d| !d.as_os_str().is_empty())
                .map(|d| d.join("wineserver").to_string_lossy().to_string())
                .unwrap_or_else(|| "wineserver".into());
            *WINE_SESSION.lock().unwrap_or_else(|e| e.into_inner()) = Some((server, p.clone()));
        }
    }
    let status = tokio::task::spawn_blocking(move || -> Result<std::process::ExitStatus, String> {
        if CANCEL.load(Ordering::SeqCst) {
            return Err("cancelled".into());
        }
        let mut cmd = build_installer_command(&setup, &dest_for_cmd, platform, prefix.as_deref(), wine.as_deref())?;
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            // Windows: instalatorul cere drepturi de administrator (ERROR_ELEVATION_REQUIRED)
            #[cfg(target_os = "windows")]
            Err(e) if e.raw_os_error() == Some(740) => elevated_installer(&setup, &dest_for_cmd)
                .spawn()
                .map_err(|e| format!("Instalatorul nu a putut fi pornit: {}", e))?,
            Err(e) => return Err(format!("Instalatorul nu a putut fi pornit: {}", e)),
        };
        INSTALLER_PID.store(child.id(), Ordering::SeqCst);
        child.wait().map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    if CANCEL.load(Ordering::SeqCst) {
        return Err("cancelled".into());
    }

    // 3. Executabilul jocului
    let inst = InstalledGog {
        path: dest.to_path_buf(),
        platform: platform.to_string(),
        wine_prefix: req.wine_prefix.as_ref().map(|p| p.to_string_lossy().to_string()),
        runner_path: req.wine_bin.clone(),
        heroic: false,
    };
    let mut game = GogGame {
        id: format!("gog_{}", req.product_id),
        product_id: req.product_id.clone(),
        title: req.title.clone(),
        ..Default::default()
    };
    apply_install(&mut game, &inst);
    if !game.installed {
        return Err(format!(
            "Instalatorul s-a încheiat ({}), dar executabilul jocului nu a fost găsit în {}.",
            status,
            dest.display()
        ));
    }
    game.install_path = Some(dest.to_string_lossy().to_string());
    game.version = version;
    Ok(game)
}

/// Versiunea instalatorului disponibil acum pentru fiecare joc: (product id, platforma instalată)
pub async fn installer_versions(
    client: &reqwest::Client,
    games: Vec<(String, String)>,
) -> Result<HashMap<String, String>, String> {
    let token = access_token(client).await?;
    let mut out = HashMap::new();
    for (product_id, platform) in games {
        let Ok(resp) = client
            .get(format!("https://api.gog.com/products/{}", product_id))
            .query(&[("expand", "downloads")])
            .bearer_auth(&token)
            .send()
            .await
        else {
            continue;
        };
        let Ok(details) = resp.json::<serde_json::Value>().await else { continue };
        let Some(inst) = pick_installer(&details["downloads"], platform == "linux") else { continue };
        if inst["os"].as_str() != Some(platform.as_str()) {
            continue;
        }
        if let Some(v) = inst["version"].as_str().filter(|v| !v.is_empty()) {
            out.insert(product_id, v.to_string());
        }
    }
    Ok(out)
}

/// Comanda instalatorului: InnoSetup (Windows) cu `/VERYSILENT /DIR=`, MojoSetup (Linux) cu `--noprompt`
fn build_installer_command(
    setup: &Path,
    dest: &Path,
    platform: &str,
    wine_prefix: Option<&Path>,
    wine_bin: Option<&str>,
) -> Result<std::process::Command, String> {
    use std::process::Command;
    if platform == "linux" {
        let mut cmd = Command::new("sh");
        cmd.arg(setup).args([
            "--",
            "--i-agree-to-all-licenses",
            "--noreadme",
            "--nooptions",
            "--noprompt",
            "--destination",
        ]);
        cmd.arg(dest);
        return Ok(cmd);
    }
    let inno_args = |dir: String| -> Vec<String> {
        vec![
            "/SP-".into(),
            "/VERYSILENT".into(),
            "/SUPPRESSMSGBOXES".into(),
            "/NORESTART".into(),
            "/NOICONS".into(),
            format!("/DIR={}", dir),
        ]
    };
    if cfg!(target_os = "windows") {
        let mut cmd = Command::new(setup);
        cmd.args(inno_args(dest.to_string_lossy().to_string()));
        return Ok(cmd);
    }
    let wine = wine_bin.filter(|w| !w.is_empty()).unwrap_or("wine");
    let prefix = wine_prefix.ok_or("Lipsește prefixul Wine pentru instalare.")?;
    fs::create_dir_all(prefix).map_err(|e| format!("{}: {}", prefix.display(), e))?;
    let mut cmd = Command::new(wine);
    cmd.arg(setup);
    cmd.args(inno_args(format!("Z:{}", dest.to_string_lossy().replace('/', "\\"))));
    cmd.env("WINEPREFIX", prefix);
    // Fără dialogurile Wine Mono / Gecko la crearea prefixului
    cmd.env("WINEDLLOVERRIDES", "mscoree,mshtml=");
    Ok(cmd)
}

/// Instalatorul pornit cu cererea UAC, prin PowerShell (`Start-Process -Verb RunAs -Wait`)
#[cfg(target_os = "windows")]
fn elevated_installer(setup: &Path, dest: &Path) -> std::process::Command {
    let quote = |s: &str| format!("'{}'", s.replace('\'', "''"));
    let args = ["/SP-", "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/NOICONS"]
        .iter()
        .map(|a| quote(a))
        .chain(std::iter::once(quote(&format!("\"/DIR={}\"", dest.to_string_lossy()))))
        .collect::<Vec<_>>()
        .join(",");
    let mut cmd = std::process::Command::new("powershell");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        &format!(
            "Start-Process -FilePath {} -ArgumentList {} -Verb RunAs -Wait",
            quote(&setup.to_string_lossy()),
            args
        ),
    ]);
    cmd
}

/// Ce cere interfața pentru o instalare (sau actualizare) GOG
#[derive(Debug, Clone, Default, Deserialize)]
pub struct InstallParams {
    pub product_id: String,
    pub game_title: String,
    pub install_dir: Option<String>,
    pub prefix_base: Option<String>,
    /// Actualizare: folderul jocului instalat și prefixul / runner-ul lui
    pub update_path: Option<String>,
    pub wine_prefix: Option<String>,
    pub runner_path: Option<String>,
}

/// Instalarea completă: alege folderul, prefixul și runner-ul, descarcă și rulează instalatorul,
/// apoi trimite starea finală (completed / cancelled / error) pe `gog-install-progress`.
pub async fn install_game(events: &crate::events::Events, params: InstallParams) -> Result<GogGame, String> {
    use crate::launch::resolve_tilde;

    let InstallParams { product_id, game_title, install_dir, prefix_base, update_path, wine_prefix, runner_path } = params;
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
        let runners = crate::runners::collect_available_runners();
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
            .unwrap_or_else(|| crate::fsutil::prefix_base_dir(prefix_base.as_deref()).join("GOG").join(&product_id));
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
    let req = InstallRequest {
        product_id: product_id.clone(),
        title: game_title.clone(),
        base_dir,
        wine_prefix,
        wine_bin,
        dest_override,
    };
    let ev = events.clone();
    let emit = move |p: GogInstallProgress| {
        let _ = ev.emit("gog-install-progress", p);
    };
    let result = install(&crate::http::client(), req, emit.clone()).await;
    let base = GogInstallProgress {
        product_id,
        title: game_title,
        status: String::new(),
        percent: 0.0,
        message: String::new(),
        game: None,
    };
    match &result {
        Ok(game) => emit(GogInstallProgress { status: "completed".into(), percent: 100.0, game: Some(game.clone()), ..base }),
        Err(e) if e == "cancelled" => emit(GogInstallProgress { status: "cancelled".into(), ..base }),
        Err(e) => emit(GogInstallProgress { status: "error".into(), message: e.clone(), ..base }),
    }
    result
}

/// Șterge un joc GOG instalat prin NexusDeck (folderul jocului și prefixul lui).
/// Refuză folderele care nu arată ca un joc GOG.
pub fn uninstall_blocking(install_path: String, wine_prefix: Option<String>) -> Result<(), String> {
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
    crate::fsutil::remove_dir_if_safe(&dir);
    if let Some(prefix) = wine_prefix.filter(|p| p.contains("/GOG/")) {
        crate::fsutil::remove_dir_if_safe(Path::new(&prefix));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_the_code_from_the_redirect_url() {
        assert_eq!(
            extract_code("https://embed.gog.com/on_login_success?origin=client&code=AbC-123_x").as_deref(),
            Some("AbC-123_x")
        );
        assert_eq!(extract_code("  AbC123 ").as_deref(), Some("AbC123"));
        assert_eq!(extract_code("code=; rm -rf /"), None);
        assert_eq!(extract_code(""), None);
    }

    #[test]
    fn picks_native_linux_installer_then_windows_in_english() {
        let d: serde_json::Value = serde_json::json!({"installers": [
            {"os": "windows", "language": "de", "id": "w_de"},
            {"os": "windows", "language": "en", "id": "w_en"},
            {"os": "linux", "language": "en", "id": "l_en"}
        ]});
        assert_eq!(pick_installer(&d, true).unwrap()["id"], "l_en");
        assert_eq!(pick_installer(&d, false).unwrap()["id"], "w_en");
        let win_only: serde_json::Value = serde_json::json!({"installers": [{"os": "windows", "language": "fr", "id": "w_fr"}]});
        assert_eq!(pick_installer(&win_only, true).unwrap()["id"], "w_fr");
    }

    #[test]
    fn finds_the_primary_play_task() {
        let d = std::env::temp_dir().join(format!("nd_gog_{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("bin")).unwrap();
        fs::write(d.join("bin/witcher.exe"), b"x").unwrap();
        fs::write(d.join("launcher.exe"), b"x").unwrap();
        fs::write(
            d.join("goggame-1207658924.info"),
            r#"{"playTasks":[{"type":"FileTask","path":"launcher.exe"},{"isPrimary":true,"type":"FileTask","path":"bin\\witcher.exe","arguments":"-x"}]}"#,
        )
        .unwrap();
        let (exe, args) = play_task(&d, "1207658924", "windows").unwrap();
        let _ = fs::remove_dir_all(&d);
        assert!(exe.ends_with("bin/witcher.exe"));
        assert_eq!(args.as_deref(), Some("-x"));
    }

    #[test]
    fn folder_names_are_safe() {
        assert_eq!(safe_folder_name("The Witcher: Enhanced Edition", "1"), "The Witcher_ Enhanced Edition");
        assert_eq!(safe_folder_name("../..", "7"), "gog_7");
    }
}
