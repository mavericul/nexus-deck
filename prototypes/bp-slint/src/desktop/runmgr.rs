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
                    with_state(|s| {
                        if let Some(r) = s.desk.rm.online.iter_mut().find(|r| r.tag_name == tag) {
                            r.installed = true;
                        }
                    });
                    with_state(|s| s.runners.clear());
                }
                Err(e) => dtoast(ui, &tv("toast.runner_install_error", &[("tag", &tag), ("err", &e)]), 2),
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
            d.set_rm_banner(msg.into());
        }
    }
}
