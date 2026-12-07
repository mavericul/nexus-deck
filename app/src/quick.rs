// Setările rapide (View / Select), ca drawer-ul din Big Picture-ul aplicației: Acces rapid, Rețea,
// Sistem, Temă, Alimentare. Volumul, luminozitatea, Wi-Fi-ul, Bluetooth-ul și alimentarea trec prin
// nexusdeck-core (wpctl, brightnessctl, nmcli, rfkill, systemctl), ca în aplicație.
//
// Comutatoarele interfeței (MangoHud / GameMode global, sunete, lumina nocturnă, FPS) se salvează în
// nexus_bp_system_state_v1, iar tema aleasă în nexus_theme_config (settings.json), ca în aplicație.

use super::*;
use nexusdeck_core::{quick_settings, sysdeps};

const SET_TABS: [(&str, &str); 5] = [
    ("quick", "bp.settings.tab.quick"),
    ("network", "bp.settings.tab.network"),
    ("system", "bp.settings.tab.system"),
    ("theme", "bp.settings.tab.theme"),
    ("power", "bp.settings.tab.power"),
];

/// Filele afișate: pe Windows fără Rețea (Wi-Fi / Bluetooth se controlează prin nmcli / rfkill)
fn set_tabs() -> Vec<(&'static str, &'static str)> {
    SET_TABS.iter().copied().filter(|(id, _)| !(crate::win_ui() && *id == "network")).collect()
}

/// Rândurile care țin doar de Linux (BP_LINUX_ONLY_ITEMS din aplicație)
const LINUX_ONLY: [&str; 8] = ["brightness", "volume", "mute_audio", "global_mangohud", "global_gamemode", "wifi_toggle", "bt_toggle", "check_dependencies"];

#[derive(Default)]
pub struct QuickState {
    pub volume: u8,
    pub muted: bool,
    pub has_brightness: bool,
    pub brightness: u8,
    pub wifi: bool,
    pub wifi_ssid: String,
    pub bt: bool,
    pub night_light: bool,
    pub fps_overlay: bool,
    /// Rezultatul verificării dependențelor (textul de sub buton)
    pub deps: Option<String>,
    /// Tema aplicată acum (ID-ul presetului sau al temei salvate)
    pub theme_id: String,
    /// Tema din aplicație, dacă nu e un preset: (id, nume, culori)
    pub saved_theme: Option<(String, String, ui_settings::ThemeColors)>,
}

pub struct Drawer {
    tab: usize,
    sel: usize,
    /// Acțiunea care cere a doua apăsare (repornire / oprire)
    armed: Option<String>,
}

fn item(kind: &str, label: String, sub: String) -> SetItem {
    SetItem {
        kind: kind.into(),
        label: label.into(),
        sub: sub.into(),
        value: 0,
        on: false,
        tone: SharedString::new(),
        sw_a: Color::default(),
        sw_b: Color::default(),
        badge: SharedString::new(),
        active: false,
    }
}

fn items(s: &State) -> Vec<(String, SetItem)> {
    let mut v = all_items(s);
    if crate::win_ui() {
        v.retain(|(id, _)| !LINUX_ONLY.contains(&id.as_str()));
    }
    v
}

