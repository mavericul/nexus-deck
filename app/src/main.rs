// Prototip: Big Picture din NexusDeck cu interfață nativă Slint (fără WebView), peste nexusdeck-core.
// Folosește biblioteca reală (~/.config/nexusdeck/games.json), tema și limba alese în aplicație și
// face aceleași lucruri ca Big Picture-ul din aplicație: file, nivelurile din Emulare și magazine,
// opțiunile jocului (Manage, Properties), jurnalul ultimei lansări, pornirea și oprirea jocurilor,
// căutarea cu tastatura virtuală, setările rapide și instalarea jocurilor Epic / GOG.
//
// Rulare:  cargo run --release                     (ecran complet)
//          cargo run --release -- --windowed
//          cargo run --release -- --theme cyber-crimson --lang ro
// Pe Windows: aplicație cu fereastră, fără consola neagră alături
#![cfg_attr(windows, windows_subsystem = "windows")]

slint::include_modules!();

mod backdrop;
mod core_msgs;
mod desktop;
mod installs;
mod lucide;
mod notify;
mod preflight;
mod instance;
mod pattern;
mod quick;
mod search;
mod sysmon;
mod tray;
mod ui_settings;
#[cfg(target_os = "linux")]
mod wayland_dnd;

use nexusdeck_core::emulation::{self, EmulationOverview};
use nexusdeck_core::events::Events;
use nexusdeck_core::library::{self, Game};
use nexusdeck_core::runners::{self, RunnerInfo};
use nexusdeck_core::{device, launch, launch_log, steam, uisound};
use serde_json::{json, Value};
use slint::{Color, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, Timer, TimerMode, VecModel};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use ui_settings::{parse_color, I18n};

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

fn arg_value(name: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

// ---------------------------------------------------------------------------------------------
// Biblioteca (aceleași reguli ca src/main.js)
// ---------------------------------------------------------------------------------------------

fn is_tool(g: &Game) -> bool {
    let t = g.title.to_lowercase();
    ["proton", "steam linux runtime", "steamworks", "steamvr"].iter().any(|k| t.contains(k))
}

fn listed(g: &Game) -> bool {
    g.hidden != Some(true) && !is_tool(g)
}

fn is_emulated(g: &Game) -> bool {
    g.source.as_deref() == Some("emulator") || g.id.starts_with("emu_")
}

fn extra_str<'a>(g: &'a Game, key: &str) -> &'a str {
    g.extra.get(key).and_then(|v| v.as_str()).unwrap_or("")
}

fn system_of(g: &Game) -> String {
    extra_str(g, "system").to_string()
}

/// getSourceTag
/// Eticheta afișată a sursei: jocurile adăugate manual (LUTRIS intern) apar ca SIDELOADED
pub fn display_tag(tag: &str) -> &str {
    if tag == "LUTRIS" { "SIDELOADED" } else { tag }
}

fn source_tag(g: &Game) -> &'static str {
    if is_emulated(g) {
        return "EMULATOR";
    }
    if let Some(src) = g.source.as_deref().map(str::to_lowercase) {
        if src == "steam" || g.exe_path.starts_with("steam://") {
            return "STEAM";
        }
        match src.as_str() {
            "epic" => return "EPIC",
            "gog" => return "GOG",
            "itch" => return "ITCH",
            "amazon" => return "AMAZON",
            "ea" => return "EA",
            "ubisoft" => return "UBISOFT",
            "battlenet" => return "BATTLENET",
            "heroic" => return "HEROIC",
            "lutris" => return "LUTRIS",
            "custom" => return if is_linux_native(g) { "NATIVE" } else { "CUSTOM" },
            _ => {}
        }
        if g.exe_path.starts_with("heroic://") {
            return "HEROIC";
        }
        if g.exe_path.starts_with("lutris:") {
            return "LUTRIS";
        }
    }
    if g.runner_path == "/usr/bin/wine" {
        return "WINE";
    }
    if g.runner_path.contains("lutris") {
        return "LUTRIS";
    }
    if g.runner_path.contains("Proton") {
        return "PROTON";
    }
    "NATIVE"
}

/// Un joc Linux nativ adăugat de mână: runner-ul „Linux Native”, sau (jocurile adăugate înainte
/// de opțiune) un executabil care nu e .exe, pe care lansarea îl pornea oricum direct
fn is_linux_native(g: &Game) -> bool {
    if win_ui() || is_emulated(g) {
        return false;
    }
    let exe = g.exe_path.to_lowercase();
    g.runner_path == "native" || (!exe.is_empty() && !exe.contains("://") && !exe.ends_with(".exe"))
}

fn is_gog(g: &Game) -> bool {
    source_tag(g) == "GOG" || g.id.starts_with("gog_")
}

fn is_itch(g: &Game) -> bool {
    source_tag(g) == "ITCH" || g.id.starts_with("itch_")
}

fn is_amazon(g: &Game) -> bool {
    source_tag(g) == "AMAZON" || g.id.starts_with("amazon_")
}

/// Șterge fișierele unui joc instalat dintr-un magazin (sau dintr-un folder oarecare)
fn uninstall_files_blocking(g: &Game) -> Result<(), String> {
    if source_tag(g) == "EPIC" || g.id.starts_with("epic_") {
        nexusdeck_core::epic_install::uninstall_blocking(g.id.clone(), g.exe_path.clone())
    } else if is_gog(g) {
        nexusdeck_core::gog::uninstall_blocking(extra_str(g, "gog_install_path").to_string(), g.wine_prefix.clone())
    } else if is_itch(g) {
        nexusdeck_core::itch::uninstall_blocking(extra_str(g, "itch_install_path"), g.wine_prefix.as_deref())
    } else if matches!(source_tag(g), "EA" | "UBISOFT" | "BATTLENET") {
        // Fișierele lor le gestionează aplicația oficială (și folderul aplicației nu se șterge)
        let app = nexusdeck_core::launchers::display_name(g.source.as_deref().unwrap_or(""));
        Err(format!("Dezinstalează jocul din {}, apoi resincronizează.", app))
    } else if is_amazon(g) {
        nexusdeck_core::amazon::uninstall_blocking(g.id.trim_start_matches("amazon_"), g.wine_prefix.as_deref())
    } else {
        nexusdeck_core::fsutil::uninstall_game_files_blocking(g.exe_path.clone(), g.wine_prefix.clone())
    }
}

fn sys_short(id: &str) -> String {
    emulation::system_def(id).map(|s| s.short.to_string()).unwrap_or_else(|| id.to_uppercase())
}

fn sys_name(id: &str) -> String {
    emulation::system_def(id).map(|s| s.name.to_string()).unwrap_or_else(|| sys_short(id))
}

fn emulator_name(id: &str) -> String {
    emulation::emulator_def(id).map(|e| e.name.to_string()).unwrap_or_else(|| id.to_string())
}

/// Adresele de artwork pe care le știm încărca: http(s), data:, fișiere locale (cale, file://,
/// sau forma convertFileSrc a WebView-ului: asset://localhost/... / http://asset.localhost/...)
fn usable_art(u: &str) -> bool {
    let u = u.trim();
    u.starts_with("http") || u.starts_with("data:image/") || u.starts_with("file://") || u.starts_with("asset://") || u.starts_with('/') || u.starts_with("~/")
}

fn cover_of(g: &Game) -> Option<String> {
    g.cover_url.clone().filter(|u| usable_art(u))
}

/// Interfața de Windows: fără opțiunile care țin doar de Linux (Wine/Proton, GameMode, MangoHud,
/// Flatpak...). NEXUSDECK_WINDOWS_UI o arată și pe Linux, pentru verificarea aspectului.
pub fn win_ui() -> bool {
    cfg!(windows) || std::env::var_os("NEXUSDECK_WINDOWS_UI").is_some()
}

/// Deschide un link, un folder sau un URI (steam://) cu aplicația implicită a sistemului:
/// xdg-open pe Linux, explorer pe Windows
pub fn opener() -> std::process::Command {
    std::process::Command::new(if cfg!(windows) { "explorer" } else { "xdg-open" })
}

/// Artwork-ul mare pentru fundal: bannerul, apoi eroul Steam, apoi coperta
fn hero_of(g: &Game) -> Option<String> {
    g.banner_url
        .clone()
        .filter(|u| usable_art(u))
        .or_else(|| g.steam_id().map(|id| format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{id}/library_hero.jpg")))
        .or_else(|| cover_of(g))
}

fn load_library() -> (Vec<Game>, bool) {
    // O bibliotecă goală rămâne goală (un utilizator nou nu trebuie să vadă jocuri demo)
    let mut games = library::load_games().unwrap_or_default();
    // Coperta unui joc Steam care e de fapt a altui joc Steam (căutarea veche după titlu lua
    // primul rezultat, ex. editorul în loc de Football Manager 2024): coperta jocului însuși.
    // Dacă adresa veche nu mai există, încărcarea o înlocuiește cu cea actuală.
    let mut fixed = false;
    for g in games.iter_mut() {
        let Some(id) = g.steam_id() else { continue };
        let other = g.cover_url.as_deref().and_then(nexusdeck_core::covers::steam_asset_in_url);
        if matches!(other, Some((cid, nexusdeck_core::covers::SteamAsset::Capsule)) if cid != id) {
            g.cover_url = Some(format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{id}/library_600x900.jpg"));
            fixed = true;
        }
    }
    if fixed {
        let _ = library::save_games(&games);
    }
    // „Continue” are sens din prima zi: ultima rulare și orele din Steam (doar în memorie)
    let history = steam::play_history();
    for g in games.iter_mut() {
        if let Some((last, minutes)) = g.steam_id().and_then(|id| history.get(&id)) {
            g.merge_steam_history(*last, *minutes);
        }
    }
    (games, false)
}

/// formatPlaytime: „144h 10m” / „25m”
fn fmt_playtime(min: u64) -> String {
    // „2h” la ore întregi, ca pe carduri (nu „2h 0m”)
    if min == 0 {
        String::new()
    } else if min >= 60 && min % 60 == 0 {
        format!("{}h", min / 60)
    } else if min >= 60 {
        format!("{}h {}m", min / 60, min % 60)
    } else {
        format!("{min}m")
    }
}

/// relativeTime din gamepage.js (Intl.RelativeTimeFormat, numeric: "auto"); textele sunt în i18n.json (rel.*)
fn relative_time(ms: u64, lang: &str, tr: &I18n) -> String {
    let diff = now_ms().saturating_sub(ms) / 1000;
    if diff < 90 {
        return tr.t("game.just_now");
    }
    let steps: [(u64, u64, usize); 7] = [
        (60, 1, 0),
        (3600, 60, 1),
        (86_400, 3600, 2),
        (86_400 * 7, 86_400, 3),
        (86_400 * 30, 86_400 * 7, 4),
        (86_400 * 365, 86_400 * 30, 5),
        (u64::MAX, 86_400 * 365, 6),
    ];
    let (_, unit, which) = steps.iter().copied().find(|(limit, _, _)| diff < *limit).unwrap();
    let mut n = ((diff as f64) / unit as f64).round() as u64;
    let mut which = which;
    // „ieri”, nu „acum 14 ore”
    if which == 2 && diff >= 3600 * 6 {
        let today = chrono::Local::now().date_naive();
        let day = chrono::DateTime::from_timestamp_millis(ms as i64).map(|d| d.with_timezone(&chrono::Local).date_naive());
        if day.is_some_and(|d| d != today) {
            which = 3;
            n = 1;
        }
    }
    let _ = lang;
    if n == 1 && which >= 3 {
        return tr.t(["rel.yesterday", "rel.last_week", "rel.last_month", "rel.last_year"][which - 3]);
    }
    let key = ["rel.second", "rel.minute", "rel.hour", "rel.day", "rel.week", "rel.month", "rel.year"][which];
    tr.tv(key, &[("count", &n.to_string())])
}

// ---------------------------------------------------------------------------------------------
// Imagini: descărcate pe fire separate, decodate și micșorate acolo, trimise gata de afișat
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Cover,
    Hero,
    /// Bannerul clar din vederea desktop („Continue playing”, pagina jocului)
    Banner,
}

struct Job {
    key: String,
    url: String,
    kind: Kind,
}

fn cache_path(url: &str) -> PathBuf {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in url.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    dirs::cache_dir().unwrap_or_else(|| PathBuf::from("/tmp")).join("nexusdeck-bp-proto").join(format!("{h:016x}"))
}

/// Calea locală din file://, asset://localhost/..., http://asset.localhost/... sau o cale simplă
fn local_path(url: &str) -> Option<PathBuf> {
    let url = url.trim();
    let rest = url
        .strip_prefix("file://")
        .or_else(|| url.strip_prefix("asset://localhost"))
        .or_else(|| url.strip_prefix("http://asset.localhost"))
        .or_else(|| url.strip_prefix("https://asset.localhost"))
        .or_else(|| url.starts_with('/').then_some(url))?;
    Some(PathBuf::from(percent_decode(rest)))
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\n' | b'\r' | b' ' => continue,
            _ => return None,
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

fn fetch(url: &str) -> Option<Vec<u8>> {
    if let Some(data) = url.strip_prefix("data:") {
        let (_, payload) = data.split_once(";base64,")?;
        return base64_decode(payload);
    }
    if let Some(rest) = url.strip_prefix("~/") {
        return std::fs::read(dirs::home_dir()?.join(rest)).ok();
    }
    if let Some(path) = local_path(url) {
        return std::fs::read(path).ok();
    }
    let path = cache_path(url);
    if let Ok(bytes) = std::fs::read(&path) {
        return (!bytes.is_empty()).then_some(bytes);
    }
    // Unele CDN-uri (Epic, GOG) refuză clienții fără User-Agent de browser
    let bytes = ureq::get(url)
        .header("User-Agent", "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15 (KHTML, like Gecko)")
        .call()
        .ok()?
        .body_mut()
        .with_config()
        .limit(32 * 1024 * 1024)
        .read_to_vec()
        .ok()?;
    let _ = std::fs::create_dir_all(path.parent()?);
    let _ = std::fs::write(&path, &bytes);
    Some(bytes)
}

fn decode(bytes: &[u8], kind: Kind) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = match kind {
        Kind::Cover => img.thumbnail(420, 630),
        // Fundal: mic și estompat (blur(24px) din CSS), întins pe tot ecranul
        Kind::Hero => image::DynamicImage::ImageRgba8(image::imageops::fast_blur(&img.thumbnail(640, 640).to_rgba8(), 6.0)),
        Kind::Banner => img.thumbnail(1600, 900),
    };
    let rgba = img.to_rgba8();
    Some(SharedPixelBuffer::clone_from_slice(rgba.as_raw(), rgba.width(), rgba.height()))
}

/// Coperțile jocurilor neinstalate apar în tonuri de gri (grayscale în aplicație)
fn grayscale(px: &SharedPixelBuffer<Rgba8Pixel>) -> SharedPixelBuffer<Rgba8Pixel> {
    let mut out = px.clone();
    for p in out.make_mut_slice() {
        let l = (0.2126 * p.r as f32 + 0.7152 * p.g as f32 + 0.0722 * p.b as f32) as u8;
        p.r = l;
        p.g = l;
        p.b = l;
    }
    out
}

fn spawn_workers(rx: Arc<Mutex<Receiver<Job>>>, n: usize, ui: slint::Weak<AppWindow>) {
    for _ in 0..n {
        let rx = rx.clone();
        let ui = ui.clone();
        std::thread::spawn(move || loop {
            let job = match rx.lock() {
                Ok(r) => match r.recv() {
                    Ok(j) => j,
                    Err(_) => return,
                },
                Err(_) => return,
            };
            let mut pixels = fetch(&job.url).and_then(|b| decode(&b, job.kind));
            // O imagine Steam care nu mai există la adresa veche (jocurile noi sau actualizate au
            // imaginile sub o cale cu hash): cerem adresa actuală și, pentru copertă, o salvăm
            let mut healed = None;
            if pixels.is_none() {
                if let Some((app_id, asset)) = nexusdeck_core::covers::steam_asset_in_url(&job.url) {
                    if let Some(url) = nexusdeck_core::events::block_on(nexusdeck_core::covers::steam_asset_url(&app_id, asset)) {
                        if url != job.url {
                            pixels = fetch(&url).and_then(|b| decode(&b, job.kind));
                            if pixels.is_some() && job.kind == Kind::Cover {
                                healed = Some((job.url.clone(), url));
                            }
                        }
                    }
                }
            }
            let ui = ui.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some((old, new)) = healed {
                    let key = job.key.clone();
                    let known = with_state(|s| s.games.iter().any(|g| g.id == key && g.cover_url.as_deref() == Some(old.as_str()))).unwrap_or(false);
                    if known {
                        update_game(&key, move |g| g.cover_url = Some(new.clone()));
                    }
                }
                image_arrived(&ui, job.key, job.kind, pixels)
            });
        });
    }
}

// ---------------------------------------------------------------------------------------------
// Starea interfeței (doar pe firul UI)
// ---------------------------------------------------------------------------------------------

/// Filele de sus: magazinele sunt într-o singură filă, pe niveluri (ca Emularea), iar jocurile
/// din afara magazinelor (Lutris, Linux Native, adăugate de mână) în „Sideloaded”
const TABS: [&str; 5] = ["installed", "favorites", "stores", "sideloaded", "emulator"];
/// Magazinele din fila Stores, în ordine
const STORES: [&str; 8] = ["steam", "epic", "gog", "itch", "amazon", "ea", "ubisoft", "battlenet"];

