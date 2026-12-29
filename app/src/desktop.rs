// Vederea desktop: bara laterală, biblioteca (aceleași filtre, sortări și secțiuni ca renderGames din
// src/main.js), „Continue playing” și pagina jocului (gamepage.js). Big Picture se deschide din bara de
// sus și se închide înapoi aici, în aceeași fereastră, ca în aplicație.

use super::*;
use nexusdeck_core::backup::{self, BackupEntry};
use nexusdeck_core::gameinfo::GameInfo;
use nexusdeck_core::hltb::HltbTimes;
use nexusdeck_core::metadata;

pub mod appupdate;
mod cfg;
pub mod menuentry;
pub mod dash;
mod deps;
mod emus;
mod filters;
mod gamecfg;
mod instlog;
mod runmgr;
mod stores;
mod themes;
mod tricks;
mod tux;
mod palette;

const CONTINUE_MAX: usize = 4;
const SORTS: [&str; 6] = ["name-asc", "name-desc", "source-asc", "source-desc", "last-played", "playtime"];

pub struct DeskState {
    pub active: bool,
    pub nav: String,
    pub sort: usize,
    pub grid: bool,
    pub query: String,
    /// Pagina jocului deschisă
    pub page: Option<String>,
    pub range: u32,
    /// Cardurile afișate: ID → (secțiunea, poziția), ca o copertă sosită să-și găsească locul
    index: HashMap<String, Vec<(usize, usize)>>,
    sections: Vec<Rc<VecModel<DCard>>>,
    recent: Vec<String>,
    banners: HashMap<String, Option<Image>>,
    about: HashMap<String, Option<GameInfo>>,
    backups: Vec<BackupEntry>,
    /// HowLongToBeat și mărimea pe disc, pe ID (None: căutat, negăsit)
    hltb: HashMap<String, Option<HltbTimes>>,
    sizes: HashMap<String, Option<u64>>,
    pub windowed: bool,
    /// Jocul meniului contextual / al ferestrei deschise
    ctx: Option<String>,
    /// Calea jurnalului afișat (pentru „Deschide fișierul” și copiere)
    log_path: Option<String>,
    /// Fereastra de setări a jocului deschisă
    gm: gamecfg::GameCfg,
    /// Ce face „OK” în fereastra de confirmare
    confirm: Option<gamecfg::Pending>,
    /// Jocurile Epic instalate care au o actualizare (check_epic_updates)
    pub updates: HashSet<String>,
    /// Chip-urile de filtrare rapidă de deasupra grilei („recent”, „updates” …), toate trebuie îndeplinite
    pub quick: HashSet<String>,
    /// Filtrul pe sistem din Emulare (selectedEmuSystem)
    pub emu_sys: String,
    /// Emulator Manager
    emus: emus::EmuUi,
    /// Runner Manager
    rm: runmgr::RunMgr,
    /// Dashboard
    dash: dash::DashUi,
    /// Theme Centre
    tc: themes::TcUi,
    /// Asistentul de dependențe
    deps: deps::DepsUi,
    /// Easter egg-ul Tux Runner
    tux: tux::TuxUi,
    /// Filtrele bibliotecii
    filters: filters::Filters,
    /// Winetricks: instalările în curs
    tricks: tricks::Tricks,
}

impl DeskState {
    pub fn new(active: bool, windowed: bool) -> Self {
        DeskState {
            active,
            nav: "installed".into(),
            sort: 0,
            grid: true,
            query: String::new(),
            page: None,
            range: 7,
            index: HashMap::new(),
            sections: Vec::new(),
            recent: Vec::new(),
            banners: HashMap::new(),
            about: HashMap::new(),
            backups: Vec::new(),
            hltb: HashMap::new(),
            sizes: HashMap::new(),
            windowed,
            ctx: None,
            log_path: None,
            gm: Default::default(),
            confirm: None,
            updates: HashSet::new(),
            quick: HashSet::new(),
            emu_sys: "all".into(),
            emus: Default::default(),
            rm: Default::default(),
            dash: Default::default(),
            tc: Default::default(),
            deps: Default::default(),
            tux: Default::default(),
            filters: Default::default(),
            tricks: Default::default(),
        }
    }
}

// Traducerile pentru Desk.t(): separat de STATE, pentru că Slint le cere și în timp ce starea e împrumutată
thread_local! {
    static TR: RefCell<Option<I18n>> = const { RefCell::new(None) };
}

pub fn set_translations(lang: &str) {
    TR.with(|t| *t.borrow_mut() = Some(I18n::new(lang)));
}

fn t(key: &str) -> String {
    TR.with(|t| t.borrow().as_ref().map(|i| i.t(key)).unwrap_or_else(|| key.to_string()))
}

fn tv(key: &str, vars: &[(&str, &str)]) -> String {
    TR.with(|t| t.borrow().as_ref().map(|i| i.tv(key, vars)).unwrap_or_else(|| key.to_string()))
}


/// Ce n-a fost încă mutat în prototip

// ---------------------------------------------------------------------------------------------
// Ajutoare (aceleași reguli ca aplicația)
// ---------------------------------------------------------------------------------------------

