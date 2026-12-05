// Prototip: Big Picture din NexusDeck cu interfață nativă Slint (fără WebView).
// Citește biblioteca reală (~/.config/nexusdeck/games.json, doar citire), descarcă artwork-ul
// în fundal (cache în ~/.cache/nexusdeck-bp-proto) și se navighează cu tastatura sau controller-ul.
// Contorul din dreapta sus arată câte cadre pe secundă se desenează în timpul animațiilor.
//
// Rulare:  cargo run --release            (ecran complet)
//          cargo run --release -- --windowed
slint::include_modules!();

use nexusdeck_core::events::Events;
use nexusdeck_core::library::{self, Game};
use nexusdeck_core::{launch, steam, uisound};
use slint::{Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, Timer, TimerMode, VecModel};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

// ---------------------------------------------------------------------------------------------
// Biblioteca: aceeași ca a aplicației (nexusdeck-core), plus istoricul din Steam
// ---------------------------------------------------------------------------------------------

fn is_tool(g: &Game) -> bool {
    let t = g.title.to_lowercase();
    ["proton", "steam linux runtime", "steamworks", "steamvr"].iter().any(|k| t.contains(k))
}

fn source_label(g: &Game) -> String {
    let s = g.source.clone().unwrap_or_else(|| g.id.split('_').next().unwrap_or("").to_string());
    match s.as_str() {
        "steam" => "STEAM".into(),
        "epic" => "EPIC".into(),
        "gog" => "GOG".into(),
        "lutris" => "LUTRIS".into(),
        "emulator" | "emu" => "EMULATION".into(),
        other => other.to_uppercase(),
    }
}

fn cover_of(g: &Game) -> Option<String> {
    g.cover_url.clone().filter(|u| u.starts_with("http"))
}