/// Magazinul unui joc (steam / epic / gog); jocurile Heroic merg la magazinul din care vin
fn store_of(g: &Game) -> Option<&'static str> {
    match source_tag(g) {
        "STEAM" => Some("steam"),
        "EPIC" => Some("epic"),
        "GOG" => Some("gog"),
        "ITCH" => Some("itch"),
        "AMAZON" => Some("amazon"),
        "EA" => Some("ea"),
        "UBISOFT" => Some("ubisoft"),
        "BATTLENET" => Some("battlenet"),
        "HEROIC" if g.id.starts_with("epic_") => Some("epic"),
        "HEROIC" if g.id.starts_with("gog_") => Some("gog"),
        _ => None,
    }
}

/// Jocurile din fila Sideloaded: nici din magazine, nici emulate
fn is_sideloaded(g: &Game) -> bool {
    !is_emulated(g) && store_of(g).is_none()
}
const RECENT_MAX: usize = 5;

#[derive(Clone, PartialEq)]
enum Entry {
    Game(usize),
    /// Un sistem din Emulare (nivelul 1)
    System(String),
    /// Un magazin din fila Stores (nivelul 1)
    Shop(String),
    /// Cardul „Neinstalate” din magazinul ales (nivelul 2)
    Store,
}

struct RowData {
    key: String,
    entries: Vec<Entry>,
    cards: Rc<VecModel<Card>>,
    col: usize,
}

struct Menu {
    game_id: String,
    /// 0 lista principală, 1 submeniul Manage
    col: usize,
    main_sel: usize,
    manage_sel: usize,
    /// Acțiunea distructivă apăsată o dată (id, rândul), care cere a doua apăsare
    armed: Option<(&'static str, usize)>,
}

#[derive(Clone, Default)]
struct Draft {
    runner_path: String,
    use_gamemode: bool,
    use_mangohud: bool,
    dxvk: bool,
    vkd3d: bool,
    esync: bool,
    fsync: bool,
    fsr: bool,
    battleye: bool,
    eac: bool,
    launch_args: String,
    emulator: String,
    core: String,
}

struct Props {
    game_id: String,
    sel: usize,
    draft: Draft,
}

struct State {
    games: Vec<Game>,
    tr: I18n,
    lang: String,
    /// Sunete la navigare (setarea navSounds din aplicație)
    sounds: bool,
    global_mangohud: bool,
    global_gamemode: bool,
    shader_async: bool,
    /// Minimizarea la pornirea unui joc (minimizeOnLaunch)
    minimize_on_launch: bool,
    /// Discord Rich Presence (Launcher Config)
    discord_rpc: bool,

    tab: usize,
    emu_system: Option<String>,
    emu_return: usize,
    /// Magazinul deschis în fila Stores (nivelul 2) și cardul la care se întoarce B
    store: Option<String>,
    shop_return: usize,
    store_level2: bool,
    store_return: usize,

    rows: Vec<RowData>,
    rows_model: Rc<VecModel<Row>>,
    sel_row: usize,

    covers: HashMap<String, SharedPixelBuffer<Rgba8Pixel>>,
    images: HashMap<(String, bool), Image>,
    heroes: HashMap<String, Option<Image>>,
    requested: HashSet<(String, Kind)>,
    cover_tx: Sender<Job>,
    hero_tx: Sender<Job>,
    hero_for: String,
    show_b: bool,
    demo: bool,

    /// Jocurile pornite din prototip: "starting" / "playing"
    status: HashMap<String, String>,
    /// Când a început sesiunea fiecărui joc pornit (pastila „Playing” din bara de sus)
    play_since: HashMap<String, Instant>,
    running: Arc<Mutex<HashMap<String, u32>>>,
    events: Events,

    menu: Option<Menu>,
    props: Option<Props>,
    log_open: bool,
    /// Dashboard-ul din Big Picture e deschis
    dash_open: bool,
    emu: Option<Rc<EmulationOverview>>,
    runners: Vec<RunnerInfo>,

    /// Căutarea (Y) și tasta selectată pe tastatura virtuală, când e deschisă
    search: String,
    osk: Option<(usize, usize)>,
    /// Tastatura virtuală editează argumentele de lansare din Properties (prompt-ul din aplicație)
    osk_args: Option<String>,
    /// Setările rapide (View / Select)
    drawer: Option<quick::Drawer>,
    quick: quick::QuickState,
    /// Instalările Epic / GOG în curs: ID-ul jocului → procentul
    installs: HashMap<String, f32>,
    /// Instalările pornite în clientul Steam, urmărite după appmanifest (procentul)
    steam_installs: HashMap<String, f32>,
    /// Coada de descărcări, pauza Epic, viteza
    dl: installs::DlState,
    epic_dl: Arc<nexusdeck_core::epic_install::DownloadState>,
    /// Folderul jocurilor și cel al prefixelor din setările aplicației
    games_dir: Option<String>,
    prefix_dir: Option<String>,
    /// Vederea desktop
    desk: desktop::DeskState,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.borrow_mut().as_mut().map(f))
}

fn sound(state: &State, kind: &str) {
    // Sunetele de navigare sunt doar pentru Big Picture, nu și pentru vederea desktop
    if state.sounds && !state.desk.active {
        uisound::play(kind);
    }
}

fn play_sound(kind: &str) {
    with_state(|s| sound(s, kind));
}

impl State {
    fn tab_key(&self) -> &'static str {
        TABS[self.tab]
    }

    fn game(&self, id: &str) -> Option<&Game> {
        self.games.iter().find(|g| g.id == id)
    }

    /// Emulatorul folosit de un joc: cel ales pentru joc, altfel cel implicit al sistemului
    fn emulator_of(&self, g: &Game) -> Option<String> {
        let chosen = extra_str(g, "emulator");
        if !chosen.is_empty() {
            return Some(chosen.to_string());
        }
        let sys = system_of(g);
        self.emu.as_ref()?.systems.iter().find(|s| s.id == sys)?.emulator.clone()
    }

    fn runner_label(&self, g: &Game) -> String {
        if is_emulated(g) {
            return self.emulator_of(g).map(|e| emulator_name(&e)).unwrap_or_else(|| self.tr.t("emu.no_emulator"));
        }
        let p = g.runner_path.as_str();
        if p == "steam" {
            self.tr.t("runner.steam")
        } else if win_ui() {
            self.tr.t("runner.native")
        } else if p == "native" || source_tag(g) == "NATIVE" {
            self.tr.t("runner.linux_native")
        } else if p.is_empty() || p == "/usr/bin/wine" {
            "System Wine".into()
        } else if p.contains("lutris") {
            "Lutris Wine".into()
        } else if p.contains("Proton") || p.contains("compatibilitytools") {
            "Proton GE".into()
        } else {
            "Custom Runner".into()
        }
    }

    fn badge_text(&self, g: &Game) -> String {
        if is_emulated(g) {
            sys_short(&system_of(g))
        } else {
            display_tag(source_tag(g)).to_string()
        }
    }

    fn image(&mut self, id: &str, gray: bool) -> Option<Image> {
        let key = (id.to_string(), gray);
        if let Some(img) = self.images.get(&key) {
            return Some(img.clone());
        }
        let px = self.covers.get(id)?;
        let img = Image::from_rgba8(if gray { grayscale(px) } else { px.clone() });
        self.images.insert(key, img.clone());
        Some(img)
    }
}

/// Rândurile filei curente: (cheie, etichetă, intrări) și dacă e o singură bandă fără etichete
fn build_rows(state: &mut State) -> (Vec<(String, String, Vec<Entry>)>, bool) {
    let games = &state.games;
    let by_title = |mut v: Vec<usize>| {
        v.sort_by_key(|&i| games[i].title.to_lowercase());
        v
    };
    let all: Vec<usize> = by_title((0..games.len()).filter(|&i| listed(&games[i])).collect());
    let to_entries = |v: Vec<usize>| v.into_iter().map(Entry::Game).collect::<Vec<_>>();
    // Cu o căutare activă: o singură bandă cu rezultatele din fila curentă
    let q = state.search.trim().to_lowercase();
    if !q.is_empty() {
        return (vec![("search".into(), String::new(), search::search_rows(state, &all, &q))], true);
    }
    let tr = &state.tr;
    match TABS[state.tab] {
        "installed" => {
            let installed: Vec<usize> = all.iter().copied().filter(|&i| games[i].is_installed()).collect();
            let mut recent: Vec<usize> = installed.iter().copied().filter(|&i| games[i].last_played_ms() > 0).collect();
            recent.sort_by_key(|&i| std::cmp::Reverse(games[i].last_played_ms()));
            recent.truncate(RECENT_MAX);
            let favorites: Vec<usize> = installed.iter().copied().filter(|&i| games[i].favorite == Some(true)).collect();
            let mut rows = vec![
                ("continue".to_string(), tr.t("bp.continue").to_uppercase(), to_entries(recent)),
                ("favorites".to_string(), tr.t("bp.row.favorites").to_uppercase(), to_entries(favorites)),
                ("all".to_string(), tr.t("bp.all_games").to_uppercase(), to_entries(installed.clone())),
            ];
            rows.retain(|r| !r.2.is_empty());
            if rows.len() > 1 {
                return (rows, false);
            }
            (vec![("all".into(), String::new(), to_entries(installed))], true)
        }
        "favorites" => {
            let fav = all.iter().copied().filter(|&i| games[i].favorite == Some(true)).collect();
            (vec![("favorites".into(), String::new(), to_entries(fav))], true)
        }
        "emulator" => {
            let emu: Vec<usize> = all.iter().copied().filter(|&i| is_emulated(&games[i]) && games[i].is_installed()).collect();
            if let Some(sys) = state.emu_system.clone() {
                let inside: Vec<usize> = emu.iter().copied().filter(|&i| system_of(&games[i]) == sys).collect();
                if !inside.is_empty() {
                    return (vec![(format!("sys:{sys}"), String::new(), to_entries(inside))], true);
                }
                // Sistemul nu mai are jocuri (ROM-uri șterse): înapoi la sisteme
                state.emu_system = None;
            }
            let mut systems: Vec<String> = Vec::new();
            for &i in &emu {
                let s = system_of(&games[i]);
                if !systems.contains(&s) {
                    systems.push(s);
                }
            }
            systems.sort_by_key(|s| sys_name(s).to_lowercase());
            (vec![("systems".into(), String::new(), systems.into_iter().map(Entry::System).collect())], true)
        }
        "sideloaded" => {
            // Câte un rând pe fel: Linux Native, Lutris, Windows prin Wine / Proton
            let side: Vec<usize> = all.iter().copied().filter(|&i| is_sideloaded(&games[i]) && games[i].is_installed()).collect();
            let of = |tag: &str| side.iter().copied().filter(|&i| source_tag(&games[i]) == tag).collect::<Vec<_>>();
            let rest: Vec<usize> = side.iter().copied().filter(|&i| !matches!(source_tag(&games[i]), "NATIVE" | "LUTRIS")).collect();
            let mut rows = vec![
                ("native".to_string(), tr.t("runner.linux_native").to_uppercase(), to_entries(of("NATIVE"))),
                ("lutris".to_string(), "LUTRIS".to_string(), to_entries(of("LUTRIS"))),
                ("wine".to_string(), tr.t("bp.row.wine").to_uppercase(), to_entries(rest)),
            ];
            rows.retain(|r| !r.2.is_empty());
            if rows.len() > 1 {
                return (rows, false);
            }
            (vec![("side".into(), String::new(), to_entries(side))], true)
        }
        _ => {
            // Nivelul 1: magazinele care au jocuri
            let Some(src) = state.store.clone() else {
                let shops: Vec<Entry> =
                    STORES.iter().filter(|st| all.iter().any(|&i| store_of(&games[i]) == Some(**st))).map(|st| Entry::Shop(st.to_string())).collect();
                return (vec![("shops".into(), String::new(), shops)], true);
            };
            let mine: Vec<usize> = all.iter().copied().filter(|&i| store_of(&games[i]) == Some(src.as_str())).collect();
            if mine.is_empty() {
                // Magazinul nu mai are jocuri (deconectat): înapoi la magazine
                state.store = None;
                state.store_level2 = false;
                return build_rows(state);
            }
            let installed: Vec<usize> = mine.iter().copied().filter(|&i| games[i].is_installed()).collect();
            let uninstalled: Vec<usize> = mine.iter().copied().filter(|&i| !games[i].is_installed()).collect();
            if state.store_level2 {
                if !uninstalled.is_empty() {
                    return (vec![("store2".into(), String::new(), to_entries(uninstalled))], true);
                }
                // Totul s-a instalat: înapoi pe nivelul 1
                state.store_level2 = false;
            }
            let mut entries = to_entries(installed);
            if !uninstalled.is_empty() {
                entries.push(Entry::Store);
            }
            (vec![("store1".into(), String::new(), entries)], true)
        }
    }
}

/// Jocurile din spatele unei intrări (pentru sisteme și „Neinstalate”)
fn entry_games(state: &State, e: &Entry) -> Vec<usize> {
    let store = state.store.as_deref();
    match e {
        Entry::Game(i) => vec![*i],
        Entry::System(sys) => (0..state.games.len())
            .filter(|&i| {
                let g = &state.games[i];
                listed(g) && is_emulated(g) && g.is_installed() && &system_of(g) == sys
            })
            .collect(),
        Entry::Store => {
            let mut v: Vec<usize> = (0..state.games.len())
                .filter(|&i| {
                    let g = &state.games[i];
                    listed(g) && !g.is_installed() && store_of(g).is_some() && store_of(g) == store
                })
                .collect();
            v.sort_by_key(|&i| state.games[i].title.to_lowercase());
            v
        }
        Entry::Shop(st) => {
            // Instalatele întâi (coperta de pe card și fundalul)
            let mut v: Vec<usize> = (0..state.games.len()).filter(|&i| listed(&state.games[i]) && store_of(&state.games[i]) == Some(st.as_str())).collect();
            v.sort_by_key(|&i| (!state.games[i].is_installed(), std::cmp::Reverse(state.games[i].last_played_ms())));
            v
        }
    }
}

fn card_for(state: &mut State, e: &Entry) -> Card {
    match e {
        Entry::Game(gi) => {
            let g = state.games[*gi].clone();
            let installed = g.is_installed();
            let cover = state.image(&g.id, !installed);
            let progress = installs::installing(state, &g.id);
            let status = if progress.is_some() { "installing".to_string() } else { state.status.get(&g.id).cloned().unwrap_or_default() };
            let status_label = progress.map(|p| state.tr.tv("game.status.installing_pct", &[("pct", &format!("{p:.0}"))]).to_uppercase()).unwrap_or_default();
            Card {
                kind: 0,
                id: g.id.clone().into(),
                title: g.title.clone().into(),
                badge: state.badge_text(&g).into(),
                badge_tag: source_tag(&g).into(),
                has_cover: cover.is_some(),
                cover: cover.unwrap_or_default(),
                status: status.into(),
                status_label: status_label.into(),
                progress: progress.map(|p| p / 100.0).unwrap_or(-1.0),
                installed,
                favorite: g.favorite == Some(true),
                big: SharedString::new(),
                tiles: ModelRc::default(),
            }
        }
        Entry::System(sys) => {
            let list = entry_games(state, e);
            let sample = list.iter().map(|&i| state.games[i].id.clone()).find(|id| state.covers.contains_key(id));
            let cover = sample.and_then(|id| state.image(&id, false));
            Card {
                kind: 1,
                id: format!("__emusys_{sys}").into(),
                title: sys_name(sys).into(),
                badge: state.tr.tv("sidebar.games_count", &[("count", &list.len().to_string())]).into(),
                badge_tag: SharedString::new(),
                has_cover: cover.is_some(),
                cover: cover.unwrap_or_default(),
                status: SharedString::new(),
                status_label: SharedString::new(),
                progress: -1.0,
                installed: true,
                favorite: false,
                big: sys_short(sys).into(),
                tiles: ModelRc::default(),
            }
        }
        Entry::Shop(st) => {
            let list = entry_games(state, e);
            let sample = list.iter().map(|&i| state.games[i].id.clone()).find(|id| state.covers.contains_key(id));
            let cover = sample.and_then(|id| state.image(&id, false));
            Card {
                kind: 1,
                id: format!("__shop_{st}").into(),
                title: state.tr.t(&format!("bp.stores.name.{st}")).into(),
                badge: state.tr.tv("sidebar.games_count", &[("count", &list.len().to_string())]).into(),
                badge_tag: st.to_uppercase().into(),
                has_cover: cover.is_some(),
                cover: cover.unwrap_or_default(),
                status: SharedString::new(),
                status_label: SharedString::new(),
                progress: -1.0,
                installed: true,
                favorite: false,
                big: st.to_uppercase().into(),
                tiles: ModelRc::default(),
            }
        }
        Entry::Store => {
            let list = entry_games(state, e);
            let ids: Vec<String> = list.iter().map(|&i| state.games[i].id.clone()).filter(|id| state.covers.contains_key(id)).take(4).collect();
            let tiles: Vec<Image> = ids.iter().filter_map(|id| state.image(id, true)).collect();
            Card {
                kind: 2,
                id: format!("__store_{}", state.store.as_deref().unwrap_or("")).into(),
                title: state.tr.t("bp.store.uninstalled").into(),
                badge: state.tr.t("bp.store.library_card").into(),
                badge_tag: SharedString::new(),
                has_cover: false,
                cover: Image::default(),
                status: SharedString::new(),
                status_label: SharedString::new(),
                progress: -1.0,
                installed: true,
                favorite: false,
                big: list.len().to_string().into(),
                tiles: ModelRc::from(Rc::new(VecModel::from(tiles))),
            }
        }
    }
}

