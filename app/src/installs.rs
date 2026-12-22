// Instalarea jocurilor Epic (legendary) și GOG din Big Picture, cu progres pe card și pe butonul
// din erou. Aceleași funcții din nexusdeck-core ca aplicația; la final jocul e marcat instalat în
// games.json cu aceleași câmpuri (exe_path, prefixul, runner-ul).
//
// Folderul: „Folderul jocurilor” din setările aplicației (gamesDir; GOG în <gamesDir>/GOG), altfel
// cel implicit (legendary / ~/Games/GOG). Fără dialogul de alegere a folderului din aplicație.

use super::*;
use nexusdeck_core::{amazon, epic_install, gog, itch};

pub fn is_epic(g: &Game) -> bool {
    source_tag(g) == "EPIC" || g.id.starts_with("epic_")
}

pub fn installing(state: &State, id: &str) -> Option<f32> {
    state.installs.get(id).or_else(|| state.steam_installs.get(id)).copied()
}

/// startSteamInstallTracking: la 3 s citim appmanifest-ul jocului. În descărcare: procentul pe
/// card; instalat: exe_path devine steam://rungameid/<id> și se salvează. Dacă manifestul dispare
/// după ce a apărut (instalare anulată) sau nu apare deloc în ~1 minut, urmărirea se oprește.
pub fn watch_steam(ui: &AppWindow, id: &str, app_id: &str) {
    let fresh = with_state(|s| {
        if s.steam_installs.contains_key(id) {
            return false;
        }
        s.steam_installs.insert(id.to_string(), 0.0);
        true
    })
    .unwrap_or(false);
    if !fresh {
        return;
    }
    refresh_game(ui, id);
    let weak = ui.as_weak();
    let (id, app_id) = (id.to_string(), app_id.to_string());
    std::thread::spawn(move || {
        let (mut saw_manifest, mut misses) = (false, 0);
        loop {
            std::thread::sleep(std::time::Duration::from_secs(3));
            let st = nexusdeck_core::steam::install_status(app_id.clone());
            let done = match st.state.as_str() {
                "installed" => true,
                "downloading" => {
                    saw_manifest = true;
                    false
                }
                _ => {
                    misses += 1;
                    if saw_manifest || misses >= 20 {
                        // Anulată sau nepornită: cardul revine la „Install”
                        let (weak, id) = (weak.clone(), id.clone());
                        let _ = slint::invoke_from_event_loop(move || {
                            with_state(|s| s.steam_installs.remove(&id));
                            if let Some(ui) = weak.upgrade() {
                                refresh_game(&ui, &id);
                            }
                        });
                        return;
                    }
                    false
                }
            };
            let (weak2, id2, pct) = (weak.clone(), id.clone(), st.percent);
            let alive = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak2.upgrade() else { return };
                if done {
                    with_state(|s| s.steam_installs.remove(&id2));
                    let exe = format!("steam://rungameid/{}", id2.trim_start_matches("steam_"));
                    update_game(&id2, move |g| {
                        g.exe_path = exe.clone();
                        g.extra.insert("is_installed".into(), json!(true));
                    });
                    let title = with_state(|s| s.game(&id2).map(|g| g.title.clone())).flatten().unwrap_or_default();
                    refresh_game(&ui, &id2);
                    rebuild_rows(&ui);
                    let msg = trv("toast.steam_installed", &[("title", &title)]);
                    toast(&ui, &msg);
                    crate::notify::send(&ui, &tr("notify.installed"), &msg);
                } else {
                    with_state(|s| s.steam_installs.insert(id2.clone(), pct));
                    refresh_game(&ui, &id2);
                }
            });
            if done || alive.is_err() {
                return;
            }
        }
    });
}

fn report_error(weak: &slint::Weak<AppWindow>, id: String, msg: String) {
    let weak = weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = weak.upgrade() {
            let epic = with_state(|s| {
                s.installs.remove(&id);
                s.game(&id).is_some_and(is_epic)
            })
            .unwrap_or(false);
            finished(&ui, epic, &id);
            refresh_game(&ui, &id);
            toast(&ui, &trv("toast.error_generic", &[("err", &msg)]));
        }
    });
}

/// Pornește instalarea. Întoarce false dacă jocul nu e Epic / GOG.
pub fn start(ui: &AppWindow, g: &Game) -> bool {
    start_with(ui, g, false)
}