fn all_items(s: &State) -> Vec<(String, SetItem)> {
    let t = |k: &str| s.tr.t(k);
    let q = &s.quick;
    let Some(d) = s.drawer.as_ref() else { return Vec::new() };
    let toggle = |id: &str, label: &str, sub: &str, on: bool| {
        let mut it = item("toggle", t(label), t(sub));
        it.on = on;
        (id.to_string(), it)
    };
    let action = |id: &str, label: &str, sub: String, tone: &str| {
        let mut it = item("action", t(label), sub);
        it.tone = tone.into();
        if d.armed.as_deref() == Some(id) {
            it.sub = format!("{} — {}", it.sub, t("bp.opt.confirm_again")).into();
        }
        (id.to_string(), it)
    };
    match set_tabs()[d.tab].0 {
        "quick" => {
            let mut v = Vec::new();
            if q.has_brightness {
                let mut it = item("slider", t("bp.settings.brightness"), String::new());
                it.value = q.brightness as i32;
                v.push(("brightness".to_string(), it));
            }
            let mut it = item("slider", t("bp.settings.volume"), String::new());
            it.value = q.volume as i32;
            v.push(("volume".to_string(), it));
            v.push(toggle("mute_audio", "bp.settings.mute_audio", "bp.settings.mute_audio_sub", q.muted));
            v.push(toggle("night_light", "bp.settings.night_light", "bp.settings.night_light_sub", q.night_light));
            v.push(toggle("fps_overlay", "bp.settings.fps_overlay", "bp.settings.fps_overlay_sub", q.fps_overlay));
            v.push(toggle("global_mangohud", "bp.settings.global_mangohud", "bp.settings.global_mangohud_sub", s.global_mangohud));
            v.push(toggle("global_gamemode", "bp.settings.global_gamemode", "bp.settings.global_gamemode_sub", s.global_gamemode));
            v.push(toggle("nav_sounds", "bp.settings.nav_sounds", "bp.settings.nav_sounds_sub", s.sounds));
            v
        }
        "network" => {
            let mut wifi = toggle("wifi_toggle", "bp.settings.wifi", "", q.wifi);
            wifi.1.sub = if q.wifi { format!("{}: {}", t("bp.settings.connected"), q.wifi_ssid) } else { t("bp.settings.disconnected") }.into();
            let mut bt = toggle("bt_toggle", "bp.settings.bluetooth", "", q.bt);
            bt.1.sub = if q.bt { "Bluetooth".to_string() } else { t("bp.settings.disabled") }.into();
            vec![wifi, bt]
        }
        "system" => vec![
            // Actualizarea aplicației: verificare sau, dacă există o versiune nouă, Download & Restart
            {
                use crate::desktop::appupdate;
                match appupdate::pending() {
                    Some(rel) => {
                        let sub = match appupdate::progress() {
                            Some(p) => format!("{} {p}%", t("modal.cfg.downloading_update")),
                            None => s.tr.tv("bp.settings.update_ready_sub", &[("version", &rel.version)]),
                        };
                        action("app_update", "bp.settings.download_and_restart", sub, "warn")
                    }
                    None => action(
                        "check_updates",
                        "bp.settings.check_updates",
                        format!("{}: v{}", t("bp.settings.current_version"), env!("CARGO_PKG_VERSION")),
                        "",
                    ),
                }
            },
            action("check_dependencies", "bp.settings.check_dependencies", q.deps.clone().unwrap_or_else(|| t("bp.settings.check_deps_sub")), ""),
            action("reload_ui", "bp.settings.reload_ui", t("bp.settings.reload_ui_sub"), ""),
        ],
        "theme" => {
            let mut v = Vec::new();
            let mut push = |id: String, name: String, group: &str, c: &ui_settings::ThemeColors| {
                let mut it = item("theme", name, format!("{} • {}", t(group), if c.light { "LIGHT" } else { "DARK" }));
                it.sw_a = parse_color(&c.accent);
                it.sw_b = parse_color(&c.glow);
                it.active = q.theme_id == id;
                it.badge = if it.active { t("bp.settings.theme.active") } else { "›".into() }.into();
                v.push((format!("theme:{id}"), it));
            };
            for (id, name) in ui_settings::PRESETS {
                push(id.to_string(), name.to_string(), "bp.settings.theme.presets", &ui_settings::preset_theme(id));
            }
            // Toate temele proprii din Theme Centre (nexus_custom_themes), ca în galeria din desktop
            let customs = ui_settings::load().json("nexus_custom_themes").and_then(|v| v.as_array().cloned()).unwrap_or_default();
            let mut seen = Vec::new();
            for cfg in &customs {
                let Some(id) = cfg.get("id").and_then(Value::as_str).filter(|i| !i.is_empty()) else { continue };
                let name = cfg.get("name").and_then(Value::as_str).unwrap_or(id);
                push(id.to_string(), name.to_string(), "bp.settings.theme.custom", &ui_settings::colors_from_config(cfg));
                seen.push(id.to_string());
            }
            // Tema activă care nu e nici preset, nici salvată în listă (ex. una importată)
            if let Some((id, name, c)) = q.saved_theme.as_ref().filter(|(id, _, _)| !seen.contains(id)) {
                push(id.clone(), name.clone(), "bp.settings.theme.custom", c);
            }
            v
        }
        _ => vec![
            action("sleep", "bp.settings.sleep", t("bp.settings.sleep_sub"), ""),
            action("reboot", "bp.settings.reboot", t("bp.settings.reboot_sub"), "warn"),
            action("shutdown", "bp.settings.shutdown", t("bp.settings.shutdown_sub"), "danger"),
            action("exit_bp", "bp.settings.exit_bp", t("bp.settings.exit_bp_sub"), ""),
            action("restart_app", "bp.settings.restart_app", t("bp.settings.restart_app_sub"), "warn"),
            action("quit_app", "bp.settings.quit_app", t("bp.settings.quit_app_sub"), "danger"),
        ],
    }
}

