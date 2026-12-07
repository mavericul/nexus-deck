// Asistentul de dependențe (#deps-wizard-modal, openDependenciesWizard / renderDependenciesWizard
// din main.js): Wine, Winetricks, GameMode, MangoHud, legendary. Se deschide la pornire dacă
// lipsește ceva (cu „Nu afișa automat la pornire”) și din Configurare Launcher.

use super::*;
use nexusdeck_core::sysdeps::{self, DependenciesCheckResult};

const SKIP_KEY: &str = "nexus_skip_deps_wizard";

#[derive(Default)]
pub struct DepsUi {
    last: Option<DependenciesCheckResult>,
    /// Pachetele bifate (după index)
    checked: Vec<bool>,
    installing: bool,
}

fn check() -> Option<DependenciesCheckResult> {
    nexusdeck_core::events::block_on(sysdeps::check_system_dependencies()).ok()
}

/// La pornire, în vederea desktop: doar dacă lipsește ceva și nu s-a cerut să nu mai apară
pub fn startup(ui: &AppWindow) {
    if crate::win_ui() || crate::ui_settings::load().get(SKIP_KEY) == Some("true") {
        return;
    }
    let weak = ui.as_weak();
    slint::Timer::single_shot(std::time::Duration::from_millis(600), move || {
        if let Some(ui) = weak.upgrade() {
            open(&ui, false);
        }
    });
}

pub fn open(ui: &AppWindow, force: bool) {
    stores::bg(ui, check, move |ui, res| {
        let Some(res) = res else {
            if force {
                dtoast(ui, &tv("toast.error_generic", &[("err", "check_system_dependencies")]), 2);
            }
            return;
        };
        if !res.is_linux || (!force && res.all_installed) {
            return;
        }
        // Nu peste altă fereastră deschisă la pornire
        let d = ui.global::<Desk>();
        if !force && !d.get_modal().is_empty() {
            return;
        }
        d.set_deps_dont_show(crate::ui_settings::load().get(SKIP_KEY) == Some("true"));
        render(ui, res, true);
        d.set_modal("deps".into());
    });
}

fn pkg_name(res: &DependenciesCheckResult, i: usize) -> String {
    let dep = &res.dependencies[i];
    dep.packages.get(&res.pkg_manager).cloned().unwrap_or_else(|| dep.id.clone())
}

/// buildManualInstallCommand
fn manual_command(manager: &str, pkgs: &[String]) -> String {
    let p = pkgs.join(" ");
    match manager {
        "pacman" => format!("sudo pacman -S --needed {p}"),
        "apt" => format!("sudo apt update && sudo apt install -y {p}"),
        "dnf" => format!("sudo dnf install -y {p}"),
        "zypper" => format!("sudo zypper install -y {p}"),
        _ => p,
    }
}

fn render(ui: &AppWindow, res: DependenciesCheckResult, reset_checks: bool) {
    let d = ui.global::<Desk>();
    d.set_deps_distro(tv("modal.deps.detected_os", &[("distro", &res.distro_name), ("manager", &res.pkg_manager)]).into());
    let checked: Vec<bool> = if reset_checks {
        res.dependencies.iter().map(|x| !x.installed).collect()
    } else {
        let old = with_state(|s| s.desk.deps.checked.clone()).unwrap_or_default();
        res.dependencies.iter().enumerate().map(|(i, x)| !x.installed && old.get(i).copied().unwrap_or(true)).collect()
    };
    let rows: Vec<DepRow> = res
        .dependencies
        .iter()
        .enumerate()
        .map(|(i, dep)| {
            let key = format!("modal.deps.desc_{}", dep.id);
            let desc = t(&key);
            DepRow {
                name: dep.name.clone().into(),
                pkg: pkg_name(&res, i).into(),
                desc: if desc == key { dep.required_for.clone() } else { desc }.into(),
                installed: dep.installed,
                checked: checked[i],
            }
        })
        .collect();
    let missing: Vec<String> = (0..res.dependencies.len()).filter(|&i| !res.dependencies[i].installed).map(|i| pkg_name(&res, i)).collect();
    d.set_deps_cmd(if missing.is_empty() { String::new() } else { manual_command(&res.pkg_manager, &missing) }.into());
    d.set_deps_any_missing(!missing.is_empty());
    d.set_deps_can_install(!missing.is_empty() && res.pkg_manager != "unknown");
    d.set_deps_rows(ModelRc::new(VecModel::from(rows)));
    with_state(|s| {
        s.desk.deps.last = Some(res);
        s.desk.deps.checked = checked;
    });
}