/// Coada de descărcări (Epic + GOG, una câte una, cel mult 3 în total) și descărcarea Epic pusă
/// pe pauză, ca în aplicație (nexus_paused_epic rămâne salvat și după repornire)
#[derive(Default)]
pub struct DlState {
    /// Viteza / ETA-ul (Epic) sau mesajul instalatorului (GOG)
    pub speed: String,
    pub paused: Option<Paused>,
    pub queue: Vec<Job>,
    /// "" sau sidebar.pausing / sidebar.resuming / sidebar.cancelling
    pub busy: &'static str,
}

/// Ca pausedEpicDownload din aplicație (gameId, title, installDir, percent, paused, update)
#[derive(Clone)]
pub struct Paused {
    pub game_id: String,
    pub title: String,
    pub install_dir: String,
    pub percent: f32,
    pub paused: bool,
    pub update: bool,
}

impl Paused {
    fn from_json(v: &Value) -> Option<Self> {
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        let game_id = s("gameId");
        (!game_id.is_empty()).then(|| Paused {
            game_id,
            title: s("title"),
            install_dir: s("installDir"),
            percent: v["percent"].as_f64().unwrap_or(0.0) as f32,
            paused: v["paused"].as_bool().unwrap_or(false),
            update: v["update"].as_bool().unwrap_or(false),
        })
    }

    fn to_json(&self) -> String {
        json!({
            "gameId": self.game_id,
            "title": self.title,
            "installDir": self.install_dir,
            "percent": self.percent,
            "paused": self.paused,
            "update": self.update,
        })
        .to_string()
    }
}

#[derive(Clone)]
pub struct Job {
    pub id: String,
    pub title: String,
    update: bool,
    dir: Option<String>,
}

const QUEUE_MAX: usize = 3;
const PAUSED_KEY: &str = "nexus_paused_epic";

/// Descărcarea Epic pusă pe pauză în sesiunea trecută (aplicația o reia de unde a rămas)
pub fn load_paused() -> Option<Paused> {
    let mut p = Paused::from_json(&crate::ui_settings::load().json(PAUSED_KEY)?)?;
    p.paused = true;
    Some(p)
}

fn save_paused(p: Option<&Paused>) {
    let v = p.map(Paused::to_json);
    let _ = crate::ui_settings::set(PAUSED_KEY, v.as_deref());
}

/// Locul e ocupat de o descărcare în curs sau de una Epic pusă pe pauză
fn slot_busy(s: &State) -> bool {
    !s.installs.is_empty() || s.dl.paused.as_ref().is_some_and(|p| p.paused)
}

fn active_id(s: &State) -> Option<String> {
    s.installs.keys().next().cloned().or_else(|| s.dl.paused.as_ref().filter(|p| p.paused).map(|p| p.game_id.clone()))
}

/// `update`: actualizarea unui joc deja instalat (startEpicUpdate / startGogInstall(game, true))
pub fn start_with(ui: &AppWindow, g: &Game, update: bool) -> bool {
    start_dir(ui, g, update, None)
}

/// enqueueOrRun: pornește acum dacă locul e liber, altfel intră în coadă
pub fn start_dir(ui: &AppWindow, g: &Game, update: bool, dir: Option<String>) -> bool {
    if !is_epic(g) && !is_gog(g) && !is_itch(g) && !is_amazon(g) {
        return false;
    }
    let job = Job { id: g.id.clone(), title: g.title.clone(), update, dir };
    let verdict = with_state(|s| {
        if !slot_busy(s) && s.dl.queue.is_empty() {
            return Ok(true);
        }
        if active_id(s).as_deref() == Some(job.id.as_str()) || s.dl.queue.iter().any(|j| j.id == job.id) {
            return Err(trv("queue.already", &[("title", &job.title)]));
        }
        if 1 + s.dl.queue.len() >= QUEUE_MAX {
            return Err(trv("queue.full", &[("max", &QUEUE_MAX.to_string())]));
        }
        s.dl.queue.push(job.clone());
        Ok(false)
    });
    match verdict {
        Some(Ok(true)) => run(ui, job),
        Some(Ok(false)) => {
            let pos = with_state(|s| s.dl.queue.len()).unwrap_or(1);
            toast(ui, &trv("queue.added", &[("title", &g.title), ("pos", &pos.to_string())]));
            desktop::refresh(ui);
            advance(ui);
        }
        Some(Err(msg)) => toast(ui, &msg),
        None => {}
    }
    true
}

