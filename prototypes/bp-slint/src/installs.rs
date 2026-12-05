// Instalarea jocurilor Epic (legendary) și GOG din Big Picture, cu progres pe card și pe butonul
// din erou. Aceleași funcții din nexusdeck-core ca aplicația; la final jocul e marcat instalat în
// games.json cu aceleași câmpuri (exe_path, prefixul, runner-ul).
//
// Folderul: „Folderul jocurilor” din setările aplicației (gamesDir; GOG în <gamesDir>/GOG), altfel
// cel implicit (legendary / ~/Games/GOG). Fără dialogul de alegere a folderului din aplicație.

use super::*;
use nexusdeck_core::{epic_install, gog};

pub fn is_epic(g: &Game) -> bool {
    source_tag(g) == "EPIC" || g.id.starts_with("epic_")
}

pub fn installing(state: &State, id: &str) -> Option<f32> {
    state.installs.get(id).copied()
}

fn report_error(weak: &slint::Weak<AppWindow>, id: String, msg: String) {
    let weak = weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = weak.upgrade() {
            with_state(|s| s.installs.remove(&id));
            refresh_game(&ui, &id);
            toast(&ui, &trv("toast.error_generic", &[("err", &msg)]));
        }
    });
}

/// Pornește instalarea. Întoarce false dacă jocul nu e Epic / GOG.
pub fn start(ui: &AppWindow, g: &Game) -> bool {
    let epic = is_epic(g);
    if !epic && !is_gog(g) {
        return false;
    }
    let ctx = with_state(|s| {
        // Câte o instalare pe magazin, ca în aplicație
        let busy = s.installs.keys().any(|id| s.game(id).is_some_and(|o| is_epic(o) == epic));
        (busy, s.events.clone(), s.epic_dl.clone(), s.games_dir.clone(), s.prefix_dir.clone())
    });
    let Some((busy, events, dl, games_dir, prefix_dir)) = ctx else { return true };
    if busy {
        toast(ui, &if epic { "Another Epic download is already running.".to_string() } else { tr("gog.busy") });
        return true;
    }
    with_state(|s| s.installs.insert(g.id.clone(), 0.0));
    refresh_game(ui, &g.id);
    toast(ui, &trv(if epic { "toast.epic_started" } else { "gog.install_started" }, &[("title", &g.title)]));

    let weak = ui.as_weak();
    let (id, title) = (g.id.clone(), g.title.clone());
    if epic {
        std::thread::spawn(move || {
            let status = epic_install::legendary_status();
            if !status.installed {
                return report_error(&weak, id, "legendary is not installed (NexusDeck › Settings › Dependencies)".into());
            }
            let dir = games_dir.unwrap_or(status.default_dir);
            if let Err(e) = epic_install::install(events, &dl, id.clone(), title, dir, None, prefix_dir) {
                report_error(&weak, id, e);
            }
        });
    } else {
        let product_id = extra_str(g, "gog_product_id").to_string();
        let product_id = if product_id.is_empty() { g.id.trim_start_matches("gog_").to_string() } else { product_id };
        std::thread::spawn(move || {
            let params = gog::InstallParams {
                product_id,
                game_title: title,
                install_dir: games_dir.map(|d| format!("{}/GOG", d.trim_end_matches(['/', '\\']))),
                prefix_base: prefix_dir,
                ..Default::default()
            };
            // Progresul și rezultatul vin prin evenimentul gog-install-progress
            if let Err(e) = nexusdeck_core::events::block_on(gog::install_game(&events, params)) {
                eprintln!("[bp-slint] instalarea GOG a eșuat: {e}");
            }
        });
    }
    true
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
        gog::request_cancel();
    }
    toast(ui, &tr("toast.installer_cancelled"));
}

/// Jocul din biblioteca prototipului pentru un ID din evenimente (Epic trimite app_name fără prefix)
fn resolve(state: &State, raw: &str) -> Option<String> {
    let alt = format!("epic_{raw}");
    state.games.iter().find(|g| g.id == raw || g.id == alt).map(|g| g.id.clone())
}

/// epic-install-progress / gog-install-progress
pub fn on_progress(ui: &AppWindow, event: &str, payload: &Value) {
    let epic = event.starts_with("epic");
    let raw = if epic { payload["app_name"].as_str().unwrap_or("").to_string() } else { format!("gog_{}", payload["product_id"].as_str().unwrap_or("")) };
    let Some(Some(id)) = with_state(|s| resolve(s, &raw)) else { return };
    let status = payload["status"].as_str().unwrap_or("");
    let title = payload["title"].as_str().unwrap_or("").to_string();
    let percent = payload["percent"].as_f64().unwrap_or(0.0) as f32;
    match status {
        "starting" | "downloading" | "installing" => {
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
            with_state(|s| s.installs.remove(&id));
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
                toast(ui, &trv("toast.epic_installed", &[("title", &title)]));
            } else {
                let info = payload["game"].clone();
                update_game(&id, move |g| apply_gog_fields(g, &info));
                toast(ui, &trv("gog.installed", &[("title", &title)]));
            }
            play_sound("select");
            rebuild_rows(ui);
        }
        "paused" | "cancelled" | "error" => {
            with_state(|s| s.installs.remove(&id));
            refresh_game(ui, &id);
            let msg = payload["message"].as_str().unwrap_or("").to_string();
            match status {
                "paused" => toast(ui, &trv("toast.epic_paused", &[("title", &title)])),
                "cancelled" if !epic => toast(ui, &trv("gog.cancelled", &[("title", &title)])),
                "cancelled" => toast(ui, &tr("toast.installer_cancelled")),
                _ => toast(ui, &if msg.is_empty() { title } else { msg }),
            }
        }
        _ => {}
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