/// Artwork-ul mare pentru fundal: bannerul, apoi eroul Steam, apoi coperta
fn hero_of(g: &Game) -> Option<String> {
    g.banner_url
        .clone()
        .filter(|u| u.starts_with("http"))
        .or_else(|| g.steam_id().map(|id| format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{id}/library_hero.jpg")))
        .or_else(|| cover_of(g))
}

fn load_library() -> (Vec<Game>, bool) {
    let mut games = library::load_games().unwrap_or_default();
    if games.is_empty() {
        return (demo_library(), true);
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

/// Câteva jocuri Steam, ca prototipul să arate ceva și fără NexusDeck instalat
fn demo_library() -> Vec<Game> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as f64;
    let list: [(&str, u32, u64, f64, bool); 12] = [
        ("ELDEN RING", 1245620, 8650, 1.0, true),
        ("Baldur's Gate 3", 1086940, 6120, 24.0, true),
        ("The Witcher 3: Wild Hunt", 292030, 4300, 50.0, false),
        ("Hades", 1145360, 2240, 75.0, false),
        ("Red Dead Redemption 2", 1174180, 3900, 0.0, false),
        ("Cyberpunk 2077", 1091500, 2880, 0.0, false),
        ("Hollow Knight", 367520, 1730, 0.0, false),
        ("Stardew Valley", 413150, 2610, 0.0, true),
        ("Sekiro: Shadows Die Twice", 814380, 1320, 0.0, false),
        ("Celeste", 504230, 610, 0.0, false),
        ("Hades II", 1145350, 920, 0.0, false),
        ("Portal 2", 620, 760, 0.0, false),
    ];
    list.iter()
        .filter_map(|(title, id, pt, hours_ago, fav)| {
            let mut v = serde_json::json!({
                "id": format!("steam_{id}"),
                "title": title,
                "source": "steam",
                "exe_path": format!("steam://rungameid/{id}"),
                "runner_path": "steam",
                "cover_url": format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{id}/library_600x900.jpg"),
                "steam_app_id": id.to_string(),
                "playtime_minutes": pt,
                "favorite": fav,
                "is_installed": true,
                "protondb_tier": if *id == 1245620 { "gold" } else { "platinum" },
            });
            if *hours_ago > 0.0 {
                v["last_played"] = serde_json::json!(now - hours_ago * 3600e3);
            }
            serde_json::from_value(v).ok()
        })
        .collect()
}

fn fmt_playtime(min: u64) -> String {
    match (min / 60, min % 60) {
        (0, 0) => String::new(),
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h {m}m"),
    }
}

fn fmt_ago(ms: u64) -> String {
    if ms == 0 {
        return String::new();
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
    let s = now.saturating_sub(ms) / 1000;
    let (n, unit) = match s {
        0..=59 => return "Played just now".into(),
        60..=3599 => (s / 60, "minute"),
        3600..=86_399 => (s / 3600, "hour"),
        86_400..=2_591_999 => (s / 86_400, "day"),
        2_592_000..=31_535_999 => (s / 2_592_000, "month"),
        _ => (s / 31_536_000, "year"),
    };
    if unit == "day" && n == 1 {
        return "Played yesterday".into();
    }
    format!("Played {n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

// ---------------------------------------------------------------------------------------------
// Imagini: descărcate pe fire separate, decodate și micșorate acolo, trimise gata de afișat
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Cover,
    Hero,
}

struct Job {
    key: String,
    url: String,
    kind: Kind,
}

fn cache_path(url: &str) -> PathBuf {
    // FNV-1a: nume de fișier stabil pentru un URL, fără altă dependență
    let mut h: u64 = 0xcbf29ce484222325;
    for b in url.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    dirs::cache_dir().unwrap_or_else(|| PathBuf::from("/tmp")).join("nexusdeck-bp-proto").join(format!("{h:016x}"))
}

fn fetch(url: &str) -> Option<Vec<u8>> {
    let path = cache_path(url);
    if let Ok(bytes) = std::fs::read(&path) {
        return (!bytes.is_empty()).then_some(bytes);
    }
    let bytes = ureq::get(url).call().ok()?.body_mut().read_to_vec().ok()?;
    let _ = std::fs::create_dir_all(path.parent()?);
    let _ = std::fs::write(&path, &bytes);
    Some(bytes)
}

fn decode(bytes: &[u8], kind: Kind) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = match kind {
        // Coperți: cât trebuie pentru un card mărit, nu 600x900
        Kind::Cover => img.thumbnail(420, 630),
        // Fundal: mic și estompat; întins pe tot ecranul arată la fel ca blur-ul din CSS
        Kind::Hero => image::DynamicImage::ImageRgba8(image::imageops::fast_blur(&img.thumbnail(640, 640).to_rgba8(), 5.0)),
    };
    let rgba = img.to_rgba8();
    Some(SharedPixelBuffer::clone_from_slice(rgba.as_raw(), rgba.width(), rgba.height()))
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
            let pixels = fetch(&job.url).and_then(|b| decode(&b, job.kind));
            let ui = ui.clone();
            let _ = slint::invoke_from_event_loop(move || image_arrived(&ui, job.key, job.kind, pixels));
        });
    }
}

// ---------------------------------------------------------------------------------------------
// Starea interfeței (doar pe firul UI)
// ---------------------------------------------------------------------------------------------

struct RowData {
    label: String,
    games: Vec<usize>,
    cards: Rc<VecModel<Card>>,
    col: usize,
}

struct State {
    games: Vec<Game>,
    rows: Vec<RowData>,
    rows_model: Rc<VecModel<Row>>,
    sel_row: usize,
    covers: HashMap<String, Image>,
    heroes: HashMap<String, Option<Image>>,
    requested: HashSet<(String, Kind)>,
    cover_tx: Sender<Job>,
    hero_tx: Sender<Job>,
    hero_for: String,
    show_b: bool,
    demo: bool,
    /// Jocurile pornite din prototip: "starting" / "playing"
    status: HashMap<String, String>,
    /// PID-urile urmărite de nexusdeck-core (aceeași structură ca în aplicație)
    running: Arc<Mutex<HashMap<String, u32>>>,
    events: Events,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.borrow_mut().as_mut().map(f))
}

fn card_for(state: &State, gi: usize) -> Card {
    let g = &state.games[gi];
    let cover = state.covers.get(&g.id).cloned();
    Card {
        id: g.id.clone().into(),
        title: g.title.clone().into(),
        source: source_label(g).into(),
        status: state.status.get(&g.id).cloned().unwrap_or_default().into(),
        has_cover: cover.is_some(),
        cover: cover.unwrap_or_default(),
    }
}