/// Reface lista dacă setările rapide sunt deschise (progresul unei actualizări, rezultatul verificării)
pub fn refresh(ui: &AppWindow) {
    if with_state(|s| s.drawer.is_some()).unwrap_or(false) {
        render(ui);
    }
}

pub fn render(ui: &AppWindow) {
    with_state(|s| {
        let Some(d) = s.drawer.as_ref() else {
            ui.set_settings_open(false);
            return;
        };
        let (tab, sel) = (d.tab, d.sel);
        let list: Vec<SetItem> = items(s).into_iter().map(|(_, it)| it).collect();
        let sel = sel.min(list.len().saturating_sub(1));
        if let Some(d) = s.drawer.as_mut() {
            d.sel = sel;
        }
        ui.set_settings_items(ModelRc::from(Rc::new(VecModel::from(list))));
        ui.set_settings_tab(tab as i32);
        ui.set_settings_sel(sel as i32);
        ui.set_settings_tab_label(s.tr.t(set_tabs()[tab].1).to_uppercase().into());
        ui.set_settings_open(true);
    });
}

pub fn open(ui: &AppWindow) {
    with_state(|s| {
        sound(s, "select");
        s.drawer = Some(Drawer { tab: 0, sel: 0, armed: None });
        ui.set_settings_title(s.tr.t("bp.settings.title").into());
    });
    render(ui);
    refresh_system(ui.as_weak(), 0);
}

pub fn close(ui: &AppWindow) {
    with_state(|s| {
        sound(s, "back");
        s.drawer = None;
    });
    ui.set_settings_open(false);
}

/// Volumul, luminozitatea, Wi-Fi-ul și Bluetooth-ul reale (după `delay_ms`)
fn refresh_system(weak: slint::Weak<AppWindow>, delay_ms: u64) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(delay_ms));
        let Ok(sys) = nexusdeck_core::events::block_on(quick_settings::get_quick_system_settings()) else { return };
        let _ = slint::invoke_from_event_loop(move || {
            with_state(|s| {
                let q = &mut s.quick;
                q.volume = sys.volume;
                q.muted = sys.muted;
                q.has_brightness = sys.has_brightness;
                q.brightness = sys.brightness;
                q.wifi = sys.wifi_enabled;
                q.wifi_ssid = sys.wifi_ssid.clone();
                q.bt = sys.bt_enabled;
            });
            if let Some(ui) = weak.upgrade() {
                render(&ui);
            }
        });
    });
}

/// Rulează o comandă de sistem pe alt fir; o eroare ajunge ca toast
fn system_call(ui: &AppWindow, f: impl FnOnce() -> Result<(), String> + Send + 'static) {
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        if let Err(e) = f() {
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    toast(&ui, &trv("toast.error_generic", &[("err", &e)]));
                }
            });
        }
    });
}

fn block<F: std::future::Future<Output = Result<(), String>>>(f: F) -> Result<(), String> {
    nexusdeck_core::events::block_on(f)
}

pub fn nav(ui: &AppWindow, dx: i32, dy: i32) {
    let slider = with_state(|s| {
        let d = s.drawer.as_ref()?;
        let list = items(s);
        let is_slider = list.get(d.sel).is_some_and(|(_, it)| it.kind == "slider");
        let n = list.len().max(1);
        let d = s.drawer.as_mut()?;
        d.armed = None;
        if dy != 0 {
            d.sel = (d.sel as i32 + dy.signum()).rem_euclid(n as i32) as usize;
            sound(s, "move");
            return Some(false);
        }
        Some(is_slider)
    })
    .flatten();
    match slider {
        // Stânga / dreapta: pe un slider îl ajustează, altfel schimbă fila (ca în aplicație)
        Some(true) if dx != 0 => adjust(ui, dx.signum()),
        Some(false) if dx != 0 => switch_tab(ui, dx.signum()),
        _ => render(ui),
    }
}