fn sessions(g: &Game) -> Vec<(u64, u64)> {
    g.extra
        .get("play_sessions")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|s| {
                    let s = s.as_array()?;
                    Some((s.first()?.as_f64()? as u64, s.get(1).and_then(|d| d.as_f64()).unwrap_or(0.0) as u64))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn today_start() -> i64 {
    let now = chrono::Local::now();
    now.date_naive().and_hms_opt(0, 0, 0).and_then(|d| d.and_local_timezone(chrono::Local).earliest()).map(|d| d.timestamp()).unwrap_or(0)
}

/// dayBuckets: secundele jucate în fiecare din ultimele `n` zile (ultima = azi)
fn day_buckets(sessions: &[(u64, u64)], n: usize) -> Vec<(i64, u64)> {
    let start = today_start();
    let mut days: Vec<(i64, u64)> = (0..n).map(|i| (start - (n as i64 - 1 - i as i64) * 86_400, 0)).collect();
    for &(begin, dur) in sessions {
        if dur == 0 {
            continue;
        }
        let begin = begin as i64;
        let idx = if begin >= start { n as i64 - 1 } else { n as i64 - 2 - (start - begin - 1) / 86_400 };
        if idx >= 0 && (idx as usize) < n {
            days[idx as usize].1 += dur;
        }
    }
    days
}

fn fmt_hours(sec: u64) -> String {
    let m = (sec as f64 / 60.0).round() as u64;
    if m >= 60 {
        format!("{}h {}m", m / 60, m % 60)
    } else {
        format!("{m}m")
    }
}

/// Data scurtă de sub bare: „Nov 28” / „28 nov”
fn short_date(ts: i64, lang: &str) -> String {
    let Some(d) = chrono::DateTime::from_timestamp(ts, 0).map(|d| d.with_timezone(&chrono::Local)) else { return String::new() };
    let day = d.format("%-d");
    let m = d.format("%m").to_string().parse::<usize>().unwrap_or(1).clamp(1, 12) - 1;
    let months: [&str; 12] = match lang {
        "ro" => ["ian", "feb", "mar", "apr", "mai", "iun", "iul", "aug", "sept", "oct", "nov", "dec"],
        "de" => ["Jan.", "Feb.", "März", "Apr.", "Mai", "Juni", "Juli", "Aug.", "Sept.", "Okt.", "Nov.", "Dez."],
        "fr" => ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."],
        "it" => ["gen", "feb", "mar", "apr", "mag", "giu", "lug", "ago", "set", "ott", "nov", "dic"],
        "es" => ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic"],
        "pt" => ["jan.", "fev.", "mar.", "abr.", "mai.", "jun.", "jul.", "ago.", "set.", "out.", "nov.", "dez."],
        "pl" => ["sty", "lut", "mar", "kwi", "maj", "cze", "lip", "sie", "wrz", "paź", "lis", "gru"],
        "uk" => ["січ.", "лют.", "бер.", "квіт.", "трав.", "черв.", "лип.", "серп.", "вер.", "жовт.", "лист.", "груд."],
        _ => return d.format("%b %-d").to_string(),
    };
    if lang == "de" { format!("{day}. {}", months[m]) } else { format!("{day} {}", months[m]) }
}

/// Ora în formatul limbii: 12 ore în engleză, 24 în rest
fn clock_time(dt: &chrono::DateTime<chrono::Local>, lang: &str) -> String {
    if lang == "en" { dt.format("%-I:%M %p").to_string() } else { dt.format("%H:%M").to_string() }
}

/// formatBackupBytes
fn fmt_bytes(bytes: u64) -> String {
    if bytes == 0 {
        return "0 B".into();
    }
    let units = ["B", "KB", "MB", "GB"];
    let i = ((bytes as f64).ln() / 1024f64.ln()).floor().min(3.0) as usize;
    let v = bytes as f64 / 1024f64.powi(i as i32);
    if i == 0 {
        format!("{v:.0} {}", units[i])
    } else {
        format!("{v:.1} {}", units[i])
    }
}

fn fmt_backup_date(secs: u64, lang: &str) -> String {
    let Some(d) = chrono::DateTime::from_timestamp(secs as i64, 0).map(|d| d.with_timezone(&chrono::Local)) else { return String::new() };
    if lang == "en" {
        return d.format("%b %-d, %Y, %-I:%M %p").to_string();
    }
    format!("{} {}, {}", short_date(secs as i64, lang), d.format("%Y"), d.format("%H:%M"))
}

/// lastPlayedLabel: „Played yesterday”, gol pentru timp de joc fără dată, altfel „Never played”
fn last_played_label(state: &State, g: &Game) -> String {
    let ms = g.last_played_ms();
    if ms > 0 {
        return tv("game.played_when", &[("when", &relative_time(ms, &state.lang, &state.tr))]);
    }
    if g.playtime_minutes.unwrap_or(0) > 0 {
        String::new()
    } else {
        t("game.never_played")
    }
}

fn hex(c: u32) -> Color {
    Color::from_argb_encoded(c)
}

thread_local! {
    /// Tema curentă e deschisă: badge-urile folosesc nuanțe mai închise (contrast pe alb)
    static LIGHT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// getSourceBadgeClass (culoarea textului)
fn source_color(tag: &str, accent: Color) -> Color {
    if LIGHT.with(|l| l.get()) {
        return match tag {
            "STEAM" => hex(0xff0284c7),
            "EMULATOR" => hex(0xffc2410c),
            "LUTRIS" => hex(0xffb45309),
            "EPIC" => hex(0xff9333ea),
            "GOG" => hex(0xffdb2777),
            "ITCH" => hex(0xffdc2626),
            "AMAZON" => hex(0xff4f46e5),
            "EA" => hex(0xff7c3aed),
            "UBISOFT" => hex(0xff2563eb),
            "BATTLENET" => hex(0xff0891b2),
            "HEROIC" | "" => accent,
            _ => hex(0xff047857),
        };
    }
    match tag {
        "STEAM" => hex(0xff38bdf8),
        "EMULATOR" => hex(0xfffb923c),
        "LUTRIS" => hex(0xfffbbf24),
        // aceleași culori ca sursele din bara laterală
        "EPIC" => hex(0xffc084fc),
        "GOG" => hex(0xfff472b6),
        "ITCH" => hex(0xfffa5c5c),
        "AMAZON" => hex(0xff818cf8),
        "EA" => hex(0xffa78bfa),
        "UBISOFT" => hex(0xff60a5fa),
        "BATTLENET" => hex(0xff22d3ee),
        "HEROIC" | "" => accent,
        _ => hex(0xff34d399),
    }
}

/// getProtonDbBadgeHtml: (text, fg, bg, border)
fn proton_badge(g: &Game) -> Option<(String, Color, Color, Color)> {
    if crate::win_ui() || !matches!(source_tag(g), "STEAM" | "EPIC" | "GOG") {
        return None;
    }
    let tier = g.protondb_tier.as_deref().unwrap_or("").to_lowercase();
    let (fg, bg, border) = match tier.as_str() {
        "native" => (0xff34d399, 0xe6022c22, 0x6610b981),
        "platinum" => (0xff67e8f9, 0xe6083344, 0x8022d3ee),
        "gold" => (0xfffbbf24, 0xe6451a03, 0x66f59e0b),
        "silver" => (0xffe2e8f0, 0xf20f172a, 0x6694a3b8),
        "bronze" => (0xfffb923c, 0xe6431407, 0x66f97316),
        "borked" => (0xfff87171, 0xe6450a0a, 0x66ef4444),
        _ => return None,
    };
    // pe temele deschise: fundal pastel și text închis (ca etichetele de sursă)
    let (fg, bg) = if LIGHT.with(|l| l.get()) {
        match tier.as_str() {
            "native" => (0xff047857, 0xf2d1fae5),
            "platinum" => (0xff0e7490, 0xf2cffafe),
            "gold" => (0xffb45309, 0xf2fef3c7),
            "silver" => (0xff475569, 0xf2f1f5f9),
            "bronze" => (0xffc2410c, 0xf2ffedd5),
            _ => (0xffdc2626, 0xf2fee2e2),
        }
    } else {
        (fg, bg)
    };
    Some((tier.to_uppercase(), hex(fg), hex(bg), hex(border)))
}

/// Bannerul, apoi eroul Steam, apoi coperta (ca fundalul din Big Picture, dar clar)
/// `game.banner_url || game.cover_url`, ca în Continue playing și pe pagina jocului din aplicație
fn banner_of(g: &Game) -> Option<String> {
    g.banner_url.clone().filter(|u| usable_art(u)).or_else(|| cover_of(g))
}

fn sort_key(s: &str) -> String {
    s.to_lowercase()
}

// ---------------------------------------------------------------------------------------------
// Biblioteca
// ---------------------------------------------------------------------------------------------

fn card(state: &mut State, gi: usize, accent: Color) -> DCard {
    let g = state.games[gi].clone();
    let inst = g.is_installed();
    let status = state.status.get(&g.id).cloned().unwrap_or_default();
    let installing = installs::installing(state, &g.id);
    let list_label = match installing {
        Some(p) if p > 0.0 => tv("game.status.installing_list_pct", &[("pct", &format!("{p:.0}"))]),
        _ => t("game.status.installing"),
    };
    let (status, status_label) = if status == "starting" {
        ("starting", t("game.status.starting"))
    } else if status == "playing" {
        ("playing", t("game.status.playing"))
    } else if let Some(p) = installing {
        ("installing", if p > 0.0 { tv("game.status.installing_pct", &[("pct", &format!("{p:.0}"))]) } else { t("game.status.installing") })
    } else if !inst {
        ("uninstalled", t("game.status.uninstalled"))
    } else if state.desk.updates.contains(&g.id) {
        ("update", t("epic.update_badge"))
    } else {
        ("", String::new())
    };
    let pt = g.playtime_minutes.unwrap_or(0);
    // ca pe Continue playing, dar fără „0m” la ore întregi: „1h 40m”, „2h”, „25m”
    let pt_short = if pt >= 60 && pt % 60 > 0 {
        format!("{}h {}m", pt / 60, pt % 60)
    } else if pt >= 60 {
        format!("{}h", pt / 60)
    } else if pt > 0 {
        format!("{pt}m")
    } else {
        String::new()
    };
    let lp = g.last_played_ms();
    let meta = if lp > 0 {
        let when = tv("game.played_when", &[("when", &relative_time(lp, &state.lang, &state.tr))]);
        if pt_short.is_empty() { when } else { format!("{when} · {pt_short}") }
    } else if !pt_short.is_empty() {
        pt_short
    } else {
        t("game.never_played")
    };
    let tags: Vec<SharedString> = g
        .tags
        .iter()
        .flatten()
        .filter(|t| !["installed", "lutris", "epic games", "steam", "gog"].contains(&t.to_lowercase().as_str()))
        .map(|t| t.as_str().into())
        .collect();
    let proton = proton_badge(&g);
    let dim = !inst && installing.is_none();
    let color = state.image(&g.id, false);
    let base = if dim { state.image(&g.id, true) } else { color.clone() };
    DCard {
        id: g.id.clone().into(),
        title: g.title.clone().into(),
        meta: meta.into(),
        runner: state.runner_label(&g).into(),
        played: last_played_label(state, &g).into(),
        badge: state.badge_text(&g).into(),
        badge_fg: source_color(source_tag(&g), accent),
        tier: proton.as_ref().map(|p| p.0.clone()).unwrap_or_default().into(),
        tier_fg: proton.as_ref().map(|p| p.1).unwrap_or_default(),
        tier_bg: proton.as_ref().map(|p| p.2).unwrap_or_default(),
        tier_border: proton.as_ref().map(|p| p.3).unwrap_or_default(),
        has_cover: base.is_some(),
        cover: base.unwrap_or_default(),
        cover_hover: color.unwrap_or_default(),
        installed: inst,
        fav: g.favorite == Some(true),
        status: status.into(),
        status_label: status_label.into(),
        status_label_list: list_label.into(),
        progress: installing.map(|p| p / 100.0).unwrap_or(0.0),
        tags: ModelRc::new(VecModel::from(tags)),
    }
}

fn is_sideloaded_desk(g: &Game) -> bool {
    crate::is_sideloaded(g) && source_tag(g) != "NATIVE"
}

fn nav_matches(state: &State, g: &Game) -> bool {
    let nav = state.desk.nav.as_str();
    match nav {
        "hidden" => g.hidden == Some(true),
        _ if g.hidden == Some(true) => false,
        "installed" => g.is_installed(),
        "favorites" => g.favorite == Some(true),
        // Sideloaded, ca fila din Big Picture: Lutris și jocurile adăugate de mână (fără cele Linux
        // native, care au rândul lor)
        "lutris" => is_sideloaded_desk(g),
        _ => {
            if let Some(tag) = nav.strip_prefix("tag:") {
                g.tags.as_ref().is_some_and(|t| t.iter().any(|x| x == tag))
            } else {
                source_tag(g).eq_ignore_ascii_case(nav)
            }
        }
    }
}

fn sort_games(state: &State, v: &mut [usize]) {
    let gs = &state.games;
    let name = |i: &usize| sort_key(&gs[*i].title);
    match SORTS[state.desk.sort] {
        "name-desc" => v.sort_by_key(|i| std::cmp::Reverse(name(i))),
        "source-asc" => v.sort_by_key(|i| source_tag(&gs[*i])),
        "source-desc" => v.sort_by_key(|i| std::cmp::Reverse(source_tag(&gs[*i]))),
        "last-played" => v.sort_by(|a, b| gs[*b].last_played_ms().cmp(&gs[*a].last_played_ms()).then_with(|| name(a).cmp(&name(b)))),
        "playtime" => v.sort_by(|a, b| gs[*b].playtime_minutes.unwrap_or(0).cmp(&gs[*a].playtime_minutes.unwrap_or(0)).then_with(|| name(a).cmp(&name(b)))),
        _ => v.sort_by_key(name),
    }
}

/// Bara laterală, biblioteca și pagina jocului, din starea curentă
/// Setările rapide din Big Picture: aplică o temă proprie din Theme Centre
pub fn apply_custom_theme(ui: &AppWindow, id: &str) -> bool {
    themes::apply_custom(ui, id)
}

// Undo pentru acțiunile sigure: starea jocului de dinainte (ascuns, favorit, colecții)
thread_local! {
    static UNDO: RefCell<Option<(String, Option<bool>, Option<bool>, Option<Vec<String>>)>> = const { RefCell::new(None) };
}

fn offer_undo(ui: &AppWindow, before: &Game, text: &str) {
    UNDO.with(|u| *u.borrow_mut() = Some((before.id.clone(), before.hidden, before.favorite, before.tags.clone())));
    let d = ui.global::<Desk>();
    d.set_undo_text(text.into());
    d.set_undo_gen(d.get_undo_gen() + 1);
}

fn undo_last(ui: &AppWindow) {
    let d = ui.global::<Desk>();
    d.set_undo_text(SharedString::new());
    let Some((id, hidden, fav, tags)) = UNDO.with(|u| u.borrow_mut().take()) else { return };
    update_game(&id, move |x| {
        x.hidden = hidden;
        x.favorite = fav;
        x.tags = tags.clone();
    });
    refresh(ui);
}

/// Chip-urile rapide de deasupra grilei: (cheie, etichetă)
fn quick_defs() -> Vec<(&'static str, String)> {
    let mut v = vec![
        ("recent", t("filter.act.recent")),
        ("never", t("game.never_played")),
        ("updates", t("quick.updates")),
        ("notinst", t("game.status.uninstalled")),
    ];
    if !crate::win_ui() {
        v.push(("pdb", t("quick.pdb_gold")));
        v.push(("native", t("runner.linux_native")));
    }
    v
}

fn quick_match(state: &State, g: &Game, key: &str, now: u64) -> bool {
    const DAY: u64 = 86_400_000;
    let lp = g.last_played_ms();
    match key {
        "recent" => lp > 0 && now.saturating_sub(lp) <= 30 * DAY,
        "never" => lp == 0 && g.playtime_minutes.unwrap_or(0) == 0,
        "updates" => state.desk.updates.contains(&g.id),
        "notinst" => !g.is_installed(),
        "pdb" => matches!(g.protondb_tier.as_deref().unwrap_or("").to_lowercase().as_str(), "native" | "platinum" | "gold"),
        "native" => filters::is_native(g),
        _ => true,
    }
}

pub fn refresh(ui: &AppWindow) {
    with_state(|s| refresh_in(ui, s));
}

pub fn refresh_in(ui: &AppWindow, state: &mut State) {
    if !state.desk.active {
        return;
    }
    let d = ui.global::<Desk>();
    let accent = ui.global::<Theme>().get_accent();
    LIGHT.with(|l| l.set(ui.global::<Theme>().get_light()));
    let valid: Vec<usize> = (0..state.games.len()).filter(|&i| !is_tool(&state.games[i])).collect();
    let gs = &state.games;
    let visible: Vec<usize> = valid.iter().copied().filter(|&i| gs[i].hidden != Some(true)).collect();

    // Bara laterală
    d.set_nav(state.desk.nav.clone().into());
    d.set_count_installed(visible.iter().filter(|&&i| gs[i].is_installed()).count() as i32);
    d.set_count_favorites(visible.iter().filter(|&&i| gs[i].favorite == Some(true)).count() as i32);
    d.set_count_hidden(valid.iter().filter(|&&i| gs[i].hidden == Some(true)).count() as i32);
    let src_counts: Vec<SharedString> = ["STEAM", "EPIC", "GOG", "LUTRIS", "EMULATOR", "NATIVE", "ITCH", "AMAZON", "EA", "UBISOFT", "BATTLENET"]
        .iter()
        .map(|tag| {
            let n = if *tag == "LUTRIS" { visible.iter().filter(|&&i| is_sideloaded_desk(&gs[i])).count() } else { visible.iter().filter(|&&i| source_tag(&gs[i]) == *tag).count() };
            if n == 0 { SharedString::new() } else { tv("sidebar.games_count", &[("count", &n.to_string())]).into() }
        })
        .collect();
    d.set_src_counts(ModelRc::new(VecModel::from(src_counts)));
    let src_nums: Vec<SharedString> = ["STEAM", "EPIC", "GOG", "LUTRIS", "EMULATOR", "NATIVE", "ITCH", "AMAZON", "EA", "UBISOFT", "BATTLENET"]
        .iter()
        .map(|tag| {
            let n = if *tag == "LUTRIS" { visible.iter().filter(|&&i| is_sideloaded_desk(&gs[i])).count() } else { visible.iter().filter(|&&i| source_tag(&gs[i]) == *tag).count() };
            if n == 0 { SharedString::new() } else { n.to_string().into() }
        })
        .collect();
    d.set_src_nums(ModelRc::new(VecModel::from(src_nums)));
    let mut tag_counts: Vec<(String, usize)> = Vec::new();
    for &i in &visible {
        for tag in gs[i].tags.iter().flatten() {
            match tag_counts.iter_mut().find(|(n, _)| n == tag) {
                Some(e) => e.1 += 1,
                None => tag_counts.push((tag.clone(), 1)),
            }
        }
    }
    tag_counts.sort_by_key(|(n, _)| n.to_lowercase());
    d.set_tags(ModelRc::new(VecModel::from(tag_counts.iter().map(|(n, c)| DTag { name: n.into(), count: c.to_string().into() }).collect::<Vec<_>>())));
    render_downloads(&d, state);
    d.set_act_updates(valid.iter().filter(|&&i| state.desk.updates.contains(&gs[i].id)).count() as i32);

    // Ce se afișează
    let q = state.desk.query.trim().to_lowercase();
    let nav = state.desk.nav.clone();
    let mut shown: Vec<usize> = if !q.is_empty() {
        valid.iter().copied().filter(|&i| gs[i].title.to_lowercase().contains(&q)).collect()
    } else {
        valid.iter().copied().filter(|&i| nav_matches(state, &state.games[i])).collect()
    };
    let title = if !q.is_empty() {
        tv("lib.search_results", &[("query", state.desk.query.trim())])
    } else {
        match nav.as_str() {
            "hidden" => t("lib.hidden_games"),
            "favorites" => t("lib.favorite_games"),
            "installed" => t("lib.installed_games"),
            "emulator" => tv("lib.source_prefix", &[("source", &t("sidebar.emulation"))]),
            "native" => tv("lib.source_prefix", &[("source", &t("runner.linux_native"))]),
            "lutris" => tv("lib.source_prefix", &[("source", &t("sidebar.sideloaded"))]),
            "itch" => tv("lib.source_prefix", &[("source", "itch.io")]),
            "amazon" => tv("lib.source_prefix", &[("source", "Amazon Games")]),
            "ea" => tv("lib.source_prefix", &[("source", "EA app")]),
            "ubisoft" => tv("lib.source_prefix", &[("source", "Ubisoft Connect")]),
            "battlenet" => tv("lib.source_prefix", &[("source", "Battle.net")]),
            n => match n.strip_prefix("tag:") {
                Some(tag) => tv("lib.collection_prefix", &[("name", tag)]),
                None => tv("lib.source_prefix", &[("source", &n.to_uppercase())]),
            },
        }
    };
    filters::render(&d, state, &shown);
    let now = now_ms();
    shown.retain(|&i| state.desk.filters.matches(&state.games[i], now));
    // Chip-urile rapide: numărul fiecăruia pe lista de acum, apoi se aplică cele bifate
    {
        let defs = quick_defs();
        let items: Vec<DFilterItem> = defs
            .iter()
            .map(|(k, label)| {
                let n = shown.iter().filter(|&&i| quick_match(state, &state.games[i], k, now)).count();
                let on = state.desk.quick.contains(*k);
                (n, DFilterItem { key: (*k).into(), label: label.clone().into(), count: n as i32, on })
            })
            .filter(|(n, it)| *n > 0 || it.on)
            .map(|(_, it)| it)
            .collect();
        d.set_quick(ModelRc::new(VecModel::from(items)));
        d.set_quick_active(state.desk.quick.len() as i32);
        let on: Vec<String> = state.desk.quick.iter().cloned().collect();
        shown.retain(|&i| on.iter().all(|k| quick_match(state, &state.games[i], k, now)));
    }
    sort_games(state, &mut shown);
    d.set_lib_title(title.into());
    d.set_lib_count(tv("lib.items_count", &[("count", &shown.len().to_string())]).into());
    d.set_sort(state.desk.sort as i32);
    d.set_grid(state.desk.grid);
    d.set_empty(if state.desk.filters.on.is_empty() { t("lib.no_games") } else { t("filter.none_match") }.into());

    // Secțiunile
    let shown_systems: Vec<String> =
        if nav == "emulator" { shown.iter().map(|&i| system_of(&state.games[i])).collect() } else { Vec::new() };
    let is_source = !matches!(nav.as_str(), "installed" | "favorites" | "hidden") && !nav.starts_with("tag:");
    // renderEmuSystemChips: „Toate” + câte un filtru pe sistem, doar cu cel puțin două sisteme
    let mut chip_rows: Vec<DSysChipRow> = Vec::new();
    if q.is_empty() && nav == "emulator" {
        let mut counts: Vec<(String, usize)> = Vec::new();
        for sys in &shown_systems {
            match counts.iter_mut().find(|(s, _)| s == sys) {
                Some(c) => c.1 += 1,
                None => counts.push((sys.clone(), 1)),
            }
        }
        counts.sort_by_key(|(s, _)| sys_short(s));
        if state.desk.emu_sys != "all" && !counts.iter().any(|(s, _)| *s == state.desk.emu_sys) {
            state.desk.emu_sys = "all".into();
        }
        if counts.len() >= 2 {
            let sel = state.desk.emu_sys.clone();
            let mut chips = vec![("all".to_string(), t("emu.all_systems"), shown_systems.len())];
            chips.extend(counts.iter().map(|(s, c)| (s.clone(), sys_short(s), *c)));
            // flex-wrap: lățimea zonei bibliotecii (fereastra − bara laterală − padding)
            let size = ui.window().size();
            let sf = ui.window().scale_factor().max(0.1);
            let fs = ui.global::<Theme>().get_fs();
            let max_w = (size.width as f32 / sf - 256.0 * fs - 64.0).max(200.0);
            let fpx = ui.global::<Theme>().get_fpx();
            let mut rows: Vec<Vec<DSysChip>> = vec![Vec::new()];
            let mut used = 0.0;
            for (id, label, count) in chips {
                let n = count.to_string();
                let w = (label.chars().count() + n.len()) as f32 * 7.5 * fpx + 29.0;
                if used + w > max_w && !rows.last().is_some_and(Vec::is_empty) {
                    rows.push(Vec::new());
                    used = 0.0;
                }
                used += w + 8.0;
                let on = id == sel;
                rows.last_mut().unwrap().push(DSysChip { id: id.into(), label: label.into(), count: n.into(), on });
            }
            chip_rows = rows.into_iter().map(|c| DSysChipRow { chips: ModelRc::new(VecModel::from(c)) }).collect();
        }
    }
    d.set_emu_chips(ModelRc::new(VecModel::from(chip_rows)));
    let emu_sel = state.desk.emu_sys.clone();
    let wanted = |sys: &str| emu_sel == "all" || sys == emu_sel;
    let mut groups: Vec<(String, i32, String, Vec<usize>)> = Vec::new();
    if q.is_empty() && nav == "emulator" {
        let mut systems: Vec<String> = Vec::new();
        for &i in &shown {
            let sys = system_of(&state.games[i]);
            if !systems.contains(&sys) {
                systems.push(sys);
            }
        }
        systems.sort_by_key(|s| sys_short(s));
        for sys in systems.into_iter().filter(|s| wanted(s)) {
            let list: Vec<usize> = shown.iter().copied().filter(|&i| system_of(&state.games[i]) == sys).collect();
            let emu = state
                .emu
                .as_ref()
                .and_then(|e| e.systems.iter().find(|x| x.id == sys).and_then(|x| x.emulator.clone()))
                .map(|e| emulator_name(&e))
                .unwrap_or_default();
            groups.push((sys_name(&sys), 3, emu, list));
        }
    } else if q.is_empty() && is_source {
        let (inst, rest): (Vec<usize>, Vec<usize>) = shown.iter().partition(|&&i| state.games[i].is_installed());
        if !inst.is_empty() {
            groups.push((t("lib.installed_games"), 1, String::new(), inst));
        }
        if !rest.is_empty() {
            groups.push((t("lib.uninstalled_cloud"), 2, String::new(), rest));
        }
    } else if !shown.is_empty() {
        groups.push((String::new(), 0, String::new(), shown));
    }

    state.desk.index.clear();
    state.desk.sections.clear();
    let mut secs = Vec::new();
    for (si, (label, kind, sub, list)) in groups.into_iter().enumerate() {
        let cards: Vec<DCard> = list.iter().map(|&i| card(state, i, accent)).collect();
        for (ci, &i) in list.iter().enumerate() {
            state.desk.index.entry(state.games[i].id.clone()).or_default().push((si, ci));
        }
        let has_tags = cards.iter().any(|c| c.tags.row_count() > 0);
        let model = Rc::new(VecModel::from(cards));
        state.desk.sections.push(model.clone());
        secs.push(DSection {
            label: label.to_uppercase().into(),
            kind,
            count: list.len().to_string().into(),
            sub: sub.into(),
            has_tags,
            cards: ModelRc::from(model),
        });
    }
    d.set_sections(ModelRc::new(VecModel::from(secs)));

    // Emulare: sistemele cu emulator instalat dar fără ROM-uri, la final (emuReadySystemIds)
    let mut empty: Vec<DEmuSys> = Vec::new();
    if q.is_empty() && nav == "emulator" {
        if let Some(e) = state.emu.as_ref() {
            for sys in e.systems.iter().filter(|x| x.emulator.is_some() && !shown_systems.contains(&x.id) && wanted(&x.id)) {
                empty.push(DEmuSys {
                    id: sys.id.clone().into(),
                    short: sys_short(&sys.id).into(),
                    name: sys_name(&sys.id).into(),
                    emulator: sys.emulator.as_deref().map(emulator_name).unwrap_or_default().into(),
                    folder: sys.folder.clone().into(),
                });
            }
        }
        empty.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    }
    d.set_emu_empty_label(t("emu.empty_systems").to_uppercase().into());
    d.set_emu_empty(ModelRc::new(VecModel::from(empty)));

    // „Continue playing”: doar pe „Installed”, fără căutare și fără filtre
    let mut recent: Vec<usize> = Vec::new();
    if q.is_empty() && nav == "installed" && state.desk.filters.on.is_empty() {
        recent = visible.iter().copied().filter(|&i| state.games[i].is_installed() && state.games[i].last_played_ms() > 0).collect();
        recent.sort_by_key(|&i| std::cmp::Reverse(state.games[i].last_played_ms()));
        recent.truncate(CONTINUE_MAX);
    }
    state.desk.recent = recent.iter().map(|&i| state.games[i].id.clone()).collect();
    let items: Vec<DRecent> = recent.iter().map(|&i| recent_card(state, i)).collect();
    d.set_recent(ModelRc::new(VecModel::from(items)));

    if state.desk.page.is_some() {
        update_page(ui, state);
    }
}

fn recent_card(state: &mut State, gi: usize) -> DRecent {
    let g = state.games[gi].clone();
    let playing = matches!(state.status.get(&g.id).map(String::as_str), Some("playing" | "starting"));
    let pt = fmt_playtime(g.playtime_minutes.unwrap_or(0));
    let when = if playing { t("game.status.playing") } else { last_played_label(state, &g) };
    let meta = match (when.is_empty(), pt.is_empty()) {
        (false, false) => format!("{when} · {pt}"),
        (true, false) => pt,
        _ => when,
    };
    let art = banner(state, &g);
    let on_cover = matches!(state.desk.banners.get(&g.id), Some(None)) || !g.banner_url.as_deref().is_some_and(usable_art);
    DRecent { id: g.id.clone().into(), title: g.title.clone().into(), meta: meta.into(), has_art: art.is_some(), art: art.unwrap_or_default(), focus: if on_cover { 0.2 } else { 0.35 }, playing }
}

/// Bannerul (clar, mare) pentru „Continue” și pagina jocului; se cere o singură dată
fn banner(state: &mut State, g: &Game) -> Option<Image> {
    if let Some(img) = state.desk.banners.get(&g.id) {
        if img.is_some() {
            return img.clone();
        }
        // bannerul (sau eroul Steam) n-a putut fi încărcat: coperta, ca `banner_url || cover_url`
        if let Some(buf) = state.covers.get(&g.id) {
            return Some(Image::from_rgba8(buf.clone()));
        }
        if let Some(url) = cover_of(g) {
            if state.requested.insert((g.id.clone(), Kind::Cover)) {
                let _ = state.cover_tx.send(Job { key: g.id.clone(), url, kind: Kind::Cover });
            }
        }
        return None;
    }
    if let Some(url) = banner_of(g) {
        if state.requested.insert((g.id.clone(), Kind::Banner)) {
            let _ = state.hero_tx.send(Job { key: g.id.clone(), url, kind: Kind::Banner });
        }
    }
    None
}

/// Kind::Banner sosit pe firul UI
pub fn banner_arrived(ui: &AppWindow, state: &mut State, key: &str, img: Option<Image>) {
    state.desk.banners.insert(key.to_string(), img);
    if state.desk.recent.iter().any(|id| id == key) || state.desk.page.as_deref() == Some(key) {
        refresh_in(ui, state);
    }
}

/// O copertă sosită: cardurile care o folosesc
pub fn cover_arrived(ui: &AppWindow, state: &mut State, key: &str) {
    if state.desk.recent.iter().any(|id| id == key) && matches!(state.desk.banners.get(key), Some(None)) {
        refresh_in(ui, state);
    }
    let Some(places) = state.desk.index.get(key).cloned() else { return };
    let Some(gi) = state.games.iter().position(|g| g.id == key) else { return };
    let accent = ui.global::<Theme>().get_accent();
    let c = card(state, gi, accent);
    for (si, ci) in places {
        if let Some(m) = state.desk.sections.get(si) {
            if ci < m.row_count() {
                m.set_row_data(ci, c.clone());
            }
        }
    }
}

fn need_cover(id: &str) {
    with_state(|s| {
        if s.covers.contains_key(id) {
            return;
        }
        let Some(url) = s.game(id).and_then(cover_of) else { return };
        if s.requested.insert((id.to_string(), Kind::Cover)) {
            let _ = s.cover_tx.send(Job { key: id.to_string(), url, kind: Kind::Cover });
        }
    });
}

// ---------------------------------------------------------------------------------------------
// Pagina jocului
// ---------------------------------------------------------------------------------------------

fn update_page(ui: &AppWindow, state: &mut State) {
    let d = ui.global::<Desk>();
    let Some(id) = state.desk.page.clone() else { return };
    let Some(g) = state.game(&id).cloned() else {
        state.desk.page = None;
        d.set_page_open(false);
        return;
    };
    let accent = ui.global::<Theme>().get_accent();
    let inst = g.is_installed();
    d.set_p_id(g.id.clone().into());
    d.set_p_title(g.title.clone().into());
    d.set_p_install_log(instlog::saved_path(&g.id).is_some());
    let art = banner(state, &g);
    d.set_p_has_art(art.is_some());
    d.set_p_art(art.unwrap_or_default());
    d.set_p_installed(inst);
    let tag = source_tag(&g);
    d.set_p_fav(g.favorite == Some(true));
    d.set_p_hidden(g.hidden == Some(true));
    d.set_p_update(g.is_installed() && state.desk.updates.contains(&g.id));
    d.set_p_wine(!crate::win_ui() && tag != "STEAM" && tag != "NATIVE" && g.runner_path != "native" && !is_emulated(&g));
    d.set_p_checks(ModelRc::new(VecModel::from(if inst { ready_checks(&g) } else { Vec::new() })));
    let status = state.status.get(&id).cloned().unwrap_or_default();
    let (action, label) = if status == "playing" || status == "starting" {
        ("stop", t("game.btn.stop"))
    } else if let Some(p) = installs::installing(state, &id) {
        ("installing", if p > 0.0 { tv("game.status.installing_pct", &[("pct", &format!("{p:.0}"))]) } else { t("game.status.installing") })
    } else if !inst {
        ("install", t("game.btn.install"))
    } else {
        ("play", t("game.btn.launch"))
    };
    d.set_p_action(action.into());
    d.set_p_action_label(label.into());

    // Etichetele de lângă butoane
    let tag = source_tag(&g);
    let fg = source_color(tag, accent);
    let mut chips = vec![DChip { text: state.badge_text(&g).into(), kind: 1, fg, bg: state_bg(ui), border: fg.with_alpha(0.4), ..Default::default() }];
    if let Some((text, fg, bg, border)) = proton_badge(&g) {
        chips.push(DChip { text: text.into(), kind: 2, fg, bg, border, ..Default::default() });
    }
    if let Some(Some(h)) = state.desk.hltb.get(&id) {
        let main = if h.main > 0 { h.main } else if h.plus > 0 { h.plus } else { h.full };
        let part = |k: &str, v: u64| (v > 0).then(|| format!("{}: {}", t(k), fmt_hltb(v)));
        let tip: Vec<String> = [part("gp.hltb_main", h.main), part("gp.hltb_plus", h.plus), part("gp.hltb_full", h.full)].into_iter().flatten().collect();
        chips.push(DChip { text: fmt_hltb(main).into(), kind: 4, tip: format!("HowLongToBeat · {}", tip.join(" · ")).into(), ..Default::default() });
    }
    if let Some(Some(bytes)) = state.desk.sizes.get(&id) {
        chips.push(DChip { text: fmt_bytes(*bytes).into(), kind: 5, tip: t("gp.size_on_disk").into(), ..Default::default() });
    }
    if !is_emulated(&g) {
        chips.push(DChip { text: state.runner_label(&g).into(), kind: 3, ..Default::default() });
    }
    if g.use_gamemode && !crate::win_ui() {
        chips.push(DChip { text: "GameMode".into(), ..Default::default() });
    }
    if g.use_mangohud && !crate::win_ui() {
        chips.push(DChip { text: "MangoHud".into(), ..Default::default() });
    }
    for tag in g.tags.iter().flatten() {
        chips.push(DChip { text: tag.into(), ..Default::default() });
    }
    d.set_p_chips(ModelRc::new(VecModel::from(chips)));

    // Statisticile din sesiuni
    let sess = sessions(&g);
    let total: u64 = sess.iter().map(|s| s.1).sum();
    let count = sess.len() as u64;
    let sum = |n| day_buckets(&sess, n).iter().map(|d| d.1).sum::<u64>();
    let range = state.desk.range;
    let lp = g.last_played_ms();
    let last_when = if lp > 0 {
        tv("game.played_when", &[("when", &relative_time(lp, &state.lang, &state.tr))])
    } else if g.playtime_minutes.unwrap_or(0) > 0 {
        String::new()
    } else {
        t("game.never_played")
    };
    let pt = fmt_playtime(g.playtime_minutes.unwrap_or(0));
    let stats = vec![
        DStat { label: t("dash.this_week").to_uppercase().into(), value: fmt_hours(sum(7)).into(), sub: "".into(), range: 7 },
        DStat { label: t("dash.this_month").to_uppercase().into(), value: fmt_hours(sum(30)).into(), sub: "".into(), range: 30 },
        DStat { label: t("gp.playtime").to_uppercase().into(), value: if pt.is_empty() { "0m".into() } else { pt.into() }, sub: last_when.into(), range: 0 },
        DStat {
            label: t("gp.sessions").to_uppercase().into(),
            value: count.to_string().into(),
            sub: if count > 0 { format!("{}: {}", t("gp.avg_session"), fmt_hours(total / count)).into() } else { "".into() },
            range: 0,
        },
    ];
    d.set_p_stats(ModelRc::new(VecModel::from(stats)));
    d.set_p_range(range as i32);
    let days = day_buckets(&sess, range as usize);
    let max = days.iter().map(|d| d.1).max().unwrap_or(0).max(1) as f32;
    let n = days.len();
    let every = if n > 10 { 5 } else { 1 };
    let lang = state.lang.as_str();
    let bars: Vec<DBar> = days
        .iter()
        .enumerate()
        .map(|(i, (ts, sec))| DBar {
            label: if (n - 1 - i) % every == 0 { short_date(*ts, lang).into() } else { "".into() },
            frac: *sec as f32 / max,
            today: false,
            tip: format!("{}: {}", short_date(*ts, lang), if *sec > 0 { fmt_hours(*sec) } else { "—".into() }).into(),
            secs: *sec as i32,
            value: if *sec > 0 { fmt_hours(*sec).into() } else { SharedString::new() },
        })
        .collect();
    d.set_p_chart_title(t(if range == 30 { "dash.this_month" } else { "dash.this_week" }).into());
    d.set_p_days_played(tv("gp.days_played", &[("n", &days.iter().filter(|d| d.1 > 0).count().to_string())]).into());
    d.set_p_bars(ModelRc::new(VecModel::from(bars)));
    d.set_p_no_sessions(if count == 0 { t("gp.no_sessions") } else { String::new() }.into());

    // Sesiunile recente (cele mai noi întâi)
    let today = today_start();
    let mut by_date: Vec<(u64, u64)> = sess.iter().copied().filter(|s| s.1 > 0).collect();
    by_date.sort_by(|a, b| b.0.cmp(&a.0));
    let recent: Vec<DSession> = by_date
        .into_iter()
        .take(8)
        .map(|(begin, dur)| {
            let b = begin as i64;
            let Some(dt) = chrono::DateTime::from_timestamp(b, 0).map(|d| d.with_timezone(&chrono::Local)) else { return DSession::default() };
            let time = clock_time(&dt, lang);
            let day = if b >= today {
                t("gp.today")
            } else if b >= today - 86_400 {
                t("gp.yesterday")
            } else {
                short_date(b, lang)
            };
            DSession { when: format!("{day}, {time}").into(), dur: fmt_hours(dur).into() }
        })
        .collect();
    d.set_p_sessions(ModelRc::new(VecModel::from(recent)));

    // Despre
    match state.desk.about.get(&id) {
        _ if is_emulated(&g) => d.set_about_state(0),
        None => d.set_about_state(1),
        Some(None) => d.set_about_state(0),
        Some(Some(info)) => {
            d.set_about_state(2);
            d.set_about_text(info.description.clone().into());
            let source = if info.source == "steam" { "Steam" } else { "PCGamingWiki" };
            d.set_about_link(if info.url.is_empty() { String::new() } else { tv("gp.view_on", &[("source", source)]) }.into());
            let facts: Vec<DFact> = [
                (t("gp.developer"), info.developers.join(", ")),
                (t("gp.publisher"), info.publishers.join(", ")),
                (t("gp.release"), info.release.clone()),
                (t("gp.genres"), info.genres.join(", ")),
            ]
            .into_iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| DFact { k: k.into(), v: v.into() })
            .collect();
            d.set_about_facts(ModelRc::new(VecModel::from(facts)));
        }
    }

    // Backup-urile
    let list: Vec<DBackup> = state.desk.backups.iter().map(|b| backup_row(b, &state.lang)).collect();
    d.set_backups(ModelRc::new(VecModel::from(list)));
    d.set_p_backup_note(if is_emulated(&g) { t("backup_emu_note") } else { String::new() }.into());
}

fn backup_row(b: &BackupEntry, lang: &str) -> DBackup {
    let label = match b.label.as_str() {
        "AUTO_PRE_RESTORE" => t("backup_auto_pre_restore"),
        "AUTO_PRE_LAUNCH" => t("backup_auto_pre_launch"),
        "" => t("backup_manual_label"),
        l => l.to_string(),
    };
    let n = b.file_count;
    let files = tv("backup.files", &[("count", &n.to_string())]);
    DBackup { id: b.id.clone().into(), label: label.into(), meta: format!("{} · {} · {files}", fmt_backup_date(b.created_at, lang), fmt_bytes(b.size_bytes)).into() }
}

/// Durata de pe HowLongToBeat: „25h”, „12½h”, „45m”
fn fmt_hltb(secs: u64) -> String {
    let half_hours = (secs + 900) / 1800;
    if secs < 3600 {
        format!("{}m", (secs + 30) / 60)
    } else if half_hours % 2 == 1 {
        format!("{}½h", half_hours / 2)
    } else {
        format!("{}h", half_hours / 2)
    }
}

fn hltb_cache(id: &str) -> PathBuf {
    cache_path(&format!("hltb:{id}")).with_extension("json")
}

/// HowLongToBeat: din cache (30 de zile dacă s-a găsit, 3 dacă nu), altfel de pe site
fn load_hltb(ui: &AppWindow, g: &Game) {
    let id = g.id.clone();
    if is_emulated(g) || with_state(|s| s.desk.hltb.contains_key(&id)).unwrap_or(true) {
        return;
    }
    let path = hltb_cache(&id);
    if let Ok(raw) = std::fs::read_to_string(&path).map(|r| serde_json::from_str::<Value>(&r).unwrap_or(Value::Null)) {
        let saved = raw["t"].as_u64().unwrap_or(0);
        let times = HltbTimes::from_json(&raw["hltb"]);
        let ttl = if times.is_some() { 30 } else { 3 } * 86_400_000;
        if now_ms().saturating_sub(saved) < ttl && raw["title"].as_str() == Some(g.title.as_str()) {
            with_state(|s| s.desk.hltb.insert(id, times));
            return;
        }
    }
    // Ținut minte imediat, ca să nu pornească două căutări
    with_state(|s| s.desk.hltb.insert(id.clone(), None));
    let title = g.title.clone();
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let res = nexusdeck_core::events::block_on(nexusdeck_core::hltb::lookup(title.clone()));
        let times = match res {
            Ok(times) => {
                let _ = std::fs::create_dir_all(path.parent().unwrap_or(&path));
                let _ = std::fs::write(&path, json!({ "t": now_ms(), "title": title, "hltb": times.as_ref().map(HltbTimes::to_json) }).to_string());
                times
            }
            Err(e) => {
                eprintln!("HowLongToBeat: {e}");
                None
            }
        };
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            with_state(|s| {
                s.desk.hltb.insert(id.clone(), times);
                if s.desk.page.as_deref() == Some(&id) {
                    update_page(&ui, s);
                }
            });
        });
    });
}