fn build_rows(games: &[Game]) -> Vec<(String, Vec<usize>)> {
    let mut visible: Vec<usize> =
        (0..games.len()).filter(|&i| games[i].is_installed() && games[i].hidden != Some(true) && !is_tool(&games[i])).collect();
    visible.sort_by_key(|&i| games[i].title.to_lowercase());

    let mut recent: Vec<usize> = visible.iter().copied().filter(|&i| games[i].last_played_ms() > 0).collect();
    recent.sort_by_key(|&i| std::cmp::Reverse(games[i].last_played_ms()));
    recent.truncate(10);
    let favorites: Vec<usize> = visible.iter().copied().filter(|&i| games[i].favorite == Some(true)).collect();

    let mut rows = Vec::new();
    if !recent.is_empty() {
        rows.push(("CONTINUE".to_string(), recent));
    }
    if !favorites.is_empty() {
        rows.push(("FAVORITES".to_string(), favorites));
    }
    rows.push(("ALL GAMES".to_string(), visible));
    rows
}

fn row_value(r: &RowData) -> Row {
    Row { label: r.label.clone().into(), cards: ModelRc::from(r.cards.clone()), col: r.col as i32 }
}

/// Cere coperțile din jurul poziției curente în fiecare rând (nu toată biblioteca odată)
fn request_visible(state: &mut State) {
    let mut jobs = Vec::new();
    for (ri, row) in state.rows.iter().enumerate() {
        let near = ri.abs_diff(state.sel_row) <= 1;
        let (from, to) = if near { (row.col.saturating_sub(3), row.col + 10) } else { (0, 0) };
        for &gi in row.games.iter().skip(from).take(to - from) {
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
    for j in jobs {
        let _ = state.cover_tx.send(j);
    }
}

fn selected_game(state: &State) -> Option<usize> {
    let row = state.rows.get(state.sel_row)?;
    row.games.get(row.col).copied()
}

fn update_hero(ui: &AppWindow, state: &mut State) {
    let Some(gi) = selected_game(state) else { return };
    let g = state.games[gi].clone();
    ui.set_hero_title(g.title.clone().into());
    ui.set_hero_source(source_label(&g).into());
    ui.set_hero_status(match state.status.get(&g.id).map(String::as_str) {
        Some("playing") => "PLAYING".into(),
        Some(_) => "STARTING…".into(),
        None => SharedString::new(),
    });
    ui.set_hero_playtime(fmt_playtime(g.playtime_minutes.unwrap_or(0)).into());
    ui.set_hero_last(fmt_ago(g.last_played_ms()).into());
    ui.set_hero_protondb(
        g.protondb_tier
            .as_deref()
            .filter(|t| !t.is_empty() && *t != "pending")
            .map(|t| format!("ProtonDB {}{}", t[..1].to_uppercase(), &t[1..]))
            .unwrap_or_default()
            .into(),
    );
    if state.hero_for == g.id {
        return;
    }
    state.hero_for = g.id.clone();
    match state.heroes.get(&g.id) {
        Some(Some(img)) => show_background(ui, state, img.clone()),
        Some(None) => {}
        None => {
            if let Some(url) = hero_of(&g) {
                if state.requested.insert((g.id.clone(), Kind::Hero)) {
                    let _ = state.hero_tx.send(Job { key: g.id.clone(), url, kind: Kind::Hero });
                }
            }
        }
    }
}

fn show_background(ui: &AppWindow, state: &mut State, img: Image) {
    // Imaginea nouă intră pe stratul ascuns, apoi cele două straturi își schimbă opacitatea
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
            state.covers.insert(key.clone(), Image::from_rgba8(px));
            for ri in 0..state.rows.len() {
                for ci in 0..state.rows[ri].games.len() {
                    let gi = state.rows[ri].games[ci];
                    if state.games[gi].id == key {
                        let card = card_for(state, gi);
                        state.rows[ri].cards.set_row_data(ci, card);
                    }
                }
            }
        }
        Kind::Hero => {
            let img = pixels.map(Image::from_rgba8);
            if img.is_none() {
                // Fără erou Steam (sau descărcare eșuată): încercăm coperta, estompată
                let gi = state.games.iter().position(|g| g.id == key);
                if let Some(cover) = gi.and_then(|gi| cover_of(&state.games[gi])) {
                    if state.requested.insert((key.clone() + "#cover", Kind::Hero)) {
                        let _ = state.hero_tx.send(Job { key, url: cover, kind: Kind::Hero });
                        return;
                    }
                }
            }
            state.heroes.insert(key.clone(), img.clone());
            if let (Some(img), true) = (img, state.hero_for == key) {
                show_background(&ui, state, img);
            }
        }
    });
}

