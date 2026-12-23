// Filtrele bibliotecii (vederea desktop): tip (Windows / Linux nativ / emulat / Steam), nota
// ProtonDB, gen și activitate. În același grup opțiunile se adună (oricare), între grupuri
// trebuie îndeplinite toate. Genurile vin din „Despre” (Steam / PCGamingWiki): ce e deja în cache
// se citește de pe disc, iar la prima deschidere a filtrelor restul se completează în fundal, câte
// un joc pe secundă (Steam limitează cererile).
use super::*;

const DAY_MS: u64 = 86_400_000;
const MAX_GENRES: usize = 10;

#[derive(Default)]
pub struct Filters {
    /// Opțiunile bifate: „type:windows”, „pdb:gold”, „genre:Action”, „act:never”
    pub on: HashSet<String>,
    /// Genurile pe ID (din cache sau din completarea în fundal)
    genres: HashMap<String, Vec<String>>,
    /// Cache-ul de pe disc a fost citit; completarea în fundal a pornit
    loaded: bool,
    filling: bool,
}

fn kind(g: &Game) -> &'static str {
    if is_emulated(g) {
        "emulated"
    } else if source_tag(g) == "STEAM" {
        "steam"
    } else if g.runner_path == "native" || source_tag(g) == "NATIVE" || extra_str(g, "gog_platform") == "linux" {
        "native"
    } else {
        "windows"
    }
}

pub(super) fn is_native(g: &Game) -> bool {
    kind(g) == "native"
}

fn pdb(g: &Game) -> &'static str {
    match g.protondb_tier.as_deref().unwrap_or("").to_lowercase().as_str() {
        "native" => "native",
        "platinum" => "platinum",
        "gold" => "gold",
        "silver" => "silver",
        "bronze" => "bronze",
        "borked" => "borked",
        _ => "unknown",
    }
}

fn activity(g: &Game, now: u64) -> Vec<&'static str> {
    let lp = g.last_played_ms();
    let mut v = Vec::new();
    if lp == 0 && g.playtime_minutes.unwrap_or(0) == 0 {
        v.push("never");
    }
    if lp > 0 && now.saturating_sub(lp) <= 30 * DAY_MS {
        v.push("recent");
    }
    if lp > 0 && now.saturating_sub(lp) > 90 * DAY_MS {
        v.push("stale");
    }
    v
}

impl Filters {
    fn genres_of(&self, g: &Game) -> Vec<String> {
        let mut v: Vec<String> = g.genre.as_deref().unwrap_or("").split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        for x in self.genres.get(&g.id).into_iter().flatten() {
            if !v.iter().any(|y| y.eq_ignore_ascii_case(x)) {
                v.push(x.clone());
            }
        }
        v
    }

    /// Valorile jocului pentru fiecare grup („type:…”, „pdb:…” …)
    fn keys(&self, g: &Game, now: u64) -> Vec<String> {
        let mut k = vec![format!("type:{}", kind(g)), format!("pdb:{}", pdb(g))];
        k.extend(self.genres_of(g).into_iter().map(|x| format!("genre:{x}")));
        k.extend(activity(g, now).into_iter().map(|a| format!("act:{a}")));
        k
    }

    pub fn matches(&self, g: &Game, now: u64) -> bool {
        if self.on.is_empty() {
            return true;
        }
        let keys = self.keys(g, now);
        ["type:", "pdb:", "genre:", "act:"].iter().all(|grp| {
            let chosen: Vec<&String> = self.on.iter().filter(|k| k.starts_with(grp)).collect();
            chosen.is_empty() || chosen.iter().any(|c| keys.contains(c))
        })
    }
}

fn item(key: String, label: String, count: usize, on: &HashSet<String>) -> DFilterItem {
    DFilterItem { on: on.contains(&key), key: key.into(), label: label.into(), count: count as i32 }
}