/// Mărimea jocului instalat (o dată pe sesiune; la Steam din appmanifest, altfel numărată)
fn load_size(ui: &AppWindow, g: &Game) {
    let id = g.id.clone();
    if !g.is_installed() || is_emulated(g) || with_state(|s| s.desk.sizes.contains_key(&id)).unwrap_or(true) {
        return;
    }
    with_state(|s| s.desk.sizes.insert(id.clone(), None));
    let req = nexusdeck_core::dashboard::DiskGameRequest {
        id: g.id.clone(),
        title: g.title.clone(),
        install_dir: dash::install_dir_for(g),
        wine_prefix: g.wine_prefix.clone().filter(|p| !p.is_empty()),
        runner_path: None,
    };
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let size = nexusdeck_core::dashboard::game_size(req).filter(|b| *b > 0);
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            with_state(|s| {
                s.desk.sizes.insert(id.clone(), size);
                if s.desk.page.as_deref() == Some(&id) {
                    update_page(&ui, s);
                }
            });
        });
    });
}

fn state_bg(ui: &AppWindow) -> Color {
    ui.global::<Theme>().get_bg().with_alpha(0.85)
}

fn info_cache(id: &str, lang: &str) -> PathBuf {
    cache_path(&format!("gameinfo:{lang}:{id}")).with_extension("json")
}

