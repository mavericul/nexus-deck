// Actualizările aplicației (checkForAppUpdates / installPendingAppUpdate din aplicația 1.x).
//
// Verificarea: cel mai nou release native-v* din GitHub Releases, la 4 s după pornire, din Launcher
// Config și din setările rapide (Big Picture). Cât timp există o versiune nouă, lângă Launcher
// Config apare indicatorul verde.
//
// Instalarea: doar când aplicația rulează ca AppImage ($APPIMAGE). AppImage-ul nou se descarcă
// lângă cel curent, se verifică cu fișierul .sha256 din același release, îl înlocuiește (rename
// atomic) și aplicația repornește. Pentru .tar.gz / PKGBUILD fișierele sunt ale sistemului, deci
// butonul deschide pagina release-ului.

use super::*;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

const RELEASES_API: &str = "https://api.github.com/repos/mavericul/nexus-deck/releases?per_page=40";

#[derive(Clone, Default)]
pub struct Release {
    pub version: String,
    /// pagina release-ului
    pub page: String,
    pub notes: String,
    /// Pachetul care se poate instala din aplicație: AppImage-ul pe Linux, installer-ul pe
    /// Windows (adresa lui, adresa fișierului .sha256)
    pub package: Option<(String, String)>,
}

/// De unde s-a cerut verificarea (ce mesaje se arată)
#[derive(Clone, Copy, PartialEq)]
pub enum Origin {
    /// La pornire: doar notificarea, dacă există o versiune nouă
    Startup,
    /// Butonul din Launcher Config: starea scrisă în fereastră
    Config,
    /// Setările rapide din Big Picture: rezultatul ca notificare
    Quick,
    /// La fiecare 6 ore, cât timp aplicația rulează (de ex. în tray): silențios, și anunță o
    /// versiune nouă o singură dată (nu redeschide cardul după „Install later”)
    Periodic,
}

thread_local! {
    static PENDING: std::cell::RefCell<Option<Release>> = const { std::cell::RefCell::new(None) };
    /// Progresul instalării pentru setările rapide: (procent, sau -1 când nu se instalează)
    static PROGRESS: std::cell::Cell<i32> = const { std::cell::Cell::new(-1) };
}
static CHECKING: AtomicBool = AtomicBool::new(false);
static INSTALLING: AtomicBool = AtomicBool::new(false);

/// Versiunea nouă găsită (dacă există)
pub fn pending() -> Option<Release> {
    PENDING.with(|p| p.borrow().clone())
}

/// Procentul descărcării în curs, pentru setările rapide
pub fn progress() -> Option<i32> {
    let p = PROGRESS.with(|p| p.get());
    (p >= 0).then_some(p)
}

/// Calea AppImage-ului care rulează acum (variabila pusă de runtime-ul AppImage)
pub fn appimage_path() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("APPIMAGE")?);
    p.is_file().then_some(p)
}

/// Windows: aplicația a fost instalată cu installer-ul (are dezinstalatorul Inno Setup lângă ea);
/// varianta portabilă (.zip) nu se actualizează singură
pub fn installed_with_setup() -> bool {
    cfg!(windows) && std::env::current_exe().ok().and_then(|e| Some(e.parent()?.join("unins000.exe").is_file())).unwrap_or(false)
}

/// Se poate instala din aplicație: rulează ca AppImage (sau instalată cu installer-ul pe Windows)
/// și release-ul are pachetul potrivit, cu .sha256
pub fn can_install(rel: &Release) -> bool {
    rel.package.is_some() && (appimage_path().is_some() || installed_with_setup())
}

/// Numele pachetului potrivit pentru sistemul curent
fn is_package(name: &str, windows: bool) -> bool {
    if windows {
        name.ends_with("-x64-setup.exe")
    } else {
        name.ends_with(".AppImage") && name.contains(std::env::consts::ARCH)
    }
}

// ---------------------------------------------------------------------------------------------
// Versiuni
// ---------------------------------------------------------------------------------------------

/// „2.0.0-beta.1” → ([2,0,0], Some(["beta", "1"])); fără sufix e mai nou decât orice pre-release
fn parse_version(v: &str) -> ([u64; 3], Option<Vec<String>>) {
    let v = v.trim().trim_start_matches('v');
    let (core, pre) = match v.split_once('-') {
        Some((c, p)) => (c, Some(p.split('.').map(str::to_string).collect())),
        None => (v, None),
    };
    let mut n = [0u64; 3];
    for (i, part) in core.split('.').take(3).enumerate() {
        n[i] = part.parse().unwrap_or(0);
    }
    (n, pre)
}