/// Grupurile din fereastra de filtre, cu numărul de jocuri din lista de bază (navigarea / căutarea curentă)
pub fn render(d: &Desk, state: &State, base: &[usize]) {
    let f = &state.desk.filters;
    let now = now_ms();
    let gs = &state.games;
    let count = |key: &str| base.iter().filter(|&&i| f.keys(&gs[i], now).iter().any(|k| k == key)).count();
    let mk = |prefix: &str, opts: &[(&str, String)]| -> Vec<DFilterItem> {
        opts.iter()
            .map(|(v, label)| {
                let key = format!("{prefix}:{v}");
                let n = count(&key);
                (n, item(key, label.clone(), n, &f.on))
            })
            // Opțiunile fără niciun joc nu apar, decât dacă sunt deja bifate
            .filter(|(n, it)| *n > 0 || it.on)
            .map(|(_, it)| it)
            .collect()
    };
    let win = crate::win_ui();
    let mut types = vec![("windows", t(if win { "filter.type.pc" } else { "filter.type.windows" }))];
    if !win {
        types.push(("native", t("runner.linux_native")));
    }
    types.push(("steam", "Steam".to_string()));
    types.push(("emulated", t("sidebar.emulation")));
    let types = mk("type", &types);
    let acts = mk("act", &[("recent", t("filter.act.recent")), ("stale", t("filter.act.stale")), ("never", t("game.never_played"))]);
    let pdbs = if win {
        Vec::new()
    } else {
        mk(
            "pdb",
            &[
                ("native", "Native".into()),
                ("platinum", "Platinum".into()),
                ("gold", "Gold".into()),
                ("silver", "Silver".into()),
                ("bronze", "Bronze".into()),
                ("borked", "Borked".into()),
                ("unknown", t("filter.pdb.unknown")),
            ],
        )
    };
    // Genurile cele mai des întâlnite în lista curentă (plus cele bifate)
    let mut genre_counts: Vec<(String, usize)> = Vec::new();
    for &i in base {
        for gname in f.genres_of(&gs[i]) {
            match genre_counts.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(&gname)) {
                Some(e) => e.1 += 1,
                None => genre_counts.push((gname, 1)),
            }
        }
    }
    genre_counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
    let mut genres: Vec<DFilterItem> = genre_counts.iter().take(MAX_GENRES).map(|(n, c)| item(format!("genre:{n}"), n.clone(), *c, &f.on)).collect();
    for k in f.on.iter().filter(|k| k.starts_with("genre:")) {
        if !genres.iter().any(|g| g.key.as_str() == k) {
            genres.push(item(k.clone(), k.trim_start_matches("genre:").to_string(), 0, &f.on));
        }
    }
    let group = |title: String, items: Vec<DFilterItem>| DFilterGroup { title: title.into(), items: ModelRc::new(VecModel::from(items)) };
    let mut left = vec![group(t("filter.group.type"), types), group(t("filter.group.activity"), acts)];
    let mut right = Vec::new();
    if !pdbs.is_empty() {
        right.push(group("ProtonDB".into(), pdbs));
    }
    let genre_title = if f.filling { t("filter.group.genre_loading") } else { t("filter.group.genre") };
    if genres.is_empty() {
        left.push(group(genre_title, Vec::new()));
    } else if right.is_empty() {
        left.push(group(genre_title, genres));
    } else {
        right.push(group(genre_title, genres));
    }
    d.set_filter_left(ModelRc::new(VecModel::from(left)));
    d.set_filter_right(ModelRc::new(VecModel::from(right)));
    d.set_filter_active(f.on.len() as i32);
}