/// „Despre”: din cache (30 de zile dacă a fost găsit, 3 dacă nu), altfel de pe Steam / PCGamingWiki
fn load_about(ui: &AppWindow, g: &Game, lang: &str) {
    let id = g.id.clone();
    if is_emulated(g) || with_state(|s| s.desk.about.contains_key(&id)).unwrap_or(true) {
        return;
    }
    let path = info_cache(&id, lang);
    if let Ok(raw) = std::fs::read_to_string(&path).map(|r| serde_json::from_str::<Value>(&r).unwrap_or(Value::Null)) {
        let saved = raw["t"].as_u64().unwrap_or(0);
        let info = parse_info(&raw["info"]);
        let ttl = if info.is_some() { 30 } else { 3 } * 86_400_000;
        if now_ms().saturating_sub(saved) < ttl {
            with_state(|s| s.desk.about.insert(id, info));
            return;
        }
    }
    let app_id = g.steam_id();
    let (title, lang) = (g.title.clone(), lang.to_string());
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let res = nexusdeck_core::events::block_on(metadata::get_game_info(app_id, title, lang));
        let info = match res {
            Ok(info) => {
                let _ = std::fs::create_dir_all(path.parent().unwrap_or(&path));
                let _ = std::fs::write(&path, json!({ "t": now_ms(), "info": info }).to_string());
                info
            }
            // Fără rețea: nu se ține minte
            Err(_) => None,
        };
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            with_state(|s| {
                s.desk.about.insert(id.clone(), info);
                if s.desk.page.as_deref() == Some(&id) {
                    update_page(&ui, s);
                }
            });
        });
    });
}

fn parse_info(v: &Value) -> Option<GameInfo> {
    if !v.is_object() {
        return None;
    }
    let list = |k: &str| v[k].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    let info = GameInfo { description: s("description"), developers: list("developers"), publishers: list("publishers"), release: s("release"), genres: list("genres"), source: s("source"), url: s("url") };
    (!info.description.is_empty()).then_some(info)
}

fn load_backups(ui: &AppWindow, id: &str) {
    ui.global::<Desk>().set_backups_loading(true);
    let weak = ui.as_weak();
    let id = id.to_string();
    std::thread::spawn(move || {
        let list = nexusdeck_core::events::block_on(backup::list_game_backups(id.clone())).unwrap_or_default();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            with_state(|s| {
                if s.desk.page.as_deref() == Some(&id) {
                    s.desk.backups = list;
                    ui.global::<Desk>().set_backups_loading(false);
                    update_page(&ui, s);
                }
            });
        });
    });
}

/// „Ready to launch”: verificările de la pornire (preflight), arătate dinainte pe pagina jocului
fn ready_checks(g: &Game) -> Vec<DCheck> {
    use crate::preflight::{self, Blocker};
    let mut v = Vec::new();
    let b = preflight::blocker(g, crate::win_ui());
    let ck = |label: String, value: String, level: i32| DCheck { label: label.into(), value: value.into(), level };
    v.push(match &b {
        Some(Blocker::ExeMissing(_)) => ck(t("ready.exe"), t("ready.missing"), 2),
        _ => ck(t("ready.exe"), t("ready.found"), 0),
    });
    let tag = source_tag(g);
    if !crate::win_ui() && tag != "STEAM" && tag != "NATIVE" && g.runner_path != "native" && !is_emulated(g) {
        let name = |r: &str| {
            let p = std::path::Path::new(r.trim());
            let last = p.file_name().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
            if last == "proton" || last == "wine" {
                p.parent().and_then(|x| x.file_name()).map(|x| x.to_string_lossy().into_owned()).unwrap_or(last)
            } else if last.is_empty() {
                t("ready.auto")
            } else {
                last
            }
        };
        v.push(match &b {
            Some(Blocker::RunnerMissing(r)) => ck(t("ready.runner"), name(r), 2),
            _ if nexusdeck_core::runners::foreign_arch(&g.runner_path) => ck(t("ready.runner"), t("ready.wrong_arch"), 2),
            _ => ck(t("ready.runner"), if g.runner_path.trim().is_empty() || g.runner_path == "wine" { t("ready.auto") } else { name(&g.runner_path) }, 0),
        });
    }
    if let Some(dir) = preflight::disk_target(g) {
        let free = nexusdeck_core::fsutil::available_disk_bytes(&dir);
        if free > 0 {
            let gb = free as f64 / 1_073_741_824.0;
            v.push(ck(t("ready.free"), format!("{gb:.1} GB"), if free < preflight::LOW_DISK_BYTES { 1 } else { 0 }));
        }
    }
    let has_save = g.save_path.as_deref().is_some_and(|p| !p.trim().is_empty());
    let auto = g.extra.get("auto_backup").and_then(|v| v.as_bool()) == Some(true);
    v.push(ck(t("ready.backup"), if !has_save { t("ready.backup_none") } else if auto { t("ready.on") } else { t("ready.off") }, if has_save && auto { 0 } else { 1 }));
    v
}

/// Tab-ul Settings din pagina jocului (click dreapta pe card, rotița, „Settings”)
pub fn open_settings(ui: &AppWindow, id: &str) {
    let d = ui.global::<Desk>();
    d.set_ctx_open(false);
    if !(d.get_page_open() && d.get_p_id() == id) {
        open_page(ui, id);
    }
    d.set_p_tab(2);
    gamecfg::load(ui, Some(id));
}

pub fn open_page(ui: &AppWindow, id: &str) {
    ui.global::<Desk>().set_p_tab(0);
    page_store_path(ui);
    page_store_notes(ui);
    let Some((g, lang)) = with_state(|s| {
        s.desk.page = Some(id.to_string());
        s.desk.backups.clear();
        s.game(id).cloned().map(|g| (g, s.lang.clone()))
    })
    .flatten() else {
        return;
    };
    play_sound("select");
    let d = ui.global::<Desk>();
    d.set_p_save_path(g.save_path.clone().unwrap_or_default().into());
    d.set_p_backup_label(SharedString::new());
    d.set_p_auto_backup(g.extra.get("auto_backup").and_then(|v| v.as_bool()) == Some(true));
    d.set_p_backup_busy(false);
    d.set_can_backup(g.save_path.as_deref().is_some_and(|p| !p.trim().is_empty()));
    d.set_p_notes(extra_str(&g, "notes").into());
    load_about(ui, &g, &lang);
    load_hltb(ui, &g);
    load_size(ui, &g);
    load_backups(ui, id);
    with_state(|s| update_page(ui, s));
    ui.global::<Desk>().set_page_open(true);
    ui.invoke_desk_reset_page_scroll();
}

pub fn close_page(ui: &AppWindow) {
    // Un folder de salvări scris, dar încă neconfirmat, nu se pierde
    page_store_path(ui);
    page_store_notes(ui);
    with_state(|s| s.desk.page = None);
    play_sound("back");
    ui.global::<Desk>().set_page_open(false);
}

/// Jocul paginii deschise
fn page_game() -> Option<Game> {
    with_state(|s| s.desk.page.as_deref().and_then(|id| s.game(id).cloned())).flatten()
}

/// Salvează folderul de salvări scris pe pagină (dacă s-a schimbat)
/// Notițele de pe pagina jocului: salvate la o secundă după ultima tastă (și la ieșirea de pe pagină)
fn page_notes_edited(ui: &AppWindow) {
    thread_local! {
        static TIMER: slint::Timer = slint::Timer::default();
    }
    let weak = ui.as_weak();
    TIMER.with(|t| {
        t.start(slint::TimerMode::SingleShot, Duration::from_millis(1000), move || {
            if let Some(ui) = weak.upgrade() {
                page_store_notes(&ui);
            }
        })
    });
}

fn page_store_notes(ui: &AppWindow) {
    let Some(g) = page_game() else { return };
    let notes = ui.global::<Desk>().get_p_notes().to_string();
    if extra_str(&g, "notes") != notes {
        update_game(&g.id, move |x| {
            if notes.trim().is_empty() {
                x.extra.remove("notes");
            } else {
                x.extra.insert("notes".into(), Value::String(notes.clone()));
            }
        });
    }
}