pub(crate) fn version_newer(a: &str, b: &str) -> bool {
    use std::cmp::Ordering;
    let (an, ap) = parse_version(a);
    let (bn, bp) = parse_version(b);
    match an.cmp(&bn) {
        Ordering::Greater => return true,
        Ordering::Less => return false,
        Ordering::Equal => {}
    }
    match (ap, bp) {
        (None, Some(_)) => true,
        (Some(_), None) | (None, None) => false,
        (Some(x), Some(y)) => {
            for (p, q) in x.iter().zip(y.iter()) {
                let o = match (p.parse::<u64>(), q.parse::<u64>()) {
                    (Ok(i), Ok(j)) => i.cmp(&j),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    _ => p.cmp(q),
                };
                if o != Ordering::Equal {
                    return o == Ordering::Greater;
                }
            }
            x.len() > y.len()
        }
    }
}

// ---------------------------------------------------------------------------------------------
// GitHub Releases
// ---------------------------------------------------------------------------------------------

fn get(url: &str) -> Result<ureq::http::Response<ureq::Body>, String> {
    ureq::get(url)
        .header("User-Agent", "NexusDeck-Launcher")
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| e.to_string())
}

/// Cel mai nou release native-v* publicat (fără draft-uri)
fn latest_release(list: &Value) -> Option<Release> {
    let mut best: Option<Release> = None;
    for r in list.as_array().into_iter().flatten() {
        if r["draft"].as_bool() == Some(true) {
            continue;
        }
        let Some(ver) = r["tag_name"].as_str().and_then(|t| t.strip_prefix("native-v")) else { continue };
        if best.as_ref().is_some_and(|b| !version_newer(ver, &b.version)) {
            continue;
        }
        let assets: Vec<&Value> = r["assets"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
        let url_of = |name: &str| {
            assets.iter().find(|a| a["name"].as_str() == Some(name)).and_then(|a| a["browser_download_url"].as_str()).map(str::to_string)
        };
        let package = assets
            .iter()
            .filter_map(|a| a["name"].as_str())
            .find(|n| is_package(n, cfg!(windows)))
            .and_then(|n| Some((url_of(n)?, url_of(&format!("{n}.sha256"))?)));
        best = Some(Release {
            version: ver.to_string(),
            page: r["html_url"].as_str().unwrap_or("").to_string(),
            notes: r["body"].as_str().unwrap_or("").trim().to_string(),
            package,
        });
    }
    best
}

fn fetch_latest() -> Result<Option<Release>, String> {
    // NEXUSDECK_UPDATE_API: altă sursă pentru teste (un server local)
    let api = std::env::var("NEXUSDECK_UPDATE_API").unwrap_or_else(|_| RELEASES_API.to_string());
    let text = get(&api)?.body_mut().with_config().limit(20 * 1024 * 1024).read_to_string().map_err(|e| e.to_string())?;
    let list: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok(latest_release(&list))
}

/// Textul fără etichetele HTML (cheile din aplicație au un <span> colorat)
fn plain(html: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for c in html.chars() {
        match c {
            '<' => tag = true,
            '>' => tag = false,
            c if !tag => out.push(c),
            _ => {}
        }
    }
    out
}

/// Starea din Launcher Config și indicatorul din bara laterală
fn push_state(ui: &AppWindow) {
    let d = ui.global::<Desk>();
    match pending() {
        Some(rel) => {
            d.set_app_update(rel.version.clone().into());
            d.set_cfg_upd_url(rel.page.clone().into());
            d.set_cfg_upd_can_install(can_install(&rel));
            d.set_cfg_upd_notes(if rel.notes.is_empty() { t("modal.cfg.default_notes") } else { rel.notes.clone() }.into());
        }
        None => {
            d.set_app_update(SharedString::new());
            d.set_cfg_upd_url(SharedString::new());
            d.set_cfg_upd_can_install(false);
            d.set_cfg_upd_notes(SharedString::new());
        }
    }
}

pub fn check(ui: &AppWindow, origin: Origin) {
    if CHECKING.swap(true, Ordering::SeqCst) || INSTALLING.load(Ordering::SeqCst) {
        return;
    }
    let d = ui.global::<Desk>();
    d.set_cfg_upd_busy(true);
    if origin == Origin::Config {
        d.set_cfg_upd_state(0);
        d.set_cfg_upd_status(t("modal.cfg.checking_github").into());
    }
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let res = fetch_latest();
        let _ = slint::invoke_from_event_loop(move || {
            CHECKING.store(false, Ordering::SeqCst);
            let Some(ui) = weak.upgrade() else { return };
            let d = ui.global::<Desk>();
            d.set_cfg_upd_busy(false);
            let cur = env!("CARGO_PKG_VERSION");
            let silent = matches!(origin, Origin::Startup | Origin::Periodic);
            match res {
                Ok(Some(rel)) if version_newer(&rel.version, cur) => {
                    let ver = rel.version.clone();
                    let known = PENDING.with(|p| p.borrow().as_ref().is_some_and(|r| r.version == ver));
                    PENDING.with(|p| *p.borrow_mut() = Some(rel));
                    d.set_cfg_upd_status(plain(&tv("modal.cfg.update_available_html", &[("version", &ver)])).into());
                    d.set_cfg_upd_state(1);
                    // În vederea desktop: cardul din dreapta-jos (Install now / Install later);
                    // din Launcher Config starea apare deja în fereastră; în Big Picture, notificarea
                    if !(origin == Origin::Periodic && known) && origin != Origin::Config {
                        crate::notify::send(&ui, &t("notify.app_update"), &tv("toast.update_available", &[("version", &ver)]));
                    }
                    if origin == Origin::Periodic && known {
                        // deja anunțată: indicatorul din Launcher Config rămâne, fără card nou
                    } else if super::is_active() {
                        if origin != Origin::Config {
                            d.set_upd_open(true);
                        }
                    } else {
                        crate::toast(&ui, &tv("toast.update_available", &[("version", &ver)]));
                    }
                }
                Ok(_) => {
                    PENDING.with(|p| *p.borrow_mut() = None);
                    if !silent {
                        d.set_cfg_upd_status(t("modal.cfg.latest_version").into());
                        d.set_cfg_upd_state(2);
                        if origin == Origin::Quick {
                            crate::toast(&ui, &t("modal.cfg.latest_version"));
                        }
                    }
                }
                Err(e) => {
                    eprintln!("[nexusdeck] verificarea actualizărilor: {e}");
                    if !silent {
                        d.set_cfg_upd_status(t("modal.cfg.check_failed").into());
                        d.set_cfg_upd_state(3);
                        if origin == Origin::Quick {
                            crate::toast(&ui, &t("modal.cfg.check_failed"));
                        }
                    }
                }
            }
            push_state(&ui);
            crate::quick::refresh(&ui);
        });
    });
}