/// Genurile din cache-ul „Despre” de pe disc
fn cached_genres(id: &str, lang: &str) -> Option<Vec<String>> {
    let raw = std::fs::read_to_string(info_cache(id, lang)).ok()?;
    let v: Value = serde_json::from_str(&raw).ok()?;
    Some(v["info"]["genres"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default())
}

/// La deschiderea filtrelor: cache-ul de pe disc, apoi (o singură dată) completarea în fundal
pub fn opened(ui: &AppWindow) {
    let todo = with_state(|s| {
        if s.desk.filters.loaded {
            return Vec::new();
        }
        s.desk.filters.loaded = true;
        let lang = s.lang.clone();
        let mut todo = Vec::new();
        for g in s.games.iter().filter(|g| !is_tool(g) && !is_emulated(g)) {
            match cached_genres(&g.id, &lang) {
                Some(v) => {
                    s.desk.filters.genres.insert(g.id.clone(), v);
                }
                None => todo.push((g.id.clone(), g.steam_id(), g.title.clone())),
            }
        }
        s.desk.filters.filling = !todo.is_empty();
        todo.into_iter().map(|t| (t, lang.clone())).collect::<Vec<_>>()
    })
    .unwrap_or_default();
    refresh(ui);
    if todo.is_empty() {
        return;
    }
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        for ((id, app_id, title), lang) in todo {
            let path = info_cache(&id, &lang);
            let res = nexusdeck_core::events::block_on(metadata::get_game_info(app_id, title, lang));
            let Ok(info) = res else { continue };
            let _ = std::fs::create_dir_all(path.parent().unwrap_or(&path));
            let _ = std::fs::write(&path, json!({ "t": now_ms(), "info": info }).to_string());
            let genres = info.map(|i| i.genres).unwrap_or_default();
            let w = weak.clone();
            let alive = slint::invoke_from_event_loop(move || {
                with_state(|s| s.desk.filters.genres.insert(id, genres));
                if let Some(ui) = w.upgrade() {
                    refresh(&ui);
                }
            });
            if alive.is_err() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        let _ = slint::invoke_from_event_loop(move || {
            with_state(|s| s.desk.filters.filling = false);
            if let Some(ui) = weak.upgrade() {
                refresh(&ui);
            }
        });
    });
}

pub fn toggle(ui: &AppWindow, key: &str) {
    with_state(|s| {
        let on = &mut s.desk.filters.on;
        if !on.remove(key) {
            on.insert(key.to_string());
        }
    });
    refresh(ui);
}

pub fn clear(ui: &AppWindow) {
    with_state(|s| s.desk.filters.on.clear());
    refresh(ui);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(id: &str, source: &str, runner: &str, tier: Option<&str>, last: u64) -> Game {
        let mut g: Game = serde_json::from_value(json!({
            "id": id, "title": id, "exe_path": "/x.exe", "runner_path": runner,
            "use_gamemode": false, "use_mangohud": false
        }))
        .unwrap();
        g.source = Some(source.into());
        g.protondb_tier = tier.map(str::to_string);
        if last > 0 {
            g.extra.insert("last_played".into(), json!(last));
        }
        g
    }

    #[test]
    fn groups_and_or() {
        let now = 1000 * DAY_MS;
        let a = game("steam_1", "steam", "steam", Some("gold"), now - DAY_MS);
        let b = game("epic_1", "epic", "/r/proton", Some("borked"), now - 200 * DAY_MS);
        let mut f = Filters::default();
        assert!(f.matches(&a, now) && f.matches(&b, now));
        f.on.insert("pdb:gold".into());
        f.on.insert("pdb:borked".into());
        // același grup: oricare
        assert!(f.matches(&a, now) && f.matches(&b, now));
        f.on.insert("act:stale".into());
        // grupuri diferite: toate
        assert!(!f.matches(&a, now) && f.matches(&b, now));
        f.on.insert("type:steam".into());
        assert!(!f.matches(&b, now));
    }

    #[test]
    fn genres_from_field_and_cache() {
        let mut f = Filters::default();
        let mut g = game("gog_1", "gog", "", None, 0);
        g.genre = Some("RPG, Strategy".into());
        f.genres.insert("gog_1".into(), vec!["rpg".into(), "Indie".into()]);
        assert_eq!(f.genres_of(&g), vec!["RPG", "Strategy", "Indie"]);
        f.on.insert("genre:Indie".into());
        assert!(f.matches(&g, 0));
        assert_eq!(activity(&g, 0), vec!["never"]);
    }
}
