// Dashboard (#dashboard-modal, src/dashboard.js): statisticile de joc (plăcuțele, graficul pe
// zile, cele mai jucate, luna aceasta, recente, biblioteca) și spațiul pe disc cu curățenia
// (prefixe, runneri, shader cache, compatdata Steam).

use super::*;
use nexusdeck_core::dashboard::{self, CleanupItem, DiskGameRequest, DiskReport};

#[derive(Default)]
pub struct DashUi {
    report: Option<DiskReport>,
    scanning: bool,
}


/// fmtBytes din dashboard.js
fn fmt_bytes(bytes: u64) -> String {
    if bytes == 0 {
        return "0 B".into();
    }
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < units.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if v >= 100.0 || i == 0 {
        format!("{v:.0} {}", units[i])
    } else {
        format!("{v:.1} {}", units[i])
    }
}

/// fmtDuration
fn fmt_duration(seconds: f64) -> String {
    let m = (seconds / 60.0).round() as u64;
    // câteva secunde jucate: „<1 min”, nu „0 min” (graficul are totuși o bară)
    if m == 0 && seconds > 0.0 {
        return tv("dash.minutes", &[("n", "<1")]);
    }
    if m < 60 {
        return tv("dash.minutes", &[("n", &m.to_string())]);
    }
    let (h, rest) = (m / 60, m % 60);
    if rest > 0 {
        tv("dash.hours_minutes", &[("h", &h.to_string()), ("m", &rest.to_string())])
    } else {
        tv("dash.hours", &[("h", &h.to_string())])
    }
}

fn source_of(g: &Game) -> &'static str {
    let id = g.id.as_str();
    if id.starts_with("steam_") {
        "steam"
    } else if id.starts_with("epic_") {
        "epic"
    } else if id.starts_with("gog_") {
        "gog"
    } else if is_emulated(g) {
        "emulator"
    } else if g.source.as_deref() == Some("lutris") {
        "lutris"
    } else {
        "custom"
    }
}

fn source_label(s: &str) -> String {
    match s {
        "steam" => "Steam".into(),
        "epic" => "Epic Games".into(),
        "gog" => "GOG".into(),
        "itch" => "itch.io".into(),
        "amazon" => "Amazon".into(),
        "ea" => "EA app".into(),
        "ubisoft" => "Ubisoft Connect".into(),
        "battlenet" => "Battle.net".into(),
        "lutris" => "Lutris".into(),
        other => t(&format!("dash.source_{other}")),
    }
}

/// Rânduri de etichete (flex-wrap): lățimea estimată a fiecăreia
pub fn wrap_chips(items: Vec<String>, max_w: f32) -> Vec<DTextRow> {
    let mut rows: Vec<Vec<SharedString>> = vec![Vec::new()];
    let mut used = 0.0;
    for it in items {
        let w = it.chars().count() as f32 * 6.0 + 18.0;
        if used + w > max_w && !rows.last().is_some_and(Vec::is_empty) {
            rows.push(Vec::new());
            used = 0.0;
        }
        used += w + 8.0;
        rows.last_mut().unwrap().push(it.into());
    }
    rows.into_iter().map(|r| DTextRow { items: ModelRc::new(VecModel::from(r)) }).collect()
}

pub fn open(ui: &AppWindow) {
    let d = ui.global::<Desk>();
    d.set_add_menu(false);
    d.set_ctx_open(false);
    d.set_modal("dash".into());
    let tab = d.get_dash_tab();
    switch_tab(ui, if tab.is_empty() { "stats" } else { tab.as_str() });
}

fn switch_tab(ui: &AppWindow, tab: &str) {
    let d = ui.global::<Desk>();
    d.set_dash_tab(tab.into());
    if tab == "stats" {
        render_stats(ui);
    } else {
        let (has, busy) = with_state(|s| (s.desk.dash.report.is_some(), s.desk.dash.scanning)).unwrap_or((false, false));
        render_storage(ui);
        if !has && !busy {
            scan(ui);
        }
    }
}