fn row_value(r: &RowData, label: &str) -> Row {
    Row { label: label.into(), cards: ModelRc::from(r.cards.clone()), col: r.col as i32 }
}

fn row_label(state: &State, ri: usize) -> String {
    state.rows_model.row_data(ri).map(|r| r.label.to_string()).unwrap_or_default()
}

/// Cere coperțile din jurul poziției curente (nu toată biblioteca odată)
fn request_visible(state: &mut State) {
    let mut jobs = Vec::new();
    for (ri, row) in state.rows.iter().enumerate() {
        if ri.abs_diff(state.sel_row) > 1 {
            continue;
        }
        let from = row.col.saturating_sub(3);
        for e in row.entries.iter().skip(from).take(13) {
            let ids: Vec<usize> = match e {
                Entry::Game(i) => vec![*i],
                // Sistemele și „Neinstalate” au nevoie de câteva coperți
                other => entry_games(state, other).into_iter().take(6).collect(),
            };
            for gi in ids {
                let g = &state.games[gi];
                if state.covers.contains_key(&g.id) {
                    continue;
                }
                if let Some(url) = cover_of(g) {
                    if state.requested.insert((g.id.clone(), Kind::Cover)) {
                        jobs.push(Job { key: g.id.clone(), url, kind: Kind::Cover });
                    }
                }
            }
        }
    }
    for j in jobs {
        let _ = state.cover_tx.send(j);
    }
}

fn selected_entry(state: &State) -> Option<Entry> {
    let row = state.rows.get(state.sel_row)?;
    row.entries.get(row.col).cloned()
}

fn selected_game_id(state: &State) -> Option<String> {
    match selected_entry(state)? {
        Entry::Game(gi) => Some(state.games[gi].id.clone()),
        _ => None,
    }
}

fn strings(v: Vec<String>) -> ModelRc<SharedString> {
    ModelRc::from(Rc::new(VecModel::from(v.into_iter().map(SharedString::from).collect::<Vec<_>>())))
}

fn update_breadcrumb(ui: &AppWindow, state: &State) {
    let tab = state.tab_key();
    let tr = &state.tr;
    if search::active(state) {
        ui.set_crumb_visible(false);
    } else if tab == "emulator" {
        ui.set_crumb_visible(true);
        ui.set_crumb_a(tr.t("sidebar.emulation").to_uppercase().into());
        match &state.emu_system {
            Some(sys) => {
                ui.set_crumb_first_accent(false);
                ui.set_crumb_b(sys_name(sys).to_uppercase().into());
                ui.set_crumb_back(format!("B · {}", tr.t("bp.emu.back_systems")).to_uppercase().into());
            }
            None => {
                ui.set_crumb_first_accent(true);
                ui.set_crumb_b(tr.t("bp.emu.choose_system").to_uppercase().into());
                ui.set_crumb_back(SharedString::new());
            }
        }
    } else if tab == "stores" {
        // Stores › Steam › Neinstalate
        ui.set_crumb_visible(true);
        let stores = tr.t("bp.tab.stores");
        match (&state.store, state.store_level2) {
            (None, _) => {
                ui.set_crumb_first_accent(true);
                ui.set_crumb_a(stores.to_uppercase().into());
                ui.set_crumb_b(tr.t("bp.stores.choose").to_uppercase().into());
                ui.set_crumb_back(SharedString::new());
            }
            (Some(st), false) => {
                ui.set_crumb_first_accent(false);
                ui.set_crumb_a(stores.to_uppercase().into());
                ui.set_crumb_b(tr.t(&format!("bp.stores.name.{st}")).to_uppercase().into());
                ui.set_crumb_back(format!("B · {stores}").to_uppercase().into());
            }
            (Some(st), true) => {
                ui.set_crumb_first_accent(false);
                ui.set_crumb_a(format!("{stores} › {}", tr.t(&format!("bp.stores.name.{st}"))).to_uppercase().into());
                ui.set_crumb_b(tr.t("bp.store.uninstalled").to_uppercase().into());
                ui.set_crumb_back(format!("B · {}", tr.t("bp.store.back_installed")).to_uppercase().into());
            }
        }
    } else {
        ui.set_crumb_visible(false);
    }
}

fn update_hero(ui: &AppWindow, state: &mut State) {
    update_breadcrumb(ui, state);
    ui.set_hero_progress(-1.0);
    let tr = &state.tr;
    let Some(entry) = selected_entry(state) else {
        ui.set_hero_kind(-1);
        ui.set_hero_title(tr.t("bp.no_games").into());
        ui.set_hero_chips(strings(Vec::new()));
        ui.set_hero_desc(
            tr.t(match state.tab_key() {
                "favorites" => "bp.no_fav_desc",
                "emulator" => "bp.emu.empty_desc",
                _ => "bp.no_games_desc",
            })
            .into(),
        );
        ui.set_hero_button(SharedString::new());
        return;
    };
    let hero_key: String;
    match &entry {
        Entry::Game(gi) => {
            let g = state.games[*gi].clone();
            hero_key = g.id.clone();
            ui.set_hero_kind(0);
            ui.set_hero_title(g.title.clone().into());
            if is_emulated(&g) {
                ui.set_hero_badge(format!("{} · {}", sys_short(&system_of(&g)), state.runner_label(&g)).into());
            } else {
                ui.set_hero_badge(display_tag(source_tag(&g)).into());
            }
            ui.set_hero_badge_tag(source_tag(&g).into());
            let pt = fmt_playtime(g.playtime_minutes.unwrap_or(0));
            ui.set_hero_pt_icon(if pt.is_empty() { 1 } else { 0 });
            ui.set_hero_pt(if pt.is_empty() { tr.t("game.never_played") } else { pt }.into());
            if is_emulated(&g) {
                ui.set_hero_chips(strings(Vec::new()));
                ui.set_hero_desc(tr.t("bp.emu.game_desc").into());
            } else {
                let mut chips = Vec::new();
                let last = g.last_played_ms();
                if last > 0 {
                    chips.push(tr.tv("game.played_when", &[("when", &relative_time(last, &state.lang, tr))]));
                }
                if let Some(t) = g.protondb_tier.as_deref().map(str::to_lowercase).filter(|t| !t.is_empty() && t != "none" && t != "pending") {
                    if !win_ui() {
                        chips.push(format!("ProtonDB {}{}", t[..1].to_uppercase(), &t[1..]));
                    }
                }
                chips.push(state.runner_label(&g));
                if let Some(args) = g.launch_args.as_deref().filter(|a| !a.is_empty()) {
                    chips.push(tr.tv("bp.args_chip", &[("args", args)]));
                }
                ui.set_hero_chips(strings(chips));
                ui.set_hero_desc(SharedString::new());
            }
            let progress = installs::installing(state, &g.id);
            let (button, label) = match (state.status.get(&g.id), progress) {
                (Some(_), _) => ("playing", tr.t("bp.playing")),
                (None, Some(p)) => ("installing", tr.tv("bp.installing_pct", &[("pct", &format!("{p:.0}"))])),
                (None, None) if g.is_installed() => ("play", tr.t("bp.play_game")),
                (None, None) => ("install", tr.t("bp.install_game")),
            };
            ui.set_hero_progress(progress.map(|p| p / 100.0).unwrap_or(-1.0));
            ui.set_hero_button(button.into());
            ui.set_hero_button_label(label.into());
        }
        Entry::System(sys) => {
            let list = entry_games(state, &entry);
            hero_key = list.first().map(|&i| state.games[i].id.clone()).unwrap_or_default();
            let minutes: u64 = list.iter().map(|&i| state.games[i].playtime_minutes.unwrap_or(0)).sum();
            let emu = state.emu.as_ref().and_then(|o| o.systems.iter().find(|s| &s.id == sys)).and_then(|s| s.emulator.clone());
            ui.set_hero_kind(1);
            ui.set_hero_title(sys_name(sys).into());
            ui.set_hero_badge(match emu {
                Some(e) => format!("{} · {}", sys_short(sys), emulator_name(&e)),
                None => sys_short(sys),
            }
            .into());
            ui.set_hero_badge_tag("EMULATOR".into());
            let count = tr.tv("sidebar.games_count", &[("count", &list.len().to_string())]);
            let pt = fmt_playtime(minutes);
            ui.set_hero_pt_icon(2);
            ui.set_hero_pt(if pt.is_empty() { count } else { format!("{count} · {pt}") }.into());
            ui.set_hero_chips(strings(Vec::new()));
            ui.set_hero_desc(tr.t("bp.emu.system_desc").into());
            ui.set_hero_button("open".into());
            ui.set_hero_button_label(tr.t("bp.emu.open_system").to_uppercase().into());
        }
        Entry::Store => {
            let list = entry_games(state, &entry);
            hero_key = list.first().map(|&i| state.games[i].id.clone()).unwrap_or_default();
            let st = state.store.clone().unwrap_or_default();
            ui.set_hero_kind(2);
            ui.set_hero_title(tr.t("bp.store.uninstalled").into());
            ui.set_hero_badge(st.to_uppercase().into());
            ui.set_hero_badge_tag(st.to_uppercase().into());
            ui.set_hero_pt_icon(3);
            ui.set_hero_pt(tr.tv("sidebar.games_count", &[("count", &list.len().to_string())]).into());
            ui.set_hero_chips(strings(Vec::new()));
            ui.set_hero_desc(tr.t("bp.store.library_desc").into());
            ui.set_hero_button("open-store".into());
            ui.set_hero_button_label(tr.t("bp.emu.open_system").to_uppercase().into());
        }
        Entry::Shop(st) => {
            let list = entry_games(state, &entry);
            hero_key = list.first().map(|&i| state.games[i].id.clone()).unwrap_or_default();
            let installed = list.iter().filter(|&&i| state.games[i].is_installed()).count();
            let minutes: u64 = list.iter().map(|&i| state.games[i].playtime_minutes.unwrap_or(0)).sum();
            ui.set_hero_kind(1);
            ui.set_hero_title(tr.t(&format!("bp.stores.name.{st}")).into());
            ui.set_hero_badge(st.to_uppercase().into());
            ui.set_hero_badge_tag(st.to_uppercase().into());
            let count = tr.tv("bp.stores.count", &[("installed", &installed.to_string()), ("total", &list.len().to_string())]);
            let pt = fmt_playtime(minutes);
            ui.set_hero_pt_icon(2);
            ui.set_hero_pt(if pt.is_empty() { count } else { format!("{count} · {pt}") }.into());
            ui.set_hero_chips(strings(Vec::new()));
            ui.set_hero_desc(tr.t("bp.stores.desc").into());
            ui.set_hero_button("open".into());
            ui.set_hero_button_label(tr.t("bp.emu.open_system").to_uppercase().into());
        }
    }

    // Fundalul
    if state.hero_for == hero_key {
        return;
    }
    state.hero_for = hero_key.clone();
    match state.heroes.get(&hero_key) {
        Some(Some(img)) => show_background(ui, state, img.clone()),
        // jocul nu are nicio imagine: fundalul se golește, nu rămâne cel al jocului anterior
        Some(None) => show_background(ui, state, Image::default()),
        None => match state.game(&hero_key).and_then(hero_of) {
            Some(url) => {
                if state.requested.insert((hero_key.clone(), Kind::Hero)) {
                    let _ = state.hero_tx.send(Job { key: hero_key, url, kind: Kind::Hero });
                }
            }
            None => show_background(ui, state, Image::default()),
        },
    }
}

fn show_background(ui: &AppWindow, state: &mut State, img: Image) {
    if state.show_b {
        ui.set_bg_a(img);
    } else {
        ui.set_bg_b(img);
    }
    state.show_b = !state.show_b;
    ui.set_show_b(state.show_b);
}

fn image_arrived(ui: &slint::Weak<AppWindow>, key: String, kind: Kind, pixels: Option<SharedPixelBuffer<Rgba8Pixel>>) {
    let Some(ui) = ui.upgrade() else { return };
    with_state(|state| match kind {
        Kind::Cover => {
            let Some(px) = pixels else { return };
            state.covers.insert(key.clone(), px);
            // Cardurile care folosesc coperta: jocul, sistemul lui, cardul „Neinstalate”
            let gi = state.games.iter().position(|g| g.id == key);
            for ri in 0..state.rows.len() {
                for ci in 0..state.rows[ri].entries.len() {
                    let e = state.rows[ri].entries[ci].clone();
                    let uses = match &e {
                        Entry::Game(i) => Some(*i) == gi,
                        other => gi.is_some_and(|gi| entry_games(state, other).contains(&gi)),
                    };
                    if uses {
                        let card = card_for(state, &e);
                        state.rows[ri].cards.set_row_data(ci, card);
                    }
                }
            }
            desktop::cover_arrived(&ui, state, &key);
        }
        Kind::Banner => desktop::banner_arrived(&ui, state, &key, pixels.map(Image::from_rgba8)),
        Kind::Hero => {
            let img = pixels.map(Image::from_rgba8);
            if img.is_none() {
                // Fără erou Steam (sau descărcare eșuată): încercăm coperta, estompată
                if let Some(cover) = state.game(&key).and_then(cover_of) {
                    if state.requested.insert((key.clone() + "#cover", Kind::Hero)) {
                        let _ = state.hero_tx.send(Job { key, url: cover, kind: Kind::Hero });
                        return;
                    }
                }
            }
            state.heroes.insert(key.clone(), img.clone());
            if state.hero_for == key {
                show_background(&ui, state, img.unwrap_or_default());
            }
        }
    });
}

/// Rândurile din nou. Focusul rămâne pe aceeași intrare, în același rând, chiar dacă și-a schimbat
/// poziția (ex. jocul pornit urcă primul în „Continue”). Cu `reset`, focusul trece pe primul card.
/// Textele fixe din Big Picture (la pornire și la schimbarea limbii)
fn apply_bp_texts(ui: &AppWindow, tr: &I18n) {
    ui.set_search_label(tr.t("bp.search.trigger").into());
    ui.set_settings_label(tr.t("bp.settings.btn").into());
    ui.set_exit_label(tr.t("bp.exit").into());
    ui.set_hint_launch(tr.t("bp.hint.launch").into());
    ui.set_dash_title(tr.t("dash.title").into());
    ui.set_dash_label(tr.t("dash.title").into());
    ui.set_dash_hint(tr.t("bp.dash.range").into());
    ui.set_dash_storage(tr.t("bp.dash.storage").into());
    ui.set_dash_day(tr.t("bp.dash.day").into());
    ui.set_dash_library(tr.t("dash.library").to_uppercase().into());
    ui.set_hint_back(tr.t("bp.hint.back").into());
    ui.set_hint_details(tr.t("bp.hint.details").into());
    ui.set_hint_search(tr.t("bp.hint.search").into());
    ui.set_hint_nav(tr.t("bp.hint.nav").into());
    ui.set_hint_select(tr.t("bp.hint.select").into());
    ui.set_hint_back_only(tr.t("bp.hint.back").into());
    ui.set_hint_change(tr.t("bp.hint.change_runner").into());
    ui.set_hint_toggle(tr.t("bp.hint.toggle_apply").into());
    ui.set_osk_placeholder(tr.t("bp.search.placeholder").into());
    ui.set_osk_clear_label(tr.t("bp.search.clear").into());
    ui.set_osk_done_label(tr.t("bp.search.done").into());
    ui.set_osk_hint_type(tr.t("bp.osk.type").into());
    ui.set_osk_hint_backspace(tr.t("bp.osk.backspace").into());
    ui.set_osk_hint_space(tr.t("bp.osk.space").into());
    ui.set_osk_hint_close(tr.t("bp.osk.close").into());
    ui.set_osk_help(tr.t("bp.osk.help").into());
    ui.set_hint_adjust(tr.t("bp.hint.adjust").into());
}

/// Launcher Config → Limba: se aplică pe loc, fără repornire
pub fn set_language(ui: &AppWindow, lang: &str) {
    core_msgs::set_language(lang);
    desktop::set_translations(lang);
    let tr = I18n::new(lang);
    apply_bp_texts(ui, &tr);
    let d = ui.global::<Desk>();
    d.set_lang_gen(d.get_lang_gen() + 1);
    with_state(|state| {
        state.tr = tr;
        state.lang = lang.to_string();
        rebuild_rows_in(ui, state, false, None);
        desktop::refresh_in(ui, state);
    });
}

