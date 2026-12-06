// Launcher Config (#config-modal): General, Performanță, Căi, Interfață. Setările se salvează
// sub aceleași chei ca în aplicație (nexusdeck_ui_config / nexus_bp_system_state_v1 /
// nexus_language) în ~/.config/nexusdeck/settings.json (ui_settings), plus tray_settings.json și
// folderul backup-urilor. „Pornește în fundal” scrie și intrarea din ~/.config/autostart.

use super::*;
use crate::ui_settings;
use nexusdeck_core::{appdata, backup};

const UI_KEY: &str = "nexusdeck_ui_config";
const SYS_KEY: &str = "nexus_bp_system_state_v1";
const FONT_SIZES: [&str; 4] = ["sm", "base", "lg", "xl"];
const UI_SCALES: [&str; 4] = ["90", "100", "110", "125"];
const EXPORTED_UI_KEYS: [&str; 9] = [
    "nexusdeck_ui_config",
    "nexus_theme_config",
    "nexus_custom_themes",
    "nexus_language",
    "nexus_bp_system_state_v1",
    "nexus_default_runner",
    "nexus_ge_skipped",
    "nexus_skip_deps_wizard",
    "nexus_tux_highscore",
];

fn tray_path() -> std::path::PathBuf {
    library::config_dir().join("tray_settings.json")
}

fn read_json(key: &str) -> serde_json::Map<String, Value> {
    ui_settings::load().json(key).and_then(|v| v.as_object().cloned()).unwrap_or_default()
}

/// saveLauncherPref / saveUiSettings: o cheie din nexusdeck_ui_config (sau din starea Big Picture)
fn save_key(ui: &AppWindow, store: &str, key: &str, value: Value) {
    let mut obj = read_json(store);
    obj.insert(key.into(), value);
    if let Err(e) = ui_settings::set(store, Some(&Value::Object(obj).to_string())) {
        dtoast(ui, &tv("toast.error_generic", &[("err", &e)]), 2);
    }
}

pub fn open(ui: &AppWindow) {
    let d = ui.global::<Desk>();
    d.set_add_menu(false);
    d.set_ctx_open(false);
    let cfg = read_json(UI_KEY);
    let sys = read_json(SYS_KEY);
    let b = |o: &serde_json::Map<String, Value>, k: &str, def: bool| o.get(k).and_then(Value::as_bool).unwrap_or(def);
    let s = |k: &str| cfg.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    d.set_cfg_start_bp(b(&cfg, "startInBp", false));
    d.set_cfg_min_launch(b(&cfg, "minimizeOnLaunch", true));
    let speed = cfg.get("speedLimitMb").and_then(Value::as_f64).unwrap_or(0.0);
    d.set_cfg_speed(if speed > 0.0 { format!("{speed}") } else { String::new() }.into());
    d.set_cfg_ge_notify(b(&cfg, "geNotify", true));
    d.set_cfg_global_gm(b(&sys, "globalGamemode", true));
    d.set_cfg_global_mh(b(&sys, "globalMangohud", true));
    d.set_cfg_shader_index(if b(&cfg, "shaderAsync", true) { 0 } else { 1 });
    d.set_cfg_games_dir(s("gamesDir").into());
    d.set_cfg_prefix_dir(s("prefixDir").into());
    d.set_cfg_glass(b(&cfg, "glassmorphism", true));
    d.set_cfg_monitor(b(&cfg, "resourceMonitor", true));
    let font = cfg.get("fontSize").and_then(Value::as_str).unwrap_or("base");
    d.set_cfg_font_index(FONT_SIZES.iter().position(|f| *f == font).unwrap_or(1) as i32);
    let scale = cfg.get("uiScale").map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())).unwrap_or_else(|| "100".into());
    d.set_cfg_scale_index(UI_SCALES.iter().position(|f| *f == scale).unwrap_or(1) as i32);
    let lang = with_state(|s| s.lang.clone()).unwrap_or_default();
    d.set_cfg_lang_index(if lang == "ro" { 1 } else { 0 });
    // Tray-ul (get_tray_settings)
    let tray: Value = std::fs::read_to_string(tray_path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
    d.set_cfg_close_tray(tray["close_to_tray"].as_bool().unwrap_or(true));
    d.set_cfg_start_bg(tray["start_in_background"].as_bool().unwrap_or(false));
    show_backup(ui, &backup::get_backup_folder());
    d.set_cfg_backup_busy(false);
    if d.get_cfg_tab().is_empty() {
        d.set_cfg_tab("general".into());
    }
    d.set_modal("config".into());
}