pub fn switch_tab(ui: &AppWindow, dir: i32) {
    with_state(|s| {
        if let Some(d) = s.drawer.as_mut() {
            d.tab = (d.tab as i32 + dir).rem_euclid(set_tabs().len() as i32) as usize;
            d.sel = 0;
            d.armed = None;
        }
        sound(s, "tab");
    });
    render(ui);
}

pub fn tab_clicked(ui: &AppWindow, tab: usize) {
    with_state(|s| {
        if let Some(d) = s.drawer.as_mut() {
            d.tab = tab.min(set_tabs().len() - 1);
            d.sel = 0;
            d.armed = None;
        }
        sound(s, "tab");
    });
    render(ui);
}

pub fn picked(ui: &AppWindow, i: usize) {
    with_state(|s| {
        if let Some(d) = s.drawer.as_mut() {
            if d.sel != i {
                d.armed = None;
            }
            d.sel = i;
        }
    });
    activate(ui);
}

fn adjust(ui: &AppWindow, dir: i32) {
    let picked = with_state(|s| {
        let d = s.drawer.as_ref()?;
        let (id, _) = items(s).into_iter().nth(d.sel)?;
        let q = &mut s.quick;
        let value = match id.as_str() {
            "volume" => {
                q.volume = (q.volume as i32 + dir * 5).clamp(0, 100) as u8;
                q.muted = false;
                q.volume
            }
            "brightness" => {
                q.brightness = (q.brightness as i32 + dir * 5).clamp(10, 100) as u8;
                q.brightness
            }
            _ => return None,
        };
        sound(s, "move");
        Some((id, value))
    })
    .flatten();
    let Some((id, value)) = picked else { return };
    if id == "volume" {
        system_call(ui, move || block(quick_settings::set_system_volume(value)));
    } else {
        system_call(ui, move || block(quick_settings::set_screen_brightness(value)));
    }
    render(ui);
}