/// advanceDownloadQueue: după evenimentul de final, starea se actualizează întâi
pub fn advance(ui: &AppWindow) {
    let weak = ui.as_weak();
    slint::Timer::single_shot(std::time::Duration::from_millis(400), move || {
        let Some(ui) = weak.upgrade() else { return };
        let next = with_state(|s| if slot_busy(s) || s.dl.queue.is_empty() { None } else { Some(s.dl.queue.remove(0)) }).flatten();
        if let Some(job) = next {
            run(&ui, job);
        }
        desktop::refresh(&ui);
    });
}

pub fn unqueue(ui: &AppWindow, index: usize) {
    with_state(|s| {
        if index < s.dl.queue.len() {
            s.dl.queue.remove(index);
        }
    });
    desktop::refresh(ui);
}

fn run(ui: &AppWindow, job: Job) {
    let Some(g) = with_state(|s| s.game(&job.id).cloned()).flatten() else { return };
    let epic = is_epic(&g);
    let update = job.update;
    let Some((events, dl, games_dir, prefix_dir)) = with_state(|s| (s.events.clone(), s.epic_dl.clone(), s.games_dir.clone(), s.prefix_dir.clone())) else { return };
    with_state(|s| {
        s.installs.insert(g.id.clone(), 0.0);
        s.dl.speed.clear();
        s.dl.busy = "";
    });
    let key = if update { "epic.update_started" } else if epic { "toast.epic_started" } else if is_itch(&g) { "store.install_started_itch" } else if is_amazon(&g) { "store.install_started_amazon" } else { "gog.install_started" };
    toast(ui, &trv(key, &[("title", &g.title)]));

    let weak = ui.as_weak();
    let (id, title) = (g.id.clone(), g.title.clone());
    if epic {
        // Folderul ales în fereastra de instalare, altfel cel din setări sau ~/Games/Epic (legendary)
        let default_dir = dirs::home_dir().map(|h| h.join("Games").join("Epic").to_string_lossy().to_string()).unwrap_or_default();
        let dir = if update { String::new() } else { job.dir.clone().or(games_dir).unwrap_or(default_dir) };
        let paused = Paused { game_id: id.clone(), title: title.clone(), install_dir: dir.clone(), percent: 0.0, paused: false, update };
        save_paused(Some(&paused));
        with_state(|s| s.dl.paused = Some(paused));
        refresh_game(ui, &g.id);
        std::thread::spawn(move || {
            if !epic_install::legendary_status().installed {
                return report_error(&weak, id, "legendary is not installed (NexusDeck › Settings › Dependencies)".into());
            }
            if let Err(e) = epic_install::install(events, &dl, id.clone(), title, dir, Some(update), prefix_dir) {
                report_error(&weak, id, e);
            }
        });
    } else if is_itch(&g) {
        refresh_game(ui, &g.id);
        let game_id = g.id.trim_start_matches("itch_").parse::<u64>().unwrap_or(0);
        let key_id = g.extra.get("itch_key_id").and_then(|v| v.as_u64()).unwrap_or(0);
        std::thread::spawn(move || {
            let params = itch::InstallParams {
                game_id,
                key_id,
                title,
                install_dir: games_dir.map(|d| format!("{}/itch", d.trim_end_matches(['/', '\\']))),
                prefix_base: prefix_dir,
            };
            // Progresul și rezultatul vin prin evenimentul itch-install-progress
            let _ = nexusdeck_core::events::block_on(itch::install_game(&events, params));
        });
    } else if is_amazon(&g) {
        refresh_game(ui, &g.id);
        let product_id = g.id.trim_start_matches("amazon_").to_string();
        std::thread::spawn(move || {
            let params = amazon::InstallParams {
                product_id,
                title,
                install_dir: games_dir.map(|d| format!("{}/Amazon", d.trim_end_matches(['/', '\\']))),
                prefix_base: prefix_dir,
            };
            // Progresul și rezultatul vin prin evenimentul amazon-install-progress
            let _ = amazon::install_game(&events, params);
        });
    } else {
        refresh_game(ui, &g.id);
        let product_id = extra_str(&g, "gog_product_id").to_string();
        let product_id = if product_id.is_empty() { g.id.trim_start_matches("gog_").to_string() } else { product_id };
        let upd = |v: Option<String>| if update { v.filter(|x| !x.is_empty()) } else { None };
        let update_path = upd(Some(extra_str(&g, "gog_install_path").to_string()));
        let wine_prefix = upd(g.wine_prefix.clone());
        let runner_path = upd(Some(g.runner_path.clone()));
        std::thread::spawn(move || {
            let params = gog::InstallParams {
                product_id,
                game_title: title,
                install_dir: games_dir.map(|d| format!("{}/GOG", d.trim_end_matches(['/', '\\']))),
                prefix_base: prefix_dir,
                update_path,
                wine_prefix,
                runner_path,
            };
            // Progresul și rezultatul vin prin evenimentul gog-install-progress
            if let Err(e) = nexusdeck_core::events::block_on(gog::install_game(&events, params)) {
                eprintln!("[nexusdeck] instalarea GOG a eșuat: {e}");
            }
        });
    }
}