fn show_backup(ui: &AppWindow, info: &backup::BackupFolderInfo) {
    let d = ui.global::<Desk>();
    d.set_cfg_backup_dir(info.path.clone().into());
    d.set_cfg_backup_default(info.is_default);
}

pub fn action(ui: &AppWindow, action: &str) {
    let d = ui.global::<Desk>();
    let (verb, arg) = action.split_once(':').unwrap_or((action, ""));
    match verb {
        "tab" => d.set_cfg_tab(arg.into()),
        "close" => d.set_modal(SharedString::new()),
        // Salvare: doar tray-ul (restul se salvează la fiecare schimbare, ca în aplicație)
        "save" => {
            let mut obj: serde_json::Map<String, Value> =
                std::fs::read_to_string(tray_path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
            obj.insert("close_to_tray".into(), json!(d.get_cfg_close_tray()));
            obj.insert("start_in_background".into(), json!(d.get_cfg_start_bg()));
            let _ = std::fs::create_dir_all(library::config_dir());
            let res = std::fs::write(tray_path(), Value::Object(obj).to_string())
                .map_err(|e| e.to_string())
                .and_then(|_| crate::tray::set_autostart(d.get_cfg_start_bg()));
            if let Err(e) = res {
                dtoast(ui, &tv("toast.error_generic", &[("err", &e)]), 2);
            }
            d.set_modal(SharedString::new());
        }
        "updates" => check_updates(ui),
        "update-open" => {
            let url = d.get_cfg_upd_url().to_string();
            if !url.is_empty() {
                std::thread::spawn(move || {
                    if let Ok(mut c) = std::process::Command::new("xdg-open").arg(&url).spawn() {
                        let _ = c.wait();
                    }
                });
            }
        }
        "startInBp" => save_key(ui, UI_KEY, "startInBp", json!(d.get_cfg_start_bp())),
        "minimizeOnLaunch" => {
            let on = d.get_cfg_min_launch();
            with_state(|s| s.minimize_on_launch = on);
            save_key(ui, UI_KEY, "minimizeOnLaunch", json!(on));
        }
        "geNotify" => save_key(ui, UI_KEY, "geNotify", json!(d.get_cfg_ge_notify())),
        "speed" => {
            let mb = d.get_cfg_speed().trim().replace(',', ".").parse::<f64>().unwrap_or(0.0).max(0.0);
            d.set_cfg_speed(if mb > 0.0 { format!("{mb}") } else { String::new() }.into());
            save_key(ui, UI_KEY, "speedLimitMb", json!(mb));
            nexusdeck_core::throttle::set_limit((mb * 1024.0 * 1024.0).round() as u64);
        }
        "globalGamemode" => {
            let on = d.get_cfg_global_gm();
            with_state(|s| s.global_gamemode = on);
            save_key(ui, SYS_KEY, "globalGamemode", json!(on));
        }
        "globalMangohud" => {
            let on = d.get_cfg_global_mh();
            with_state(|s| s.global_mangohud = on);
            save_key(ui, SYS_KEY, "globalMangohud", json!(on));
        }
        "shaderAsync" => {
            let on = d.get_cfg_shader_index() == 0;
            with_state(|s| s.shader_async = on);
            save_key(ui, UI_KEY, "shaderAsync", json!(on));
        }
        "gamesDir" | "prefixDir" => {
            let value = if verb == "gamesDir" { d.get_cfg_games_dir() } else { d.get_cfg_prefix_dir() }.trim().to_string();
            let opt = Some(value.clone()).filter(|v| !v.is_empty());
            with_state(|s| if verb == "gamesDir" { s.games_dir = opt } else { s.prefix_dir = opt });
            save_key(ui, UI_KEY, verb, json!(value));
        }
        "browse" => {
            let key = arg.to_string();
            gamecfg::pick(ui, vec!["--getexistingdirectory".into(), gamecfg::home()], vec!["--file-selection".into(), "--directory".into()], move |ui, path| {
                let d = ui.global::<Desk>();
                if key == "gamesDir" {
                    d.set_cfg_games_dir(path.into());
                } else {
                    d.set_cfg_prefix_dir(path.into());
                }
                self::action(ui, &key);
            });
        }
        "backup-browse" => gamecfg::pick(ui, vec!["--getexistingdirectory".into(), gamecfg::home()], vec!["--file-selection".into(), "--directory".into()], |ui, path| {
            change_backup(ui, Some(path));
        }),
        "backup-default" => change_backup(ui, None),
        "glassmorphism" => {
            save_key(ui, UI_KEY, "glassmorphism", json!(d.get_cfg_glass()));
            crate::apply_ui_prefs(ui, &Value::Object(read_json(UI_KEY)));
        }
        "resourceMonitor" => {
            let on = d.get_cfg_monitor();
            d.set_show_stats(on);
            save_key(ui, UI_KEY, "resourceMonitor", json!(on));
        }
        "fontSize" => {
            save_key(ui, UI_KEY, "fontSize", json!(FONT_SIZES[d.get_cfg_font_index().clamp(0, 3) as usize]));
            crate::apply_ui_prefs(ui, &Value::Object(read_json(UI_KEY)));
        }
        "uiScale" => {
            save_key(ui, UI_KEY, "uiScale", json!(UI_SCALES[d.get_cfg_scale_index().clamp(0, 3) as usize]));
            crate::apply_ui_prefs(ui, &Value::Object(read_json(UI_KEY)));
        }
        "lang" => {
            let lang = if d.get_cfg_lang_index() == 1 { "ro" } else { "en" };
            match ui_settings::set("nexus_language", Some(lang)) {
                Ok(()) => {
                    crate::set_language(ui, lang);
                    dtoast(ui, &t("toast.lang_changed"), 1);
                }
                Err(e) => dtoast(ui, &tv("toast.error_generic", &[("err", &e)]), 2),
            }
        }
        "export" => export(ui),
        "import" => import(ui),
        "deps" => {
            ui.global::<Desk>().set_modal(SharedString::new());
            super::deps::open(ui, true);
        }
        _ => {}
    }
}

/// set_backup_folder: mută backup-urile existente
fn change_backup(ui: &AppWindow, path: Option<String>) {
    let d = ui.global::<Desk>();
    d.set_cfg_backup_busy(true);
    stores::bg(ui, move || nexusdeck_core::events::block_on(backup::set_backup_folder(path)), |ui, res| {
        ui.global::<Desk>().set_cfg_backup_busy(false);
        match res {
            Ok(r) => {
                show_backup(ui, &r.info);
                if r.left_behind > 0 {
                    dtoast(ui, &tv("toast.backup_dir_partial", &[("moved", &r.moved.to_string()), ("left", &r.left_behind.to_string())]), 3);
                } else {
                    dtoast(ui, &tv("toast.backup_dir_changed", &[("n", &r.moved.to_string())]), 1);
                }
            }
            Err(e) if e.contains("ERR_BACKUP_DIR_NESTED") => dtoast(ui, &t("toast.backup_dir_nested"), 2),
            Err(e) if e.contains("ERR_BACKUP_DIR_NOT_WRITABLE") => dtoast(ui, &t("toast.backup_dir_not_writable"), 2),
            Err(e) => dtoast(ui, &tv("toast.error_generic", &[("err", &e)]), 2),
        }
    });
}

fn appdata_error(e: &str) -> String {
    if e.contains("ERR_IMPORT_INVALID") {
        t("toast.appdata_invalid")
    } else if e.contains("ERR_IMPORT_NEWER") {
        t("toast.appdata_newer")
    } else {
        tv("toast.error_generic", &[("err", e)])
    }
}

/// export_app_data: biblioteca, setările backend-ului și cheile interfeței
fn export(ui: &AppWindow) {
    let start = format!("{}/{}", gamecfg::home(), appdata::default_export_name());
    gamecfg::pick(ui, vec!["--getsavefilename".into(), start.clone(), "*.json".into()], vec!["--file-selection".into(), "--save".into(), format!("--filename={start}")], |ui, path| {
        let values = ui_settings::load();
        let mut obj = serde_json::Map::new();
        for k in EXPORTED_UI_KEYS {
            if let Some(v) = values.get(k) {
                obj.insert(k.into(), json!(v));
            }
        }
        let version = ui.global::<Desk>().get_version().trim_start_matches('v').to_string();
        match appdata::export_to(std::path::Path::new(&path), &version, Value::Object(obj)) {
            Ok(()) => dtoast(ui, &t("toast.appdata_exported"), 1),
            Err(e) => dtoast(ui, &appdata_error(&e), 2),
        }
    });
}

/// pick_app_data_import + apply_app_data_import
fn import(ui: &AppWindow) {
    gamecfg::pick(ui, vec!["--getopenfilename".into(), gamecfg::home(), "*.json".into()], vec!["--file-selection".into()], |ui, path| {
        let summary = match appdata::read_summary(std::path::Path::new(&path)) {
            Ok(s) => s,
            Err(e) => return dtoast(ui, &appdata_error(&e), 2),
        };
        let date = chrono::DateTime::from_timestamp(summary.exported_at as i64, 0)
            .map(|d| d.with_timezone(&chrono::Local).format("%d.%m.%Y").to_string())
            .unwrap_or_else(|| "?".into());
        let version = if summary.app_version.is_empty() { "?".to_string() } else { summary.app_version.clone() };
        let msg = tv("modal.cfg.appdata_confirm", &[("games", &summary.games.to_string()), ("date", &date), ("version", &version)]);
        gamecfg::confirm(ui, &msg, false, None, move |ui| match appdata::apply_import(std::path::Path::new(&summary.path)) {
            Ok(values) => {
                for k in EXPORTED_UI_KEYS {
                    if let Some(v) = values.get(k).and_then(Value::as_str) {
                        let _ = ui_settings::set(k, Some(v));
                    }
                }
                // Biblioteca importată, fără repornire
                if let Ok(games) = library::load_games() {
                    with_state(|s| s.games = games);
                    refresh(ui);
                    rebuild_rows(ui);
                }
                dtoast(ui, &t("toast.appdata_imported"), 1);
            }
            Err(e) => dtoast(ui, &appdata_error(&e), 2),
        });
    });
}

// ---------------------------------------------------------------------------------------------
// Actualizări: cea mai nouă versiune native-v* din GitHub Releases față de versiunea curentă
// ---------------------------------------------------------------------------------------------

const RELEASES_API: &str = "https://api.github.com/repos/mavericul/nexus-deck/releases?per_page=40";

/// „2.0.0-beta.1” → ([2,0,0], Some(["beta", "1"])); fără sufix e mai nou decât orice pre-release
fn parse_version(v: &str) -> ([u64; 3], Option<Vec<String>>) {
    let v = v.trim().trim_start_matches('v');
    let (core, pre) = match v.split_once('-') {
        Some((c, p)) => (c, Some(p.split('.').map(str::to_string).collect())),
        None => (v, None),
    };
    let mut n = [0u64; 3];
    for (i, part) in core.split('.').take(3).enumerate() {
        n[i] = part.parse().unwrap_or(0);
    }
    (n, pre)
}

pub(crate) fn version_newer(a: &str, b: &str) -> bool {
    use std::cmp::Ordering;
    let (an, ap) = parse_version(a);
    let (bn, bp) = parse_version(b);
    match an.cmp(&bn) {
        Ordering::Greater => return true,
        Ordering::Less => return false,
        Ordering::Equal => {}
    }
    match (ap, bp) {
        (None, Some(_)) => true,
        (Some(_), None) | (None, None) => false,
        (Some(x), Some(y)) => {
            for (p, q) in x.iter().zip(y.iter()) {
                let o = match (p.parse::<u64>(), q.parse::<u64>()) {
                    (Ok(i), Ok(j)) => i.cmp(&j),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    _ => p.cmp(q),
                };
                if o != Ordering::Equal {
                    return o == Ordering::Greater;
                }
            }
            x.len() > y.len()
        }
    }
}

/// (versiunea, pagina release-ului) celei mai noi versiuni native publicate
fn latest_native_release() -> Result<Option<(String, String)>, String> {
    let text = ureq::get(RELEASES_API)
        .header("User-Agent", "NexusDeck-Launcher")
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let list: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let mut best: Option<(String, String)> = None;
    for r in list.as_array().into_iter().flatten() {
        if r["draft"].as_bool() == Some(true) {
            continue;
        }
        let Some(ver) = r["tag_name"].as_str().and_then(|t| t.strip_prefix("native-v")) else { continue };
        let url = r["html_url"].as_str().unwrap_or("").to_string();
        if best.as_ref().map_or(true, |(b, _)| version_newer(ver, b)) {
            best = Some((ver.to_string(), url));
        }
    }
    Ok(best)
}

fn check_updates(ui: &AppWindow) {
    let d = ui.global::<Desk>();
    if d.get_cfg_upd_busy() {
        return;
    }
    d.set_cfg_upd_busy(true);
    d.set_cfg_upd_url(SharedString::new());
    d.set_cfg_upd_state(0);
    d.set_cfg_upd_status(t("modal.cfg.checking_github").into());
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let res = latest_native_release();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            let d = ui.global::<Desk>();
            d.set_cfg_upd_busy(false);
            let cur = env!("CARGO_PKG_VERSION");
            match res {
                Ok(Some((ver, url))) if version_newer(&ver, cur) => {
                    // textul are un <span> pentru aplicația web; aici e text simplu
                    let html = tv("modal.cfg.update_available_html", &[("version", &ver)]);
                    let mut plain = String::new();
                    let mut tag = false;
                    for c in html.chars() {
                        match c {
                            '<' => tag = true,
                            '>' => tag = false,
                            c if !tag => plain.push(c),
                            _ => {}
                        }
                    }
                    d.set_cfg_upd_status(plain.into());
                    d.set_cfg_upd_state(1);
                    d.set_cfg_upd_url(url.into());
                    dtoast(&ui, &tv("toast.update_available", &[("version", &ver)]), 0);
                }
                Ok(_) => {
                    d.set_cfg_upd_status(t("modal.cfg.latest_version").into());
                    d.set_cfg_upd_state(2);
                }
                Err(_) => {
                    d.set_cfg_upd_status(t("modal.cfg.check_failed").into());
                    d.set_cfg_upd_state(3);
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::version_newer;
    #[test]
    fn versions() {
        assert!(version_newer("2.0.0", "2.0.0-beta.1"));
        assert!(version_newer("2.0.0-beta.2", "2.0.0-beta.1"));
        assert!(version_newer("2.0.0-beta.10", "2.0.0-beta.9"));
        assert!(version_newer("2.0.0-rc.1", "2.0.0-beta.3"));
        assert!(version_newer("2.1.0", "2.0.9"));
        assert!(!version_newer("2.0.0-beta.1", "2.0.0-beta.1"));
        assert!(!version_newer("1.9.9", "2.0.0-beta.1"));
    }
}
