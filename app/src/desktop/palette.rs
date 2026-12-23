// Paleta de comenzi (Ctrl K): caută în jocuri, în paginile aplicației și în acțiuni (Resync,
// verificarea update-urilor, mărimea cardurilor …). Nu adaugă nimic nou: e o ușă mai rapidă spre
// ce există deja în bara laterală, în meniuri și în Launcher Config.
use super::*;

#[derive(Clone)]
enum Cmd {
    Game(String),
    Nav(String),
    Manage(&'static str),
    Themes,
    BigPicture,
    AddGame(bool),
    Resync(&'static str),
    CheckUpdate,
    Grid(bool),
    Density(i32),
    ClearFilters,
}

thread_local! {
    static LAST: RefCell<Vec<Cmd>> = const { RefCell::new(Vec::new()) };
}

const MAX: usize = 9;

const STORES: [(&str, &str, &str); 10] = [
    ("steam", "STEAM", "Steam"),
    ("epic", "EPIC", "Epic Games"),
    ("gog", "GOG", "GOG"),
    ("itch", "ITCH", "itch.io"),
    ("amazon", "AMAZON", "Amazon Games"),
    ("ea", "EA", "EA app"),
    ("ubisoft", "UBISOFT", "Ubisoft Connect"),
    ("battlenet", "BATTLENET", "Battle.net"),
    ("lutris", "LUTRIS", ""),
    ("emulator", "EMULATOR", ""),
];

fn score(hay: &str, q: &str) -> Option<usize> {
    if q.is_empty() {
        return Some(1);
    }
    let h = hay.to_lowercase();
    if h.starts_with(q) {
        Some(0)
    } else if h.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(q)) {
        Some(1)
    } else if h.contains(q) {
        Some(2)
    } else {
        None
    }
}

fn entries(state: &State) -> Vec<(String, String, String, Cmd)> {
    // (tip, text, scurtătura din dreapta, comanda)
    let mut v: Vec<(String, String, String, Cmd)> = Vec::new();
    let page = t("pal.kind.page");
    let act = t("pal.kind.action");
    let set = t("pal.kind.setting");
    let win = crate::win_ui();
    v.push((page.clone(), t("lib.installed_games"), String::new(), Cmd::Nav("installed".into())));
    v.push((page.clone(), t("lib.favorite_games"), String::new(), Cmd::Nav("favorites".into())));
    v.push((page.clone(), t("lib.hidden_games"), String::new(), Cmd::Nav("hidden".into())));
    v.push((page.clone(), t("sidebar.dashboard"), String::new(), Cmd::Manage("dashboard")));
    if !win {
        v.push((page.clone(), t("sidebar.runner_manager"), String::new(), Cmd::Manage("runners")));
    }
    v.push((page.clone(), t("sidebar.emulator_manager"), String::new(), Cmd::Manage("emulators")));
    v.push((page.clone(), t("sidebar.launcher_config"), String::new(), Cmd::Manage("config")));
    v.push((page.clone(), t("top.theme_centre"), String::new(), Cmd::Themes));
    v.push((page.clone(), t("top.big_picture"), String::new(), Cmd::BigPicture));
    v.push((act.clone(), t("top.add_game"), String::new(), Cmd::AddGame(false)));
    v.push((act.clone(), t("pal.install_exe"), String::new(), Cmd::AddGame(true)));
    let has = |tag: &str| state.games.iter().any(|g| !is_tool(g) && if tag == "LUTRIS" { is_sideloaded_desk(g) } else { source_tag(g) == tag });
    for (key, tag, name) in STORES {
        let label = match key {
            "lutris" => t("sidebar.sideloaded"),
            "emulator" => t("sidebar.emulation"),
            _ => name.to_string(),
        };
        if has(tag) {
            v.push((page.clone(), label.clone(), String::new(), Cmd::Nav(key.into())));
            if key != "steam" && key != "lutris" {
                v.push((act.clone(), tv("pal.resync", &[("name", &label)]), String::new(), Cmd::Resync(key)));
            }
        }
    }
    v.push((act.clone(), t("pal.check_update"), String::new(), Cmd::CheckUpdate));
    if !state.desk.filters.on.is_empty() || !state.desk.quick.is_empty() {
        v.push((act.clone(), t("filter.clear"), String::new(), Cmd::ClearFilters));
    }
    v.push((set.clone(), t("pal.view_grid"), String::new(), Cmd::Grid(true)));
    v.push((set.clone(), t("pal.view_list"), String::new(), Cmd::Grid(false)));
    v.push((set.clone(), t("pal.cards_larger"), "Ctrl −".into(), Cmd::Density(-1)));
    v.push((set, t("pal.cards_smaller"), "Ctrl +".into(), Cmd::Density(1)));
    v
}

pub fn edited(ui: &AppWindow, q: &str) {
    let q = q.trim().to_lowercase();
    let d = ui.global::<Desk>();
    let rows = with_state(|state| {
        let mut games: Vec<(usize, String, String, Cmd)> = state
            .games
            .iter()
            .filter(|g| !is_tool(g) && g.hidden != Some(true))
            .filter_map(|g| {
                let s = score(&g.title, &q)?;
                // fără text: jocurile jucate recent, nu toată biblioteca
                if q.is_empty() && g.last_played_ms() == 0 {
                    return None;
                }
                let hint = if g.is_installed() { t("bp.opt.play") } else { t("game.btn.install") };
                Some((s, g.title.clone(), hint, Cmd::Game(g.id.clone())))
            })
            .collect();
        if q.is_empty() {
            let mut idx: Vec<(u64, usize)> = Vec::new();
            for (i, g) in games.iter().enumerate() {
                if let Cmd::Game(id) = &g.3 {
                    let lp = state.games.iter().find(|x| &x.id == id).map(|x| x.last_played_ms()).unwrap_or(0);
                    idx.push((lp, i));
                }
            }
            idx.sort_by(|a, b| b.0.cmp(&a.0));
            let keep: Vec<usize> = idx.iter().take(4).map(|x| x.1).collect();
            games = games.into_iter().enumerate().filter(|(i, _)| keep.contains(i)).map(|(_, g)| g).collect();
        }
        games.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));
        let mut other: Vec<(usize, String, String, String, Cmd)> =
            entries(state).into_iter().filter_map(|(k, l, h, c)| score(&l, &q).map(|s| (s, k, l, h, c))).collect();
        other.sort_by_key(|x| x.0);
        let gk = t("pal.kind.game");
        // Cele mai bune potriviri întâi: un joc care începe cu textul bate o pagină care doar îl conține
        let mut all: Vec<(usize, String, String, String, Cmd)> = games.into_iter().map(|(s, l, h, c)| (s, gk.clone(), l, h, c)).collect();
        all.extend(other);
        all.sort_by_key(|x| x.0);
        all.truncate(MAX);
        all
    })
    .unwrap_or_default();
    LAST.with(|l| *l.borrow_mut() = rows.iter().map(|r| r.4.clone()).collect());
    let items: Vec<DPal> = rows.into_iter().map(|(_, k, l, h, _)| DPal { kind: k.to_uppercase().into(), label: l.into(), hint: h.into() }).collect();
    d.set_pal_items(ModelRc::new(VecModel::from(items)));
    d.set_pal_sel(0);
}