fn navigate(ui: &AppWindow, dx: i32, dy: i32) {
    with_state(|state| {
        if state.rows.is_empty() {
            return;
        }
        if dy != 0 {
            let next = (state.sel_row as i32 + dy).clamp(0, state.rows.len() as i32 - 1) as usize;
            if next == state.sel_row {
                return;
            }
            state.sel_row = next;
            ui.set_sel_row(next as i32);
        }
        if dx != 0 {
            let r = state.sel_row;
            let len = state.rows[r].games.len() as i32;
            let next = (state.rows[r].col as i32 + dx).clamp(0, (len - 1).max(0)) as usize;
            if next == state.rows[r].col {
                return;
            }
            state.rows[r].col = next;
            let v = row_value(&state.rows[r]);
            state.rows_model.set_row_data(r, v);
        }
        uisound::play("move");
        update_hero(ui, state);
        request_visible(state);
    });
}

fn toast(ui: &AppWindow, text: &str) {
    ui.set_toast(text.into());
    let weak = ui.as_weak();
    Timer::single_shot(Duration::from_millis(2600), move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_toast(SharedString::new());
        }
    });
}

fn activate(ui: &AppWindow) {
    let picked = with_state(|s| {
        let gi = selected_game(s)?;
        let g = s.games[gi].clone();
        if s.status.contains_key(&g.id) {
            return Some(Err(g.title));
        }
        s.status.insert(g.id.clone(), "starting".into());
        Some(Ok((g, s.events.clone(), s.running.clone())))
    })
    .flatten();
    let (game, events, running) = match picked {
        Some(Ok(v)) => v,
        Some(Err(title)) => {
            toast(ui, &format!("{title} is already running · X stops it"));
            return;
        }
        None => return,
    };
    uisound::play("select");
    refresh_game(ui, &game.id);

    std::thread::spawn(move || {
        let id = game.id.clone();
        // Backup automat al salvărilor, dacă jocul îl are activat (ca în aplicație)
        let auto_backup = game.extra.get("auto_backup").and_then(|v| v.as_bool()).unwrap_or(false);
        if let (true, Some(save)) = (auto_backup, game.save_path.clone().filter(|p| !p.is_empty())) {
            let _ = nexusdeck_core::events::block_on(nexusdeck_core::backup::auto_backup_before_launch(id.clone(), save, Some(3)));
        }
        let mut cfg = serde_json::to_value(&game).unwrap_or_default();
        // Compilarea asincronă a shaderelor (DXVK_ASYNC), implicit pornită în aplicație
        let emulated = game.source.as_deref() == Some("emulator");
        if !cfg!(windows) && !emulated {
            if let Some(env) = cfg.get_mut("env_vars") {
                if env.is_null() {
                    *env = serde_json::json!({});
                }
                if let Some(map) = env.as_object_mut() {
                    map.entry("DXVK_ASYNC").or_insert(serde_json::json!("1"));
                }
            }
        }
        if let Err(e) = launch::launch_game_blocking(events.clone(), cfg, running) {
            let _ = events.emit("game-launch-failed", serde_json::json!({ "game_id": id, "message": e }));
        }
    });
}

/// Oprește jocul selectat, dacă a fost pornit din prototip
fn stop_selected(ui: &AppWindow) {
    let picked = with_state(|s| {
        let gi = selected_game(s)?;
        let id = s.games[gi].id.clone();
        s.status.contains_key(&id).then(|| (id, s.events.clone(), s.running.clone()))
    })
    .flatten();
    let Some((id, events, running)) = picked else { return };
    uisound::play("back");
    toast(ui, "Stopping the game…");
    std::thread::spawn(move || {
        let _ = launch::kill_game_process_blocking(events, id, running);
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
                "game-launch-failed" => {
                    with_state(|s| s.status.remove(&id));
                    refresh_game(&ui, &id);
                    toast(&ui, payload["message"].as_str().unwrap_or("Could not start the game"));
                }
                _ => {}
            }
        });
    })
}

fn on_game_status(ui: &AppWindow, id: &str, status: &str, secs: u64) {
    let (title, first_play) = with_state(|s| {
        let title = s.games.iter().find(|g| g.id == id).map(|g| g.title.clone()).unwrap_or_default();
        let prev = if status == "stopped" { s.status.remove(id) } else { s.status.insert(id.to_string(), status.to_string()) };
        (title, status == "playing" && prev.as_deref() != Some("playing"))
    })
    .unwrap_or_default();

    match status {
        "playing" if first_play => {
            // „Continue”: jocul pornit urcă primul; fereastra se ascunde cât rulează jocul
            update_game(id, |g| g.mark_played_now());
            rebuild_rows(ui);
            ui.window().set_minimized(true);
        }
        "stopped" => {
            if secs > 2 {
                update_game(id, move |g| g.record_session(secs));
            }
            rebuild_rows(ui);
            let idle = with_state(|s| s.status.is_empty()).unwrap_or(true);
            if idle {
                ui.window().set_minimized(false);
            }
            if secs > 0 {
                toast(ui, &format!("{title} closed · {}", fmt_playtime((secs + 30) / 60).if_empty("under a minute")));
            }
        }
        _ => refresh_game(ui, id),
    }
}