fn page_store_path(ui: &AppWindow) -> Option<(Game, String)> {
    let g = page_game()?;
    let path = ui.global::<Desk>().get_p_save_path().trim().to_string();
    if g.save_path.as_deref().unwrap_or("") != path {
        let p = Some(path.clone()).filter(|p| !p.is_empty());
        update_game(&g.id, move |x| x.save_path = p.clone());
    }
    ui.global::<Desk>().set_can_backup(!path.is_empty());
    Some((g, path))
}

/// Acțiunile din secțiunea „Backup-uri salvări” a paginii jocului
fn page_backup(ui: &AppWindow, action: &str, arg: &str) {
    match action {
        "path" => {
            page_store_path(ui);
        }
        "browse" => {
            gamecfg::pick(ui, vec!["--getexistingdirectory".into(), gamecfg::home()], vec!["--file-selection".into(), "--directory".into()], |ui, path| {
                ui.global::<Desk>().set_p_save_path(path.into());
                page_store_path(ui);
            });
        }
        "detect" => {
            let Some(g) = page_game() else { return };
            gamecfg::detect_save_for(ui, &g, None, None, None, None, |ui, p| {
                ui.global::<Desk>().set_p_save_path(p.into());
                page_store_path(ui);
            });
        }
        "auto" => {
            let Some(g) = page_game() else { return };
            let on = ui.global::<Desk>().get_p_auto_backup();
            update_game(&g.id, move |x| {
                x.extra.insert("auto_backup".into(), Value::Bool(on));
            });
        }
        "create" => {
            let Some((g, save)) = page_store_path(ui) else { return };
            let d = ui.global::<Desk>();
            if save.is_empty() || d.get_p_backup_busy() {
                return;
            }
            let label = Some(d.get_p_backup_label().trim().to_string()).filter(|l| !l.is_empty());
            d.set_p_backup_busy(true);
            let id = g.id.clone();
            gamecfg::background(
                ui,
                {
                    let id = id.clone();
                    move || nexusdeck_core::events::block_on(backup::create_game_backup(id, save, label))
                },
                move |ui, res| {
                    let d = ui.global::<Desk>();
                    d.set_p_backup_busy(false);
                    match res {
                        Ok(_) => {
                            d.set_p_backup_label(SharedString::new());
                            dtoast(ui, &t("backup_toast_created"), 1);
                        }
                        Err(e) => dtoast(ui, &gamecfg::backup_error(&e), 2),
                    }
                    load_backups(ui, &id);
                },
            );
        }
        "restore" => {
            let Some((g, save)) = page_store_path(ui) else { return };
            if save.is_empty() {
                dtoast(ui, &t("backup_err_dir_missing"), 2);
                return;
            }
            let backup_id = arg.to_string();
            gamecfg::confirm(ui, &t("backup_confirm_restore"), false, Some(t("backup_restore_btn")), move |ui| {
                let id = g.id.clone();
                gamecfg::background(
                    ui,
                    {
                        let id = id.clone();
                        move || nexusdeck_core::events::block_on(backup::restore_game_backup(id, backup_id, save))
                    },
                    move |ui, res| {
                        match res {
                            Ok(_) => dtoast(ui, &t("backup_toast_restored"), 1),
                            Err(e) => dtoast(ui, &gamecfg::backup_error(&e), 2),
                        }
                        load_backups(ui, &id);
                    },
                );
            });
        }
        "delete" => {
            let Some(g) = page_game() else { return };
            let backup_id = arg.to_string();
            gamecfg::confirm(ui, &t("backup_confirm_delete"), true, None, move |ui| {
                let id = g.id.clone();
                gamecfg::background(
                    ui,
                    {
                        let id = id.clone();
                        move || nexusdeck_core::events::block_on(backup::delete_game_backup(id, backup_id))
                    },
                    move |ui, res| {
                        match res {
                            Ok(_) => dtoast(ui, &t("backup_toast_deleted"), 1),
                            Err(e) => dtoast(ui, &gamecfg::backup_error(&e), 2),
                        }
                        load_backups(ui, &id);
                    },
                );
            });
        }
        _ => {}
    }
}

/// Folderul jocului instalat, în managerul de fișiere
fn open_folder(ui: &AppWindow) {
    let Some(Some(g)) = with_state(|s| s.desk.page.as_deref().and_then(|id| s.game(id).cloned())) else { return };
    let gog = extra_str(&g, "gog_install_path");
    let dir = if !gog.is_empty() {
        Some(PathBuf::from(gog))
    } else if g.exe_path.contains("://") {
        None
    } else {
        PathBuf::from(&g.exe_path).parent().map(PathBuf::from)
    };
    match dir.filter(|d| d.is_dir()) {
        Some(d) => {
            let _ = crate::opener().arg(d).spawn();
        }
        // Fără folder pe disc: aceeași căutare ca „Răsfoiește fișierele” (prefixul, folderul jocului)
        None => browse_files(ui, &g),
    }
}

/// open_game_folder (ctx-browse-files)
fn browse_files(ui: &AppWindow, g: &Game) {
    let (exe, prefix, title) = (g.exe_path.clone(), g.wine_prefix.clone(), g.title.clone());
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let res = nexusdeck_core::wine_tools::open_game_folder(exe, prefix, Some(title.clone()));
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak.upgrade() {
                match res {
                    Ok(()) => dtoast(&ui, &tv("toast.folder_opened", &[("title", &title)]), 1),
                    Err(e) => dtoast(&ui, &tv("toast.error_generic", &[("err", &e)]), 2),
                }
            }
        });
    });
}

// ---------------------------------------------------------------------------------------------
// Comutarea cu Big Picture, CPU / RAM
// ---------------------------------------------------------------------------------------------

pub fn enter_big_picture(ui: &AppWindow) {
    let windowed = with_state(|s| {
        s.desk.active = false;
        s.desk.windowed
    })
    .unwrap_or(true);
    ui.global::<Desk>().set_active(false);
    ui.set_fullscreen_mode(!windowed);
    rebuild_rows(ui);
    ui.invoke_focus_bp();
    play_sound("select");
}

pub fn exit_big_picture(ui: &AppWindow) {
    with_state(|s| {
        s.desk.active = true;
        s.osk = None;
        s.drawer = None;
    });
    ui.set_osk_open(false);
    ui.set_settings_open(false);
    ui.set_fullscreen_mode(false);
    ui.global::<Desk>().set_active(true);
    refresh(ui);
    ui.invoke_focus_desktop();
}

pub fn is_active() -> bool {
    with_state(|s| s.desk.active).unwrap_or(false)
}


/// Pastila „Playing” din bara de sus: jocul pornit (primul, dacă sunt mai multe) și cât rulează
pub fn update_now_playing(ui: &AppWindow) {
    let d = ui.global::<Desk>();
    let info = with_state(|s| {
        let (id, st) = s.status.iter().min_by_key(|(id, _)| s.play_since.get(*id).copied())?;
        let title = s.game(id)?.title.clone();
        let label = if st == "playing" {
            let mins = s.play_since.get(id).map(|t| t.elapsed().as_secs() / 60).unwrap_or(0);
            if mins >= 60 { format!("{}h {:02}m", mins / 60, mins % 60) } else { format!("{mins}m") }
        } else {
            t("game.status.starting")
        };
        Some((id.clone(), title, label, s.status.len()))
    })
    .flatten();
    match info {
        Some((id, title, label, n)) => {
            d.set_np_id(id.into());
            d.set_np_title(if n > 1 { format!("{title} +{}", n - 1) } else { title }.into());
            d.set_np_time(label.into());
        }
        None => d.set_np_id(SharedString::new()),
    }
}

/// get_system_stats: CPU, RAM (prin sysinfo, și pe Windows) și spațiul liber pe discul jocurilor.
/// Vederea desktop arată CPU / RAM în bara de sus, Big Picture pe toate trei în bara de jos.
pub fn update_stats(ui: &AppWindow) {
    let desk = is_active();
    if desk {
        update_now_playing(ui);
    }
    let games_dir = with_state(|s| s.games_dir.clone()).flatten();
    let m = crate::sysmon::sample(games_dir.as_deref());
    let d = ui.global::<Desk>();
    if let Some(pct) = m.cpu {
        let txt: SharedString = format!("{:.1}%", pct).into();
        d.set_cpu(txt.clone());
        ui.set_sys_cpu(format!("{}%", pct.round() as u32).into());
        ui.set_sys_cpu_frac(pct / 100.0);
    }
    if m.ram_total > 0 {
        let (used, total) = (crate::sysmon::gb(m.ram_used), crate::sysmon::gb(m.ram_total));
        d.set_ram(format!("{used} / {total}GB").into());
        ui.set_sys_ram(format!("{used} / {total} GB").into());
        ui.set_sys_ram_frac(m.ram_used as f32 / m.ram_total as f32);
    }
    match m.disk {
        Some((free, total)) if total > 0 => {
            ui.set_sys_disk(tv("bp.sys.free", &[("size", &crate::sysmon::short_size(free))]).into());
            ui.set_sys_disk_frac(1.0 - free as f32 / total as f32);
        }
        _ => ui.set_sys_disk(SharedString::new()),
    }
}

/// Versiunea aplicației (din Cargo.toml)
pub fn app_version() -> String {
    format!("v{}", env!("CARGO_PKG_VERSION"))
}

// ---------------------------------------------------------------------------------------------
// Legăturile cu interfața
// ---------------------------------------------------------------------------------------------