fn rebuild_rows_in(ui: &AppWindow, state: &mut State, reset: bool, focus_col: Option<usize>) {
    let focused = selected_entry(state).filter(|_| !reset).map(|e| match e {
        Entry::Game(gi) => format!("g:{}", state.games[gi].id),
        Entry::System(s) => format!("s:{s}"),
        Entry::Shop(st) => format!("shop:{st}"),
        Entry::Store => "store".into(),
    });
    let row_key = state.rows.get(state.sel_row).map(|r| r.key.clone()).filter(|_| !reset);
    let old_cols: HashMap<String, usize> = if reset { HashMap::new() } else { state.rows.iter().map(|r| (r.key.clone(), r.col)).collect() };

    ui.set_tabs(strings(TABS.iter().map(|t| state.tr.t(&format!("bp.tab.{t}"))).collect()));
    ui.set_tab(state.tab as i32);

    let (built, single) = build_rows(state);
    let mut rows = Vec::new();
    let mut labels = Vec::new();
    for (key, label, entries) in built {
        let mut col = old_cols.get(&key).copied().unwrap_or(0).min(entries.len().saturating_sub(1));
        if Some(&key) == row_key.as_ref() {
            let pos = entries.iter().position(|e| {
                Some(match e {
                    Entry::Game(gi) => format!("g:{}", state.games[*gi].id),
                    Entry::System(s) => format!("s:{s}"),
                    Entry::Shop(st) => format!("shop:{st}"),
                    Entry::Store => "store".into(),
                }) == focused
            });
            if let Some(pos) = pos {
                col = pos;
            }
        }
        if let Some(c) = focus_col {
            col = c.min(entries.len().saturating_sub(1));
        }
        let cards: Vec<Card> = entries.iter().map(|e| card_for(state, e)).collect();
        rows.push(RowData { key, entries, cards: Rc::new(VecModel::from(cards)), col });
        labels.push(label);
    }
    state.sel_row = row_key.and_then(|k| rows.iter().position(|r| r.key == k)).unwrap_or(0).min(rows.len().saturating_sub(1));
    state.rows = rows;
    state.rows_model.set_vec(state.rows.iter().zip(&labels).map(|(r, l)| row_value(r, l)).collect::<Vec<_>>());
    ui.set_single_row(single);
    ui.set_sel_row(state.sel_row as i32);
    state.hero_for.clear();
    update_hero(ui, state);
    request_visible(state);
}

fn rebuild_rows(ui: &AppWindow) {
    with_state(|state| rebuild_rows_in(ui, state, false, None));
    desktop::refresh(ui);
}

fn navigate(ui: &AppWindow, dx: i32, dy: i32) {
    with_state(|state| {
        if state.rows.is_empty() {
            return;
        }
        let dy = dy.signum();
        if dy != 0 {
            let next = (state.sel_row as i32 + dy).clamp(0, state.rows.len() as i32 - 1) as usize;
            if next == state.sel_row {
                return;
            }
            // Aceeași coloană în rândul nou (moveBpRow)
            let col = state.rows[state.sel_row].col.min(state.rows[next].entries.len().saturating_sub(1));
            state.sel_row = next;
            state.rows[next].col = col;
            let label = row_label(state, next);
            let v = row_value(&state.rows[next], &label);
            state.rows_model.set_row_data(next, v);
            ui.set_sel_row(next as i32);
        }
        if dx != 0 {
            let r = state.sel_row;
            let len = state.rows[r].entries.len() as i32;
            let next = (state.rows[r].col as i32 + dx).clamp(0, (len - 1).max(0)) as usize;
            if next == state.rows[r].col {
                return;
            }
            state.rows[r].col = next;
            let label = row_label(state, r);
            let v = row_value(&state.rows[r], &label);
            state.rows_model.set_row_data(r, v);
        }
        sound(state, "move");
        update_hero(ui, state);
        request_visible(state);
    });
}

/// Repornirea aplicației (setările rapide, după o actualizare): procesul nou așteaptă să se
/// închidă cel vechi (NEXUSDECK_WAIT_PID), altfel i-ar trimite doar cererea prin socket și ar ieși
fn restart_app(ui: &AppWindow) {
    if let Ok(exe) = nexusdeck_core::shortcuts::launcher_exe() {
        let _ = std::process::Command::new(exe)
            .args(std::env::args().skip(1))
            .env("NEXUSDECK_WAIT_PID", std::process::id().to_string())
            .spawn();
    }
    let _ = ui.hide();
    let _ = slint::quit_event_loop();
}

/// Pornit de restart_app: așteaptă (cel mult 15 s) să se închidă instanța veche
fn wait_for_previous_instance() {
    let Some(pid) = std::env::var("NEXUSDECK_WAIT_PID").ok().and_then(|p| p.parse::<u32>().ok()) else { return };
    std::env::remove_var("NEXUSDECK_WAIT_PID");
    let start = Instant::now();
    while process_alive(pid) && start.elapsed() < Duration::from_secs(15) {
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(not(windows))]
fn process_alive(pid: u32) -> bool {
    std::path::Path::new(&format!("/proc/{pid}")).exists()
}

/// Windows: tasklist (fără fereastră de consolă) listează procesul cât timp rulează
#[cfg(windows)]
fn process_alive(pid: u32) -> bool {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
        .creation_flags(0x0800_0000)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).contains(&format!("\"{pid}\"")))
        .unwrap_or(false)
}

fn toast(ui: &AppWindow, text: &str) {
    let text = &core_msgs::localize(text);
    // În vederea desktop, notificarea are stilul din aplicație (dreapta-jos)
    if desktop::is_active() {
        desktop::dtoast(ui, text, 0);
        return;
    }
    ui.set_toast(text.into());
    let weak = ui.as_weak();
    let text = text.to_string();
    Timer::single_shot(Duration::from_millis(3200), move || {
        if let Some(ui) = weak.upgrade() {
            if ui.get_toast() == text.as_str() {
                ui.set_toast(SharedString::new());
            }
        }
    });
}

fn tr(key: &str) -> String {
    with_state(|s| s.tr.t(key)).unwrap_or_default()
}

fn trv(key: &str, vars: &[(&str, &str)]) -> String {
    with_state(|s| s.tr.tv(key, vars)).unwrap_or_default()
}

// ---------------------------------------------------------------------------------------------
// Pornirea și oprirea jocurilor
// ---------------------------------------------------------------------------------------------

fn launch(ui: &AppWindow, id: &str) {
    // Executabilul sau runner-ul lipsă: mesaj clar în loc de un eșec fără explicații
    if let Some(g) = with_state(|s| s.game(id).cloned()).flatten() {
        if !with_state(|s| s.status.contains_key(id)).unwrap_or(false) {
            if let Some(b) = preflight::blocker(&g, cfg!(windows)) {
                let msg = match b {
                    preflight::Blocker::ExeMissing(p) => trv("preflight.exe_missing", &[("title", &g.title), ("path", &p)]),
                    preflight::Blocker::RunnerMissing(r) => trv("preflight.runner_missing", &[("title", &g.title), ("runner", &r)]),
                };
                play_sound("back");
                if desktop::is_active() {
                    desktop::dtoast_for(ui, &msg, 2, 8000);
                } else {
                    toast(ui, &msg);
                }
                return;
            }
        }
    }
    let picked = with_state(|s| {
        let g = s.game(id)?.clone();
        if s.status.contains_key(&g.id) {
            return None;
        }
        s.status.insert(g.id.clone(), "starting".into());
        Some((g, s.events.clone(), s.running.clone(), s.global_mangohud, s.global_gamemode, s.shader_async))
    })
    .flatten();
    let Some((game, events, running, mangohud, gamemode, shader_async)) = picked else { return };
    play_sound("select");
    refresh_game(ui, &game.id);

    // Discul aproape plin: doar avertizare (jocul pornește). Citirea discurilor poate dura pe un
    // mount de rețea, deci în fundal.
    if let Some(dir) = preflight::disk_target(&game) {
        let (weak, title) = (ui.as_weak(), game.title.clone());
        std::thread::spawn(move || {
            let free = nexusdeck_core::fsutil::available_disk_bytes(&dir);
            if free > 0 && free < preflight::LOW_DISK_BYTES {
                let mb = (free / (1024 * 1024)).to_string();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        let msg = trv("preflight.low_disk", &[("title", &title), ("mb", &mb)]);
                        if desktop::is_active() {
                            desktop::dtoast_for(&ui, &msg, 2, 8000);
                        } else {
                            toast(&ui, &msg);
                        }
                    }
                });
            }
        });
    }
    std::thread::spawn(move || {
        let id = game.id.clone();
        // Backup automat al salvărilor, dacă jocul îl are activat
        let auto_backup = game.extra.get("auto_backup").and_then(|v| v.as_bool()).unwrap_or(false);
        if let (true, Some(save)) = (auto_backup, game.save_path.clone().filter(|p| !p.is_empty())) {
            let _ = nexusdeck_core::events::block_on(nexusdeck_core::backup::auto_backup_before_launch(id.clone(), save, Some(3)));
        }
        let mut cfg = serde_json::to_value(&game).unwrap_or_default();
        // Întrerupătoarele generale din setările rapide (MangoHud / GameMode)
        cfg["use_mangohud"] = json!(game.use_mangohud && mangohud);
        cfg["use_gamemode"] = json!(game.use_gamemode && gamemode);
        // Compilarea asincronă a shaderelor (DXVK_ASYNC), ca în aplicație
        if !cfg!(windows) && !is_emulated(&game) && shader_async {
            let mut env = game.env_vars.clone().unwrap_or_default();
            env.entry("DXVK_ASYNC".into()).or_insert_with(|| "1".into());
            cfg["env_vars"] = json!(env);
        }
        if let Err(e) = launch::launch_game_blocking(events.clone(), cfg, running) {
            let _ = events.emit("game-launch-failed", json!({ "game_id": id, "message": e }));
        }
    });
}

fn stop_game(ui: &AppWindow, id: &str) {
    let picked = with_state(|s| s.status.contains_key(id).then(|| (s.events.clone(), s.running.clone()))).flatten();
    let Some((events, running)) = picked else { return };
    play_sound("back");
    let title = with_state(|s| s.game(id).map(|g| g.title.clone())).flatten().unwrap_or_default();
    toast(ui, &trv("toast.force_stop", &[("title", &title)]));
    let id = id.to_string();
    std::thread::spawn(move || {
        let _ = launch::kill_game_process_blocking(events, id, running);
    });
}

/// Instalarea unui joc neinstalat. Steam: prin clientul Steam, ca în aplicație.
fn install(ui: &AppWindow, id: &str) {
    let Some(g) = with_state(|s| s.game(id).cloned()).flatten() else { return };
    let tag = source_tag(&g);
    if tag == "STEAM" || g.id.starts_with("steam_") {
        let app_id = g.steam_id().unwrap_or_else(|| g.id.trim_start_matches("steam_").to_string());
        let ok = crate::opener().arg(format!("steam://install/{app_id}")).spawn().is_ok();
        toast(ui, &if ok { trv("toast.steam_installing", &[("title", &g.title)]) } else { trv("toast.error_generic", &[("err", "xdg-open")]) });
        if ok {
            installs::watch_steam(ui, &g.id, &app_id);
        }
    } else if installs::is_epic(&g) && with_state(|s| s.desk.active).unwrap_or(false) {
        // În vederea desktop, ca în aplicație: întâi fereastra cu folderul și spațiul pe disc
        desktop::epic_install_open(ui, &g);
    } else if !installs::start(ui, &g) {
        let msg = with_state(|s| s.tr.tv("toast.cannot_install", &[("title", &g.title)])).unwrap_or_default();
        toast(ui, &msg);
    }
}

/// Performance Mode; cine dezactivase „Glassmorphism” (până la 2.0.4) îl are pornit
pub fn performance_mode(cfg: &Value) -> bool {
    match cfg.get("performanceMode").and_then(Value::as_bool) {
        Some(on) => on,
        None => cfg.get("glassmorphism").and_then(Value::as_bool) == Some(false),
    }
}

thread_local! {
    /// Factorul „Interface Scaling” aplicat acum peste scara sistemului
    static UI_SCALE: std::cell::Cell<f32> = const { std::cell::Cell::new(1.0) };
}

/// Launcher Config: mărimea textului (fontSize), Interface Scaling (uiScale, ca `zoom` din
/// aplicație), Performance Mode și fontul textului
pub fn apply_ui_prefs(ui: &AppWindow, cfg: &Value) {
    let theme = ui.global::<Theme>();
    theme.set_fs(match cfg.get("fontSize").and_then(Value::as_str).unwrap_or("base") {
        "sm" => 1.0,
        "lg" => 1.22,
        "xl" => 1.35,
        _ => 1.1,
    });
    let perf = performance_mode(cfg);
    theme.set_glass(!perf);
    theme.set_motion(!perf);
    theme.set_body_font(match cfg.get("fontFamily").and_then(Value::as_str).unwrap_or("") {
        "" => "Inter",
        // Slint alege singur fontul implicit al sistemului
        "system" => "",
        f => f,
    }.into());
    let pct: f32 = match cfg.get("uiScale") {
        Some(Value::String(s)) => s.parse().unwrap_or(100.0),
        Some(Value::Number(n)) => n.as_f64().unwrap_or(100.0) as f32,
        _ => 100.0,
    };
    let factor = (pct / 100.0).clamp(0.5, 2.0);
    theme.set_ui_scale(factor);
    // După ce fereastra există (scara sistemului e cunoscută abia atunci)
    let weak = ui.as_weak();
    Timer::single_shot(Duration::from_millis(30), move || {
        let Some(ui) = weak.upgrade() else { return };
        let applied = UI_SCALE.with(|c| c.get());
        if (applied - factor).abs() < 0.001 {
            return;
        }
        let system = ui.window().scale_factor() / applied;
        UI_SCALE.with(|c| c.set(factor));
        ui.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: system * factor });
        // Mărimea logică a ferestrei se schimbă odată cu scara
        let size = ui.window().size();
        ui.window().dispatch_event(slint::platform::WindowEvent::Resized { size: size.to_logical(system * factor) });
    });
}

/// Evenimentele din nexusdeck-core ajung pe firul UI
fn core_events(ui: slint::Weak<AppWindow>) -> Events {
    Events::new(move |name, payload| {
        let name = name.to_string();
        let ui = ui.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = ui.upgrade() else { return };
            let id = payload["game_id"].as_str().unwrap_or("").to_string();
            match name.as_str() {
                "game-status-changed" => {
                    let status = payload["status"].as_str().unwrap_or("").to_string();
                    let secs = payload["playtime_seconds"].as_u64().unwrap_or(0);
                    on_game_status(&ui, &id, &status, secs);
                }
                "epic-install-progress" | "gog-install-progress" | "itch-install-progress" | "amazon-install-progress" => installs::on_progress(&ui, &name, &payload),
                "launcher-install-progress" => desktop::launcher_progress(&ui, &payload),
                "runner-install-progress" => desktop::runner_progress(&ui, &payload),
                "gog-cloud-sync" | "epic-cloud-sync" => cloud_sync_toast(&ui, &name, &id, &payload),
                "game-launch-failed" => {
                    with_state(|s| s.status.remove(&id));
                    refresh_game(&ui, &id);
                    let msg = payload["message"].as_str().unwrap_or("Could not start the game").to_string();
                    toast(&ui, &trv("toast.error_generic", &[("err", &msg)]));
                }
                _ => {}
            }
        });
    })
}

/// gog-cloud-sync / epic-cloud-sync: salvările descărcate la pornire și urcate la închidere
fn cloud_sync_toast(ui: &AppWindow, name: &str, id: &str, payload: &Value) {
    let store = if name.starts_with("gog") { "gog" } else { "epic" };
    let title = with_state(|s| s.game(id).map(|g| g.title.clone())).flatten().unwrap_or_else(|| id.to_string());
    let upload = payload["direction"].as_str() == Some("upload");
    let outcome = &payload["outcome"];
    let (msg, kind, ms) = match outcome.as_str() {
        Some("downloaded") => (trv(&format!("{store}.saves_downloaded"), &[("title", &title)]), 1, 4000),
        Some("uploaded") => (trv(&format!("{store}.saves_uploaded"), &[("title", &title)]), 1, 4000),
        _ => match outcome.get("failed") {
            Some(err) => {
                let err = err.as_str().map(str::to_string).unwrap_or_else(|| err.to_string());
                let key = format!("{store}.saves_{}_failed", if upload { "upload" } else { "download" });
                (trv(&key, &[("title", &title), ("err", &err)]), 3, 8000)
            }
            None => return,
        },
    };
    if desktop::is_active() {
        desktop::dtoast_for(ui, &msg, kind, ms);
    } else {
        toast(ui, &msg);
    }
}

fn on_game_status(ui: &AppWindow, id: &str, status: &str, secs: u64) {
    let (title, first_play) = with_state(|s| {
        let title = s.game(id).map(|g| g.title.clone()).unwrap_or_default();
        let prev = if status == "stopped" { s.status.remove(id) } else { s.status.insert(id.to_string(), status.to_string()) };
        if status == "stopped" {
            s.play_since.remove(id);
        } else if status == "playing" {
            s.play_since.entry(id.to_string()).or_insert_with(Instant::now);
        }
        (title, status == "playing" && prev.as_deref() != Some("playing"))
    })
    .unwrap_or_default();

    match status {
        "playing" if first_play => {
            update_game(id, |g| g.mark_played_now());
            rebuild_rows(ui);
            if with_state(|s| s.minimize_on_launch).unwrap_or(true) {
                ui.window().set_minimized(true);
            }
        }
        "stopped" => {
            if secs > 2 {
                update_game(id, move |g| g.record_session(secs));
            }
            rebuild_rows(ui);
            if with_state(|s| s.status.is_empty()).unwrap_or(true) {
                ui.window().set_minimized(false);
            }
            if secs > 0 {
                let pt = fmt_playtime((secs + 30) / 60);
                let dur = if pt.is_empty() { "<1m".to_string() } else { pt };
                if desktop::is_active() {
                    // „Jocul s-a închis. Durata sesiunii: 1h 20m.”
                    toast(ui, &trv("toast.game_closed", &[("dur", &dur)]));
                } else {
                    toast(ui, &format!("{title} · {dur}"));
                }
            }
        }
        _ => refresh_game(ui, id),
    }
    if desktop::is_active() {
        desktop::update_now_playing(ui);
    }
    update_discord();
    show_menu(ui);
}

/// Aplicația NexusDeck din Discord Developer Portal (Application ID, nu e un secret)
const DISCORD_CLIENT_ID: &str = "1580931371885535354";