/// Butoanele cardului „NexusDeck vX e disponibil”
pub fn card_action(ui: &AppWindow, action: &str) {
    let d = ui.global::<Desk>();
    match action {
        "install" => {
            // Fără instalare din aplicație se deschide doar pagina release-ului: cardul se închide
            if !pending().is_some_and(|r| can_install(&r)) {
                d.set_upd_open(false);
            }
            install(ui);
        }
        _ => d.set_upd_open(false),
    }
}

/// Pagina release-ului în browser (când nu se poate instala din aplicație)
pub fn open_page(url: &str) {
    if url.is_empty() {
        return;
    }
    let url = url.to_string();
    std::thread::spawn(move || {
        if let Ok(mut c) = crate::opener().arg(&url).spawn() {
            let _ = c.wait();
        }
    });
}

// ---------------------------------------------------------------------------------------------
// Instalarea (AppImage)
// ---------------------------------------------------------------------------------------------

/// Suma SHA-256 a unui fișier (sha256sum din coreutils; pe Windows certutil)
#[cfg(windows)]
fn sha256_of(path: &Path) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new("certutil")
        .args(["-hashfile".as_ref(), path.as_os_str(), "SHA256".as_ref()])
        .creation_flags(0x0800_0000)
        .output()
        .map_err(|e| format!("certutil: {e}"))?;
    // a doua linie e suma (versiunile vechi o scriu cu spații între octeți)
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.replace(' ', "").to_lowercase())
        .find(|l| l.len() == 64 && l.chars().all(|c| c.is_ascii_hexdigit()))
        .ok_or_else(|| "certutil: no SHA-256 in the output".to_string())
}

