// Runner Manager (#runners-modal): runner-ele instalate (implicit, ștergerea celor din NexusDeck)
// și descărcarea GE-Proton de pe GitHub, cu bannerul de progres.

use super::*;
use nexusdeck_core::runner_install::{self, AvailableRunnerRelease};

#[derive(Default)]
pub struct RunMgr {
    online: Vec<AvailableRunnerRelease>,
    installing: Option<String>,
    /// Căile runner-elor din lista „Implicit” (după „Auto”)
    paths: Vec<String>,
    /// Release-ul din cardul GE-Proton (geUpdateRelease)
    ge: Option<AvailableRunnerRelease>,
    /// După instalarea din card: (tag, asset, vechiul runner implicit), ca să devină implicit
    ge_default: Option<(String, String, String)>,
}

const DEFAULT_KEY: &str = "nexus_default_runner";

fn default_runner() -> String {
    crate::ui_settings::load().get(DEFAULT_KEY).unwrap_or("").to_string()
}

pub fn open(ui: &AppWindow) {
    let d = ui.global::<Desk>();
    d.set_add_menu(false);
    d.set_ctx_open(false);
    d.set_rm_tab("installed".into());
    d.set_modal("runners".into());
    load_installed(ui);
}

/// loadRunners
fn load_installed(ui: &AppWindow) {
    let d = ui.global::<Desk>();
    d.set_rm_msg(t("modal.runners.scanning").into());
    d.set_rm_rows(ModelRc::default());
    stores::bg(ui, || (runners::collect_available_runners(), default_runner()), |ui, (list, def)| {
        let d = ui.global::<Desk>();
        let rows: Vec<RunnerRow> = list
            .iter()
            .map(|r| {
                let custom = r.path.contains("/.nexusdeck/runners/");
                let proton = r.name.to_lowercase().contains("proton") || r.path.contains("compatibilitytools.d") || custom;
                RunnerRow {
                    name: r.name.clone().into(),
                    path: r.path.clone().into(),
                    kind: if proton { "Proton" } else { "Wine" }.into(),
                    custom,
                    is_default: r.path == def,
                }
            })
            .collect();
        let mut options = vec![t("modal.runners.auto_option")];
        options.extend(list.iter().map(|r| r.name.clone()));
        let paths: Vec<String> = list.iter().map(|r| r.path.clone()).collect();
        d.set_rm_default_index(paths.iter().position(|p| *p == def).map(|i| i as i32 + 1).unwrap_or(0));
        d.set_rm_default_options(strings(options));
        d.set_rm_msg(if rows.is_empty() { t("modal.runners.none_found") } else { String::new() }.into());
        d.set_rm_empty(rows.is_empty());
        d.set_rm_rows(ModelRc::new(VecModel::from(rows)));
        with_state(|s| {
            s.desk.rm.paths = paths;
            // Setările jocurilor citesc lista din nou
            s.runners = list;
        });
    });
}

/// loadOnlineRunners
fn load_online(ui: &AppWindow, force: bool) {
    let cached = with_state(|s| !s.desk.rm.online.is_empty()).unwrap_or(false);
    if cached && !force {
        render_online(ui);
        return;
    }
    let d = ui.global::<Desk>();
    d.set_rm_online(ModelRc::default());
    d.set_rm_msg(t("modal.runners.loading_online").into());
    stores::bg(ui, || nexusdeck_core::events::block_on(runner_install::fetch_available()), |ui, res| match res {
        Ok(list) => {
            with_state(|s| s.desk.rm.online = list);
            render_online(ui);
        }
        Err(e) => ui.global::<Desk>().set_rm_msg(tv("modal.runners.online_error", &[("err", &e)]).into()),
    });
}

fn render_online(ui: &AppWindow) {
    let d = ui.global::<Desk>();
    let Some((list, busy)) = with_state(|s| (s.desk.rm.online.clone(), s.desk.rm.installing.clone())) else { return };
    let rows: Vec<OnlineRow> = list
        .iter()
        .map(|r| OnlineRow {
            tag: r.tag_name.clone().into(),
            date: r.published_at.clone().into(),
            size: format!("~{} MB", r.size_mb).into(),
            asset: r.asset_name.clone().into(),
            installed: r.installed,
            busy: busy.as_deref() == Some(r.tag_name.as_str()),
        })
        .collect();
    d.set_rm_msg(if rows.is_empty() { t("modal.runners.none_online") } else { String::new() }.into());
    d.set_rm_any_busy(busy.is_some());
    d.set_rm_online(ModelRc::new(VecModel::from(rows)));
}

fn set_default(ui: &AppWindow, path: &str) {
    let res = crate::ui_settings::set(DEFAULT_KEY, Some(path));
    match res {
        Ok(()) => dtoast(ui, &t(if path.is_empty() { "toast.default_runner_auto" } else { "toast.default_runner_saved" }), 1),
        Err(e) => dtoast(ui, &tv("toast.error_generic", &[("err", &e)]), 2),
    }
    load_installed(ui);
}

