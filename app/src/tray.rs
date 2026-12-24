// Iconița din tray, ca în vechea aplicație Tauri: Deschide NexusDeck, Lansare rapidă
// (primele 6 jocuri instalate după timpul de joc) și Ieșire. Cu „Închide în tray” fereastra doar se
// ascunde; cu „Pornește în fundal” nici nu apare la pornire. Pe Linux, prin libayatana-appindicator
// (aceeași ca aplicația), pe un fir GTK separat.

use crate::*;

/// Setările din tray_settings.json (get_tray_settings)
fn settings() -> (bool, bool) {
    let v: Value = std::fs::read_to_string(library::config_dir().join("tray_settings.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null);
    (v["close_to_tray"].as_bool().unwrap_or(true), v["start_in_background"].as_bool().unwrap_or(false))
}

/// tray_quick_launch_entries: (id, titlu)
fn entries(games: &[Game]) -> Vec<(String, String)> {
    let mut v: Vec<&Game> = games
        .iter()
        .filter(|g| {
            let exe = g.exe_path.trim();
            g.hidden != Some(true) && !exe.is_empty() && !exe.starts_with("steam://install/")
                && g.extra.get("is_installed").and_then(Value::as_bool) != Some(false)
        })
        .collect();
    v.sort_by_cached_key(|g| (std::cmp::Reverse(g.playtime_minutes.unwrap_or(0)), g.title.to_lowercase()));
    v.into_iter().take(6).map(|g| (g.id.clone(), g.title.clone())).collect()
}

/// Textele meniului, în limba aplicației. Merg în listă ca intrări „#…” (citite pe firul UI, unde
/// sunt traducerile), ca meniul să se refacă și la schimbarea limbii.
fn with_labels(mut list: Vec<(String, String)>) -> Vec<(String, String)> {
    for k in ["open", "quick", "empty", "quit"] {
        let v = tr(&format!("tray.{k}"));
        list.push((format!("#{k}"), v));
    }
    list
}

#[cfg(any(target_os = "linux", windows))]
fn build_menu(list: &[(String, String)]) -> tray_icon::menu::Menu {
    use tray_icon::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
    let label = |k: &str, def: &str| {
        list.iter().find(|(id, _)| id == &format!("#{k}")).map(|x| x.1.clone()).filter(|v| !v.is_empty()).unwrap_or_else(|| def.to_string())
    };
    let games: Vec<&(String, String)> = list.iter().filter(|(id, _)| !id.starts_with('#')).collect();
    let menu = Menu::new();
    let quick = Submenu::new(label("quick", "Quick Launch"), true);
    if games.is_empty() {
        let _ = quick.append(&MenuItem::with_id("tray_empty", label("empty", "No installed games"), false, None));
    }
    for (id, title) in games {
        let _ = quick.append(&MenuItem::with_id(format!("quick_launch:{id}"), title, true, None));
    }
    let _ = menu.append(&MenuItem::with_id("tray_show", label("open", "Open NexusDeck"), true, None));
    let _ = menu.append(&quick);
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&MenuItem::with_id("tray_quit", label("quit", "Quit NexusDeck"), true, None));
    menu
}

pub fn available() -> bool {
    imp::available()
}

/// La închiderea ferestrei: true = doar se ascunde (rămâne în tray)
pub fn keep_running() -> bool {
    imp::available() && settings().0
}

/// Pornește tray-ul; fereastra apare dacă nu s-a cerut pornirea în fundal (sau tray-ul lipsește)
pub fn start(ui: &AppWindow, start_hidden_allowed: bool) -> bool {
    let list = with_labels(with_state(|s| entries(&s.games)).unwrap_or_default());
    imp::start(ui, list);
    // Meniul urmează biblioteca (timpul de joc, jocuri noi / șterse)
    let weak = ui.as_weak();
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(3), move || {
        if weak.upgrade().is_some() {
            if let Some(list) = with_state(|s| entries(&s.games)) {
                imp::update(with_labels(list));
            }
        }
    });
    std::mem::forget(timer);
    let asked = std::env::args().any(|a| a == "--background" || a == "--minimized");
    start_hidden_allowed && (settings().1 || asked)
}