pub fn wire(ui: &AppWindow) {
    let d = ui.global::<Desk>();
    d.on_tx(|k| t(&k).into());
    d.on_tx1(|k, n, v| tv(&k, &[(&n, &v)]).into());
    d.set_version(app_version().into());

    macro_rules! on {
        ($setter:ident, |$ui:ident $(, $arg:ident)*| $body:expr) => {{
            let w = ui.as_weak();
            d.$setter(move |$($arg),*| {
                if let Some($ui) = w.upgrade() {
                    $body
                }
            });
        }};
    }

    on!(on_nav_to, |ui, key| {
        with_state(|s| {
            s.desk.nav = key.to_string();
            s.desk.query.clear();
            s.desk.page = None;
        });
        ui.global::<Desk>().set_query("".into());
        ui.global::<Desk>().set_page_open(false);
        play_sound("tab");
        refresh(&ui);
        ui.invoke_desk_reset_scroll();
    });
    on!(on_set_sort, |ui, i| {
        with_state(|s| s.desk.sort = (i.max(0) as usize).min(SORTS.len() - 1));
        refresh(&ui);
    });
    on!(on_filter_open, |ui| filters::opened(&ui));
    on!(on_filter_toggle, |ui, k| filters::toggle(&ui, &k));
    on!(on_quick_toggle, |ui, k| {
        with_state(|s| {
            let k = k.to_string();
            if !s.desk.quick.remove(&k) {
                s.desk.quick.insert(k);
            }
            refresh_in(&ui, s);
        });
    });
    on!(on_show_updates, |ui| {
        with_state(|s| {
            s.desk.nav = "installed".into();
            s.desk.page = None;
            s.desk.quick.clear();
            s.desk.quick.insert("updates".into());
            s.desk.query.clear();
        });
        ui.global::<Desk>().set_query("".into());
        ui.global::<Desk>().set_page_open(false);
        refresh(&ui);
        ui.invoke_desk_reset_scroll();
    });
    on!(on_pal_show, |ui| palette::open(&ui));
    on!(on_page_action, |ui, a| {
        let id = ui.global::<Desk>().get_p_id().to_string();
        with_state(|s| s.desk.ctx = Some(id));
        ctx_action(&ui, &a);
    });
    on!(on_pal_edited, |ui, q| palette::edited(&ui, &q));
    on!(on_pal_run, |ui, i| palette::run(&ui, i));
    on!(on_undo, |ui| undo_last(&ui));
    on!(on_kb_move, |ui, delta| {
        let d = ui.global::<Desk>();
        let ids: Vec<String> = with_state(|s| {
            s.desk.sections.iter().flat_map(|m| m.iter().map(|c| c.id.to_string()).collect::<Vec<_>>()).collect()
        })
        .unwrap_or_default();
        if ids.is_empty() {
            return;
        }
        let cur = d.get_kb_id().to_string();
        let next = match ids.iter().position(|x| *x == cur) {
            None => 0,
            Some(p) => (p as i64 + delta as i64).clamp(0, ids.len() as i64 - 1) as usize,
        };
        d.set_kb_id(ids[next].clone().into());
    });
    on!(on_kb_activate, |ui| {
        let id = ui.global::<Desk>().get_kb_id().to_string();
        let installed = with_state(|s| s.games.iter().find(|g| g.id == id).map(|g| g.is_installed())).flatten();
        let running = with_state(|s| s.status.get(&id).is_some_and(|st| st == "playing" || st == "starting")).unwrap_or(false);
        match installed {
            Some(true) if !running => launch(&ui, &id),
            Some(_) => open_page(&ui, &id),
            None => {}
        }
    });
    on!(on_quick_clear, |ui| {
        with_state(|s| {
            s.desk.quick.clear();
            refresh_in(&ui, s);
        });
    });
    on!(on_set_density, |ui, v| {
        let v = v.clamp(-1, 3);
        ui.global::<Desk>().set_density(v);
        cfg::save_density(&ui, v);
    });
    d.set_density(cfg::load_density());
    on!(on_filter_clear, |ui| filters::clear(&ui));
    d.set_stores_open(crate::ui_settings::load().values.get("nexusdeck_sidebar_stores").map(String::as_str) != Some("closed"));
    d.on_stores_toggled(|open| {
        let _ = crate::ui_settings::set("nexusdeck_sidebar_stores", Some(if open { "open" } else { "closed" }));
    });
    on!(on_set_grid, |ui, g| {
        with_state(|s| s.desk.grid = g);
        refresh(&ui);
    });
    on!(on_query_edited, |ui, q| {
        with_state(|s| {
            s.desk.query = q.to_string();
            s.desk.page = None;
        });
        ui.global::<Desk>().set_page_open(false);
        refresh(&ui);
        ui.invoke_desk_reset_scroll();
    });
    on!(on_open_game, |ui, id| open_page(&ui, &id));
    on!(on_play, |ui, id| launch(&ui, &id));
    on!(on_stop, |ui, id| stop_game(&ui, &id));
    on!(on_install, |ui, id| install(&ui, &id));
    on!(on_toggle_fav, |ui, id| {
        let id = id.to_string();
        let before = with_state(|s| s.games.iter().find(|g| g.id == id).cloned()).flatten();
        update_game(&id, |g| g.favorite = Some(g.favorite != Some(true)));
        play_sound("select");
        refresh(&ui);
        if let Some(b) = before.filter(|b| b.favorite == Some(true)) {
            offer_undo(&ui, &b, &tv("undo.unfavorited", &[("title", &b.title)]));
        }
    });
    on!(on_need_cover, |_ui, id| need_cover(&id));
    on!(on_page_back, |ui| close_page(&ui));
    on!(on_page_range, |ui, r| {
        with_state(|s| {
            s.desk.range = if r == 30 { 30 } else { 7 };
            update_page(&ui, s);
        });
    });
    on!(on_page_folder, |ui| open_folder(&ui));
    on!(on_about_open, |_ui| {
        let url = with_state(|s| s.desk.page.as_ref().and_then(|id| s.desk.about.get(id).cloned().flatten()).map(|i| i.url)).flatten();
        if let Some(url) = url.filter(|u| u.starts_with("http")) {
            let _ = crate::opener().arg(url).spawn();
        }
    });
    on!(on_open_protondb, |_ui, id| {
        let app = with_state(|s| s.game(&id).and_then(|g| g.steam_id())).flatten();
        if let Some(app) = app {
            if let Ok(mut c) = crate::opener().arg(format!("https://www.protondb.com/app/{app}")).spawn() {
                std::thread::spawn(move || c.wait());
            }
        }
    });
    on!(on_page_backup, |ui, a, arg| page_backup(&ui, &a, &arg));
    on!(on_page_notes_edited, |ui| page_notes_edited(&ui));
    on!(on_open_hltb, |_ui, id| {
        let url = with_state(|s| s.desk.hltb.get(id.as_str()).cloned().flatten().map(|h| h.url())).flatten();
        if let Some(url) = url {
            let _ = crate::opener().arg(url).spawn();
        }
    });
    on!(on_big_picture, |ui| enter_big_picture(&ui));
    on!(on_game_settings, |ui, id| gamecfg::open(&ui, Some(&id)));
    on!(on_gm_undo, |ui| gamecfg::undo(&ui));
    gamecfg::start_autosave(ui);
    on!(on_page_settings, |ui| {
        let id = ui.global::<Desk>().get_p_id().to_string();
        gamecfg::load(&ui, Some(&id));
    });
    on!(on_remove, |ui, id| open_remove(&ui, &id));
    on!(on_add_game, |ui, install| if install { gamecfg::wizard_open(&ui) } else { gamecfg::open(&ui, None) });
    on!(on_gm_action, |ui, a| gamecfg::action(&ui, &a));
    on!(on_gm_row_remove, |ui, kind, i| gamecfg::row_remove(&ui, &kind, i));
    on!(on_confirm_done, |ui, ok| gamecfg::confirm_done(&ui, ok));
    on!(on_context_menu, |ui, id, x, y| context_menu(&ui, &id, x, y));
    on!(on_ctx_action, |ui, action| ctx_action(&ui, &action));
    on!(on_capture_backdrop, |ui, kind| crate::backdrop::capture(&ui, &kind));
    // open_rom_folder: creează folderul sistemului dacă lipsește și îl deschide
    on!(on_open_rom_folder, |ui, id| {
        let res = nexusdeck_core::emulation::ensure_system_folder(&id).and_then(|folder| {
            crate::opener()
                .arg(&folder)
                .spawn()
                .map(|mut c| {
                    std::thread::spawn(move || c.wait());
                })
                .map_err(|e| e.to_string())
        });
        if let Err(e) = res {
            dtoast(&ui, &tv("toast.error_generic", &[("err", &e)]), 2);
        }
    });
    on!(on_modal_action, |ui, action| modal_action(&ui, &action));
    on!(on_theme_centre, |ui| themes::open(&ui));
    on!(on_about_app, |ui| open_about(&ui));
    on!(on_manage, |ui, page| match page.as_str() {
        "emulators" => emus::open(&ui),
        "runners" => runmgr::open(&ui),
        "dashboard" => dash::open(&ui),
        "config" => cfg::open(&ui),
        _ => {}
    });
    on!(on_emu_action, |ui, a| emus::action(&ui, &a));
    on!(on_ge_action, |ui, a| runmgr::ge_action(&ui, &a));
    on!(on_upd_action, |ui, a| appupdate::card_action(&ui, &a));
    on!(on_rm_action, |ui, a| runmgr::action(&ui, &a));
    on!(on_dash_action, |ui, a| dash::action(&ui, &a));
    on!(on_cfg_action, |ui, a| cfg::action(&ui, &a));
    on!(on_ei_action, |ui, a| ei_action(&ui, &a));
    on!(on_deps_action, |ui, a| deps::action(&ui, &a));
    on!(on_tux_action, |ui, a| tux::action(&ui, &a));
    on!(on_logo_click, |ui| tux::logo_click(&ui));
    on!(on_dl_action, |ui, a| match a.as_str() {
        "pause" => installs::toggle_pause(&ui),
        "cancel" => installs::cancel_active(&ui),
        other => {
            if let Some(i) = other.strip_prefix("unqueue:").and_then(|i| i.parse().ok()) {
                installs::unqueue(&ui, i);
            }
        }
    });
    on!(on_tc_action, |ui, a| themes::action(&ui, &a));
    on!(on_tc_wheel_pick, |ui, x, y| themes::wheel_pick(&ui, x, y));
    on!(on_tc_wheel_value, |ui, v| themes::wheel_value(&ui, v));
    on!(on_source_action, |ui, src| stores::source_action(&ui, &src));
    on!(on_source_ctx_action, |ui, src, act| stores::source_ctx_action(&ui, &src, &act));
    on!(on_tag_action, |ui, act, tag| stores::tag_action(&ui, &act, &tag));
    on!(on_emu_chip, |ui, id| {
        with_state(|s| s.desk.emu_sys = id.to_string());
        refresh(&ui);
    });
    on!(on_login_action, |ui, a| stores::login_action(&ui, &a));
}

// ---------------------------------------------------------------------------------------------
// Notificările (showToast): 0 info, 1 succes, 2 eroare, 3 avertisment
// ---------------------------------------------------------------------------------------------

pub fn dtoast(ui: &AppWindow, text: &str, kind: i32) {
    dtoast_for(ui, text, kind, 4000);
}

pub fn dtoast_for(ui: &AppWindow, text: &str, kind: i32, ms: u64) {
    let text = &crate::core_msgs::localize(text);
    let d = ui.global::<Desk>();
    d.set_toast(text.into());
    d.set_toast_kind(kind);
    let weak = ui.as_weak();
    let text = text.to_string();
    Timer::single_shot(Duration::from_millis(ms), move || {
        if let Some(ui) = weak.upgrade() {
            let d = ui.global::<Desk>();
            if d.get_toast() == text.as_str() {
                d.set_toast(SharedString::new());
            }
        }
    });
}

// ---------------------------------------------------------------------------------------------
// Meniul contextual al jocului (showContextMenu și acțiunile lui din main.js)
// ---------------------------------------------------------------------------------------------

fn game_by_id(id: &str) -> Option<Game> {
    with_state(|s| s.games.iter().find(|g| g.id == id).cloned()).flatten()
}

fn ctx_game() -> Option<Game> {
    with_state(|s| s.desk.ctx.clone()).flatten().and_then(|id| game_by_id(&id))
}

fn context_menu(ui: &AppWindow, id: &str, x: f32, y: f32) {
    let Some(g) = game_by_id(id) else { return };
    with_state(|s| s.desk.ctx = Some(g.id.clone()));
    let tag = source_tag(&g);
    // Scurtăturile au sens doar pentru jocurile instalate; jocurile Steam sunt deja în Steam
    let can_shortcut = if is_emulated(&g) { !g.exe_path.is_empty() } else { g.is_installed() };
    let d = ui.global::<Desk>();
    d.set_add_menu(false);
    d.set_ctx_hidden(g.hidden == Some(true));
    d.set_ctx_install_log(instlog::saved_path(&g.id).is_some());
    let has_update = with_state(|s| s.desk.updates.contains(&g.id)).unwrap_or(false);
    d.set_ctx_epic_update(has_update && g.is_installed());
    d.set_ctx_shortcut(can_shortcut);
    d.set_ctx_steam(can_shortcut && !g.id.starts_with("steam_"));
    // Jocurile emulate rulează nativ (emulatorul), fără prefix Wine
    d.set_ctx_wine(!crate::win_ui() && tag != "STEAM" && tag != "NATIVE" && g.runner_path != "native" && !is_emulated(&g));
    // Colecțiile (tag-urile) din toată biblioteca, bifate cele în care e jocul
    let mine: Vec<String> = g.tags.clone().unwrap_or_default();
    let mut all: Vec<String> = with_state(|s| s.games.iter().flat_map(|x| x.tags.iter().flatten().cloned()).collect()).unwrap_or_default();
    all.sort_by_key(|n| n.to_lowercase());
    all.dedup();
    let colls: Vec<DTag> = all
        .iter()
        .map(|n| DTag { name: n.into(), count: if mine.contains(n) { "1".into() } else { SharedString::new() } })
        .collect();
    d.set_ctx_colls(ModelRc::new(VecModel::from(colls)));
    d.set_ctx_x(x);
    d.set_ctx_y(y);
    d.set_ctx_open(true);
}

fn ctx_action(ui: &AppWindow, action: &str) {
    let d = ui.global::<Desk>();
    d.set_ctx_open(false);
    let Some(g) = ctx_game() else { return };
    match action {
        "play" => launch(ui, &g.id),
        "browse" => browse_files(ui, &g),
        "log" => open_log(ui, &g),
        "install-log" => instlog::open_saved(ui, &g),
        "prefix" => {
            d.set_prefix_path(SharedString::new());
            d.set_modal("prefix".into());
        }
        "shortcut" => make_shortcut(ui, g, false),
        "steam" => make_shortcut(ui, g, true),
        "favorite" => {
            update_game(&g.id, |x| x.favorite = Some(x.favorite != Some(true)));
            refresh(ui);
            if g.favorite == Some(true) {
                offer_undo(ui, &g, &tv("undo.unfavorited", &[("title", &g.title)]));
            }
        }
        "hide" => {
            let hide = g.hidden != Some(true);
            update_game(&g.id, move |x| x.hidden = Some(hide));
            refresh(ui);
            let key = if hide { "toast.game_hidden" } else { "toast.game_unhidden" };
            offer_undo(ui, &g, &tv(key, &[("title", &g.title)]));
        }
        "remove" => open_remove(ui, &g.id),
        "configure" => open_settings(ui, &g.id),
        "tags" => {
            d.set_tags_title(tv("modal.tags.title_for", &[("title", &g.title)]).into());
            d.set_tags_text(g.tags.clone().unwrap_or_default().join(", ").into());
            d.set_modal("tags".into());
        }
        "art" => fetch_cover(ui, g),
        a if a.starts_with("coll:") => {
            let name = a.trim_start_matches("coll:").to_string();
            let added = !g.tags.as_ref().is_some_and(|t| t.contains(&name));
            let n = name.clone();
            update_game(&g.id, move |x| {
                let tags = x.tags.get_or_insert_with(Vec::new);
                if added {
                    if !tags.contains(&n) {
                        tags.push(n.clone());
                    }
                } else {
                    tags.retain(|t| *t != n);
                }
            });
            refresh(ui);
            let key = if added { "toast.coll_added" } else { "toast.coll_removed" };
            if added {
                dtoast(ui, &tv(key, &[("title", &g.title), ("name", &name)]), 1);
            } else {
                offer_undo(ui, &g, &tv(key, &[("title", &g.title), ("name", &name)]));
            }
        }
        "epic-update" => {
            installs::start_with(ui, &g, true);
        }
        a if a.starts_with("wine:") => {
            let tool = a.trim_start_matches("wine:").to_string();
            dtoast(ui, &tv("toast.wine_tool_opening", &[("tool", &tool)]), 0);
            let (prefix, runner) = (g.wine_prefix.clone(), Some(g.runner_path.clone()).filter(|r| !r.is_empty()));
            let weak = ui.as_weak();
            std::thread::spawn(move || {
                let r = nexusdeck_core::wine_tools::run_wine_tool(tool, prefix, runner);
                if let Err(e) = r {
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = weak.upgrade() {
                            dtoast(&ui, &tv("toast.error_generic", &[("err", &e)]), 2);
                        }
                    });
                }
            });
        }
        _ => {}
    }
}

/// Imaginea pentru scurtătură (coperta / bannerul jocului), ca fetch_shortcut_image
fn shortcut_image(url: Option<&str>) -> Option<(Vec<u8>, String)> {
    let url = url.map(str::trim).filter(|u| !u.is_empty())?;
    let data = fetch(url)?;
    let ext = nexusdeck_core::shortcuts::image_ext(&data)?;
    Some((data, ext.to_string()))
}

fn make_shortcut(ui: &AppWindow, g: Game, steam: bool) {
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let result: Result<(String, i32, u64), String> = if steam {
            let cover = shortcut_image(g.cover_url.as_deref());
            let hero = g.banner_url.as_deref().filter(|b| Some(*b) != g.cover_url.as_deref()).and_then(|b| shortcut_image(Some(b)));
            match nexusdeck_core::shortcuts::add_to_steam(&g.id, &g.title, nexusdeck_core::shortcuts::SteamArtwork { cover, hero }) {
                Ok(_) => Ok((tv("shortcut.steam_added", &[("title", &g.title)]), 1, 7000)),
                Err(e) if e == "ERR_STEAM_RUNNING" => Ok((t("shortcut.steam_running"), 2, 8000)),
                Err(e) if e == "ERR_STEAM_NOT_FOUND" => Ok((t("shortcut.steam_not_found"), 2, 4000)),
                Err(e) => Err(e),
            }
        } else {
            let icon = shortcut_image(g.cover_url.as_deref()).and_then(|(data, ext)| {
                let dir = dirs::data_dir()?.join("nexusdeck").join("icons");
                let path = dir.join(format!("{}.{}", g.id, ext));
                (std::fs::create_dir_all(&dir).is_ok() && std::fs::write(&path, &data).is_ok()).then_some(path)
            });
            nexusdeck_core::shortcuts::create_desktop_shortcut(&g.id, &g.title, icon)
                .map(|_| (tv("shortcut.created", &[("title", &g.title)]), 1, 4000))
        };
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            match result {
                Ok((text, kind, ms)) => dtoast_for(&ui, &text, kind, ms),
                Err(e) => dtoast(&ui, &tv("toast.error_generic", &[("err", &e)]), 2),
            }
        });
    });
}

// ---------------------------------------------------------------------------------------------
// Ferestrele: ștergerea, jurnalul lansării, .exe în prefix
// ---------------------------------------------------------------------------------------------