pub fn action(ui: &AppWindow, action: &str) {
    let (verb, arg) = action.split_once(':').unwrap_or((action, ""));
    match verb {
        "tab" => switch_tab(ui, arg),
        "range" => {
            with_state(|s| s.desk.range = if arg == "30" { 30 } else { 7 });
            render_stats(ui);
        }
        "scan" => scan(ui),
        "delete" => {
            // delete:<kind>:<cale>
            let (kind, path) = arg.split_once(':').unwrap_or(("prefix", arg));
            delete(ui, kind.to_string(), path.to_string());
        }
        "close" => ui.global::<Desk>().set_modal(SharedString::new()),
        _ => {}
    }
}

// ---------------------------------------------------------------------------------------------
// Statisticile
// ---------------------------------------------------------------------------------------------

pub fn render_stats(ui: &AppWindow) {
    let d = ui.global::<Desk>();
    let Some((games, range, lang)) = with_state(|s| (s.games.clone(), s.desk.range, s.lang.clone())) else { return };

    let mut session_count = 0u64;
    let mut session_total = 0u64;
    let mut all: Vec<(u64, u64)> = Vec::new();
    for g in &games {
        for (start, dur) in sessions(g) {
            if dur == 0 {
                continue;
            }
            session_count += 1;
            session_total += dur;
            all.push((start, dur));
        }
    }
    let sum_days = |n| day_buckets(&all, n).iter().map(|d| d.1).sum::<u64>();
    let all_time: u64 = games.iter().map(|g| g.playtime_minutes.unwrap_or(0) as u64).sum();

    let stats = vec![
        DStat { label: t("dash.this_week").to_uppercase().into(), value: fmt_duration(sum_days(7) as f64).into(), sub: "".into(), range: 7 },
        DStat { label: t("dash.this_month").to_uppercase().into(), value: fmt_duration(sum_days(30) as f64).into(), sub: "".into(), range: 30 },
        DStat { label: t("dash.all_time").to_uppercase().into(), value: fmt_duration(all_time as f64 * 60.0).into(), sub: "".into(), range: 0 },
        DStat {
            label: t("dash.sessions").to_uppercase().into(),
            value: session_count.to_string().into(),
            sub: if session_count > 0 { tv("dash.avg_session", &[("d", &fmt_duration(session_total as f64 / session_count as f64))]).into() } else { "".into() },
            range: 0,
        },
    ];
    d.set_dash_any_sub(stats.iter().any(|s| !s.sub.is_empty()));
    d.set_dash_stats(ModelRc::new(VecModel::from(stats)));
    d.set_dash_range(range as i32);

    // Graficul
    let days = day_buckets(&all, range as usize);
    let max = days.iter().map(|d| d.1).max().unwrap_or(0).max(1) as f32;
    let n = days.len();
    let every = if n > 10 { 5 } else { 1 };
    let bars: Vec<DBar> = days
        .iter()
        .enumerate()
        .map(|(i, (ts, sec))| DBar {
            label: if (n - 1 - i) % every == 0 { short_date(*ts, &lang).into() } else { "".into() },
            frac: *sec as f32 / max,
            today: i == n - 1,
            tip: format!("{}: {}", short_date(*ts, &lang), if *sec > 0 { fmt_dur(*sec) } else { "—".into() }).into(),
            secs: *sec as i32,
            value: if *sec > 0 { fmt_dur(*sec).into() } else { SharedString::new() },
        })
        .collect();
    d.set_dash_bars(ModelRc::new(VecModel::from(bars)));
    d.set_dash_chart_title(t(if range == 30 { "dash.this_month" } else { "dash.this_week" }).into());

    // Cele mai jucate
    let mut top: Vec<&Game> = games.iter().filter(|g| g.playtime_minutes.unwrap_or(0) > 0).collect();
    top.sort_by_key(|g| std::cmp::Reverse(g.playtime_minutes.unwrap_or(0)));
    top.truncate(8);
    let top_max = top.first().map(|g| g.playtime_minutes.unwrap_or(1)).unwrap_or(1).max(1) as f32;
    let top: Vec<DTop> = top
        .iter()
        .map(|g| DTop {
            title: g.title.clone().into(),
            value: fmt_duration(g.playtime_minutes.unwrap_or(0) as f64 * 60.0).into(),
            frac: g.playtime_minutes.unwrap_or(0) as f32 / top_max,
        })
        .collect();
    d.set_dash_top(ModelRc::new(VecModel::from(top)));

    // Top 5 în perioada aleasă, ca grafic circular (aceeași fereastră ca bara de zile: de la
    // începutul primei zile din grafic)
    let cutoff = today_start() - (range as i64 - 1) * 86_400;
    let mut per_game: HashMap<String, u64> = HashMap::new();
    for g in &games {
        for (start, dur) in sessions(g) {
            if dur > 0 && start as i64 >= cutoff {
                *per_game.entry(g.id.clone()).or_default() += dur;
            }
        }
    }
    let period_total: u64 = per_game.values().sum();
    let mut ranked: Vec<(String, u64)> = per_game.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut parts: Vec<(String, u64, i32)> = ranked
        .iter()
        .take(5)
        .enumerate()
        .map(|(i, (id, sec))| {
            let title = games.iter().find(|g| &g.id == id).map(|g| g.title.clone()).unwrap_or_default();
            (title, *sec, i as i32)
        })
        .collect();
    let rest: u64 = ranked.iter().skip(5).map(|r| r.1).sum();
    if rest > 0 {
        parts.push((t("dash.other"), rest, 5));
    }
    let paths = pie_paths(&parts.iter().map(|p| p.1).collect::<Vec<_>>());
    let pie: Vec<DSlice> = parts
        .into_iter()
        .zip(paths)
        .map(|((title, sec, idx), path)| DSlice {
            title: title.into(),
            value: fmt_duration(sec as f64).into(),
            pct: format!("{}%", ((sec as f64 * 100.0 / period_total.max(1) as f64).round() as u64).max(1)).into(),
            path: path.into(),
            idx,
        })
        .collect();
    let range_name = t(if range == 30 { "dash.this_month" } else { "dash.this_week" }).to_lowercase();
    d.set_dash_pie_title(tv("dash.top_range", &[("range", &range_name)]).into());
    d.set_dash_pie_total(fmt_hours(period_total).into());
    d.set_dash_pie_empty(tv("dash.no_sessions_range", &[("range", &range_name)]).into());
    d.set_dash_pie(ModelRc::new(VecModel::from(pie)));

    // Biblioteca
    let mut by_source: Vec<(&str, usize)> = Vec::new();
    for g in &games {
        let s = source_of(g);
        match by_source.iter_mut().find(|x| x.0 == s) {
            Some(x) => x.1 += 1,
            None => by_source.push((s, 1)),
        }
    }
    by_source.sort_by_key(|x| std::cmp::Reverse(x.1));
    let mut chips = vec![
        tv("dash.total_games", &[("n", &games.len().to_string())]),
        tv("dash.installed_games", &[("n", &games.iter().filter(|g| g.is_installed()).count().to_string())]),
        tv("dash.favorite_games", &[("n", &games.iter().filter(|g| g.favorite.unwrap_or(false)).count().to_string())]),
    ];
    chips.extend(by_source.iter().map(|(s, n)| format!("{}: {n}", source_label(s))));
    d.set_dash_chips(ModelRc::new(VecModel::from(wrap_chips(chips, 700.0))));
}