/// „Pornește în fundal” înseamnă și pornirea odată cu sesiunea: ~/.config/autostart/nexusdeck.desktop
/// (XDG autostart, îl citesc KDE, GNOME etc.). Exec e binarul care rulează acum.
#[cfg(windows)]
pub fn set_autostart(on: bool) -> Result<(), String> {
    // Pe Windows: HKCU\...\Run (pornirea odată cu sesiunea), prin reg.exe
    use std::os::windows::process::CommandExt;
    const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    const NO_WINDOW: u32 = 0x0800_0000;
    let mut cmd = std::process::Command::new("reg");
    if on {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        cmd.args(["add", KEY, "/v", "NexusDeck", "/t", "REG_SZ", "/f", "/d"]).arg(format!("\"{}\" --background", exe.display()));
    } else {
        cmd.args(["delete", KEY, "/v", "NexusDeck", "/f"]);
    }
    let out = cmd.creation_flags(NO_WINDOW).output().map_err(|e| e.to_string())?;
    // ștergerea unei valori care nu există nu e o eroare
    if on && !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn set_autostart(on: bool) -> Result<(), String> {
    let Some(dir) = dirs::config_dir().map(|d| d.join("autostart")) else { return Ok(()) };
    let path = dir.join("nexusdeck.desktop");
    if !on {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    }
    // Din AppImage: calea AppImage-ului, nu a binarului din montarea temporară
    let exe = nexusdeck_core::shortcuts::launcher_exe()?;
    let exe = exe.to_string_lossy();
    // Spațiile din cale trebuie puse între ghilimele în Exec
    let exe = if exe.contains(' ') { format!("\"{exe}\"") } else { exe.into_owned() };
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(
        &path,
        format!(
            "[Desktop Entry]\nType=Application\nName=NexusDeck\nComment=Game launcher\nExec={exe} --background\n\
             Icon=nexusdeck\nTerminal=false\nX-GNOME-Autostart-enabled=true\nX-KDE-autostart-after=panel\n"
        ),
    )
    .map_err(|e| e.to_string())
}

/// Acțiunile din meniu ajung pe firul UI
fn handle(ui: &AppWindow, id: &str) {
    match id {
        "tray_show" => instance::show_window(ui),
        "tray_quit" => {
            let _ = ui.hide();
            let _ = slint::quit_event_loop();
        }
        _ => {
            if let Some(game) = id.strip_prefix("quick_launch:") {
                instance::launch_by_id(ui, game);
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;
    use tray_icon::menu::MenuEvent;
    use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    static AVAILABLE: AtomicBool = AtomicBool::new(false);
    static LAST: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
    static PENDING: Mutex<Option<Vec<(String, String)>>> = Mutex::new(None);

    pub fn available() -> bool {
        AVAILABLE.load(Ordering::Relaxed)
    }


    fn icon() -> Option<tray_icon::Icon> {
        let img = image::load_from_memory(include_bytes!("../assets/icons/64x64.png")).ok()?.to_rgba8();
        let (w, h) = img.dimensions();
        tray_icon::Icon::from_rgba(img.into_raw(), w, h).ok()
    }

    pub fn start(ui: &AppWindow, list: Vec<(String, String)>) {
        let weak = ui.as_weak();
        MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
            let id = e.id().0.clone();
            let weak = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    handle(&ui, &id);
                }
            });
        }));
        let weak = ui.as_weak();
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                let weak = weak.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        instance::show_window(&ui);
                    }
                });
            }
        }));
        if let Ok(mut l) = LAST.lock() {
            *l = list.clone();
        }
        std::thread::spawn(move || {
            if gtk::init().is_err() {
                eprintln!("[nexusdeck] tray: GTK nu a pornit");
                return;
            }
            let mut b = TrayIconBuilder::new().with_menu(Box::new(build_menu(&list))).with_tooltip("NexusDeck Game Launcher").with_menu_on_left_click(false);
            if let Some(i) = icon() {
                b = b.with_icon(i);
            }
            let tray = match b.build() {
                Ok(t) => t,
                Err(e) => {
                    // Ca în aplicație: fără tray, închiderea ferestrei oprește programul
                    eprintln!("[nexusdeck] tray indisponibil: {e}");
                    return;
                }
            };
            AVAILABLE.store(true, Ordering::Relaxed);
            gtk::glib::timeout_add_local(std::time::Duration::from_millis(1000), move || {
                if let Some(list) = PENDING.lock().ok().and_then(|mut p| p.take()) {
                    tray.set_menu(Some(Box::new(build_menu(&list))));
                }
                gtk::glib::ControlFlow::Continue
            });
            gtk::main();
        });
    }

    /// Meniul se reface doar dacă intrările s-au schimbat (apply_tray_entries)
    pub fn update(list: Vec<(String, String)>) {
        let Ok(mut last) = LAST.lock() else { return };
        if *last == list {
            return;
        }
        *last = list.clone();
        if let Ok(mut p) = PENDING.lock() {
            *p = Some(list);
        }
    }
}