/// Butonul de pauză din bara laterală: pune pe pauză descărcarea Epic sau o reia
pub fn toggle_pause(ui: &AppWindow) {
    let Some((paused, dl)) = with_state(|s| (s.dl.paused.clone(), s.epic_dl.clone())) else { return };
    let Some(p) = paused else { return };
    if p.paused {
        with_state(|s| {
            s.dl.busy = "sidebar.resuming";
            if let Some(x) = s.dl.paused.as_mut() {
                x.paused = false;
            }
        });
        let job = Job { id: p.game_id.clone(), title: p.title.clone(), update: p.update, dir: Some(p.install_dir.clone()).filter(|d| !d.is_empty()) };
        run(ui, job);
        with_state(|s| s.dl.busy = "sidebar.resuming");
    } else {
        with_state(|s| s.dl.busy = "sidebar.pausing");
        if let Err(e) = epic_install::pause(&dl) {
            toast(ui, &trv("toast.error_generic", &[("err", &e)]));
        }
    }
    desktop::refresh(ui);
}

/// Butonul X din bara laterală: oprește instalarea GOG sau anulează descărcarea Epic
pub fn cancel_active(ui: &AppWindow) {
    let Some((other, paused, dl)) = with_state(|s| {
        let other = s.installs.keys().find_map(|id| s.game(id).filter(|g| !is_epic(g)).cloned());
        (other, s.dl.paused.clone(), s.epic_dl.clone())
    }) else {
        return;
    };
    with_state(|s| s.dl.busy = "sidebar.cancelling");
    desktop::refresh(ui);
    if let Some(g) = other {
        cancel_store(&g);
        return;
    }
    let Some(p) = paused else { return };
    let was_paused = p.paused;
    // La o actualizare NU trimitem jocul / folderul: curățarea ar dezinstala jocul deja instalat
    let app = (!p.update).then(|| p.game_id.clone());
    let dir = (!p.update).then(|| p.install_dir.clone());
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let res = nexusdeck_core::events::block_on(epic_install::cancel(&dl, app, dir));
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            match res {
                Ok(()) if was_paused => {
                    with_state(|s| {
                        s.dl.paused = None;
                        s.dl.busy = "";
                    });
                    save_paused(None);
                    toast(&ui, &tr("toast.epic_cancelled_paused"));
                    advance(&ui);
                }
                Ok(()) => {}
                Err(e) => {
                    with_state(|s| s.dl.busy = "");
                    toast(&ui, &trv("toast.error_generic", &[("err", &e)]));
                }
            }
            desktop::refresh(&ui);
        });
    });
}

pub fn cancel(ui: &AppWindow, g: &Game) {
    play_sound("back");
    if is_epic(g) {
        let Some((dl, dir)) = with_state(|s| (s.epic_dl.clone(), s.games_dir.clone())) else { return };
        let app = g.id.clone();
        std::thread::spawn(move || {
            let _ = nexusdeck_core::events::block_on(epic_install::cancel(&dl, Some(app), dir));
        });
    } else {
        cancel_store(g);
    }
    toast(ui, &tr("toast.installer_cancelled"));
}