pub fn action(ui: &AppWindow, action: &str) {
    let d = ui.global::<Desk>();
    let (verb, arg) = action.split_once(':').unwrap_or((action, ""));
    match verb {
        "tab" => {
            d.set_rm_tab(arg.into());
            if arg == "online" {
                load_online(ui, false);
            } else {
                load_installed(ui);
            }
        }
        "refresh" => {
            if d.get_rm_tab() == "online" {
                load_online(ui, true);
            } else {
                load_installed(ui);
            }
        }
        "default" => {
            let idx: usize = arg.parse().unwrap_or(0);
            let path = if idx == 0 { String::new() } else { with_state(|s| s.desk.rm.paths.get(idx - 1).cloned()).flatten().unwrap_or_default() };
            set_default(ui, &path);
        }
        "set-default" => set_default(ui, arg),
        "delete" => delete(ui, arg.to_string()),
        "install" => install(ui, arg.to_string()),
        "close" => d.set_modal(SharedString::new()),
        _ => {}
    }
}

fn delete(ui: &AppWindow, path: String) {
    let p = path.clone();
    stores::bg(ui, move || runner_install::delete_custom_blocking(p), move |ui, res| match res {
        Ok(()) => {
            if default_runner() == path {
                let _ = crate::ui_settings::set(DEFAULT_KEY, None);
            }
            with_state(|s| s.desk.rm.online.clear());
            dtoast(ui, &t("toast.runner_deleted"), 0);
            load_installed(ui);
        }
        Err(e) => dtoast(ui, &e, 2),
    });
}

/// downloadAndInstallRunner
fn install(ui: &AppWindow, tag: String) {
    let Some(Some((rel, events))) = with_state(|s| {
        if s.desk.rm.installing.is_some() {
            return None;
        }
        let rel = s.desk.rm.online.iter().find(|r| r.tag_name == tag)?.clone();
        s.desk.rm.installing = Some(tag.clone());
        Some((rel, s.events.clone()))
    }) else {
        return;
    };
    let d = ui.global::<Desk>();
    d.set_rm_banner(tv("modal.runners.downloading_tag", &[("tag", &tag)]).into());
    render_online(ui);
    stores::bg(
        ui,
        move || nexusdeck_core::events::block_on(runner_install::install_release(&events, rel.tag_name, rel.download_url, rel.asset_name)),
        move |ui, res| {
            with_state(|s| s.desk.rm.installing = None);
            match res {
                Ok(msg) => {
                    dtoast(ui, &msg, 1);
                    crate::notify::send(ui, &t("notify.runner"), &msg);
                    let pending = with_state(|s| s.desk.rm.ge_default.take().filter(|p| p.0 == tag)).flatten();
                    if let Some((tag, asset, old)) = pending {
                        make_default(ui, tag, asset, old);
                    }
                    with_state(|s| {
                        if let Some(r) = s.desk.rm.online.iter_mut().find(|r| r.tag_name == tag) {
                            r.installed = true;
                        }
                    });
                    with_state(|s| s.runners.clear());
                }
                Err(e) => {
                    let msg = tv("toast.runner_install_error", &[("tag", &tag), ("err", &e)]);
                    dtoast(ui, &msg, 2);
                    crate::notify::send(ui, &t("notify.failed"), &msg);
                }
            }
            ui.global::<Desk>().set_rm_banner(SharedString::new());
            if ui.global::<Desk>().get_rm_tab() == "online" {
                render_online(ui);
            } else {
                load_installed(ui);
            }
        },
    );
}