/// Discord Rich Presence: jocul pornit cel mai recent, sau nimic
pub fn update_discord() {
    let presence = with_state(|s| {
        if !s.discord_rpc {
            return None;
        }
        let (id, since) = s.play_since.iter().max_by_key(|(_, t)| **t)?;
        let g = s.game(id)?;
        let start = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_secs().saturating_sub(since.elapsed().as_secs());
        let image = g.cover_url.clone().filter(|u| u.starts_with("https://"));
        Some(nexusdeck_core::discord::Presence { title: g.title.clone(), start, image })
    })
    .flatten();
    // Ultima prezență trimisă: nu se trimite din nou același lucru
    thread_local! {
        static LAST: RefCell<Option<Option<nexusdeck_core::discord::Presence>>> = const { RefCell::new(None) };
    }
    let changed = LAST.with(|l| {
        let mut l = l.borrow_mut();
        let same = l.as_ref() == Some(&presence);
        *l = Some(presence.clone());
        !same
    });
    if changed {
        nexusdeck_core::discord::set(DISCORD_CLIENT_ID, presence);
    }
}

/// Aplică o schimbare jocului din memorie și din games.json. Fișierul e citit din nou înainte
/// de scriere, ca modificările făcute între timp de aplicație să nu se piardă.
fn update_game(id: &str, change: impl Fn(&mut Game) + Send + Clone + 'static) {
    let demo = with_state(|s| {
        if let Some(g) = s.games.iter_mut().find(|g| g.id == id) {
            change.clone()(g);
        }
        s.demo
    })
    .unwrap_or(true);
    if demo {
        return;
    }
    let id = id.to_string();
    std::thread::spawn(move || {
        let Ok(mut games) = library::load_games() else { return };
        if let Some(g) = games.iter_mut().find(|g| g.id == id) {
            change(g);
            let _ = library::save_games(&games);
        }
    });
}

fn remove_game(id: &str) {
    let demo = with_state(|s| {
        s.games.retain(|g| g.id != id);
        s.demo
    })
    .unwrap_or(true);
    if demo {
        return;
    }
    let id = id.to_string();
    std::thread::spawn(move || {
        let Ok(mut games) = library::load_games() else { return };
        games.retain(|g| g.id != id);
        let _ = library::save_games(&games);
    });
}

/// Cardurile și eroul unui joc, după o schimbare de stare
fn refresh_game(ui: &AppWindow, id: &str) {
    with_state(|state| {
        for ri in 0..state.rows.len() {
            for ci in 0..state.rows[ri].entries.len() {
                let e = state.rows[ri].entries[ci].clone();
                if matches!(e, Entry::Game(gi) if state.games[gi].id == id) {
                    let card = card_for(state, &e);
                    state.rows[ri].cards.set_row_data(ci, card);
                }
            }
        }
        let hero = state.hero_for.clone();
        state.hero_for.clear();
        update_hero(ui, state);
        if state.hero_for.is_empty() {
            state.hero_for = hero;
        }
    });
    desktop::refresh(ui);
}

// ---------------------------------------------------------------------------------------------
// File și niveluri
// ---------------------------------------------------------------------------------------------

fn set_tab(ui: &AppWindow, tab: usize) {
    with_state(|state| {
        state.tab = tab;
        state.emu_system = None;
        state.store = None;
        state.store_level2 = false;
        rebuild_rows_in(ui, state, true, None);
    });
}

fn switch_tab(ui: &AppWindow, dir: i32) {
    let tab = with_state(|s| {
        sound(s, "tab");
        (s.tab as i32 + dir).rem_euclid(TABS.len() as i32) as usize
    });
    if let Some(tab) = tab {
        set_tab(ui, tab);
    }
}

/// A pe un card: intră în sistem / în „Neinstalate”, pornește jocul sau îi deschide opțiunile
/// Dashboard-ul din Big Picture (R3 / D / iconița din bara de sus), peste bibliotecă
fn open_dash(ui: &AppWindow) {
    play_sound("select");
    with_state(|s| s.dash_open = true);
    bp_dashboard(ui);
    ui.set_dash_open(true);
}

fn close_dash(ui: &AppWindow) {
    play_sound("back");
    with_state(|s| s.dash_open = false);
    ui.set_dash_open(false);
}

/// Stânga / dreapta pe Dashboard: ziua din grafic al cărei timp se vede
fn dash_nav(ui: &AppWindow, dx: i32) {
    if dx == 0 {
        return;
    }
    let n = ui.global::<Desk>().get_dash_bars().row_count() as i32;
    let cur = ui.get_bp_dash_sel();
    let next = (cur + dx.signum()).clamp(0, (n - 1).max(0));
    if next != cur {
        play_sound("move");
        ui.set_bp_dash_sel(next);
    }
}

/// A pe Dashboard: graficul trece între 7 și 30 de zile
fn dash_toggle_range(ui: &AppWindow) {
    play_sound("select");
    with_state(|s| s.desk.range = if s.desk.range == 30 { 7 } else { 30 });
    bp_dashboard(ui);
}

/// Big Picture → Dashboard: aceleași date ca Dashboard-ul din desktop (Desk.dash-*) plus discurile
fn bp_dashboard(ui: &AppWindow) {
    desktop::dash::render_stats(ui);
    // Axa graficului: pași „rotunzi” (15 min, 30 min, 1 h, 2 h…), cel mult 4 linii peste zero
    let bars = ui.global::<Desk>().get_dash_bars();
    let max = bars.iter().map(|b| b.secs.max(0) as u64).max().unwrap_or(0);
    let step = [600u64, 900, 1800, 3600, 7200, 10800, 14400, 21600, 43200, 86400]
        .into_iter()
        .find(|st| max.div_ceil(*st) <= 4)
        .unwrap_or(86400);
    let lines = max.div_ceil(step).max(1);
    let axis: Vec<SharedString> = (0..=lines)
        .map(|k| if k == 0 { "0".into() } else { desktop::dash::fmt_dur(k * step).into() })
        .collect();
    ui.set_bp_axis(ModelRc::new(VecModel::from(axis)));
    ui.set_bp_axis_max((lines * step) as i32);
    ui.set_bp_dash_sel(bars.row_count() as i32 - 1);
    let disks: Vec<DDisk> = sysmon::disks()
        .into_iter()
        .map(|(mount, free, total)| DDisk {
            mount: mount.into(),
            meta: SharedString::new(),
            free: trv("about.disk_free", &[("free", &sysmon::short_size(free)), ("total", &sysmon::short_size(total))]).into(),
            frac: if total > 0 { (1.0 - free as f32 / total as f32).clamp(0.0, 1.0) } else { 0.0 },
        })
        .collect();
    ui.set_bp_disks(ModelRc::new(VecModel::from(disks)));
    // Etichetele bibliotecii, reîmpărțite pe rânduri după lățimea cardului din Big Picture
    // (textul e mai mare decât în desktop: ~7.5px pe caracter în loc de 6)
    let items: Vec<String> = ui.global::<Desk>().get_dash_chips().iter().flat_map(|r| r.items.iter().map(|x| x.to_string()).collect::<Vec<_>>()).collect();
    let w = ui.window().size().width as f32 / ui.window().scale_factor();
    let card = ((w - 96.0 - 18.0) * 2.0 / 5.0 - 44.0).max(240.0);
    ui.set_bp_chips(ModelRc::new(VecModel::from(desktop::dash::wrap_chips(items, card * 0.72))));
}

fn activate_selected(ui: &AppWindow) {
    let Some(entry) = with_state(|s| selected_entry(s)).flatten() else { return };
    play_sound("select");
    match entry {
        Entry::System(sys) => with_state(|s| {
            s.emu_return = s.rows.get(s.sel_row).map(|r| r.col).unwrap_or(0);
            s.emu_system = Some(sys);
            rebuild_rows_in(ui, s, true, None);
        })
        .unwrap_or(()),
        Entry::Shop(st) => with_state(|s| {
            s.shop_return = s.rows.get(s.sel_row).map(|r| r.col).unwrap_or(0);
            s.store = Some(st);
            s.store_level2 = false;
            rebuild_rows_in(ui, s, true, None);
        })
        .unwrap_or(()),
        Entry::Store => with_state(|s| {
            s.store_return = s.rows.get(s.sel_row).map(|r| r.col).unwrap_or(0);
            s.store_level2 = true;
            rebuild_rows_in(ui, s, true, None);
        })
        .unwrap_or(()),
        Entry::Game(gi) => {
            let (id, installed, running) = with_state(|s| {
                let g = &s.games[gi];
                (g.id.clone(), g.is_installed(), s.status.contains_key(&g.id))
            })
            .unwrap();
            if running {
                // Ca în aplicație: un joc pornit nu se mai pornește a doua oară; opțiunile au Stop
                open_menu(ui);
            } else if installed {
                launch(ui, &id);
            } else {
                open_menu(ui);
            }
        }
    }
}

/// B pe nivelul 2: înapoi la nivelul 1. Întoarce true dacă a tratat apăsarea.
fn level_back(ui: &AppWindow) -> bool {
    with_state(|s| {
        if s.tab_key() == "emulator" && s.emu_system.is_some() {
            s.emu_system = None;
            let col = s.emu_return;
            rebuild_rows_in(ui, s, true, Some(col));
            true
        } else if s.tab_key() == "stores" && s.store_level2 {
            s.store_level2 = false;
            let col = s.store_return;
            rebuild_rows_in(ui, s, true, Some(col));
            true
        } else if s.tab_key() == "stores" && s.store.is_some() {
            s.store = None;
            let col = s.shop_return;
            rebuild_rows_in(ui, s, true, Some(col));
            true
        } else {
            false
        }
    })
    .unwrap_or(false)
}

// ---------------------------------------------------------------------------------------------
// Opțiunile jocului (X): lista principală și submeniul Manage
// ---------------------------------------------------------------------------------------------

fn main_items(s: &State, g: &Game) -> Vec<(&'static str, MenuItem)> {
    let t = |k: &str| SharedString::from(s.tr.t(k));
    let item = |label: SharedString, icon: &str, danger: bool, submenu: bool| MenuItem { label, icon: icon.into(), danger, submenu };
    let mut v = Vec::new();
    if s.status.contains_key(&g.id) {
        v.push(("stop", item(t("game.btn.force_stop_title"), "■", true, false)));
    } else if s.installs.contains_key(&g.id) {
        v.push(("cancel_install", item(t("bp.cancel_install"), "■", true, false)));
    } else if g.is_installed() {
        v.push(("play", item(t("bp.opt.play"), "▸", false, false)));
    } else {
        v.push(("play", item(t("bp.opt.install"), "↓", false, false)));
    }
    // hasEpicUpdate: Epic / GOG instalat cu o versiune nouă
    if g.is_installed() && !s.installs.contains_key(&g.id) && s.desk.updates.contains(&g.id) {
        v.push(("epic_update", item(t("epic.update_action"), "", false, false)));
    }
    v.push(("favorite", item(if g.favorite == Some(true) { t("bp.opt.rem_fav") } else { t("bp.opt.add_fav") }, "", false, false)));
    v.push(("manage", item(t("bp.opt.manage"), "", false, true)));
    v.push(("properties", item(t("bp.opt.properties"), "", false, false)));
    v.push(("cancel", item(t("bp.opt.cancel"), "", false, false)));
    v
}

fn manage_items(s: &State, g: &Game, menu: &Menu) -> Vec<(&'static str, MenuItem)> {
    let item = |id: &'static str, key: &str, danger: bool| (id, MenuItem { label: s.tr.t(key).into(), icon: "".into(), danger, submenu: false });
    let mut v = vec![
        item("hide", if g.hidden == Some(true) { "bp.opt.unhide" } else { "bp.opt.hide" }, false),
        item("browse", "bp.opt.browse", false),
        item("log", "bp.opt.launch_log", false),
    ];
    // Jocurile emulate n-au dezinstalare: ROM-ul se șterge din folderul lui
    if g.is_installed() && !is_emulated(g) {
        v.push(item("uninstall", "bp.opt.uninstall", true));
    }
    v.push(item("remove", "bp.opt.remove", true));
    for (i, (id, it)) in v.iter_mut().enumerate() {
        if menu.armed == Some((*id, i)) {
            it.label = format!("{} — {}", it.label, s.tr.t("bp.opt.confirm_again")).into();
        }
    }
    v
}

fn show_menu(ui: &AppWindow) {
    with_state(|s| {
        let Some(menu) = s.menu.as_ref() else {
            ui.set_details_open(false);
            return;
        };
        let Some(g) = s.game(&menu.game_id).cloned() else {
            s.menu = None;
            ui.set_details_open(false);
            return;
        };
        let main = main_items(s, &g);
        let manage = manage_items(s, &g, menu);
        let manage_parent = main.iter().position(|(id, _)| *id == "manage").map(|i| i as i32).unwrap_or(-1);
        ui.set_details_label(s.tr.t("bp.opt.title").to_uppercase().into());
        ui.set_details_title(g.title.clone().into());
        ui.set_details_crumb(s.tr.t(if menu.col == 1 { "bp.opt.breadcrumb_manage" } else { "bp.opt.breadcrumb" }).into());
        ui.set_details_main(ModelRc::from(Rc::new(VecModel::from(main.into_iter().map(|(_, m)| m).collect::<Vec<_>>()))));
        ui.set_details_manage(ModelRc::from(Rc::new(VecModel::from(manage.into_iter().map(|(_, m)| m).collect::<Vec<_>>()))));
        ui.set_details_col(menu.col as i32);
        ui.set_details_main_sel(menu.main_sel as i32);
        ui.set_details_manage_sel(menu.manage_sel as i32);
        ui.set_details_manage_parent(manage_parent);
        ui.set_details_open(true);
    });
}

fn open_menu(ui: &AppWindow) {
    let opened = with_state(|s| {
        let id = selected_game_id(s)?;
        s.menu = Some(Menu { game_id: id, col: 0, main_sel: 0, manage_sel: 0, armed: None });
        Some(())
    })
    .flatten();
    if opened.is_some() {
        show_menu(ui);
    }
}

fn close_menu(ui: &AppWindow) {
    with_state(|s| s.menu = None);
    ui.set_details_open(false);
}

fn menu_nav(ui: &AppWindow, dx: i32, dy: i32) {
    with_state(|s| {
        let Some(g) = s.menu.as_ref().and_then(|m| s.game(&m.game_id)).cloned() else { return };
        let main_len = main_items(s, &g).len();
        let main_ids: Vec<&str> = main_items(s, &g).into_iter().map(|(id, _)| id).collect();
        let manage_len = manage_items(s, &g, s.menu.as_ref().unwrap()).len();
        let m = s.menu.as_mut().unwrap();
        let mut moved = false;
        if dy != 0 {
            // Lista se învârte (de la ultimul rând la primul), ca în aplicație
            if m.col == 0 {
                m.main_sel = (m.main_sel as i32 + dy.signum()).rem_euclid(main_len as i32) as usize;
            } else {
                m.manage_sel = (m.manage_sel as i32 + dy.signum()).rem_euclid(manage_len as i32) as usize;
            }
            m.armed = None;
            moved = true;
        } else if dx > 0 && m.col == 0 && main_ids.get(m.main_sel) == Some(&"manage") {
            m.col = 1;
            m.manage_sel = 0;
            moved = true;
        } else if dx < 0 && m.col == 1 {
            m.col = 0;
            m.armed = None;
            moved = true;
        }
        if moved {
            sound(s, "move");
        }
    });
    show_menu(ui);
}

fn menu_back(ui: &AppWindow) {
    let in_manage = with_state(|s| {
        sound(s, "back");
        match s.menu.as_mut() {
            Some(m) if m.col == 1 => {
                m.col = 0;
                m.armed = None;
                true
            }
            _ => false,
        }
    })
    .unwrap_or(false);
    if in_manage {
        show_menu(ui);
    } else {
        close_menu(ui);
    }
}