/// Anularea instalării GOG / itch.io / Amazon în curs
fn cancel_store(g: &Game) {
    if is_itch(g) {
        itch::request_cancel();
    } else if is_amazon(g) {
        std::thread::spawn(amazon::request_cancel);
    } else {
        gog::request_cancel();
    }
}

/// Jocul din biblioteca prototipului pentru un ID din evenimente (Epic trimite app_name fără prefix)
fn resolve(state: &State, raw: &str) -> Option<String> {
    let alt = format!("epic_{raw}");
    state.games.iter().find(|g| g.id == raw || g.id == alt).map(|g| g.id.clone())
}

/// epic-install-progress / gog-install-progress
pub fn on_progress(ui: &AppWindow, event: &str, payload: &Value) {
    let epic = event.starts_with("epic");
    // itch.io / Amazon: ID-ul jocului din bibliotecă, întreg
    let store = event.starts_with("itch") || event.starts_with("amazon");
    let raw = if epic {
        payload["app_name"].as_str().unwrap_or("").to_string()
    } else if store {
        payload["game_id"].as_str().unwrap_or("").to_string()
    } else {
        format!("gog_{}", payload["product_id"].as_str().unwrap_or(""))
    };
    let Some(Some(id)) = with_state(|s| resolve(s, &raw)) else { return };
    let status = payload["status"].as_str().unwrap_or("");
    let title = payload["title"].as_str().unwrap_or("").to_string();
    let percent = payload["percent"].as_f64().unwrap_or(0.0) as f32;
    match status {
        "starting" | "downloading" | "installing" => {
            let speed = if epic {
                let eta = payload["eta"].as_str().filter(|e| !e.is_empty() && *e != "--:--").map(|e| format!(" • ETA {e}")).unwrap_or_default();
                format!("{}{eta}", payload["speed"].as_str().unwrap_or("0.0 MiB/s"))
            } else if status == "installing" {
                tr(if store { "store.finishing" } else { "gog.installing" })
            } else {
                crate::core_msgs::localize(payload["message"].as_str().unwrap_or(""))
            };
            with_state(|s| {
                s.dl.speed = speed;
                s.dl.busy = "";
                if let Some(p) = s.dl.paused.as_mut().filter(|p| p.game_id == id) {
                    p.percent = percent;
                    p.paused = false;
                }
            });
            let changed = with_state(|s| {
                let prev = s.installs.insert(id.clone(), percent);
                // Cardul se redesenează doar la o schimbare vizibilă (1%)
                prev.is_none_or(|p| (p - percent).abs() >= 1.0 || percent >= 100.0)
            })
            .unwrap_or(false);
            if changed {
                refresh_game(ui, &id);
            }
        }
        "completed" => {
            let was_update = with_state(|s| {
                s.installs.remove(&id);
                s.desk.updates.remove(&id)
            })
            .unwrap_or(false);
            if epic {
                let exe = payload["exe_path"].as_str().map(str::to_string);
                let prefix = payload["wine_prefix"].as_str().map(str::to_string);
                let runner = payload["runner_path"].as_str().map(str::to_string);
                update_game(&id, move |g| {
                    g.extra.insert("is_installed".into(), json!(true));
                    if let Some(e) = &exe {
                        g.exe_path = e.clone();
                    }
                    if prefix.is_some() {
                        g.wine_prefix = prefix.clone();
                    }
                    if let Some(r) = &runner {
                        g.runner_path = r.clone();
                    }
                });
                let msg = trv(if was_update { "epic.updated" } else { "toast.epic_installed" }, &[("title", &title)]);
                toast(ui, &msg);
                crate::notify::send(ui, &tr(if was_update { "notify.updated" } else { "notify.installed" }), &msg);
            } else if store {
                let info = payload["game"].clone();
                let itch = event.starts_with("itch");
                update_game(&id, move |g| apply_store_fields(g, &info, itch));
                let msg = trv("gog.installed", &[("title", &title)]);
                toast(ui, &msg);
                crate::notify::send(ui, &tr("notify.installed"), &msg);
            } else {
                let info = payload["game"].clone();
                update_game(&id, move |g| apply_gog_fields(g, &info));
                let msg = trv("gog.installed", &[("title", &title)]);
                toast(ui, &msg);
                crate::notify::send(ui, &tr("notify.installed"), &msg);
            }
            play_sound("select");
            finished(ui, epic, &id);
            rebuild_rows(ui);
        }
        "paused" | "cancelled" | "error" => {
            with_state(|s| s.installs.remove(&id));
            if status == "paused" {
                // Locul rămâne ocupat până la reluare sau anulare
                let saved = with_state(|s| {
                    s.dl.busy = "";
                    s.dl.paused.as_mut().filter(|p| p.game_id == id).map(|p| {
                        p.paused = true;
                        if percent > 0.0 {
                            p.percent = percent;
                        }
                        p.clone()
                    })
                })
                .flatten();
                save_paused(saved.as_ref());
            } else {
                finished(ui, epic, &id);
            }
            refresh_game(ui, &id);
            let msg = payload["message"].as_str().unwrap_or("").to_string();
            match status {
                "paused" => toast(ui, &trv("toast.epic_paused", &[("title", &title)])),
                "cancelled" if !epic => toast(ui, &trv("gog.cancelled", &[("title", &title)])),
                "cancelled" => toast(ui, &tr("toast.installer_cancelled")),
                _ => {
                    let msg = if msg.is_empty() { title } else { msg };
                    toast(ui, &msg);
                    crate::notify::send(ui, &tr("notify.failed"), &msg);
                }
            }
        }
        _ => {}
    }
}