trait IfEmpty {
    fn if_empty(self, alt: &str) -> String;
}
impl IfEmpty for String {
    fn if_empty(self, alt: &str) -> String {
        if self.is_empty() { alt.to_string() } else { self }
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

/// Cardurile și eroul unui joc, după o schimbare de stare
fn refresh_game(ui: &AppWindow, id: &str) {
    with_state(|state| {
        for ri in 0..state.rows.len() {
            for ci in 0..state.rows[ri].games.len() {
                let gi = state.rows[ri].games[ci];
                if state.games[gi].id == id {
                    let card = card_for(state, gi);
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
}

/// Rândurile din nou (ex. ordinea din „Continue” s-a schimbat). Focusul rămâne pe același joc,
/// în același rând, chiar dacă jocul și-a schimbat poziția.
fn rebuild_rows(ui: &AppWindow) {
    with_state(|state| {
        let focused = selected_game(state).map(|gi| state.games[gi].id.clone());
        let row_label = state.rows.get(state.sel_row).map(|r| r.label.clone());
        let old_cols: HashMap<String, usize> = state.rows.iter().map(|r| (r.label.clone(), r.col)).collect();

        let mut rows = Vec::new();
        for (label, list) in build_rows(&state.games) {
            let mut col = old_cols.get(&label).copied().unwrap_or(0).min(list.len().saturating_sub(1));
            if Some(&label) == row_label.as_ref() {
                if let Some(pos) = focused.as_ref().and_then(|id| list.iter().position(|&gi| &state.games[gi].id == id)) {
                    col = pos;
                }
            }
            let cards = Rc::new(VecModel::from(list.iter().map(|&gi| card_for(state, gi)).collect::<Vec<_>>()));
            rows.push(RowData { label, games: list, cards, col });
        }
        state.sel_row = row_label
            .and_then(|l| rows.iter().position(|r| r.label == l))
            .unwrap_or(0)
            .min(rows.len().saturating_sub(1));
        state.rows = rows;
        state.rows_model.set_vec(state.rows.iter().map(row_value).collect::<Vec<_>>());
        ui.set_sel_row(state.sel_row as i32);
        state.hero_for.clear();
        update_hero(ui, state);
        request_visible(state);
    });
}

// ---------------------------------------------------------------------------------------------
// Controller: D-pad și stick-ul stâng, cu repetare când ții apăsat
// ---------------------------------------------------------------------------------------------

struct PadRepeat {
    dir: (i32, i32),
    next_at: Instant,
}

fn poll_gamepad(gilrs: &mut gilrs::Gilrs, rep: &mut PadRepeat, ui: &AppWindow) {
    use gilrs::{Axis, Button, EventType};
    while let Some(ev) = gilrs.next_event() {
        match ev.event {
            EventType::ButtonPressed(Button::South, _) => activate(ui),
            EventType::ButtonPressed(Button::West, _) => stop_selected(ui),
            EventType::ButtonPressed(Button::East, _) => {
                uisound::play("back");
                let _ = ui.hide();
                let _ = slint::quit_event_loop();
            }
            _ => {}
        }
    }
    // Direcția curentă: D-pad, altfel stick-ul (cu zonă moartă)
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
        rep.dir = dir;
        rep.next_at = now + Duration::from_millis(320);
        navigate(ui, dir.0, dir.1);
    } else if now >= rep.next_at {
        rep.next_at = now + Duration::from_millis(95);
        navigate(ui, dir.0, dir.1);
    }
}

// ---------------------------------------------------------------------------------------------

thread_local! {
    /// Momentele în care s-au desenat cadrele (doar pe firul UI)
    static FRAME_TIMES: RefCell<Vec<Instant>> = const { RefCell::new(Vec::new()) };
}

fn clock_text() -> String {
    // Ora locală fără altă dependență: `date` din sistem, o dată pe secundă
    std::process::Command::new("date")
        .arg("+%H:%M")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

fn main() -> Result<(), slint::PlatformError> {
    let windowed = std::env::args().any(|a| a == "--windowed");
    let (games, demo) = load_library();

    let ui = AppWindow::new()?;
    ui.set_fullscreen_mode(!windowed);

    let (cover_tx, cover_rx) = mpsc::channel::<Job>();
    let (hero_tx, hero_rx) = mpsc::channel::<Job>();
    spawn_workers(Arc::new(Mutex::new(cover_rx)), 4, ui.as_weak());
    spawn_workers(Arc::new(Mutex::new(hero_rx)), 1, ui.as_weak());

    let rows_model = Rc::new(VecModel::<Row>::default());
    let mut state = State {
        games,
        rows: Vec::new(),
        rows_model: rows_model.clone(),
        sel_row: 0,
        covers: HashMap::new(),
        heroes: HashMap::new(),
        requested: HashSet::new(),
        cover_tx,
        hero_tx,
        hero_for: String::new(),
        show_b: false,
        demo,
        status: HashMap::new(),
        running: Arc::new(Mutex::new(HashMap::new())),
        events: core_events(ui.as_weak()),
    };
    for (label, list) in build_rows(&state.games) {
        let cards = Rc::new(VecModel::from(list.iter().map(|&gi| card_for(&state, gi)).collect::<Vec<_>>()));
        state.rows.push(RowData { label, games: list, cards, col: 0 });
    }
    for r in &state.rows {
        rows_model.push(row_value(r));
    }
    ui.set_rows(ModelRc::from(rows_model));
    update_hero(&ui, &mut state);
    request_visible(&mut state);
    STATE.with(|s| *s.borrow_mut() = Some(state));
    if demo {
        toast(&ui, "No NexusDeck library found: showing demo games");
    }

    {
        let w = ui.as_weak();
        ui.on_nav(move |dx, dy| {
            if let Some(ui) = w.upgrade() {
                navigate(&ui, dx, dy);
            }
        });
        let w = ui.as_weak();
        ui.on_activate(move || {
            if let Some(ui) = w.upgrade() {
                activate(&ui);
            }
        });
        let w = ui.as_weak();
        ui.on_stop(move || {
            if let Some(ui) = w.upgrade() {
                stop_selected(&ui);
            }
        });
        ui.on_quit(|| {
            uisound::play("back");
            let _ = slint::quit_event_loop();
        });
    }

    // FPS: ritmul real al cadrelor în timpul animațiilor. Se măsoară intervalul dintre cadre
    // consecutive (pauzele de peste 50 ms, când nu se mișcă nimic, nu intră în calcul). Altfel o
    // animație de 300 ms la 180 Hz, împărțită la o fereastră de 500 ms, ar apărea ca ~108 FPS.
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
                // Ultimul cadru rămâne ca reper pentru intervalul următor
                t.extend(last);
                out
            });
            let gaps: Vec<f32> = times
                .windows(2)
                .map(|w| (w[1] - w[0]).as_secs_f32())
                .filter(|&d| d > 0.0 && d < 0.05)
                .collect();
            if gaps.len() >= 5 {
                let avg = gaps.iter().sum::<f32>() / gaps.len() as f32;
                shown = (1.0 / avg).round() as u32;
                ui.set_fps(format!("{shown} FPS").into());
            } else {
                ui.set_fps(if shown > 0 { format!("{shown} FPS · idle") } else { "idle".into() }.into());
            }
        });
    }

    let clock_timer = Timer::default();
    {
        let w = ui.as_weak();
        if let Some(ui) = w.upgrade() {
            ui.set_clock(clock_text().into());
        }
        clock_timer.start(TimerMode::Repeated, Duration::from_secs(5), move || {
            if let Some(ui) = w.upgrade() {
                ui.set_clock(clock_text().into());
            }
        });
    }

    // Controller-ul, citit de pe firul UI la ~120 Hz
    let pad_timer = Timer::default();
    if let Ok(mut gilrs) = gilrs::Gilrs::new() {
        let w = ui.as_weak();
        let mut rep = PadRepeat { dir: (0, 0), next_at: Instant::now() };
        pad_timer.start(TimerMode::Repeated, Duration::from_millis(8), move || {
            if let Some(ui) = w.upgrade() {
                poll_gamepad(&mut gilrs, &mut rep, &ui);
            }
        });
    }

    ui.run()
}