/// La pornirea în vederea desktop (asistentul de dependențe, ca în aplicație)
/// Un fișier tras peste fereastră (main.rs, din evenimentele winit)
pub fn file_dropped(ui: &AppWindow, path: &std::path::Path) {
    gamecfg::add_dropped(ui, path);
}

pub fn startup(ui: &AppWindow) {
    deps::startup(ui);
    runmgr::ge_startup(ui);
    auto_covers(ui);
    // Jocurile instalate între timp din EA app / Ubisoft Connect / Battle.net
    for st in nexusdeck_core::launchers::STORES {
        stores::scan_launcher(ui, st, true);
    }
}

/// #sidebar-download-box: descărcarea în curs (sau cea Epic pusă pe pauză) și coada
fn render_downloads(d: &Desk, state: &State) {
    let active = state.installs.iter().next().map(|(id, p)| {
        let g = state.game(id);
        (g.map(|g| g.title.clone()).unwrap_or_default(), *p, g.is_some_and(installs::is_epic))
    });
    let paused = state.dl.paused.as_ref().filter(|p| p.paused);
    let (title, pct, can_pause, is_paused) = match (&active, paused) {
        (Some((t, p, epic)), _) => (t.clone(), *p, *epic, false),
        (None, Some(p)) => (p.title.clone(), p.percent, true, true),
        (None, None) => (String::new(), -100.0, false, false),
    };
    d.set_dl_title(title.into());
    d.set_dl_progress(pct / 100.0);
    d.set_dl_pct(if pct >= 0.0 { format!("{pct:.1}%") } else { String::new() }.into());
    d.set_dl_can_pause(can_pause);
    d.set_dl_paused(is_paused);
    let busy = state.dl.busy;
    let badge = if !busy.is_empty() {
        busy
    } else if active.is_some() {
        "sidebar.active"
    } else if is_paused {
        "sidebar.paused"
    } else {
        "sidebar.idle"
    };
    d.set_dl_badge(t(badge).into());
    d.set_dl_badge_on(badge != "sidebar.idle");
    let speed = match busy {
        "sidebar.pausing" => t("sidebar.pausing_status"),
        "sidebar.resuming" => t("sidebar.resuming_status"),
        "sidebar.cancelling" => t("sidebar.cancelling_status"),
        _ if active.is_some() => if state.dl.speed.is_empty() { "0.0 MiB/s".into() } else { state.dl.speed.clone() },
        _ => String::new(),
    };
    d.set_dl_speed(speed.into());
    d.set_dl_queue(strings(state.dl.queue.iter().map(|j| j.title.clone()).collect()));
}

/// #epic-install-modal: folderul, spațiul pe disc, legendary
pub fn launcher_progress(ui: &AppWindow, p: &Value) {
    stores::launcher_progress(ui, p);
}

pub fn epic_install_open(ui: &AppWindow, g: &Game) {
    let d = ui.global::<Desk>();
    let cover = with_state(|s| s.image(&g.id, false)).flatten();
    d.set_ei_has_cover(cover.is_some());
    d.set_ei_cover(cover.unwrap_or_default());
    d.set_ei_title(g.title.clone().into());
    d.set_ei_path(SharedString::new());
    d.set_ei_missing(false);
    d.set_ei_enough(true);
    d.set_ei_req(t("modal.epic_inst.checking").into());
    d.set_ei_avail(t("modal.epic_inst.checking").into());
    d.set_ei_missing_text(t("modal.epic_inst.missing_title").replace("<code>", "").replace("</code>", "").into());
    with_state(|s| s.desk.ctx = Some(g.id.clone()));
    d.set_add_menu(false);
    d.set_ctx_open(false);
    d.set_modal("epicinst".into());
    ei_check_legendary(ui);
}

/// refreshLegendaryStatus
fn ei_check_legendary(ui: &AppWindow) {
    let d = ui.global::<Desk>();
    d.set_ei_ready(false);
    let games_dir = with_state(|s| s.games_dir.clone()).flatten();
    stores::bg(ui, nexusdeck_core::epic_install::legendary_status, move |ui, st| {
        let d = ui.global::<Desk>();
        if d.get_ei_path().is_empty() {
            d.set_ei_path(games_dir.clone().unwrap_or(st.default_dir.clone()).into());
        }
        d.set_ei_missing(!st.installed);
        if st.installed {
            ei_check_space(ui);
        }
    });
}

fn fmt_space(b: u64) -> String {
    if b == 0 {
        return t("modal.epic_inst.unknown");
    }
    let gb = b as f64 / (1024.0 * 1024.0 * 1024.0);
    if gb >= 1.0 {
        format!("{gb:.2} GB")
    } else {
        format!("{:.0} MB", b as f64 / (1024.0 * 1024.0))
    }
}

/// checkEpicInstallDiskSpace
fn ei_check_space(ui: &AppWindow) {
    let d = ui.global::<Desk>();
    let Some(Some(id)) = with_state(|s| s.desk.ctx.clone()) else { return };
    let dir = d.get_ei_path().trim().to_string();
    d.set_ei_checking(true);
    d.set_ei_ready(false);
    d.set_ei_enough(true);
    d.set_ei_req(t("modal.epic_inst.checking").into());
    d.set_ei_avail(t("modal.epic_inst.checking").into());
    stores::bg(
        ui,
        move || nexusdeck_core::events::block_on(nexusdeck_core::epic_install::disk_info(id, dir)),
        |ui, res| {
            let d = ui.global::<Desk>();
            d.set_ei_checking(false);
            match res {
                Ok(info) => {
                    d.set_ei_req(fmt_space(info.required_bytes).into());
                    d.set_ei_avail(fmt_space(info.available_bytes).into());
                    d.set_ei_enough(info.has_enough_space);
                    d.set_ei_ready(info.has_enough_space);
                }
                Err(_) => {
                    d.set_ei_req(t("modal.epic_inst.unknown").into());
                    d.set_ei_avail(t("modal.epic_inst.unknown").into());
                    d.set_ei_ready(true);
                }
            }
        },
    );
}

fn ei_action(ui: &AppWindow, action: &str) {
    let d = ui.global::<Desk>();
    match action {
        "cancel" => d.set_modal(SharedString::new()),
        "recheck" => ei_check_legendary(ui),
        "path" => ei_check_space(ui),
        "browse" => {
            let start = d.get_ei_path().to_string();
            let start = if start.is_empty() { gamecfg::home() } else { start };
            gamecfg::pick(
                ui,
                vec!["--getexistingdirectory".into(), start],
                vec!["--file-selection".into(), "--directory".into()],
                |ui, path| {
                    ui.global::<Desk>().set_ei_path(path.into());
                    ei_check_space(ui);
                },
            );
        }
        "start" => {
            let dir = d.get_ei_path().trim().to_string();
            if dir.is_empty() {
                return dtoast(ui, &t("toast.select_valid_dir"), 2);
            }
            let Some(g) = with_state(|s| s.desk.ctx.clone().and_then(|id| s.game(&id).cloned())).flatten() else { return };
            d.set_modal(SharedString::new());
            installs::start_dir(ui, &g, false, Some(dir));
        }
        _ => {}
    }
}

fn open_remove(ui: &AppWindow, id: &str) {
    let Some(g) = game_by_id(id) else { return };
    with_state(|s| s.desk.ctx = Some(g.id.clone()));
    let d = ui.global::<Desk>();
    // modal.remove.confirm_html, fără etichetele HTML
    let text = tv("modal.remove.confirm_html", &[("title", &g.title)]).replace("<b>", "").replace("</b>", "");
    d.set_m_title(text.into());
    d.set_m_uninstall(false);
    d.set_modal("remove".into());
}

fn open_log(ui: &AppWindow, g: &Game) {
    let view = nexusdeck_core::launch_log::read(&g.id);
    let d = ui.global::<Desk>();
    d.set_m_title(g.title.clone().into());
    match &view {
        Some(v) => {
            let when = chrono::DateTime::from_timestamp(v.modified as i64, 0)
                .map(|t| t.with_timezone(&chrono::Local).format("%d.%m.%Y, %H:%M:%S").to_string())
                .unwrap_or_default();
            let clipped = if v.clipped { t("log.clipped") } else { String::new() };
            let meta: Vec<&str> = [when.as_str(), v.path.as_str(), clipped.as_str()].into_iter().filter(|x| !x.is_empty()).collect();
            d.set_log_meta(meta.join(" · ").into());
            d.set_log_text(if v.content.trim().is_empty() { t("log.empty") } else { v.content.clone() }.into());
        }
        None => {
            d.set_log_meta(SharedString::new());
            d.set_log_text(t("log.empty").into());
        }
    }
    d.set_log_has_file(view.is_some());
    with_state(|s| s.desk.log_path = view.map(|v| v.path));
    d.set_modal("log".into());
}

/// Copiază în clipboard prin wl-copy (Wayland) sau xclip (X11)
fn copy_text(text: &str) -> bool {
    use std::io::Write;
    let tries: [(&str, &[&str]); 2] = [("wl-copy", &[]), ("xclip", &["-selection", "clipboard"])];
    for (cmd, args) in tries {
        if let Ok(mut child) = std::process::Command::new(cmd).args(args).stdin(std::process::Stdio::piped()).spawn() {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            if child.wait().map(|s| s.success()).unwrap_or(false) {
                return true;
            }
        }
    }
    false
}

/// Alegerea unui .exe: kdialog (KDE) sau zenity
fn pick_exe() -> Option<String> {
    let home = dirs::home_dir().map(|h| h.to_string_lossy().to_string()).unwrap_or_else(|| "/".into());
    let out = std::process::Command::new("kdialog")
        .args(["--getopenfilename", &home, "*.exe *.msi *.bat|Windows (*.exe, *.msi, *.bat)"])
        .output()
        .or_else(|_| {
            std::process::Command::new("zenity").args(["--file-selection", "--file-filter=*.exe *.msi *.bat"]).output()
        })
        .ok()?;
    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !path.is_empty()).then_some(path)
}

fn modal_action(ui: &AppWindow, action: &str) {
    let d = ui.global::<Desk>();
    if action.starts_with("inst-") {
        instlog::action(ui, action);
        return;
    }
    match action {
        "remove-confirm" => {
            d.set_modal(SharedString::new());
            if let Some(g) = ctx_game() {
                remove_from_library(ui, g, d.get_m_uninstall());
            }
        }
        "tags-save" => {
            d.set_modal(SharedString::new());
            if let Some(g) = ctx_game() {
                let tags: Vec<String> = d.get_tags_text().split(',').map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();
                update_game(&g.id, move |x| x.tags = Some(tags.clone()));
                refresh(ui);
            }
        }
        a if a.starts_with("tags-preset:") => {
            let tag = &a["tags-preset:".len()..];
            let mut cur: Vec<String> = d.get_tags_text().split(',').map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();
            if !cur.iter().any(|t| t == tag) {
                cur.push(tag.to_string());
                d.set_tags_text(cur.join(", ").into());
            }
        }
        "log-copy" => {
            let text = d.get_log_text().to_string();
            if copy_text(&text) {
                dtoast(ui, &t("log.copied"), 1);
            } else {
                dtoast(ui, &tv("toast.error_generic", &[("err", "wl-copy / xclip")]), 2);
            }
        }
        "log-open" => {
            if let Some(path) = with_state(|s| s.desk.log_path.clone()).flatten() {
                let _ = crate::opener().arg(path).spawn();
            }
        }
        "prefix-browse" => {
            let weak = ui.as_weak();
            std::thread::spawn(move || {
                if let Some(path) = pick_exe() {
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = weak.upgrade() {
                            ui.global::<Desk>().set_prefix_path(path.into());
                        }
                    });
                }
            });
        }
        "prefix-run" => {
            let exe = d.get_prefix_path().trim().to_string();
            let Some(g) = ctx_game().filter(|_| !exe.is_empty()) else {
                dtoast(ui, &t("toast.prefix_invalid_exe"), 2);
                return;
            };
            match nexusdeck_core::wine_tools::run_exe_in_prefix(exe, g.wine_prefix.clone(), Some(g.runner_path.clone()).filter(|r| !r.is_empty())) {
                Ok(()) => {
                    dtoast(ui, &t("toast.prefix_launched"), 1);
                    d.set_modal(SharedString::new());
                }
                Err(e) => dtoast(ui, &tv("toast.error_generic", &[("err", &e)]), 2),
            }
        }
        _ => {}
    }
}

/// btn-confirm-remove: dezinstalarea opțională, apoi jocurile din magazine rămân ca neinstalate,
/// iar cele adăugate manual dispar din bibliotecă
fn remove_from_library(ui: &AppWindow, g: Game, uninstall_files: bool) {
    let weak = ui.as_weak();
    let finish = move |ui: &AppWindow, g: Game| {
        let tag = source_tag(&g);
        if tag != "CUSTOM" && tag != "NATIVE" {
            let steam_exe = (tag == "STEAM").then(|| format!("steam://install/{}", g.id.trim_start_matches("steam_")));
            update_game(&g.id, move |x| {
                x.extra.insert("is_installed".into(), json!(false));
                x.exe_path = steam_exe.clone().unwrap_or_default();
            });
            dtoast(ui, &tv("toast.game_moved_cloud", &[("title", &g.title)]), 0);
        } else {
            remove_game(&g.id);
            dtoast(ui, &tv("toast.game_deleted", &[("title", &g.title)]), 0);
        }
        rebuild_rows(ui);
    };
    if !uninstall_files {
        finish(ui, g);
        return;
    }
    dtoast(ui, &tv("toast.game_uninstalling_files", &[("title", &g.title)]), 0);
    std::thread::spawn(move || {
        let result = crate::uninstall_files_blocking(&g);
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            match &result {
                Ok(()) => dtoast(&ui, &tv("toast.game_files_deleted", &[("title", &g.title)]), 1),
                Err(e) => dtoast(&ui, &tv("toast.error_generic", &[("err", e)]), 2),
            }
            finish(&ui, g);
        });
    });
}

// ---------------------------------------------------------------------------------------------
// Despre NexusDeck: informațiile despre sistem (renderSystemInfo din dashboard.js)
// ---------------------------------------------------------------------------------------------

fn about_bytes(bytes: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < units.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 { format!("{v:.0} {}", units[i]) } else { format!("{v:.1} {}", units[i]) }
}