fn menu_activate(ui: &AppWindow) {
    let picked = with_state(|s| {
        let menu = s.menu.as_ref()?;
        let g = s.game(&menu.game_id)?.clone();
        let action = if menu.col == 0 {
            main_items(s, &g).get(menu.main_sel)?.0
        } else {
            let items = manage_items(s, &g, menu);
            let (id, item) = items.get(menu.manage_sel)?;
            // Acțiunile distructive cer a doua apăsare (un confirm() nu se poate apăsa cu controller-ul)
            if item.danger {
                let sel = menu.manage_sel;
                let m = s.menu.as_mut().unwrap();
                if m.armed != Some((id, sel)) {
                    m.armed = Some((id, sel));
                    sound(s, "move");
                    return Some(("", g));
                }
                m.armed = None;
            }
            *id
        };
        sound(s, "select");
        Some((action, g))
    })
    .flatten();
    let Some((action, g)) = picked else { return };
    let tr_title = |key: &str| trv(key, &[("title", &g.title)]);
    match action {
        "" => show_menu(ui),
        "play" => {
            close_menu(ui);
            if g.is_installed() {
                launch(ui, &g.id);
            } else {
                install(ui, &g.id);
            }
        }
        "stop" => {
            close_menu(ui);
            stop_game(ui, &g.id);
        }
        "cancel_install" => {
            close_menu(ui);
            installs::cancel(ui, &g);
        }
        "epic_update" => {
            close_menu(ui);
            installs::start_with(ui, &g, true);
        }
        "favorite" => {
            let fav = g.favorite != Some(true);
            update_game(&g.id, move |x| x.favorite = Some(fav));
            rebuild_rows(ui);
            show_menu(ui);
            toast(ui, &tr_title(if fav { "toast.fav_added" } else { "toast.fav_removed" }));
        }
        "manage" => {
            with_state(|s| {
                if let Some(m) = s.menu.as_mut() {
                    m.col = 1;
                    m.manage_sel = 0;
                }
            });
            show_menu(ui);
        }
        "properties" => {
            close_menu(ui);
            open_props(ui, &g.id);
        }
        "hide" => {
            let hidden = g.hidden != Some(true);
            update_game(&g.id, move |x| x.hidden = Some(hidden));
            close_menu(ui);
            rebuild_rows(ui);
            toast(ui, &tr_title(if hidden { "toast.game_hidden" } else { "toast.game_unhidden" }));
        }
        "browse" => {
            close_menu(ui);
            let (exe, prefix, title) = (g.exe_path.clone(), g.wine_prefix.clone(), g.title.clone());
            std::thread::spawn(move || {
                let _ = nexusdeck_core::wine_tools::open_game_folder(exe, prefix, Some(title));
            });
        }
        "log" => {
            close_menu(ui);
            open_log(ui, &g);
        }
        "uninstall" => {
            close_menu(ui);
            uninstall(ui, g);
        }
        "remove" => {
            close_menu(ui);
            let tag = source_tag(&g);
            if tag != "CUSTOM" && tag != "NATIVE" {
                // Jocurile din magazine rămân în bibliotecă, ca neinstalate
                let steam_exe = (tag == "STEAM").then(|| format!("steam://install/{}", g.id.trim_start_matches("steam_")));
                update_game(&g.id, move |x| {
                    x.extra.insert("is_installed".into(), json!(false));
                    x.exe_path = steam_exe.clone().unwrap_or_default();
                });
            } else {
                remove_game(&g.id);
            }
            rebuild_rows(ui);
            toast(ui, &tr_title("toast.game_removed"));
        }
        _ => close_menu(ui),
    }
}

fn uninstall(ui: &AppWindow, g: Game) {
    if is_gog(&g) && g.extra.get("gog_heroic").and_then(|v| v.as_bool()) == Some(true) {
        toast(ui, &trv("gog.heroic_uninstall", &[("title", &g.title)]));
        return;
    }
    toast(ui, &trv("toast.game_uninstalling", &[("title", &g.title)]));
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let tag = source_tag(&g);
        let result = uninstall_files_blocking(&g);
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            match result {
                Ok(()) => {
                    let steam_exe = (tag == "STEAM").then(|| format!("steam://install/{}", g.id.trim_start_matches("steam_")));
                    let gog = is_gog(&g);
                    update_game(&g.id, move |x| {
                        x.extra.insert("is_installed".into(), json!(false));
                        x.exe_path = steam_exe.clone().unwrap_or_default();
                        if gog {
                            x.extra.insert("gog_install_path".into(), json!(""));
                        }
                    });
                    rebuild_rows(&ui);
                    toast(&ui, &trv("toast.game_uninstalled", &[("title", &g.title)]));
                }
                Err(e) => toast(&ui, &trv("toast.error_generic", &[("err", &e)])),
            }
        });
    });
}

// ---------------------------------------------------------------------------------------------
// Proprietăți (Properties...): runner, ajustări Wine, emulator și core
// ---------------------------------------------------------------------------------------------

fn env_on(g: &Game, key: &str, val: &str) -> bool {
    g.env_vars.as_ref().and_then(|e| e.get(key)).is_some_and(|v| v == val)
}

fn open_props(ui: &AppWindow, id: &str) {
    with_state(|s| {
        let Some(g) = s.game(id).cloned() else { return };
        if s.runners.is_empty() {
            s.runners = runners::collect_available_runners();
        }
        let draft = Draft {
            runner_path: if g.runner_path.is_empty() {
                s.runners.first().map(|r| r.path.clone()).unwrap_or_else(|| "/usr/bin/wine".into())
            } else {
                g.runner_path.clone()
            },
            use_gamemode: g.use_gamemode,
            use_mangohud: g.use_mangohud,
            dxvk: env_on(&g, "DXVK_ENABLE", "true") || env_on(&g, "DXVK_ENABLED", "1"),
            vkd3d: !env_on(&g, "NEXUS_DISABLE_VKD3D", "1"),
            esync: env_on(&g, "WINEESYNC", "1"),
            fsync: env_on(&g, "WINEFSYNC", "1"),
            fsr: env_on(&g, "WINE_FULLSCREEN_FSR", "1"),
            battleye: env_on(&g, "BATTLEYE_RUNTIME", "1"),
            eac: env_on(&g, "EASY_ANTI_CHEAT_RUNTIME", "1"),
            launch_args: g.launch_args.clone().unwrap_or_default(),
            emulator: extra_str(&g, "emulator").to_string(),
            core: extra_str(&g, "core").to_string(),
        };
        s.props = Some(Props { game_id: g.id.clone(), sel: 0, draft });
    });
    show_props(ui);
}

/// Rândurile: (cheie, rând afișat)
fn prop_rows(s: &State) -> Vec<(&'static str, PropRow)> {
    let Some(p) = s.props.as_ref() else { return Vec::new() };
    let Some(g) = s.game(&p.game_id) else { return Vec::new() };
    let d = &p.draft;
    let t = |k: &str| SharedString::from(s.tr.t(k));
    let toggle = |key: &'static str, label: SharedString, on: bool| {
        (key, PropRow { label, kind: "toggle".into(), value: if on { t("bp.props.on") } else { t("bp.props.off") }, on })
    };
    let cycle = |key: &'static str, label: SharedString, value: String| (key, PropRow { label, kind: "cycle".into(), value: format!("‹  {value}  ›").into(), on: false });
    let save = ("save", PropRow { label: t("bp.props.save"), kind: "action".into(), value: SharedString::new(), on: false });

    if is_emulated(g) {
        let sys = system_of(g);
        let info = s.emu.as_ref().and_then(|o| o.systems.iter().find(|x| x.id == sys));
        let default_emu = info.and_then(|i| i.emulator.clone());
        let emu_text = if d.emulator.is_empty() {
            s.tr.tv("emu.default_option", &[("name", &default_emu.clone().map(|e| emulator_name(&e)).unwrap_or_else(|| s.tr.t("emu.none")))])
        } else {
            emulator_name(&d.emulator)
        };
        let mut rows = vec![cycle("emulator", t("emu.emulator"), emu_text)];
        let effective = if d.emulator.is_empty() { default_emu.unwrap_or_default() } else { d.emulator.clone() };
        if effective == "retroarch" {
            let first_core = info.and_then(|i| i.cores.first().cloned()).unwrap_or_else(|| s.tr.t("emu.none"));
            let core_text = if d.core.is_empty() { s.tr.tv("emu.default_option", &[("name", &first_core)]) } else { d.core.clone() };
            rows.push(cycle("core", t("emu.core"), core_text));
        }
        if !win_ui() {
            rows.push(toggle("use_gamemode", t("modal.game.gamemode"), d.use_gamemode));
            rows.push(toggle("use_mangohud", t("modal.game.mangohud"), d.use_mangohud));
        }
        rows.push(save);
        return rows;
    }
    let runner = s.runners.iter().find(|r| r.path == d.runner_path && r.path != "native").map(|r| r.name.clone()).unwrap_or_else(|| {
        let tmp = Game { runner_path: d.runner_path.clone(), ..Default::default() };
        s.runner_label(&tmp)
    });
    let args = if d.launch_args.is_empty() { s.tr.t("bp.props.none") } else { d.launch_args.clone() };
    let mut rows = vec![
        cycle("runner_path", t("modal.game.runner"), runner),
        toggle("use_gamemode", t("modal.game.gamemode"), d.use_gamemode),
        toggle("use_mangohud", t("modal.game.mangohud"), d.use_mangohud),
        toggle("dxvk", t("bp.props.dxvk"), d.dxvk),
        toggle("vkd3d", t("bp.props.vkd3d"), d.vkd3d),
        toggle("esync", t("bp.props.esync"), d.esync),
        toggle("fsync", t("bp.props.fsync"), d.fsync),
        toggle("fsr", t("bp.props.fsr"), d.fsr),
        toggle("battleye", t("bp.props.battleye"), d.battleye),
        toggle("eac", t("bp.props.eac"), d.eac),
        ("launch_args", PropRow { label: t("modal.game.args"), kind: "info".into(), value: args.into(), on: false }),
        save,
    ];
    // Pe Windows jocurile rulează nativ: runner-ul și ajustările Wine nu au sens
    if win_ui() {
        rows.retain(|(k, _)| *k == "launch_args" || *k == "save");
    } else if d.runner_path == "native" {
        // Joc Linux nativ: fără ajustările Wine
        rows.retain(|(k, _)| matches!(*k, "runner_path" | "use_gamemode" | "use_mangohud" | "launch_args" | "save"));
    }
    rows
}

fn show_props(ui: &AppWindow) {
    with_state(|s| {
        let Some(p) = s.props.as_ref() else {
            ui.set_props_open(false);
            return;
        };
        let Some(g) = s.game(&p.game_id).cloned() else { return };
        let rows = prop_rows(s);
        let sel = p.sel.min(rows.len().saturating_sub(1));
        ui.set_props_label(s.tr.t("bp.props.title").to_uppercase().into());
        ui.set_props_title(g.title.clone().into());
        let exe = if g.exe_path.is_empty() { s.tr.t("bp.props.no_exe") } else { g.exe_path.clone() };
        ui.set_props_source(format!("{} • {exe}", source_tag(&g)).into());
        ui.set_props_rows(ModelRc::from(Rc::new(VecModel::from(rows.into_iter().map(|(_, r)| r).collect::<Vec<_>>()))));
        ui.set_props_sel(sel as i32);
        ui.set_props_open(true);
    });
}

fn close_props(ui: &AppWindow) {
    with_state(|s| {
        sound(s, "back");
        s.props = None;
    });
    ui.set_props_open(false);
}

fn props_nav(ui: &AppWindow, dx: i32, dy: i32) {
    with_state(|s| {
        let rows = prop_rows(s);
        let Some(p) = s.props.as_mut() else { return };
        if dy != 0 {
            p.sel = (p.sel as i32 + dy.signum()).rem_euclid(rows.len() as i32) as usize;
        } else if dx != 0 && rows.get(p.sel).is_some_and(|(_, r)| r.kind == "cycle") {
            let key = rows[p.sel].0;
            cycle_prop(s, key, dx.signum());
        } else {
            return;
        }
        sound(s, "move");
    });
    show_props(ui);
}

fn cycle_prop(s: &mut State, key: &str, dir: i32) {
    let emu = s.emu.clone();
    let mut runners: Vec<String> = s.runners.iter().map(|r| r.path.clone()).collect();
    // „Linux Native” după Wine-ul sistemului (lista de runnere conține doar Wine / Proton)
    if !win_ui() && !runners.iter().any(|r| r == "native") {
        runners.insert(runners.len().min(1), "native".into());
    }
    let Some(p) = s.props.as_mut() else { return };
    let sys = s.games.iter().find(|g| g.id == p.game_id).map(system_of).unwrap_or_default();
    let info = emu.as_ref().and_then(|o| o.systems.iter().find(|x| x.id == sys));
    let (options, current): (Vec<String>, &mut String) = match key {
        "emulator" => (
            std::iter::once(String::new()).chain(info.map(|i| i.available_emulators.clone()).unwrap_or_default()).collect(),
            &mut p.draft.emulator,
        ),
        "core" => (std::iter::once(String::new()).chain(info.map(|i| i.cores.clone()).unwrap_or_default()).collect(), &mut p.draft.core),
        _ => (runners, &mut p.draft.runner_path),
    };
    if options.is_empty() {
        return;
    }
    let cur = options.iter().position(|o| o == current);
    let next = match cur {
        Some(c) => (c as i32 + dir).rem_euclid(options.len() as i32) as usize,
        None => 0,
    };
    *current = options[next].clone();
}

fn props_activate(ui: &AppWindow) {
    let action = with_state(|s| {
        let rows = prop_rows(s);
        let sel = s.props.as_ref()?.sel;
        let (key, row) = rows.get(sel)?.clone();
        match row.kind.as_str() {
            "toggle" => {
                let d = &mut s.props.as_mut()?.draft;
                let flag = match key {
                    "use_gamemode" => &mut d.use_gamemode,
                    "use_mangohud" => &mut d.use_mangohud,
                    "dxvk" => &mut d.dxvk,
                    "vkd3d" => &mut d.vkd3d,
                    "esync" => &mut d.esync,
                    "fsync" => &mut d.fsync,
                    "fsr" => &mut d.fsr,
                    "battleye" => &mut d.battleye,
                    _ => &mut d.eac,
                };
                *flag = !*flag;
                sound(s, "select");
                Some(false)
            }
            "cycle" => {
                cycle_prop(s, key, 1);
                sound(s, "move");
                Some(false)
            }
            "action" => Some(true),
            // Argumentele de lansare: tastatura virtuală (bp.props.args_prompt)
            _ => {
                let p = s.props.as_ref()?;
                let title = s.game(&p.game_id).map(|g| g.title.clone()).unwrap_or_default();
                s.osk_args = Some(p.draft.launch_args.clone());
                ui.set_osk_placeholder(s.tr.tv("bp.props.args_prompt", &[("title", &title)]).into());
                None
            }
        }
    })
    .flatten();
    match action {
        Some(true) => save_props(ui),
        Some(false) => show_props(ui),
        None => {
            if with_state(|s| s.osk_args.is_some()).unwrap_or(false) {
                search::open(ui);
            }
        }
    }
}

fn save_props(ui: &AppWindow) {
    let Some((id, title, d, emulated)) = with_state(|s| {
        let p = s.props.as_ref()?;
        let g = s.game(&p.game_id)?;
        Some((g.id.clone(), g.title.clone(), p.draft.clone(), is_emulated(g)))
    })
    .flatten() else {
        return;
    };
    if emulated {
        let effective_retroarch = with_state(|s| {
            let g = s.game(&id)?;
            let def = s.emu.as_ref()?.systems.iter().find(|x| x.id == system_of(g))?.emulator.clone().unwrap_or_default();
            Some(if d.emulator.is_empty() { def == "retroarch" } else { d.emulator == "retroarch" })
        })
        .flatten()
        .unwrap_or(false);
        update_game(&id, move |g| {
            if d.emulator.is_empty() {
                g.extra.remove("emulator");
            } else {
                g.extra.insert("emulator".into(), json!(d.emulator));
            }
            if !d.core.is_empty() && effective_retroarch {
                g.extra.insert("core".into(), json!(d.core));
            } else {
                g.extra.remove("core");
            }
            g.use_gamemode = d.use_gamemode;
            g.use_mangohud = d.use_mangohud;
        });
    } else {
        update_game(&id, move |g| {
            g.runner_path = d.runner_path.clone();
            g.use_gamemode = d.use_gamemode;
            g.use_mangohud = d.use_mangohud;
            g.launch_args = Some(d.launch_args.clone());
            let mut env = g.env_vars.clone().unwrap_or_default();
            let mut set = |k: &str, on: bool, v: &str| {
                if on {
                    env.insert(k.into(), v.into());
                } else {
                    env.remove(k);
                }
            };
            set("DXVK_ENABLE", d.dxvk, "true");
            if !d.dxvk {
                env.remove("DXVK_ENABLED");
            }
            let mut set = |k: &str, on: bool, v: &str| {
                if on {
                    env.insert(k.into(), v.into());
                } else {
                    env.remove(k);
                }
            };
            set("NEXUS_DISABLE_VKD3D", !d.vkd3d, "1");
            set("WINEESYNC", d.esync, "1");
            set("WINEFSYNC", d.fsync, "1");
            set("WINE_FULLSCREEN_FSR", d.fsr, "1");
            set("BATTLEYE_RUNTIME", d.battleye, "1");
            set("EASY_ANTI_CHEAT_RUNTIME", d.eac, "1");
            if d.runner_path == "native" {
                for k in ["DXVK_ENABLE", "DXVK_ENABLED", "NEXUS_DISABLE_VKD3D", "WINEESYNC", "WINEFSYNC", "WINE_FULLSCREEN_FSR", "BATTLEYE_RUNTIME", "EASY_ANTI_CHEAT_RUNTIME", "WINEDLLOVERRIDES"] {
                    env.remove(k);
                }
            }
            g.env_vars = Some(env);
        });
    }
    with_state(|s| {
        sound(s, "select");
        s.props = None;
    });
    ui.set_props_open(false);
    rebuild_rows(ui);
    toast(ui, &trv("toast.settings_saved", &[("title", &title)]));
}

// ---------------------------------------------------------------------------------------------
// Jurnalul ultimei lansări
// ---------------------------------------------------------------------------------------------

fn open_log(ui: &AppWindow, g: &Game) {
    let view = launch_log::read(&g.id);
    ui.set_log_label(tr("log.title").to_uppercase().into());
    ui.set_log_title(g.title.clone().into());
    ui.set_log_scroll_hint(tr("bp.log.scroll").into());
    match view {
        Some(v) => {
            let when = chrono::DateTime::from_timestamp(v.modified as i64, 0)
                .map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S").to_string())
                .unwrap_or_default();
            let clipped = if v.clipped { tr("log.clipped") } else { String::new() };
            let meta: Vec<String> = [when, v.path.clone(), clipped].into_iter().filter(|s| !s.is_empty()).collect();
            ui.set_log_meta(meta.join(" · ").into());
            ui.set_log_text(if v.content.is_empty() { tr("log.empty") } else { v.content }.into());
        }
        None => {
            ui.set_log_meta(SharedString::new());
            ui.set_log_text(tr("log.empty").into());
        }
    }
    ui.set_log_open(true);
    with_state(|s| s.log_open = true);
    // Ca în aplicație, jurnalul se deschide la final
    let weak = ui.as_weak();
    Timer::single_shot(Duration::from_millis(30), move || {
        if let Some(ui) = weak.upgrade() {
            ui.invoke_scroll_log(1.0e6);
        }
    });
}