pub fn open(ui: &AppWindow) {
    let d = ui.global::<Desk>();
    d.set_pal_query("".into());
    edited(ui, "");
    d.set_pal_open(true);
}

pub fn run(ui: &AppWindow, i: i32) {
    let Some(cmd) = LAST.with(|l| l.borrow().get(i.max(0) as usize).cloned()) else { return };
    let d = ui.global::<Desk>();
    d.set_pal_open(false);
    match cmd {
        Cmd::Game(id) => open_page(ui, &id),
        Cmd::Nav(key) => d.invoke_nav_to(key.into()),
        Cmd::Manage(p) => d.invoke_manage(p.into()),
        Cmd::Themes => d.invoke_theme_centre(),
        Cmd::BigPicture => d.invoke_big_picture(),
        Cmd::AddGame(b) => d.invoke_add_game(b),
        Cmd::Resync(src) => stores::source_ctx_action(ui, src, "resync"),
        Cmd::CheckUpdate => appupdate::check(ui, appupdate::Origin::Quick),
        Cmd::Grid(g) => d.invoke_set_grid(g),
        Cmd::Density(delta) => d.invoke_set_density(d.get_density() + delta),
        Cmd::ClearFilters => {
            d.invoke_filter_clear();
            d.invoke_quick_clear();
        }
    }
}