/// runner-install-progress
pub fn on_progress(ui: &AppWindow, payload: &Value) {
    let d = ui.global::<Desk>();
    if let Some(msg) = payload["message"].as_str() {
        if !d.get_rm_banner().is_empty() {
            d.set_rm_banner(crate::core_msgs::localize(msg).into());
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Cardul pentru o versiune nouă GE-Proton (checkGeProtonUpdate din main.js)
// ---------------------------------------------------------------------------------------------

const GE_LAST: &str = "nexus_ge_last_check";
const GE_PENDING: &str = "nexus_ge_pending";
const GE_SKIPPED: &str = "nexus_ge_skipped";

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn rel_to_json(r: &AvailableRunnerRelease) -> Value {
    json!({
        "tag_name": r.tag_name, "published_at": r.published_at, "download_url": r.download_url,
        "asset_name": r.asset_name, "size_mb": r.size_mb, "installed": r.installed,
    })
}

fn rel_from_json(v: &Value) -> Option<AvailableRunnerRelease> {
    Some(AvailableRunnerRelease {
        tag_name: v["tag_name"].as_str()?.to_string(),
        published_at: v["published_at"].as_str().unwrap_or("").to_string(),
        download_url: v["download_url"].as_str()?.to_string(),
        asset_name: v["asset_name"].as_str()?.to_string(),
        size_mb: v["size_mb"].as_u64().unwrap_or(0),
        installed: v["installed"].as_bool().unwrap_or(false),
    })
}

/// La 15 s după pornire; cel mult o dată la 6 ore (limita API-ului GitHub)
pub fn ge_startup(ui: &AppWindow) {
    if cfg!(windows) {
        return;
    }
    let weak = ui.as_weak();
    slint::Timer::single_shot(std::time::Duration::from_secs(15), move || {
        if let Some(ui) = weak.upgrade() {
            ge_check(&ui);
        }
    });
}

fn ge_check(ui: &AppWindow) {
    let settings = crate::ui_settings::load();
    let notify = settings.json("nexusdeck_ui_config").and_then(|c| c["geNotify"].as_bool()).unwrap_or(true);
    if !notify || with_state(|s| s.demo).unwrap_or(true) {
        return;
    }
    let last: u64 = settings.get(GE_LAST).and_then(|v| v.parse().ok()).unwrap_or(0);
    if now_ms().saturating_sub(last) < 6 * 3600 * 1000 {
        if let Some(rel) = settings.json(GE_PENDING).as_ref().and_then(rel_from_json) {
            ge_show(ui, rel);
        }
        return;
    }
    stores::bg(ui, || nexusdeck_core::events::block_on(runner_install::fetch_available()), |ui, res| {
        let Ok(list) = res else { return };
        let _ = crate::ui_settings::set(GE_LAST, Some(&now_ms().to_string()));
        with_state(|s| s.desk.rm.online = list.clone());
        let skipped = crate::ui_settings::load().get(GE_SKIPPED).map(str::to_string);
        match list.into_iter().next() {
            Some(latest) if !latest.installed && skipped.as_deref() != Some(latest.tag_name.as_str()) => {
                let _ = crate::ui_settings::set(GE_PENDING, Some(&rel_to_json(&latest).to_string()));
                ge_show(ui, latest);
            }
            _ => {
                let _ = crate::ui_settings::set(GE_PENDING, None);
            }
        }
    });
}

fn ge_show(ui: &AppWindow, rel: AvailableRunnerRelease) {
    if crate::ui_settings::load().get(GE_SKIPPED) == Some(rel.tag_name.as_str()) {
        return;
    }
    let d = ui.global::<Desk>();
    d.set_ge_title(tv("ge.available", &[("tag", &rel.tag_name)]).into());
    d.set_ge_desc(tv("ge.desc", &[("date", &rel.published_at), ("size", &rel.size_mb.to_string())]).into());
    d.set_ge_make_default(true);
    d.set_ge_open(true);
    with_state(|s| s.desk.rm.ge = Some(rel));
}

pub fn ge_action(ui: &AppWindow, action: &str) {
    let d = ui.global::<Desk>();
    let rel = with_state(|s| s.desk.rm.ge.clone()).flatten();
    d.set_ge_open(false);
    match action {
        "skip" => {
            if let Some(r) = &rel {
                let _ = crate::ui_settings::set(GE_SKIPPED, Some(&r.tag_name));
            }
            let _ = crate::ui_settings::set(GE_PENDING, None);
        }
        "install" => {
            let Some(rel) = rel else { return };
            let _ = crate::ui_settings::set(GE_PENDING, None);
            let make_default = d.get_ge_make_default();
            let tag = rel.tag_name.clone();
            with_state(|s| {
                if !s.desk.rm.online.iter().any(|r| r.tag_name == rel.tag_name) {
                    s.desk.rm.online.insert(0, rel.clone());
                }
                s.desk.rm.ge_default = make_default.then(|| (rel.tag_name.clone(), rel.asset_name.clone(), default_runner()));
            });
            dtoast(ui, &tv("modal.runners.downloading_tag", &[("tag", &tag)]), 0);
            install(ui, tag);
        }
        _ => {}
    }
}

/// Runner-ul nou devine implicit; jocurile care foloseau explicit vechiul implicit trec pe el
fn make_default(ui: &AppWindow, tag: String, asset: String, old: String) {
    let folder = asset.trim_end_matches(".tar.gz").to_string();
    stores::bg(ui, move || runners::collect_available_runners(), move |ui, list| {
        let needle = format!("/.nexusdeck/runners/{folder}/");
        let Some(fresh) = list.iter().find(|r| r.path.contains(&needle)).map(|r| r.path.clone()) else { return };
        let _ = crate::ui_settings::set(DEFAULT_KEY, Some(&fresh));
        let moved = if old.is_empty() {
            0
        } else {
            let (old, new) = (old.clone(), fresh.clone());
            stores::mutate_library(move |games| {
                let mut n = 0;
                for g in games.iter_mut().filter(|g| g.runner_path == old) {
                    g.runner_path = new.clone();
                    n += 1;
                }
                n
            })
            .unwrap_or(0)
        };
        with_state(|s| s.runners = list);
        dtoast(ui, &tv("ge.default_set", &[("tag", &tag), ("count", &moved.to_string())]), 1);
        if ui.global::<Desk>().get_modal() == "runners" {
            load_installed(ui);
        }
    });
}