fn close_log(ui: &AppWindow) {
    with_state(|s| {
        sound(s, "back");
        s.log_open = false;
    });
    ui.set_log_open(false);
}

// ---------------------------------------------------------------------------------------------
// Intrările: tastatura, mouse-ul și controller-ul trec toate pe aici
// ---------------------------------------------------------------------------------------------

#[derive(PartialEq)]
enum Layer {
    Library,
    Dash,
    Osk,
    Settings,
    Menu,
    Props,
    Log,
}

fn layer() -> Layer {
    with_state(|s| {
        if s.osk.is_some() {
            Layer::Osk
        } else if s.drawer.is_some() {
            Layer::Settings
        } else if s.dash_open {
            Layer::Dash
        } else if s.log_open {
            Layer::Log
        } else if s.props.is_some() {
            Layer::Props
        } else if s.menu.is_some() {
            Layer::Menu
        } else {
            Layer::Library
        }
    })
    .unwrap_or(Layer::Library)
}

fn on_nav(ui: &AppWindow, dx: i32, dy: i32) {
    match layer() {
        Layer::Osk => search::nav(ui, dx, dy),
        Layer::Settings => quick::nav(ui, dx, dy),
        Layer::Log => ui.invoke_scroll_log(if dy.abs() > 1 { dy as f32 * 60.0 } else { dy as f32 * 44.0 }),
        Layer::Props => props_nav(ui, dx, dy),
        Layer::Menu => menu_nav(ui, dx, dy),
        Layer::Dash => dash_nav(ui, dx),
        Layer::Library => navigate(ui, dx, dy),
    }
}

/// R3 / D: deschide sau închide Dashboard-ul (doar din bibliotecă)
fn on_dashboard(ui: &AppWindow) {
    match layer() {
        Layer::Library => open_dash(ui),
        Layer::Dash => close_dash(ui),
        _ => {}
    }
}

fn on_accept(ui: &AppWindow) {
    match layer() {
        Layer::Osk => search::press_focused(ui),
        Layer::Settings => quick::activate(ui),
        Layer::Log => {}
        Layer::Props => props_activate(ui),
        Layer::Menu => menu_activate(ui),
        Layer::Dash => dash_toggle_range(ui),
        Layer::Library => activate_selected(ui),
    }
}

fn on_back(ui: &AppWindow) {
    match layer() {
        Layer::Osk => search::close(ui),
        Layer::Settings => quick::close(ui),
        Layer::Log => close_log(ui),
        Layer::Props => close_props(ui),
        Layer::Menu => menu_back(ui),
        Layer::Dash => close_dash(ui),
        Layer::Library => {
            play_sound("back");
            // B cu o căutare activă o șterge (ca în aplicație)
            if with_state(|s| search::active(s)).unwrap_or(false) {
                search::set_query(ui, String::new());
            } else if !level_back(ui) {
                desktop::exit_big_picture(ui);
            }
        }
    }
}

fn on_options(ui: &AppWindow) {
    match layer() {
        Layer::Library => {
            if with_state(|s| selected_game_id(s).is_some()).unwrap_or(false) {
                play_sound("select");
                open_menu(ui);
            }
        }
        Layer::Menu => menu_back(ui),
        // X pe tastatura virtuală: șterge
        Layer::Osk => search::key(ui, "⌫"),
        _ => {}
    }
}

fn on_tab(ui: &AppWindow, dir: i32) {
    match layer() {
        Layer::Library => switch_tab(ui, dir),
        Layer::Settings => quick::switch_tab(ui, dir),
        // LB / RB: o pagină în jurnal
        Layer::Log => ui.invoke_scroll_log(dir as f32 * ui.window().size().height as f32 * 0.6 / ui.window().scale_factor()),
        _ => {}
    }
}

fn on_search(ui: &AppWindow) {
    match layer() {
        Layer::Library => search::open(ui),
        // Y pe tastatura virtuală: spațiu
        Layer::Osk => search::key(ui, "SPACE"),
        _ => {}
    }
}

fn on_settings(ui: &AppWindow) {
    match layer() {
        Layer::Library => quick::open(ui),
        Layer::Settings => quick::close(ui),
        _ => {}
    }
}

fn on_card_clicked(ui: &AppWindow, ri: usize, ci: usize) {
    if layer() != Layer::Library {
        return;
    }
    let already = with_state(|s| {
        let same = s.sel_row == ri && s.rows.get(ri).is_some_and(|r| r.col == ci);
        if !same {
            if let Some(r) = s.rows.get_mut(ri) {
                r.col = ci;
            }
            s.sel_row = ri;
            let label = row_label(s, ri);
            if let Some(r) = s.rows.get(ri) {
                let v = row_value(r, &label);
                s.rows_model.set_row_data(ri, v);
            }
            ui.set_sel_row(ri as i32);
            sound(s, "move");
            update_hero(ui, s);
            request_visible(s);
        }
        same
    })
    .unwrap_or(false);
    // Primul click selectează, al doilea (pe cardul deja selectat) intră / pornește
    if already {
        activate_selected(ui);
    }
}

// ---------------------------------------------------------------------------------------------
// Controller: D-pad și stick-ul stâng, cu repetare când ții apăsat
// ---------------------------------------------------------------------------------------------

struct PadRepeat {
    dir: (i32, i32),
    next_at: Instant,
    layout: &'static str,
    /// controller-ele pentru care s-a arătat deja „Controller conectat”
    announced: Vec<gilrs::GamepadId>,
}

/// Glifele butoanelor după controller (detectPadLayout din aplicație)
fn apply_pad_layout(ui: &AppWindow, name: &str, vendor: Option<u16>) -> &'static str {
    let n = name.to_lowercase();
    let layout = if vendor == Some(0x054c) || ["playstation", "dualsense", "dualshock", "sony", "ps3 controller", "ps4 controller", "ps5 controller", "wireless controller"].iter().any(|k| n.contains(k)) {
        "playstation"
    } else if vendor == Some(0x057e) || ["nintendo", "pro controller", "joy-con", "joycon"].iter().any(|k| n.contains(k)) {
        "nintendo"
    } else {
        "xbox"
    };
    let th = ui.global::<Theme>();
    let (glyphs, colors, select): ([&str; 4], [u32; 4], &str) = match layout {
        "playstation" => (["✕", "○", "□", "△"], [0x60a5fa, 0xf87171, 0xf472b6, 0x34d399], if n.contains("dualsense") { "CREATE" } else { "SHARE" }),
        "nintendo" => (["B", "A", "Y", "X"], [0xe2e8f0; 4], "−"),
        _ => (["A", "B", "X", "Y"], [0x10b981, 0xef4444, 0x3b82f6, 0xfbbf24], "VIEW"),
    };
    let c = |v: u32| Color::from_rgb_u8((v >> 16) as u8, (v >> 8) as u8, v as u8);
    th.set_pad_a(glyphs[0].into());
    th.set_pad_b(glyphs[1].into());
    th.set_pad_x(glyphs[2].into());
    th.set_pad_y(glyphs[3].into());
    th.set_pad_a_color(c(colors[0]));
    th.set_pad_b_color(c(colors[1]));
    th.set_pad_x_color(c(colors[2]));
    th.set_pad_y_color(c(colors[3]));
    th.set_pad_select(select.into());
    layout
}

/// Controller-ul comandă aplicația doar cât fereastra e la vedere și are focusul (ca Gamepad API
/// în browser): cu un joc pornit în prim-plan, A nu trebuie să ajungă la Big Picture
pub(crate) fn window_active(ui: &AppWindow) -> bool {
    use slint::winit_030::WinitWindowAccessor;
    let win = ui.window();
    win.is_visible() && !win.is_minimized() && win.with_winit_window(|w| w.has_focus()).unwrap_or(true)
}

fn poll_gamepad(gilrs: &mut gilrs::Gilrs, rep: &mut PadRepeat, ui: &AppWindow) {
    use gilrs::{Axis, Button, EventType};
    let active = window_active(ui);
    while let Some(ev) = gilrs.next_event() {
        if rep.layout.is_empty() || matches!(ev.event, EventType::Connected) {
            let pad = gilrs.gamepad(ev.id);
            rep.layout = apply_pad_layout(ui, pad.name(), pad.vendor_id());
        }
        // gamepadconnected: „Controller conectat: <nume>”. Ca în browser, și pentru un controller
        // conectat deja la pornire: la primul lui eveniment (gilrs anunță Connected doar la conectare)
        match ev.event {
            EventType::Disconnected => rep.announced.retain(|id| *id != ev.id),
            _ if !rep.announced.contains(&ev.id) => {
                rep.announced.push(ev.id);
                let name = gilrs.gamepad(ev.id).name().to_string();
                toast(ui, &trv("toast.controller_connected", &[("id", &name)]));
            }
            _ => {}
        }
        // Fereastra în fundal: evenimentele se consumă fără efect (nu rămân în coadă)
        if !active {
            continue;
        }
        // În vederea desktop controller-ul nu navighează (ca în aplicație); doar Start / Options
        // deschide Big Picture, cât timp fereastra e la vedere și nu rulează niciun joc
        if desktop::is_active() {
            if let EventType::ButtonPressed(Button::Start, _) = ev.event {
                let win = ui.window();
                let idle = with_state(|s| s.status.is_empty()).unwrap_or(false);
                if idle && win.is_visible() && !win.is_minimized() && ui.global::<Desk>().get_modal().is_empty() {
                    desktop::enter_big_picture(ui);
                }
            }
            continue;
        }
        // Ultima intrare a fost de la controller: glifele arată butoanele, nu tastele
        if matches!(ev.event, EventType::ButtonPressed(..)) {
            ui.global::<Theme>().set_kb(false);
        }
        match ev.event {
            EventType::ButtonPressed(Button::South, _) => on_accept(ui),
            EventType::ButtonPressed(Button::West, _) => on_options(ui),
            EventType::ButtonPressed(Button::East, _) => on_back(ui),
            EventType::ButtonPressed(Button::North, _) => on_search(ui),
            EventType::ButtonPressed(Button::Select, _) => on_settings(ui),
            EventType::ButtonPressed(Button::RightThumb, _) => on_dashboard(ui),
            EventType::ButtonPressed(Button::Start, _) => match layer() {
                Layer::Osk => search::close(ui),
                Layer::Settings => quick::close(ui),
                Layer::Dash => close_dash(ui),
                _ => desktop::exit_big_picture(ui),
            },
            EventType::ButtonPressed(Button::LeftTrigger, _) => on_tab(ui, -1),
            EventType::ButtonPressed(Button::RightTrigger, _) => on_tab(ui, 1),
            _ => {}
        }
    }
    if !active {
        rep.dir = (0, 0);
        return;
    }
    let mut dir = (0, 0);
    for (_, pad) in gilrs.gamepads() {
        let x = pad.value(Axis::LeftStickX);
        let y = pad.value(Axis::LeftStickY);
        let d = if pad.is_pressed(Button::DPadLeft) {
            (-1, 0)
        } else if pad.is_pressed(Button::DPadRight) {
            (1, 0)
        } else if pad.is_pressed(Button::DPadUp) {
            (0, -1)
        } else if pad.is_pressed(Button::DPadDown) {
            (0, 1)
        } else if x.abs() > 0.55 && x.abs() >= y.abs() {
            (x.signum() as i32, 0)
        } else if y.abs() > 0.55 {
            (0, -(y.signum() as i32))
        } else {
            (0, 0)
        };
        if d != (0, 0) {
            dir = d;
            break;
        }
    }
    let now = Instant::now();
    if dir == (0, 0) {
        rep.dir = dir;
    } else if dir != rep.dir {
        ui.global::<Theme>().set_kb(false);
        rep.dir = dir;
        rep.next_at = now + Duration::from_millis(320);
        on_nav(ui, dir.0, dir.1);
    } else if now >= rep.next_at {
        // În jurnal derularea e continuă, ca în aplicație
        let fast = layer() == Layer::Log;
        rep.next_at = now + Duration::from_millis(if fast { 16 } else { 95 });
        on_nav(ui, dir.0, dir.1);
    }
}

// ---------------------------------------------------------------------------------------------

thread_local! {
    static FRAME_TIMES: RefCell<Vec<Instant>> = const { RefCell::new(Vec::new()) };
}

/// Slint nu rezolvă familia generică „monospace”: cerem numele real de la fontconfig
fn system_mono_font() -> Option<String> {
    let out = std::process::Command::new("fc-match").args(["-f", "%{family[0]}", "monospace"]).output().ok()?;
    let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!name.is_empty()).then_some(name)
}

thread_local! {
    static PATTERN_KEY: RefCell<String> = const { RefCell::new(String::new()) };
}

fn apply_theme(ui: &AppWindow, c: &ui_settings::ThemeColors) {
    let th = ui.global::<Theme>();
    let mode_changed = th.get_light() != c.light;
    th.set_light(c.light);
    th.set_bg(parse_color(&c.bg_primary));
    th.set_bg2(parse_color(&c.bg_secondary));
    th.set_card(parse_color(&c.bg_card));
    th.set_text(parse_color(&c.text_primary));
    th.set_text2(parse_color(&c.text_secondary));
    th.set_border(parse_color(&c.border));
    th.set_accent(parse_color(&c.accent));
    th.set_accent2(parse_color(&c.accent2));
    th.set_glow(parse_color(&c.glow));
    th.set_logo1(parse_color(&c.logo[0]));
    th.set_logo2(parse_color(&c.logo[1]));
    th.set_logo3(parse_color(&c.logo[2]));
    // Imaginea pattern-ului se reface doar când se schimbă: o imagine nouă la fiecare apel
    // reface și captura pentru blur, care scoate focusul din câmpurile ferestrei deschise
    let key = format!("{}|{}|{}|{}", c.pattern, c.accent2, c.glow, c.pattern_icons.join(","));
    if PATTERN_KEY.with(|k| k.replace(key.clone())) != key {
        match pattern::image(&c.pattern, &c.accent2, &c.glow, &c.pattern_icons) {
            Some(img) => {
                th.set_pattern(img);
                th.set_has_pattern(true);
            }
            None => th.set_has_pattern(false),
        }
    }
    // Culorile badge-urilor (sursă, ProtonDB) depind de temă deschisă / închisă: lista se reface
    // după apelul curent, ca să nu se suprapună cu un with_state deja deschis
    if mode_changed {
        let weak = ui.as_weak();
        slint::Timer::single_shot(std::time::Duration::ZERO, move || {
            if let Some(ui) = weak.upgrade() {
                desktop::refresh(&ui);
            }
        });
    }
}

fn update_device_status(weak: slint::Weak<AppWindow>) {
    std::thread::spawn(move || {
        let st = nexusdeck_core::events::block_on(device::get_bp_device_status());
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_net_type(st.network_type.clone().into());
            ui.set_net_name(st.network_name.clone().into());
            ui.set_pad_battery(st.controller_battery.map(|b| format!("{b}%")).unwrap_or_default().into());
            ui.set_dev_battery(if st.has_battery { st.battery_percent as i32 } else { -1 });
            ui.set_dev_charging(st.is_charging);
        });
    });
}