/// Descărcarea s-a terminat (instalată, anulată sau eșuată): locul se eliberează
fn finished(ui: &AppWindow, epic: bool, id: &str) {
    let clear = with_state(|s| {
        s.dl.busy = "";
        s.dl.speed.clear();
        let mine = epic && s.dl.paused.as_ref().is_some_and(|p| p.game_id == id);
        if mine {
            s.dl.paused = None;
        }
        mine
    })
    .unwrap_or(false);
    if clear {
        save_paused(None);
    }
    advance(ui);
}

/// Jocul itch.io / Amazon instalat: executabilul, prefixul, runner-ul și (Amazon) argumentele și
/// variabilele cerute de joc
fn apply_store_fields(g: &mut Game, info: &Value, itch: bool) {
    let s = |k: &str| info[k].as_str().unwrap_or("").to_string();
    g.exe_path = s("exe_path");
    g.runner_path = s("runner_path");
    g.wine_prefix = info["wine_prefix"].as_str().map(str::to_string);
    if let Some(a) = info["launch_args"].as_str().filter(|a| !a.is_empty()) {
        g.launch_args = Some(a.to_string());
    }
    g.extra.insert("is_installed".into(), json!(true));
    g.extra.insert(if itch { "itch_install_path" } else { "amazon_install_path" }.into(), json!(s("install_path")));
    g.extra.insert(if itch { "itch_platform" } else { "amazon_platform" }.into(), json!(s("platform")));
    let env = g.env_vars.get_or_insert_with(Default::default);
    if let Some(m) = info["env"].as_object() {
        for (k, v) in m {
            if let Some(v) = v.as_str() {
                env.insert(k.clone(), v.to_string());
            }
        }
    }
    // Ca la GOG: jocurile de Windows pornesc cu DXVK
    if !cfg!(windows) && info["platform"].as_str() == Some("windows") {
        env.insert("DXVK_ENABLE".into(), "true".into());
    }
}

/// gogInstallFields din aplicație
fn apply_gog_fields(g: &mut Game, info: &Value) {
    let s = |k: &str| info[k].as_str().unwrap_or("").to_string();
    g.exe_path = s("exe_path");
    g.runner_path = s("runner_path");
    g.wine_prefix = info["wine_prefix"].as_str().map(str::to_string);
    g.launch_args = info["launch_args"].as_str().map(str::to_string);
    g.extra.insert("is_installed".into(), json!(true));
    g.extra.insert("gog_install_path".into(), json!(s("install_path")));
    g.extra.insert("gog_platform".into(), json!(s("platform")));
    g.extra.insert("gog_heroic".into(), json!(info["heroic"].as_bool().unwrap_or(false)));
    if let Some(v) = info["version"].as_str() {
        g.extra.insert("gog_version".into(), json!(v));
    }
    // Ca în Heroic: jocurile de Windows pornesc cu DXVK
    if !cfg!(windows) && info["platform"].as_str() == Some("windows") {
        g.env_vars.get_or_insert_with(Default::default).insert("DXVK_ENABLE".into(), "true".into());
    }
}