// Pe Windows, tray-icon merge pe firul principal: bucla de evenimente a ferestrei (winit) primește
// și mesajele iconiței, deci nu e nevoie de un fir separat
#[cfg(windows)]
mod imp {
    use super::*;
    use std::cell::RefCell;
    use tray_icon::menu::MenuEvent;
    use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

    thread_local! {
        static TRAY: RefCell<Option<TrayIcon>> = const { RefCell::new(None) };
        static LAST: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
    }

    pub fn available() -> bool {
        TRAY.with(|t| t.borrow().is_some())
    }


    fn icon() -> Option<tray_icon::Icon> {
        let img = image::load_from_memory(include_bytes!("../assets/icons/64x64.png")).ok()?.to_rgba8();
        let (w, h) = img.dimensions();
        tray_icon::Icon::from_rgba(img.into_raw(), w, h).ok()
    }

    pub fn start(ui: &AppWindow, list: Vec<(String, String)>) {
        let weak = ui.as_weak();
        MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
            let id = e.id().0.clone();
            let weak = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    handle(&ui, &id);
                }
            });
        }));
        let weak = ui.as_weak();
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                let weak = weak.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        instance::show_window(&ui);
                    }
                });
            }
        }));
        let mut b = TrayIconBuilder::new().with_menu(Box::new(build_menu(&list))).with_tooltip("NexusDeck Game Launcher").with_menu_on_left_click(false);
        if let Some(i) = icon() {
            b = b.with_icon(i);
        }
        match b.build() {
            Ok(t) => TRAY.with(|c| *c.borrow_mut() = Some(t)),
            // Ca în aplicație: fără tray, închiderea ferestrei oprește programul
            Err(e) => eprintln!("[nexusdeck] tray indisponibil: {e}"),
        }
        LAST.with(|l| *l.borrow_mut() = list);
    }

    /// Meniul se reface doar dacă intrările s-au schimbat (apply_tray_entries)
    pub fn update(list: Vec<(String, String)>) {
        if LAST.with(|l| *l.borrow() == list) {
            return;
        }
        TRAY.with(|t| {
            if let Some(t) = t.borrow().as_ref() {
                t.set_menu(Some(Box::new(build_menu(&list))));
            }
        });
        LAST.with(|l| *l.borrow_mut() = list);
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod imp {
    use super::*;
    pub fn available() -> bool {
        false
    }
    pub fn start(_ui: &AppWindow, _list: Vec<(String, String)>) {}
    pub fn update(_list: Vec<(String, String)>) {}
}