fn main() -> Result<(), slint::PlatformError> {
    // Rulează deja: îi trimitem cererea (jocul din scurtătură sau „arată fereastra”) și ieșim
    if std::env::args().any(|a| a == "--version" || a == "-V") {
        println!("nexusdeck {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    wait_for_previous_instance();
    if instance::forward() {
        return Ok(());
    }
    let windowed = std::env::args().any(|a| a == "--windowed");
    // Pornește în vederea desktop, ca aplicația; --bp deschide direct Big Picture
    let arg_bp = std::env::args().any(|a| a == "--bp");
    let settings = ui_settings::load();
    match &settings.source {
        Some(p) => eprintln!("[nexusdeck] setări: {}", p.display()),
        None => eprintln!("[nexusdeck] nu există încă setări: tema și limba implicite"),
    }
    let lang = arg_value("--lang").or_else(|| settings.get("nexus_language").map(str::to_string)).unwrap_or_else(|| "en".into());
    let lang = ui_settings::normalize_lang(&lang).to_string();
    let (theme_name, colors) = ui_settings::theme(&settings, arg_value("--theme").as_deref());
    eprintln!("[nexusdeck] tema: {theme_name} · limba: {lang}");
    core_msgs::set_language(&lang);
    let sys = settings.json("nexus_bp_system_state_v1").unwrap_or(Value::Null);
    let flag = |v: &Value, k: &str| v.get(k).and_then(|x| x.as_bool()) != Some(false);
    let ui_cfg = settings.json("nexusdeck_ui_config").unwrap_or(Value::Null);
    // „Pornește în Big Picture Mode” din Launcher Config, sau --bp
    let start_bp = arg_bp || ui_cfg.get("startInBp").and_then(Value::as_bool) == Some(true);

    let (games, demo) = load_library();
    let tr = I18n::new(&lang);
    let dir_pref = |k: &str| ui_cfg.get(k).and_then(|v| v.as_str()).map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
    // Tema activă (pentru setările rapide): un preset sau o temă proprie din Theme Studio
    let theme_id = arg_value("--theme").unwrap_or_else(|| {
        settings.json("nexus_theme_config").and_then(|v| v.get("id").and_then(|i| i.as_str()).map(str::to_string)).unwrap_or_else(|| "nexus-default".into())
    });
    let saved_theme = (!ui_settings::PRESETS.iter().any(|(id, _)| *id == theme_id)).then(|| (theme_id.clone(), theme_name.clone(), colors.clone()));

    desktop::set_translations(&lang);
    let ui = AppWindow::new()?;
    // app_id pe Wayland / WM_CLASS pe X11 = numele fișierului .desktop, ca bara de activități să lege
    // fereastra de nexusdeck.desktop (altfel KDE arată iconița generică „W”). Merge doar după ce
    // există platforma (AppWindow::new) și înainte ca fereastra să fie arătată.
    let _ = slint::set_xdg_app_id("nexusdeck");
    ui.global::<Theme>().set_windows(win_ui());
    ui.set_fullscreen_mode(start_bp && !windowed);
    ui.global::<Desk>().set_active(!start_bp);
    desktop::wire(&ui);
    apply_theme(&ui, &colors);
    // Quiet Console: cifrele folosesc JetBrains Mono (inclus), nu fontul mono al sistemului
    let _ = system_mono_font;
    apply_bp_texts(&ui, &tr);
    ui.set_net_name("…".into());

    let (cover_tx, cover_rx) = mpsc::channel::<Job>();
    let (hero_tx, hero_rx) = mpsc::channel::<Job>();
    spawn_workers(Arc::new(Mutex::new(cover_rx)), 4, ui.as_weak());
    spawn_workers(Arc::new(Mutex::new(hero_rx)), 1, ui.as_weak());

    let rows_model = Rc::new(VecModel::<Row>::default());
    let mut state = State {
        games,
        tr,
        lang,
        sounds: flag(&sys, "navSounds"),
        global_mangohud: flag(&sys, "globalMangohud"),
        global_gamemode: flag(&sys, "globalGamemode"),
        shader_async: flag(&ui_cfg, "shaderAsync"),
        minimize_on_launch: flag(&ui_cfg, "minimizeOnLaunch"),
        discord_rpc: flag(&ui_cfg, "discordRpc"),
        tab: 0,
        emu_system: None,
        emu_return: 0,
        store: None,
        shop_return: 0,
        store_level2: false,
        store_return: 0,
        rows: Vec::new(),
        rows_model: rows_model.clone(),
        sel_row: 0,
        covers: HashMap::new(),
        images: HashMap::new(),
        heroes: HashMap::new(),
        requested: HashSet::new(),
        cover_tx,
        hero_tx,
        hero_for: String::new(),
        show_b: false,
        demo,
        status: HashMap::new(),
        play_since: HashMap::new(),
        running: Arc::new(Mutex::new(HashMap::new())),
        events: core_events(ui.as_weak()),
        menu: None,
        props: None,
        log_open: false,
        dash_open: false,
        emu: None,
        runners: Vec::new(),
        search: String::new(),
        osk: None,
        osk_args: None,
        drawer: None,
        quick: quick::QuickState {
            volume: 75,
            brightness: 80,
            wifi: true,
            bt: true,
            night_light: sys.get("nightLight").and_then(|v| v.as_bool()).unwrap_or(false),
            fps_overlay: sys.get("fpsOverlay").and_then(|v| v.as_bool()).unwrap_or(false),
            theme_id: theme_id.clone(),
            saved_theme,
            ..Default::default()
        },
        installs: HashMap::new(),
        steam_installs: HashMap::new(),
        dl: installs::DlState { paused: installs::load_paused(), ..Default::default() },
        epic_dl: Arc::new(Default::default()),
        games_dir: dir_pref("gamesDir"),
        prefix_dir: dir_pref("prefixDir"),
        desk: desktop::DeskState::new(!start_bp, windowed),
    };
    ui.set_night_light(state.quick.night_light);
    // Launcher Config: monitorul de resurse și limita de viteză a descărcărilor
    ui.global::<Desk>().set_show_stats(flag(&ui_cfg, "resourceMonitor"));
    ui.set_sysmon(flag(&ui_cfg, "resourceMonitor"));
    apply_ui_prefs(&ui, &ui_cfg);
    let speed_mb = ui_cfg.get("speedLimitMb").and_then(|v| v.as_f64()).unwrap_or(0.0).max(0.0);
    nexusdeck_core::throttle::set_limit((speed_mb * 1024.0 * 1024.0).round() as u64);
    ui.set_fps_overlay(state.quick.fps_overlay);
    ui.set_rows(ModelRc::from(rows_model));
    rebuild_rows_in(&ui, &mut state, true, None);
    STATE.with(|s| *s.borrow_mut() = Some(state));
    if start_bp {
        ui.invoke_focus_bp();
    } else {
        desktop::refresh(&ui);
        ui.invoke_focus_desktop();
        desktop::startup(&ui);
    }
    desktop::check_epic_updates(&ui);
    instance::listen(&ui);
    instance::pending_launch(&ui);
    {
        // Ca în aplicație: actualizările GOG la 10 s după pornire
        let weak = ui.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_secs(10), move || {
            if let Some(ui) = weak.upgrade() {
                desktop::check_gog_updates(&ui);
            }
        });
        // Aplicația poate sta zile întregi în tray: verificăm din nou la fiecare 6 ore
        let weak = ui.as_weak();
        let periodic = slint::Timer::default();
        periodic.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(6 * 3600), move || {
            if let Some(ui) = weak.upgrade() {
                desktop::check_epic_updates(&ui);
                desktop::check_gog_updates(&ui);
            }
        });
        std::mem::forget(periodic);
        let weak = ui.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(1500), move || {
            if let Some(ui) = weak.upgrade() {
                desktop::enrich(&ui);
            }
        });
    }
    if demo {
        let msg = with_state(|s| s.tr.t("toast.demo_library")).unwrap_or_default();
        toast(&ui, &msg);
    }

    // Emulatoarele instalate (pentru etichete și Proprietăți): detecția durează, deci pe alt fir
    {
        let weak = ui.as_weak();
        std::thread::spawn(move || {
            let overview = emulation::overview();
            let _ = slint::invoke_from_event_loop(move || {
                with_state(|s| s.emu = Some(Rc::new(overview)));
                if let Some(ui) = weak.upgrade() {
                    with_state(|s| {
                        s.hero_for.clear();
                        update_hero(&ui, s);
                        // Emularea din desktop arată și sistemele pregătite fără ROM-uri
                        desktop::refresh_in(&ui, s);
                    });
                }
            });
        });
    }

    {
        let w = ui.as_weak();
        ui.on_nav(move |dx, dy| {
            if let Some(ui) = w.upgrade() {
                on_nav(&ui, dx, dy);
            }
        });
        let w = ui.as_weak();
        ui.on_activate(move || {
            if let Some(ui) = w.upgrade() {
                on_accept(&ui);
            }
        });
        let w = ui.as_weak();
        ui.on_options(move || {
            if let Some(ui) = w.upgrade() {
                on_options(&ui);
            }
        });
        let w = ui.as_weak();
        ui.on_back(move || {
            if let Some(ui) = w.upgrade() {
                on_back(&ui);
            }
        });
        let w = ui.as_weak();
        ui.on_search(move || {
            if let Some(ui) = w.upgrade() {
                on_search(&ui);
            }
        });
        let w = ui.as_weak();
        ui.on_dashboard(move || {
            if let Some(ui) = w.upgrade() {
                on_dashboard(&ui);
            }
        });
        let w = ui.as_weak();
        ui.on_settings(move || {
            if let Some(ui) = w.upgrade() {
                on_settings(&ui);
            }
        });
        let w = ui.as_weak();
        ui.on_switch_tab(move |dir| {
            if let Some(ui) = w.upgrade() {
                on_tab(&ui, dir);
            }
        });
        let w = ui.as_weak();
        ui.on_tab_clicked(move |t| {
            if let Some(ui) = w.upgrade() {
                if layer() == Layer::Library {
                    play_sound("tab");
                    set_tab(&ui, t.max(0) as usize);
                }
            }
        });
        let w = ui.as_weak();
        ui.on_card_clicked(move |r, c| {
            if let Some(ui) = w.upgrade() {
                on_card_clicked(&ui, r.max(0) as usize, c.max(0) as usize);
            }
        });
        let w = ui.as_weak();
        ui.on_details_picked(move |col, i| {
            if let Some(ui) = w.upgrade() {
                with_state(|s| {
                    if let Some(m) = s.menu.as_mut() {
                        if col == 0 {
                            m.col = 0;
                            m.main_sel = i as usize;
                        } else {
                            m.col = 1;
                            m.manage_sel = i as usize;
                        }
                    }
                });
                menu_activate(&ui);
            }
        });
        let w = ui.as_weak();
        ui.on_osk_key(move |k| {
            if let Some(ui) = w.upgrade() {
                search::key(&ui, &k);
            }
        });
        let w = ui.as_weak();
        ui.on_osk_text(move |t| {
            if let Some(ui) = w.upgrade() {
                search::typed(&ui, &t);
            }
        });
        let w = ui.as_weak();
        ui.on_osk_clicked(move |r, c| {
            if let Some(ui) = w.upgrade() {
                search::clicked(&ui, r.max(0) as usize, c.max(0) as usize);
            }
        });
        let w = ui.as_weak();
        ui.on_settings_tab_clicked(move |t| {
            if let Some(ui) = w.upgrade() {
                quick::tab_clicked(&ui, t.max(0) as usize);
            }
        });
        let w = ui.as_weak();
        ui.on_settings_picked(move |i| {
            if let Some(ui) = w.upgrade() {
                quick::picked(&ui, i.max(0) as usize);
            }
        });
        let w = ui.as_weak();
        ui.on_props_picked(move |i| {
            if let Some(ui) = w.upgrade() {
                with_state(|s| {
                    if let Some(p) = s.props.as_mut() {
                        p.sel = i as usize;
                    }
                });
                props_activate(&ui);
            }
        });
    }

    // FPS: ritmul real al cadrelor în timpul animațiilor (pauzele de peste 50 ms nu intră)
    let _ = ui.window().set_rendering_notifier(|state, _| {
        if matches!(state, slint::RenderingState::BeforeRendering) {
            FRAME_TIMES.with(|t| t.borrow_mut().push(Instant::now()));
        }
    });
    let fps_timer = Timer::default();
    {
        let w = ui.as_weak();
        let mut shown = 0u32;
        fps_timer.start(TimerMode::Repeated, Duration::from_millis(500), move || {
            let Some(ui) = w.upgrade() else { return };
            let times = FRAME_TIMES.with(|t| {
                let mut t = t.borrow_mut();
                let last = t.last().copied();
                let out = std::mem::take(&mut *t);
                t.extend(last);
                out
            });
            let gaps: Vec<f32> = times.windows(2).map(|w| (w[1] - w[0]).as_secs_f32()).filter(|&d| d > 0.0 && d < 0.05).collect();
            if gaps.len() >= 5 {
                let avg = gaps.iter().sum::<f32>() / gaps.len() as f32;
                shown = (1.0 / avg).round() as u32;
                ui.set_fps(format!("{shown} FPS").into());
            } else {
                ui.set_fps(if shown > 0 { format!("{shown} FPS") } else { "idle".into() }.into());
            }
        });
    }

    // Ceasul (HH:MM:SS, ca în aplicație) și starea rețelei / controller-ului
    let clock_timer = Timer::default();
    {
        let w = ui.as_weak();
        ui.set_clock(chrono::Local::now().format("%H:%M:%S").to_string().into());
        clock_timer.start(TimerMode::Repeated, Duration::from_secs(1), move || {
            if let Some(ui) = w.upgrade() {
                ui.set_clock(chrono::Local::now().format("%H:%M:%S").to_string().into());
            }
        });
    }
    update_device_status(ui.as_weak());
    // CPU / RAM / spațiu liber (bara de sus în desktop, bara de jos în Big Picture), la 2 secunde
    let stats_timer = Timer::default();
    {
        let w = ui.as_weak();
        if let Some(ui) = w.upgrade() {
            desktop::update_stats(&ui);
        }
        stats_timer.start(TimerMode::Repeated, Duration::from_secs(2), move || {
            if let Some(ui) = w.upgrade() {
                if ui.window().is_visible() {
                    desktop::update_stats(&ui);
                }
            }
        });
    }
    let status_timer = Timer::default();
    {
        let w = ui.as_weak();
        status_timer.start(TimerMode::Repeated, Duration::from_secs(15), move || update_device_status(w.clone()));
    }

    // Controller-ul, citit de pe firul UI la ~120 Hz
    let pad_timer = Timer::default();
    if let Ok(mut gilrs) = gilrs::Gilrs::new() {
        if let Some((_, pad)) = gilrs.gamepads().next() {
            apply_pad_layout(&ui, pad.name(), pad.vendor_id());
            // Cu un controller conectat la pornire, glifele arată butoanele lui
            ui.global::<Theme>().set_kb(false);
        }
        let w = ui.as_weak();
        let mut rep = PadRepeat { dir: (0, 0), next_at: Instant::now(), layout: "", announced: Vec::new() };
        pad_timer.start(TimerMode::Repeated, Duration::from_millis(8), move || {
            if let Some(ui) = w.upgrade() {
                poll_gamepad(&mut gilrs, &mut rep, &ui);
            }
        });
    }

    // Tray-ul: la închidere fereastra doar se ascunde dacă „Închide în tray” e activ
    ui.window().on_close_requested(|| {
        if !tray::keep_running() {
            let _ = slint::quit_event_loop();
        }
        slint::CloseRequestResponse::HideWindow
    });
    // --bp cere fereastra; setarea din Launcher Config nu anulează „Pornește în fundal”
    let hidden = tray::start(&ui, !arg_bp);
    if hidden {
        // Pornește în fundal doar dacă tray-ul chiar a apărut; altfel fereastra se arată
        let weak = ui.as_weak();
        Timer::single_shot(Duration::from_millis(1500), move || {
            if let Some(ui) = weak.upgrade() {
                if !tray::available() {
                    instance::show_window(&ui);
                }
            }
        });
    } else {
        ui.show()?;
    }
    // AppImage: intrarea din meniul de aplicații (nume și iconiță în meniu, bara de activități, System Monitor)
    desktop::menuentry::startup();
    // Verificarea actualizărilor, la 4 s după pornire (checkForAppUpdates(true))
    {
        let weak = ui.as_weak();
        Timer::single_shot(Duration::from_secs(4), move || {
            if let Some(ui) = weak.upgrade() {
                desktop::appupdate::check(&ui, desktop::appupdate::Origin::Startup);
            }
        });
        // Aplicația poate sta zile întregi în tray: din nou la fiecare 6 ore
        let weak = ui.as_weak();
        let periodic = Timer::default();
        periodic.start(TimerMode::Repeated, Duration::from_secs(6 * 3600), move || {
            if let Some(ui) = weak.upgrade() {
                desktop::appupdate::check(&ui, desktop::appupdate::Origin::Periodic);
            }
        });
        std::mem::forget(periodic);
    }
    // Un .exe / .sh tras peste fereastră: „Add Game” cu fișierul completat. winit 0.30 trimite
    // DroppedFile pe X11, Windows și macOS; pe Wayland, wayland_dnd (mai jos).
    {
        use slint::winit_030::{winit::event::WindowEvent, EventResult, WinitWindowAccessor};
        let weak = ui.as_weak();
        ui.window().on_winit_window_event(move |_, ev| {
            if let WindowEvent::DroppedFile(path) = ev {
                let (weak, path) = (weak.clone(), path.clone());
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        if desktop::is_active() {
                            desktop::file_dropped(&ui, &path);
                        }
                    }
                });
            }
            EventResult::Propagate
        });
    }
    // Pe Wayland, aceleași fișiere trase prin wayland_dnd. Fereastra winit apare abia la prima
    // afișare (pornirea în tray o amână), așa că se încearcă până există.
    #[cfg(target_os = "linux")]
    let _dnd_timer = {
        let timer = Timer::default();
        let weak = ui.as_weak();
        timer.start(TimerMode::Repeated, Duration::from_millis(1500), move || {
            use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
            use slint::winit_030::WinitWindowAccessor;
            static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if STARTED.load(std::sync::atomic::Ordering::Relaxed) {
                return;
            }
            let Some(ui) = weak.upgrade() else { return };
            // None: încă fără fereastră; Some(None): nu e Wayland (X11 are DroppedFile)
            let display = ui.window().with_winit_window(|w| match w.display_handle().map(|h| h.as_raw()) {
                Ok(RawDisplayHandle::Wayland(d)) => Some(d.display.as_ptr() as usize),
                _ => None,
            });
            let Some(display) = display else { return };
            STARTED.store(true, std::sync::atomic::Ordering::Relaxed);
            let Some(display) = display else { return };
            let weak = ui.as_weak();
            // SAFETY: wl_display-ul lui winit trăiește cât aplicația
            unsafe {
                wayland_dnd::start(display as *mut std::ffi::c_void, move |path| {
                    let weak = weak.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = weak.upgrade() {
                            if desktop::is_active() {
                                desktop::file_dropped(&ui, &path);
                            }
                        }
                    });
                });
            }
        });
        timer
    };
    let res = slint::run_event_loop_until_quit();
    instance::cleanup();
    res
}