fn open_about(ui: &AppWindow) {
    let d = ui.global::<Desk>();
    d.set_modal("about".into());
    if d.get_sys_rows().row_count() > 0 {
        return;
    }
    d.set_sys_loading(true);
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let s = nexusdeck_core::dashboard::system_info();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            let row = |label: &str, value: String, sub: String| DSysRow { label: t(label).into(), value: value.into(), sub: sub.into() };
            let mut rows = vec![row("about.os", s.os.clone(), String::new())];
            if let Some(k) = s.kernel.clone().filter(|k| !k.is_empty()) {
                rows.push(row("about.kernel", k, String::new()));
            }
            if let Some(de) = s.desktop.clone().filter(|k| !k.is_empty()) {
                rows.push(row("about.desktop", de, String::new()));
            }
            let mut cpu = Vec::new();
            if let Some(c) = s.cpu_cores {
                cpu.push(tv("about.cores", &[("n", &c.to_string())]));
            }
            cpu.push(tv("about.threads", &[("n", &s.cpu_threads.to_string())]));
            if let Some(m) = s.cpu_max_mhz {
                cpu.push(format!("{:.2} GHz", m as f64 / 1000.0));
            }
            rows.push(row("about.cpu", s.cpu.clone(), cpu.join(" · ")));
            if s.gpus.is_empty() {
                rows.push(row("about.gpu", t("about.unknown"), String::new()));
            }
            for (i, g) in s.gpus.iter().enumerate() {
                let extra: Vec<String> = [g.vram_bytes.map(about_bytes), g.driver.clone()].into_iter().flatten().collect();
                let mut r = row("about.gpu", g.name.clone(), extra.join(" · "));
                if i > 0 {
                    r.label = SharedString::new();
                }
                rows.push(r);
            }
            let pct = if s.ram_total_bytes > 0 { (s.ram_used_bytes as f64 / s.ram_total_bytes as f64 * 100.0).round() as u64 } else { 0 };
            rows.push(row(
                "about.ram",
                about_bytes(s.ram_total_bytes),
                tv("about.ram_used", &[("used", &about_bytes(s.ram_used_bytes)), ("pct", &pct.to_string())]),
            ));
            let disks: Vec<DDisk> = s
                .disks
                .iter()
                .map(|disk| {
                    let used = disk.total_bytes.saturating_sub(disk.available_bytes);
                    let meta: Vec<&str> = [disk.kind.as_str(), disk.fs.as_str()].into_iter().filter(|x| !x.is_empty()).collect();
                    DDisk {
                        mount: disk.mount.clone().into(),
                        meta: meta.join(" · ").into(),
                        free: tv("about.disk_free", &[("free", &about_bytes(disk.available_bytes)), ("total", &about_bytes(disk.total_bytes))]).into(),
                        frac: if disk.total_bytes > 0 { (used as f32 / disk.total_bytes as f32).min(1.0) } else { 0.0 },
                    }
                })
                .collect();
            let d = ui.global::<Desk>();
            d.set_sys_rows(ModelRc::new(VecModel::from(rows)));
            d.set_sys_disks(ModelRc::new(VecModel::from(disks)));
            d.set_sys_loading(false);
        });
    });
}

// ---------------------------------------------------------------------------------------------
// Coperta automată (fetchCoverForGame) și actualizările Epic (checkEpicUpdates)
// ---------------------------------------------------------------------------------------------

/// Uită artwork-ul deja încărcat al unui joc (după o copertă nouă)
fn forget_art(s: &mut State, id: &str) {
    s.covers.remove(id);
    s.images.retain(|(k, _), _| k != id);
    s.requested.retain(|(k, _)| k != id && !k.starts_with(&format!("{id}#")));
    s.desk.banners.remove(id);
    s.heroes.remove(id);
}

fn fetch_cover(ui: &AppWindow, g: Game) {
    dtoast(ui, &tv("toast.searching_cover", &[("title", &g.title)]), 0);
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        // jocurile Steam: după App ID (sigur); celelalte: după titlu, doar cu un nume potrivit
        let app_id = nexusdeck_core::covers::steam_app_id_of(g.steam_app_id.as_deref(), &g.exe_path, &g.id);
        let slug = nexusdeck_core::covers::lutris_slug_of(&g.exe_path);
        let res = nexusdeck_core::events::block_on(nexusdeck_core::covers::find_cover(g.title.clone(), app_id, slug));
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            match res {
                Ok(Some(url)) => {
                    update_game(&g.id, move |x| x.cover_url = Some(url.clone()));
                    with_state(|s| forget_art(s, &g.id));
                    refresh(&ui);
                    rebuild_rows(&ui);
                    dtoast(&ui, &tv("toast.cover_found", &[("title", &g.title)]), 1);
                }
                Ok(None) => dtoast(&ui, &tv("toast.cover_not_found", &[("title", &g.title)]), 0),
                Err(e) => dtoast(&ui, &tv("toast.error_generic", &[("err", &e)]), 2),
            }
        });
    });
}

/// Căutarea automată a coperților rulează deja (una singură odată)
static AUTO_COVERS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Jocurile fără copertă (adăugate de mână, din Lutris, ROM-uri) pe care căutarea automată nu
/// le-a încercat încă; jocurile Steam își iau imaginile după App ID
fn needs_auto_cover(g: &Game) -> bool {
    cover_of(g).is_none() && g.steam_id().is_none() && g.extra.get("cover_auto").and_then(Value::as_bool) != Some(true)
}

/// Coperțile lipsă, căutate în fundal, câte un joc pe rând, fără mesaje. Un joc căutat e marcat
/// („cover_auto”), ca să nu fie căutat la fiecare pornire; după o eroare de rețea rămâne nemarcat.
/// „Find cover art” din meniul jocului caută oricând din nou.
pub fn auto_covers(ui: &AppWindow) {
    use std::sync::atomic::Ordering;
    let todo: Vec<Game> = with_state(|s| if s.demo { Vec::new() } else { s.games.iter().filter(|g| needs_auto_cover(g)).cloned().collect() })
        .unwrap_or_default();
    if todo.is_empty() || AUTO_COVERS.swap(true, Ordering::SeqCst) {
        return;
    }
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        for g in todo {
            let app_id = nexusdeck_core::covers::steam_app_id_of(g.steam_app_id.as_deref(), &g.exe_path, &g.id);
            let slug = nexusdeck_core::covers::lutris_slug_of(&g.exe_path);
            let res = nexusdeck_core::events::block_on(nexusdeck_core::covers::find_cover(g.title.clone(), app_id, slug));
            let Ok(found) = res else { continue };
            let weak = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                // între timp jocul poate să fi primit o copertă (sau șters): nu o înlocuim
                let still = with_state(|s| s.games.iter().any(|x| x.id == g.id && cover_of(x).is_none())).unwrap_or(false);
                if !still {
                    return;
                }
                let hit = found.is_some();
                update_game(&g.id, move |x| {
                    x.extra.insert("cover_auto".into(), json!(true));
                    if let Some(url) = &found {
                        x.cover_url = Some(url.clone());
                    }
                });
                if hit {
                    with_state(|s| forget_art(s, &g.id));
                    if let Some(ui) = weak.upgrade() {
                        refresh(&ui);
                        rebuild_rows(&ui);
                    }
                }
            });
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
        AUTO_COVERS.store(false, Ordering::SeqCst);
    });
}

/// La pornire: jocurile Epic instalate prin NexusDeck cu o actualizare (prin legendary)
/// runner-install-progress (Runner Manager)
pub fn runner_progress(ui: &AppWindow, payload: &Value) {
    runmgr::on_progress(ui, payload);
}

/// checkGogUpdates: versiunea instalatorului de acum față de cea instalată prin NexusDeck.
/// La primul control versiunea doar se notează (jocurile instalate înainte n-o aveau).
pub fn check_gog_updates(ui: &AppWindow) {
    let Some((candidates, demo)) = with_state(|s| {
        let c: Vec<(String, String, String, String)> = s
            .games
            .iter()
            .filter(|g| {
                g.id.starts_with("gog_") && g.is_installed() && g.extra.get("gog_heroic").and_then(Value::as_bool) != Some(true)
                    && !crate::extra_str(g, "gog_install_path").is_empty()
            })
            .map(|g| {
                let pid = Some(crate::extra_str(g, "gog_product_id")).filter(|p| !p.is_empty()).map(str::to_string).unwrap_or_else(|| g.id.trim_start_matches("gog_").to_string());
                let platform = Some(crate::extra_str(g, "gog_platform")).filter(|p| !p.is_empty()).unwrap_or("windows").to_string();
                (g.id.clone(), pid, platform, crate::extra_str(g, "gog_version").to_string())
            })
            .collect();
        (c, s.demo)
    }) else {
        return;
    };
    if candidates.is_empty() || demo {
        return;
    }
    let query: Vec<(String, String)> = candidates.iter().map(|c| (c.1.clone(), c.2.clone())).collect();
    stores::bg(
        ui,
        move || nexusdeck_core::events::block_on(nexusdeck_core::gog::installer_versions(&nexusdeck_core::http::api_client(), query)),
        move |ui, res| {
            let Ok(versions) = res else { return };
            let mut found = 0;
            let mut fresh = false;
            let mut first_seen: Vec<(String, String)> = Vec::new();
            with_state(|s| {
                for (id, pid, _, installed) in &candidates {
                    let Some(available) = versions.get(pid) else { continue };
                    if installed.is_empty() {
                        first_seen.push((id.clone(), available.clone()));
                    } else if installed != available {
                        if s.desk.updates.insert(id.clone()) {
                            fresh = true;
                        }
                        found += 1;
                    } else {
                        s.desk.updates.remove(id);
                    }
                }
            });
            if !first_seen.is_empty() {
                stores::mutate_library(move |games| {
                    for (id, v) in &first_seen {
                        if let Some(g) = games.iter_mut().find(|g| &g.id == id) {
                            g.extra.insert("gog_version".into(), json!(v));
                        }
                    }
                });
            }
            refresh(ui);
            if found > 0 && fresh {
                dtoast(ui, &tv("gog.updates_found", &[("count", &found.to_string())]), 0);
            }
        },
    );
}

/// isToolOrRuntime din aplicație (lista completă, pentru ProtonDB)
fn tool_or_runtime(title: &str) -> bool {
    let lower = title.to_lowercase();
    lower.is_empty()
        || lower.starts_with("steam game ")
        || [
            "steamworks", "source sdk", "spacewar", "steam community", "steamvr", "proton", "steam linux runtime",
            "dedicated server", "soundtrack", "bonus content", "benchmark", "editor", "redistributables", "steam client",
        ]
        .iter()
        .any(|k| lower.contains(k))
}

/// enrichSteamTitles + enrichProtonDbRatings: la 1,5 s după pornire
pub fn enrich(ui: &AppWindow) {
    if with_state(|s| s.demo).unwrap_or(true) {
        return;
    }
    enrich_steam_titles(ui);
}

fn steam_game_placeholder(title: &str) -> bool {
    title.strip_prefix("Steam Game ").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn enrich_steam_titles(ui: &AppWindow) {
    let ids: Vec<String> = with_state(|s| s.games.iter().filter(|g| steam_game_placeholder(&g.title)).map(|g| g.id.trim_start_matches("steam_").to_string()).collect()).unwrap_or_default();
    if ids.is_empty() {
        return enrich_protondb(ui);
    }
    dtoast(ui, &tv("toast.steam_fetching_titles", &[("count", &ids.len().to_string())]), 0);
    stores::bg(ui, move || nexusdeck_core::events::block_on(metadata::resolve_steam_titles(ids)), |ui, res| {
        if let Ok(map) = res {
            let map = std::sync::Arc::new(map);
            let n = stores::mutate_library(move |games| {
                let mut n = 0;
                for g in games.iter_mut().filter(|g| steam_game_placeholder(&g.title)) {
                    let Some(info) = map.get(g.id.trim_start_matches("steam_")) else { continue };
                    g.title = info.name.clone();
                    if g.cover_url.as_deref().unwrap_or("").is_empty() {
                        if let Some(c) = &info.cover_url {
                            g.cover_url = Some(c.clone());
                        }
                    }
                    n += 1;
                }
                n
            })
            .unwrap_or(0);
            if n > 0 {
                refresh(ui);
                dtoast(ui, &tv("toast.steam_updated_titles", &[("count", &n.to_string())]), 1);
            }
        }
        enrich_protondb(ui);
    });
}

fn enrich_protondb(ui: &AppWindow) {
    if cfg!(windows) {
        return;
    }
    let now = chrono::Utc::now().timestamp().max(0) as u64;
    const RECHECK: u64 = 7 * 24 * 3600;
    let req: Vec<metadata::ProtonDbRatingRequest> = with_state(|s| {
        s.games
            .iter()
            .filter(|g| {
                let tier = g.protondb_tier.as_deref().unwrap_or("");
                (tier.is_empty() || (tier == "none" && now.saturating_sub(g.protondb_updated_at.unwrap_or(0)) > RECHECK))
                    && !tool_or_runtime(&g.title)
                    && (g.id.starts_with("steam_") || matches!(crate::source_tag(g), "STEAM" | "EPIC" | "GOG" | "LUTRIS"))
            })
            .map(|g| metadata::ProtonDbRatingRequest {
                id: g.id.clone(),
                title: g.title.clone(),
                app_id: if g.id.starts_with("steam_") { Some(g.id.trim_start_matches("steam_").to_string()) } else { g.steam_app_id.clone() },
            })
            .collect()
    })
    .unwrap_or_default();
    if req.is_empty() {
        return;
    }
    stores::bg(ui, move || nexusdeck_core::events::block_on(metadata::fetch_protondb_ratings(req)), move |ui, res| {
        let Ok(map) = res else { return };
        if map.is_empty() {
            return;
        }
        let map = std::sync::Arc::new(map);
        stores::mutate_library(move |games| {
            for g in games.iter_mut() {
                let Some(info) = map.get(&g.id) else { continue };
                if let Some(a) = &info.app_id {
                    g.steam_app_id = Some(a.clone());
                }
                // Fără date: "none" (fără badge), reîncercat după 7 zile
                g.protondb_tier = Some(info.tier.clone().unwrap_or_else(|| "none".into()));
                g.protondb_updated_at = Some(now);
            }
        });
        refresh(ui);
    });
}

pub fn check_epic_updates(ui: &AppWindow) {
    let any = with_state(|s| s.games.iter().any(|g| g.id.starts_with("epic_") && g.is_installed()) && !s.demo).unwrap_or(false);
    if !any || !launch::command_exists("legendary") {
        return;
    }
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let Ok(list) = nexusdeck_core::epic_cloud::check_updates() else { return };
        let ids: HashSet<String> = list.into_iter().map(|u| format!("epic_{}", u.app_name)).collect();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            let n = ids.len();
            // La verificările periodice anunțăm doar actualizările noi
            let fresh = with_state(|s| {
                let fresh = ids.iter().any(|id| !s.desk.updates.contains(id));
                s.desk.updates.retain(|k| !k.starts_with("epic_"));
                s.desk.updates.extend(ids);
                fresh
            })
            .unwrap_or(false);
            refresh(&ui);
            if n > 0 && fresh {
                dtoast(&ui, &tv("epic.updates_found", &[("count", &n.to_string())]), 0);
            }
        });
    });
}