#[cfg(not(windows))]
fn sha256_of(path: &Path) -> Result<String, String> {
    let out = std::process::Command::new("sha256sum").arg(path).output().map_err(|e| format!("sha256sum: {e}"))?;
    if !out.status.success() {
        return Err(format!("sha256sum: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    String::from_utf8_lossy(&out.stdout).split_whitespace().next().map(str::to_lowercase).ok_or_else(|| "sha256sum".to_string())
}

/// Descarcă AppImage-ul nou lângă cel curent, îl verifică și îl pune în locul lui
fn download_and_replace(url: &str, sha_url: &str, target: &Path, progress: impl Fn(u64, u64)) -> Result<(), String> {
    let sha_text = get(sha_url)?.body_mut().read_to_string().map_err(|e| e.to_string())?;
    let expected = sha_text.split_whitespace().next().unwrap_or("").to_lowercase();
    if expected.len() != 64 || !expected.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("invalid .sha256 file".into());
    }
    let dir = target.parent().ok_or("AppImage path")?;
    let name = target.file_name().and_then(|n| n.to_str()).unwrap_or("NexusDeck.AppImage");
    // În același folder, ca rename-ul de la final să fie atomic (același sistem de fișiere)
    let tmp = dir.join(format!(".{name}.update"));
    let res = (|| {
        let mut resp = get(url)?;
        let total = resp.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok()).unwrap_or(0);
        let mut reader = resp.body_mut().as_reader();
        let mut file = std::fs::File::create(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
        let mut buf = vec![0u8; 256 * 1024];
        let mut done = 0u64;
        loop {
            let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            done += n as u64;
            progress(done, total);
        }
        file.sync_all().map_err(|e| e.to_string())?;
        drop(file);
        if total > 0 && done != total {
            return Err(format!("incomplete download ({done} / {total} bytes)"));
        }
        let got = sha256_of(&tmp)?;
        if got != expected {
            return Err("SHA-256 mismatch".into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
        }
        if cfg!(windows) {
            let _ = std::fs::remove_file(target);
        }
        std::fs::rename(&tmp, target).map_err(|e| format!("{}: {e}", target.display()))
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

fn set_progress(ui: &AppWindow, pct: i32, label: String) {
    PROGRESS.with(|p| p.set(pct));
    let d = ui.global::<Desk>();
    d.set_cfg_upd_progress(pct.max(0) as f32 / 100.0);
    d.set_cfg_upd_progress_label(label.into());
    crate::quick::refresh(ui);
}

/// Unde se descarcă pachetul: peste AppImage-ul curent, sau installer-ul în folderul temporar
fn install_target() -> Option<PathBuf> {
    if installed_with_setup() {
        return Some(std::env::temp_dir().join("NexusDeck-update-setup.exe"));
    }
    appimage_path()
}

/// Windows: installer-ul rulează fără întrebări, închide aplicația, o actualizează și o repornește
/// (/RELAUNCH=1, vezi packaging/windows/nexusdeck.iss)
fn run_setup(ui: &AppWindow, setup: &Path) -> Result<(), String> {
    std::process::Command::new(setup)
        .args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/RELAUNCH=1"])
        .spawn()
        .map_err(|e| format!("{}: {e}", setup.display()))?;
    let _ = ui.hide();
    let _ = slint::quit_event_loop();
    Ok(())
}

/// „Download & Install”: AppImage-ul (sau installer-ul pe Windows) se actualizează și aplicația
/// repornește; altfel pagina release-ului
pub fn install(ui: &AppWindow) {
    let Some(rel) = pending() else { return };
    let (Some((url, sha_url)), Some(target)) = (rel.package.clone(), install_target()) else {
        open_page(&rel.page);
        return;
    };
    if INSTALLING.swap(true, Ordering::SeqCst) {
        return;
    }
    let d = ui.global::<Desk>();
    d.set_cfg_upd_installing(true);
    d.set_cfg_upd_failed(false);
    set_progress(ui, 0, "0%".into());
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let last = std::cell::Cell::new((-1i64, std::time::Instant::now()));
        let w = weak.clone();
        let res = download_and_replace(&url, &sha_url, &target, |done, total| {
            // cel mult o actualizare la 1% / 150 ms
            let pct = if total > 0 { (done * 100 / total) as i64 } else { -((done / (1024 * 1024)) as i64) - 2 };
            let (prev, at) = last.get();
            if pct == prev || at.elapsed() < std::time::Duration::from_millis(150) {
                return;
            }
            last.set((pct, std::time::Instant::now()));
            let w = w.clone();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = w.upgrade() else { return };
                if pct >= 0 {
                    set_progress(&ui, pct as i32, format!("{pct}%"));
                } else {
                    let mb = format!("{:.1}", done as f64 / (1024.0 * 1024.0));
                    set_progress(&ui, 0, tv("modal.cfg.mb_downloaded", &[("mb", &mb)]));
                }
            });
        });
        let _ = slint::invoke_from_event_loop(move || {
            INSTALLING.store(false, Ordering::SeqCst);
            let Some(ui) = weak.upgrade() else { return };
            let d = ui.global::<Desk>();
            match res {
                Ok(()) => {
                    set_progress(&ui, 100, t("modal.cfg.installing_pct"));
                    d.set_cfg_upd_status(t("modal.cfg.update_restarting").into());
                    crate::toast(&ui, &t("modal.cfg.update_restarting"));
                    let weak = ui.as_weak();
                    Timer::single_shot(Duration::from_millis(1200), move || {
                        let Some(ui) = weak.upgrade() else { return };
                        if installed_with_setup() {
                            if let Err(e) = run_setup(&ui, &target) {
                                eprintln!("[nexusdeck] installer-ul nu a pornit: {e}");
                                crate::toast(&ui, &tv("modal.cfg.update_failed", &[("err", &e)]));
                            }
                        } else {
                            crate::restart_app(&ui);
                        }
                    });
                }
                Err(e) => {
                    eprintln!("[nexusdeck] actualizarea a eșuat: {e}");
                    PROGRESS.with(|p| p.set(-1));
                    d.set_cfg_upd_installing(false);
                    d.set_cfg_upd_failed(true);
                    let msg = tv("modal.cfg.update_failed", &[("err", &e)]);
                    d.set_cfg_upd_status(msg.clone().into());
                    d.set_cfg_upd_state(3);
                    crate::toast(&ui, &msg);
                    crate::quick::refresh(&ui);
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(version_newer("2.0.0", "2.0.0-beta.1"));
        assert!(version_newer("2.0.0-beta.2", "2.0.0-beta.1"));
        assert!(version_newer("2.0.0-beta.10", "2.0.0-beta.9"));
        assert!(version_newer("2.0.0-rc.1", "2.0.0-beta.3"));
        assert!(version_newer("2.1.0", "2.0.9"));
        assert!(!version_newer("2.0.0-beta.1", "2.0.0-beta.1"));
        assert!(!version_newer("1.9.9", "2.0.0-beta.1"));
    }

    #[test]
    fn package_names() {
        assert!(is_package("NexusDeck-2.0.0-x64-setup.exe", true));
        assert!(!is_package("nexusdeck-2.0.0-x86_64-windows.zip", true));
        assert!(!is_package("NexusDeck-2.0.0-x64-setup.exe.sha256", true));
        let img = format!("NexusDeck-2.0.0-{}.AppImage", std::env::consts::ARCH);
        assert!(is_package(&img, false));
        assert!(!is_package(&format!("{img}.sha256"), false));
        assert!(!is_package("NexusDeck-2.0.0-x64-setup.exe", false));
    }

    #[test]
    fn picks_newest_release_and_its_appimage() {
        let arch = std::env::consts::ARCH;
        let list = serde_json::json!([
            { "tag_name": "v1.7.3", "html_url": "a", "assets": [] },
            { "tag_name": "native-v2.0.0-beta.3", "draft": true, "html_url": "d", "assets": [] },
            { "tag_name": "native-v2.0.0-beta.2", "html_url": "b2", "body": " notes ", "assets": [
                { "name": format!("NexusDeck-2.0.0-beta.2-{arch}.AppImage"), "browser_download_url": "img" },
                { "name": format!("NexusDeck-2.0.0-beta.2-{arch}.AppImage.sha256"), "browser_download_url": "sha" },
                { "name": "nexusdeck-2.0.0-beta.2.tar.gz", "browser_download_url": "tgz" }
            ]},
            { "tag_name": "native-v2.0.0-beta.1", "html_url": "b1", "assets": [] }
        ]);
        let r = latest_release(&list).unwrap();
        assert_eq!(r.version, "2.0.0-beta.2");
        assert_eq!(r.page, "b2");
        assert_eq!(r.notes, "notes");
        assert_eq!(r.package, Some(("img".to_string(), "sha".to_string())));
    }

    #[test]
    fn release_without_checksum_cannot_be_installed() {
        let arch = std::env::consts::ARCH;
        let list = serde_json::json!([{ "tag_name": "native-v2.0.0", "html_url": "p", "assets": [
            { "name": format!("NexusDeck-2.0.0-{arch}.AppImage"), "browser_download_url": "img" }
        ]}]);
        assert_eq!(latest_release(&list).unwrap().package, None);
    }
}