pub fn activate(ui: &AppWindow) {
    let picked = with_state(|s| {
        let d = s.drawer.as_ref()?;
        let sel = d.sel;
        let armed = d.armed.clone();
        let (id, it) = items(s).into_iter().nth(sel)?;
        Some((id, it.kind.to_string(), armed))
    })
    .flatten();
    let Some((id, kind, armed)) = picked else { return };
    if kind == "slider" {
        return adjust(ui, 1);
    }
    play_sound("select");

    if let Some(theme_id) = id.strip_prefix("theme:") {
        // O temă proprie din Theme Centre: se aplică și se salvează ca acolo
        if crate::desktop::apply_custom_theme(ui, theme_id) {
            return render(ui);
        }
        let colors = with_state(|s| match &s.quick.saved_theme {
            Some((sid, _, c)) if sid == theme_id => c.clone(),
            _ => ui_settings::preset_theme(theme_id),
        });
        if let Some(c) = colors {
            apply_theme(ui, &c);
            with_state(|s| s.quick.theme_id = theme_id.to_string());
            // Un preset se salvează ca în Theme Centre; tema proprie e deja cea salvată
            if let Some(cfg) = ui_settings::preset_config(theme_id) {
                let _ = ui_settings::set("nexus_theme_config", Some(&cfg.to_string()));
            }
        }
        return render(ui);
    }

    match id.as_str() {
        "mute_audio" => {
            let muted = with_state(|s| {
                s.quick.muted = !s.quick.muted;
                s.quick.muted
            })
            .unwrap_or(false);
            system_call(ui, move || block(quick_settings::toggle_system_mute(muted)));
        }
        "night_light" => {
            let on = with_state(|s| {
                s.quick.night_light = !s.quick.night_light;
                s.quick.night_light
            })
            .unwrap_or(false);
            ui.set_night_light(on);
            save_flag("nightLight", on);
        }
        "fps_overlay" => {
            let on = with_state(|s| {
                s.quick.fps_overlay = !s.quick.fps_overlay;
                s.quick.fps_overlay
            })
            .unwrap_or(false);
            ui.set_fps_overlay(on);
            save_flag("fpsOverlay", on);
        }
        "global_mangohud" => {
            if let Some(on) = with_state(|s| {
                s.global_mangohud = !s.global_mangohud;
                s.global_mangohud
            }) {
                save_flag("globalMangohud", on);
            }
        }
        "global_gamemode" => {
            if let Some(on) = with_state(|s| {
                s.global_gamemode = !s.global_gamemode;
                s.global_gamemode
            }) {
                save_flag("globalGamemode", on);
            }
        }
        "nav_sounds" => {
            if let Some(on) = with_state(|s| {
                s.sounds = !s.sounds;
                sound(s, "select");
                s.sounds
            }) {
                save_flag("navSounds", on);
            }
        }
        "wifi_toggle" | "bt_toggle" => {
            let wifi = id == "wifi_toggle";
            let on = with_state(|s| {
                let v = if wifi { &mut s.quick.wifi } else { &mut s.quick.bt };
                *v = !*v;
                *v
            })
            .unwrap_or(false);
            system_call(ui, move || if wifi { block(quick_settings::toggle_wifi(on)) } else { block(quick_settings::toggle_bluetooth(on)) });
            // Conexiunea are nevoie de o clipă ca să se stabilizeze
            refresh_system(ui.as_weak(), 2500);
            update_device_status(ui.as_weak());
        }
        "check_updates" => crate::desktop::appupdate::check(ui, crate::desktop::appupdate::Origin::Quick),
        "app_update" => {
            if crate::desktop::appupdate::progress().is_none() {
                crate::desktop::appupdate::install(ui);
            }
        }
        "check_dependencies" => {
            let weak = ui.as_weak();
            with_state(|s| s.quick.deps = Some("…".into()));
            std::thread::spawn(move || {
                let res = nexusdeck_core::events::block_on(sysdeps::check_system_dependencies());
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| {
                        s.quick.deps = Some(match res {
                            Ok(r) if r.all_installed => s.tr.t("bp.settings.deps_all_installed"),
                            Ok(r) => {
                                let missing: Vec<String> = r.dependencies.iter().filter(|d| !d.installed).map(|d| d.name.clone()).collect();
                                format!("{} ({})", s.tr.tv("bp.settings.deps_missing", &[("count", &missing.len().to_string())]), missing.join(", "))
                            }
                            Err(e) => e,
                        })
                    });
                    if let Some(ui) = weak.upgrade() {
                        render(&ui);
                    }
                });
            });
        }
        "reload_ui" => {
            // Biblioteca din nou de pe disc (ce a schimbat aplicația între timp)
            let (games, _) = load_library();
            with_state(|s| {
                s.games = games;
                s.images.clear();
                rebuild_rows_in(ui, s, false, None);
            });
            close(ui);
        }
        "sleep" | "reboot" | "shutdown" => {
            // Repornirea și oprirea cer a doua apăsare (aplicația cere confirmare)
            if id != "sleep" && armed.as_deref() != Some(id.as_str()) {
                with_state(|s| {
                    if let Some(d) = s.drawer.as_mut() {
                        d.armed = Some(id.clone());
                    }
                });
                return render(ui);
            }
            toast(
                ui,
                &tr(match id.as_str() {
                    "sleep" => "bp.settings.sleeping",
                    "reboot" => "bp.settings.rebooting",
                    _ => "bp.settings.shutting_down",
                }),
            );
            let action = id.clone();
            system_call(ui, move || block(quick_settings::system_power_action(action)));
            close(ui);
            return;
        }
        "exit_bp" | "quit_app" => {
            let _ = ui.hide();
            let _ = slint::quit_event_loop();
            return;
        }
        "restart_app" => {
            crate::restart_app(ui);
            return;
        }
        _ => {}
    }
    render(ui);
}

/// Un comutator din nexus_bp_system_state_v1 (aceeași cheie ca în Big Picture-ul aplicației)
fn save_flag(key: &str, on: bool) {
    const SYS_KEY: &str = "nexus_bp_system_state_v1";
    let mut state = match ui_settings::load().json(SYS_KEY) {
        Some(Value::Object(m)) => m,
        _ => serde_json::Map::new(),
    };
    state.insert(key.to_string(), Value::Bool(on));
    if let Err(e) = ui_settings::set(SYS_KEY, Some(&Value::Object(state).to_string())) {
        eprintln!("[nexusdeck] {SYS_KEY}: {e}");
    }
}