/// La închidere se salvează „Nu afișa automat la pornire”
fn close(ui: &AppWindow) {
    let d = ui.global::<Desk>();
    let v = d.get_deps_dont_show().then_some("true");
    let _ = crate::ui_settings::set(SKIP_KEY, v);
    d.set_modal(SharedString::new());
}

fn copy_to_clipboard(text: &str) -> bool {
    use std::io::Write;
    let tries: [(&str, &[&str]); 3] = [("wl-copy", &[]), ("xclip", &["-selection", "clipboard"]), ("xsel", &["--clipboard", "--input"])];
    for (cmd, args) in tries {
        let child = std::process::Command::new(cmd).args(args).stdin(std::process::Stdio::piped()).spawn();
        if let Ok(mut c) = child {
            let ok = c.stdin.take().map(|mut s| s.write_all(text.as_bytes()).is_ok()).unwrap_or(false);
            if ok && c.wait().map(|s| s.success()).unwrap_or(false) {
                return true;
            }
        }
    }
    false
}

pub fn action(ui: &AppWindow, action: &str) {
    let d = ui.global::<Desk>();
    let (verb, arg) = action.split_once(':').unwrap_or((action, ""));
    match verb {
        "close" | "skip" => close(ui),
        "toggle" => {
            let i: usize = arg.parse().unwrap_or(usize::MAX);
            let res = with_state(|s| {
                if let Some(c) = s.desk.deps.checked.get_mut(i) {
                    *c = !*c;
                }
                s.desk.deps.last.take()
            })
            .flatten();
            if let Some(res) = res {
                render(ui, res, false);
            }
        }
        "copy" => {
            if copy_to_clipboard(&d.get_deps_cmd()) {
                dtoast(ui, &t("toast.deps_copied"), 1);
            } else {
                dtoast(ui, &tv("toast.error_generic", &[("err", "wl-copy / xclip")]), 2);
            }
        }
        "install" => install(ui),
        _ => {}
    }
}

fn install(ui: &AppWindow) {
    let picked = with_state(|s| {
        if s.desk.deps.installing {
            return None;
        }
        let res = s.desk.deps.last.as_ref()?;
        let pkgs: Vec<String> = (0..res.dependencies.len())
            .filter(|&i| !res.dependencies[i].installed && s.desk.deps.checked.get(i).copied().unwrap_or(false))
            .map(|i| pkg_name(res, i))
            .collect();
        Some((res.pkg_manager.clone(), pkgs))
    })
    .flatten();
    let Some((manager, pkgs)) = picked else { return };
    if pkgs.is_empty() {
        return dtoast(ui, &t("toast.deps_select_one"), 3);
    }
    with_state(|s| s.desk.deps.installing = true);
    ui.global::<Desk>().set_deps_installing(true);
    stores::bg(
        ui,
        move || {
            let res = nexusdeck_core::events::block_on(sysdeps::install_system_dependencies(manager, pkgs));
            (res, check())
        },
        |ui, (res, updated)| {
            with_state(|s| {
                s.desk.deps.installing = false;
                // Runner-ele noi (Wine) apar în setările jocurilor
                s.runners.clear();
            });
            ui.global::<Desk>().set_deps_installing(false);
            match res {
                Ok(msg) => dtoast(ui, &msg, 1),
                Err(e) => dtoast(ui, &tv("toast.error_generic", &[("err", &e)]), 2),
            }
            if let Some(u) = updated {
                let all = u.all_installed;
                render(ui, u, false);
                if all {
                    let weak = ui.as_weak();
                    slint::Timer::single_shot(std::time::Duration::from_millis(900), move || {
                        if let Some(ui) = weak.upgrade() {
                            if ui.global::<Desk>().get_modal() == "deps" {
                                close(&ui);
                            }
                        }
                    });
                }
            }
        },
    );
}