/// Feliile unui grafic inelar (viewbox 0..100, centru 50,50), ca SVG path: arc exterior, linie
/// spre interior, arc interior înapoi. O singură felie = inel întreg (două semicercuri).
fn pie_paths(values: &[u64]) -> Vec<String> {
    const R: f64 = 49.0;
    const RI: f64 = 31.0;
    let total: u64 = values.iter().sum();
    if total == 0 {
        return values.iter().map(|_| String::new()).collect();
    }
    let pt = |r: f64, a: f64| (50.0 + r * a.sin(), 50.0 - r * a.cos());
    let nonzero = values.iter().filter(|v| **v > 0).count();
    // un mic spațiu între felii
    let gap = if nonzero > 1 { 0.03 } else { 0.0 };
    let mut angle = 0.0f64;
    values
        .iter()
        .map(|&v| {
            let sweep = v as f64 / total as f64 * std::f64::consts::TAU;
            let (a0, a1) = (angle + gap / 2.0, angle + sweep - gap / 2.0);
            angle += sweep;
            if v == 0 || a1 <= a0 {
                return String::new();
            }
            if nonzero == 1 {
                return format!(
                    "M 50 {o0:.3} A {R} {R} 0 1 1 50 {o1:.3} A {R} {R} 0 1 1 50 {o0:.3} Z M 50 {i0:.3} A {RI} {RI} 0 1 0 50 {i1:.3} A {RI} {RI} 0 1 0 50 {i0:.3} Z",
                    o0 = 50.0 - R, o1 = 50.0 + R, i0 = 50.0 - RI, i1 = 50.0 + RI
                );
            }
            let large = if a1 - a0 > std::f64::consts::PI { 1 } else { 0 };
            let (x0, y0) = pt(R, a0);
            let (x1, y1) = pt(R, a1);
            let (x2, y2) = pt(RI, a1);
            let (x3, y3) = pt(RI, a0);
            format!("M {x0:.3} {y0:.3} A {R} {R} 0 {large} 1 {x1:.3} {y1:.3} L {x2:.3} {y2:.3} A {RI} {RI} 0 {large} 0 {x3:.3} {y3:.3} Z")
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Spațiul pe disc
// ---------------------------------------------------------------------------------------------

const GENERIC_EXE_DIRS: [&str; 16] =
    ["bin", "bin32", "bin64", "binaries", "win32", "win64", "x64", "x86", "x86_64", "amd64", "retail", "shipping", "release", "exe", "system", "program"];

/// gameRootFromExe
fn game_root_from_exe(exe: &str) -> Option<String> {
    let sep = if exe.contains('\\') && !exe.contains('/') { "\\" } else { "/" };
    let mut parts: Vec<&str> = exe.split(['/', '\\']).collect();
    parts.pop();
    while parts.len() > 2 && GENERIC_EXE_DIRS.contains(&parts[parts.len() - 1].to_lowercase().as_str()) {
        parts.pop();
    }
    let dir = parts.join(sep);
    let low = dir.to_lowercase();
    if low.ends_with("/drive_c") || low.ends_with("\\drive_c") || low.ends_with("program files") || low.ends_with("program files (x86)") {
        return None;
    }
    (!dir.is_empty()).then_some(dir)
}

/// installDirFor
pub(super) fn install_dir_for(g: &Game) -> Option<String> {
    if g.id.starts_with("gog_") {
        return Some(extra_str(g, "gog_install_path").to_string()).filter(|s| !s.is_empty());
    }
    // Epic: folderul din installed.json al legendary are prioritate; exe-ul e doar rezerva
    if g.id.starts_with("steam_") {
        return None;
    }
    let exe = g.exe_path.as_str();
    let abs = exe.starts_with('/') || exe.starts_with('\\') || exe.get(1..3).is_some_and(|x| x == ":\\" || x == ":/");
    if exe.is_empty() || exe.contains("://") || !abs {
        return None;
    }
    game_root_from_exe(exe)
}

fn scan(ui: &AppWindow) {
    let Some(Some((reqs, prefix))) = with_state(|s| {
        if s.desk.dash.scanning {
            return None;
        }
        s.desk.dash.scanning = true;
        let mut reqs: Vec<DiskGameRequest> = s
            .games
            .iter()
            .filter(|g| source_of(g) != "emulator")
            .map(|g| DiskGameRequest {
                id: g.id.clone(),
                title: if g.title.is_empty() { g.id.clone() } else { g.title.clone() },
                install_dir: install_dir_for(g),
                wine_prefix: g.wine_prefix.clone().filter(|p| !p.is_empty()),
                runner_path: Some(g.runner_path.clone()).filter(|p| !p.is_empty()),
            })
            .collect();
        let def = crate::ui_settings::load().get("nexus_default_runner").unwrap_or("").to_string();
        if !def.is_empty() {
            reqs.push(DiskGameRequest { id: "__default_runner".into(), title: String::new(), install_dir: None, wine_prefix: None, runner_path: Some(def) });
        }
        Some((reqs, s.prefix_dir.clone()))
    }) else {
        return;
    };
    render_storage(ui);
    stores::bg(ui, move || dashboard::disk_report(reqs, prefix), |ui, report| {
        with_state(|s| {
            s.desk.dash.scanning = false;
            s.desk.dash.report = Some(report);
        });
        render_storage(ui);
    });
}

fn norm(p: &str) -> String {
    p.trim_end_matches(['/', '\\']).to_string()
}

fn inside(child: &str, parent: &str) -> bool {
    child == parent || child.starts_with(&format!("{parent}/")) || child.starts_with(&format!("{parent}\\"))
}

fn render_storage(ui: &AppWindow) {
    let d = ui.global::<Desk>();
    let Some((report, scanning)) = with_state(|s| (s.desk.dash.report.clone(), s.desk.dash.scanning)) else { return };
    d.set_dash_scanning(scanning);
    let Some(r) = report else {
        d.set_dash_has_report(false);
        d.set_dash_storage_msg(t(if scanning { "dash.scanning_long" } else { "dash.scan_hint" }).into());
        return;
    };
    d.set_dash_has_report(true);

    // Totaluri fără dubluri (aceeași logică ca renderStorage din aplicație)
    let mut dirs: Vec<(String, u64)> = Vec::new();
    for g in &r.games {
        if let Some(dir) = &g.install_dir {
            let n = norm(dir);
            match dirs.iter_mut().find(|x| x.0 == n) {
                Some(x) => x.1 = g.game_bytes,
                None => dirs.push((n, g.game_bytes)),
            }
        }
    }
    let top_dirs: Vec<&(String, u64)> = dirs.iter().filter(|(d0, _)| !dirs.iter().any(|(o, _)| o != d0 && inside(d0, o))).collect();
    let games_total: u64 = top_dirs.iter().map(|x| x.1).sum();
    let mut prefixes: Vec<(String, u64)> = Vec::new();
    for g in &r.games {
        if let Some(p) = &g.prefix {
            let n = norm(p);
            let gross = if g.prefix_total_bytes > 0 { g.prefix_total_bytes } else { g.prefix_bytes };
            match prefixes.iter_mut().find(|x| x.0 == n) {
                Some(x) => x.1 = gross,
                None => prefixes.push((n, gross)),
            }
        }
    }
    let prefix_net: HashMap<String, u64> = prefixes
        .iter()
        .map(|(pfx, gross)| {
            let inner: u64 = top_dirs.iter().filter(|(d0, _)| inside(d0, pfx)).map(|x| x.1).sum();
            (pfx.clone(), gross.saturating_sub(inner))
        })
        .collect();
    let prefix_total: u64 = prefix_net.values().sum();
    let row_game = |dir: &Option<String>, bytes: u64| -> u64 {
        let Some(dir) = dir else { return 0 };
        let d0 = norm(dir);
        let nested: u64 = dirs
            .iter()
            .filter(|(o, _)| *o != d0 && inside(o, &d0) && !dirs.iter().any(|(m, _)| *m != *o && *m != d0 && inside(o, m) && inside(m, &d0)))
            .map(|x| x.1)
            .sum();
        bytes.saturating_sub(nested)
    };
    // Câte jocuri folosesc fiecare prefix (ex. Ubisoft Connect și jocurile lui)
    let mut users: HashMap<String, usize> = HashMap::new();
    for g in &r.games {
        if let Some(p) = &g.prefix {
            *users.entry(norm(p)).or_default() += 1;
        }
    }
    let mut rows: Vec<(String, u64, u64, bool)> = r
        .games
        .iter()
        .map(|g| {
            let gb = row_game(&g.install_dir, g.game_bytes);
            let pb = g.prefix.as_ref().map(|p| prefix_net.get(&norm(p)).copied().unwrap_or(g.prefix_bytes)).unwrap_or(0);
            let shared = g.prefix.as_ref().is_some_and(|p| users.get(&norm(p)).copied().unwrap_or(0) > 1);
            (g.title.clone(), gb, pb, shared)
        })
        .collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.1 + r.2));
    let sum = |l: &[CleanupItem]| l.iter().map(|x| x.bytes).sum::<u64>();
    let runners_total = sum(&r.runners);
    let reclaim = r.prefixes.iter().filter(|p| !p.in_use).map(|p| p.bytes).sum::<u64>()
        + r.runners.iter().filter(|p| !p.in_use).map(|p| p.bytes).sum::<u64>()
        + r.shader_caches.iter().filter(|x| x.location == "uninstalled").map(|x| x.bytes).sum::<u64>();
    let max = rows.iter().map(|x| x.1 + x.2).max().unwrap_or(0).max(1) as f32;

    let tile = |k: &str, v: u64| DStat { label: t(k).to_uppercase().into(), value: fmt_bytes(v).into(), sub: "".into(), range: 0 };
    // Pe Windows nu există prefixe Wine și runneri: doar jocurile
    let win = crate::win_ui();
    d.set_dash_tiles(ModelRc::new(VecModel::from(if win {
        vec![
            tile("dash.games_size", games_total),
            DStat { label: t("dash.games_measured").to_uppercase().into(), value: rows.len().to_string().into(), sub: "".into(), range: 0 },
        ]
    } else {
        vec![
            tile("dash.games_size", games_total),
            tile("dash.prefixes_size", prefix_total),
            tile("dash.runners_size", runners_total),
            tile("dash.reclaimable", reclaim),
        ]
    })));
    let disk: Vec<DDiskRow> = rows
        .iter()
        .take(25)
        .map(|(title, gb, pb, shared)| DDiskRow {
            title: title.clone().into(),
            size: fmt_bytes(gb + pb).into(),
            note: if *pb > 0 {
                let key = if *shared { "dash.prefix_shared" } else { "dash.prefix_part" };
                format!("({})", tv(key, &[("size", &fmt_bytes(*pb))])).into()
            } else {
                "".into()
            },
            f1: *gb as f32 / max,
            f2: *pb as f32 / max,
        })
        .collect();
    d.set_dash_disk(ModelRc::new(VecModel::from(disk)));

    let items = |list: &[CleanupItem], kind: &str, chip: &dyn Fn(&CleanupItem) -> String| -> ModelRc<DClean> {
        ModelRc::new(VecModel::from(
            list.iter()
                .map(|x| DClean {
                    kind: kind.into(),
                    path: x.path.clone().into(),
                    name: x.name.clone().into(),
                    chip: chip(x).into(),
                    size: fmt_bytes(x.bytes).into(),
                    in_use: x.in_use,
                })
                .collect::<Vec<_>>(),
        ))
    };
    let none = |_: &CleanupItem| String::new();
    let mut secs = Vec::new();
    if win {
        d.set_dash_secs(ModelRc::new(VecModel::from(secs)));
        d.set_dash_no_installs(rows.is_empty());
        return;
    }
    if !r.runners.is_empty() {
        secs.push(DSec { title: t("dash.runners").into(), total: "".into(), hint: t("dash.runners_hint").into(), empty: "".into(), items: items(&r.runners, "runner", &none) });
    }
    secs.push(DSec {
        title: t("dash.prefixes").into(),
        total: "".into(),
        hint: t("dash.prefixes_hint").into(),
        empty: if r.prefixes.is_empty() { t("dash.no_prefixes") } else { String::new() }.into(),
        items: items(&r.prefixes, "prefix", &none),
    });
    if !r.shader_caches.is_empty() {
        let chip = |x: &CleanupItem| if x.location == "uninstalled" { t("dash.not_installed") } else { String::new() };
        secs.push(DSec {
            title: t("dash.shader_cache").into(),
            total: fmt_bytes(sum(&r.shader_caches)).into(),
            hint: t("dash.shader_cache_hint").into(),
            empty: "".into(),
            items: items(&r.shader_caches, "shadercache", &chip),
        });
    }
    if !r.steam_compat.is_empty() {
        secs.push(DSec {
            title: t("dash.steam_compat").into(),
            total: fmt_bytes(sum(&r.steam_compat)).into(),
            hint: t("dash.steam_compat_hint").into(),
            empty: "".into(),
            items: items(&r.steam_compat, "compatdata", &none),
        });
    }
    d.set_dash_secs(ModelRc::new(VecModel::from(secs)));
    d.set_dash_no_installs(rows.is_empty());
}

fn delete(ui: &AppWindow, kind: String, path: String) {
    let name = with_state(|s| {
        let r = s.desk.dash.report.as_ref()?;
        [&r.runners, &r.prefixes, &r.shader_caches, &r.steam_compat].iter().flat_map(|l| l.iter()).find(|x| x.path == path).map(|x| x.name.clone())
    })
    .flatten()
    .unwrap_or_else(|| path.clone());
    let key = match kind.as_str() {
        "runner" => "dash.confirm_runner",
        "shadercache" => "dash.confirm_shadercache",
        "compatdata" => "dash.confirm_compatdata",
        _ => "dash.confirm_prefix",
    };
    gamecfg::confirm(ui, &tv(key, &[("name", &name)]), true, None, move |ui| {
        let prefix = with_state(|s| s.prefix_dir.clone()).flatten();
        let (k, p) = (kind.clone(), path.clone());
        stores::bg(ui, move || dashboard::delete_item(&p, &k, prefix), move |ui, res| match res {
            Ok(()) => {
                dtoast(ui, &tv("dash.deleted", &[("name", &name)]), 1);
                with_state(|s| {
                    if let Some(r) = s.desk.dash.report.as_mut() {
                        let list = match kind.as_str() {
                            "runner" => &mut r.runners,
                            "shadercache" => &mut r.shader_caches,
                            "compatdata" => &mut r.steam_compat,
                            _ => &mut r.prefixes,
                        };
                        list.retain(|x| x.path != path);
                    }
                    if kind == "runner" {
                        s.runners.clear();
                    }
                });
                render_storage(ui);
            }
            Err(e) => dtoast(ui, &tv("toast.error_generic", &[("err", &e)]), 2),
        });
    });
}

/// fmtDuration din dashboard.js (tooltip-ul graficului)
pub fn fmt_dur(sec: u64) -> String {
    let m = (sec as f64 / 60.0).round() as u64;
    if m < 60 {
        return tv("dash.minutes", &[("n", &m.to_string())]);
    }
    let (h, rest) = (m / 60, m % 60);
    if rest > 0 {
        tv("dash.hours_minutes", &[("h", &h.to_string()), ("m", &rest.to_string())])
    } else {
        tv("dash.hours", &[("h", &h.to_string())])
    }
}
