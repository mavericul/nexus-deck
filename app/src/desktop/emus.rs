// Emulator Manager (#emulator-manager-modal): folderul ROM-urilor, emulatoarele (instalarea
// Flatpak, alegerea manuală a executabilului), sistemele (emulatorul ales, core-urile RetroArch,
// BIOS-ul) și scanarea ROM-urilor în bibliotecă (scanRomsIntoLibrary).

use super::*;
use nexusdeck_core::emulation::{self, EmulationConfig, InstallKind};

/// Ce ține fereastra între randări
#[derive(Default)]
pub struct EmuUi {
    /// Emulatorul care se instalează acum (unul singur, ca în aplicație)
    installing: Option<String>,
    /// Sistemele cu core-ul RetroArch în curs de instalare
    cores: HashSet<String>,
    scanning: bool,
}

fn emu_name(id: &str) -> String {
    emulation::emulator_def(id).map(|e| e.name.to_string()).unwrap_or_else(|| id.to_string())
}

fn kind_label(k: &InstallKind) -> &'static str {
    match k {
        InstallKind::Native => "Native",
        InstallKind::Flatpak => "Flatpak",
        InstallKind::AppImage => "AppImage",
        InstallKind::Wine => "Wine",
    }
}

fn status(ui: &AppWindow, text: &str) {
    ui.global::<Desk>().set_emu_status(crate::core_msgs::localize(text).into());
}

/// openEmulatorManager
pub fn open(ui: &AppWindow) {
    let d = ui.global::<Desk>();
    d.set_add_menu(false);
    d.set_ctx_open(false);
    d.set_modal("emus".into());
    let busy = with_state(|s| s.desk.emus.installing.is_some()).unwrap_or(false);
    if !busy {
        status(ui, &t("emu.detecting"));
    }
    render(ui);
    reload(ui, move |ui| {
        if !busy {
            let flatpak = with_state(|s| s.emu.as_ref().map(|o| o.flatpak_available)).flatten().unwrap_or(true);
            status(ui, &if flatpak || crate::win_ui() { String::new() } else { t("emu.flatpak_missing") });
        }
    });
}

/// loadEmulationOverview, apoi randarea
fn reload(ui: &AppWindow, then: impl FnOnce(&AppWindow) + Send + 'static) {
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let ov = emulation::overview();
        let _ = slint::invoke_from_event_loop(move || {
            with_state(|s| s.emu = Some(Rc::new(ov)));
            if let Some(ui) = weak.upgrade() {
                render(&ui);
                then(&ui);
                refresh(&ui);
            }
        });
    });
}

/// Lățimea aproximativă a unei etichete de emulator (text 11px bold + iconiță + padding)
fn chip_width(text: &str) -> f32 {
    text.chars().count() as f32 * 6.4 + 20.0 + 12.0 + 6.0 + 24.0
}

/// renderEmulatorManager
pub fn render(ui: &AppWindow) {
    let d = ui.global::<Desk>();
    let Some(Some((ov, state, counts))) = with_state(|s| {
        let ov = s.emu.clone()?;
        let mut counts: HashMap<String, usize> = HashMap::new();
        for g in s.games.iter().filter(|g| is_emulated(g) && g.is_installed()) {
            *counts.entry(extra_str(g, "system").to_string()).or_default() += 1;
        }
        Some((ov, (s.desk.emus.installing.clone(), s.desk.emus.cores.clone(), s.desk.emus.scanning), counts))
    }) else {
        d.set_emu_rows(ModelRc::default());
        d.set_emu_systems(ModelRc::default());
        return;
    };
    let (installing, cores_busy, scanning) = state;
    if !d.get_emu_root_focus() {
        let root = if ov.config.rom_root.is_empty() { ov.rom_root.clone() } else { ov.config.rom_root.clone() };
        d.set_emu_root(root.into());
    }

    // Emulatoarele, împachetate pe rânduri (flex-wrap din aplicație)
    let mut rows: Vec<Vec<EmuChip>> = vec![Vec::new()];
    let mut used = 0.0;
    const MAX_W: f32 = 720.0;
    for (id, name) in &ov.known_emulators {
        let inst = ov.emulators.iter().find(|e| &e.id == id);
        let chip = if let Some(e) = inst {
            let kind = if e.manual { format!("{} · {}", kind_label(&e.kind), t("emu.manual_path")) } else { kind_label(&e.kind).to_string() };
            EmuChip { id: id.into(), label: format!("{name} · {kind}").into(), state: 0, manual: e.manual, enabled: true }
        } else if crate::win_ui() {
            // Pe Windows nu există Flathub: emulatorul e doar „negăsit”, cu alegerea manuală alături
            EmuChip { id: id.into(), label: format!("{name} · {}", t("emu.not_found")).into(), state: 1, manual: false, enabled: true }
        } else if !ov.installable.contains(id) {
            EmuChip { id: id.into(), label: format!("{name} · {}", t("emu.manual")).into(), state: 1, manual: false, enabled: true }
        } else {
            let busy = installing.as_deref() == Some(id.as_str());
            let can = ov.flatpak_available && installing.is_none();
            let label = if busy { name.clone() } else { format!("{name} · {}", t("emu.install")) };
            EmuChip { id: id.into(), label: label.into(), state: if busy { 3 } else { 2 }, manual: false, enabled: can || busy }
        };
        let w = chip_width(&chip.label);
        if used + w > MAX_W && !rows.last().is_some_and(Vec::is_empty) {
            rows.push(Vec::new());
            used = 0.0;
        }
        used += w + 6.0;
        rows.last_mut().unwrap().push(chip);
    }
    let rows: Vec<EmuRow> = rows.into_iter().map(|c| EmuRow { chips: ModelRc::new(VecModel::from(c)) }).collect();
    d.set_emu_rows(ModelRc::new(VecModel::from(rows)));

    let mut missing_folders = false;
    let mut missing_cores = false;
    let systems: Vec<EmuSys> = ov
        .systems
        .iter()
        .map(|sys| {
            missing_folders |= !sys.folder_exists;
            let core_busy = cores_busy.contains(&sys.id);
            missing_cores |= sys.has_retroarch_core == Some(false) && !core_busy;
            let chosen = ov.config.systems.get(&sys.id).and_then(|c| c.emulator.clone()).unwrap_or_default();
            let default_name = sys.emulator.as_deref().map(emu_name).unwrap_or_else(|| t("emu.none"));
            let mut options = vec![tv("emu.default_option", &[("name", &default_name)])];
            options.extend(sys.available_emulators.iter().map(|id| emu_name(id)));
            let index = sys.available_emulators.iter().position(|id| *id == chosen).map(|i| i + 1).unwrap_or(0);
            let mut warn = Vec::new();
            if sys.emulator.is_none() {
                warn.push(t("emu.warn_no_emulator"));
            }
            if sys.has_retroarch_core == Some(false) {
                warn.push(t("emu.warn_no_core"));
            }
            if sys.bios_ok == Some(false) {
                warn.push(t("emu.warn_no_bios"));
            }
            let count = counts.get(&sys.id).copied().unwrap_or(0);
            EmuSys {
                id: sys.id.clone().into(),
                short: sys.short.clone().into(),
                name: sys.name.clone().into(),
                count: if count > 0 { tv("sidebar.games_count", &[("count", &count.to_string())]).into() } else { SharedString::new() },
                folder: sys.folder.clone().into(),
                folder_ok: sys.folder_exists,
                warn: if warn.is_empty() { SharedString::new() } else { format!("⚠ {}", warn.join(" · ")).into() },
                core: if sys.has_retroarch_core != Some(false) { 0 } else if core_busy { 2 } else { 1 },
                bios_btn: sys.bios_ok == Some(false) && sys.emulator.is_some(),
                bios_help: sys.bios_ok == Some(false),
                bios_names: if sys.bios_files.is_empty() { t("emu.bios_any_name") } else { tv("emu.bios_names", &[("names", &sys.bios_files.join(", "))]) }.into(),
                options: strings(options),
                index: index as i32,
                enabled: !sys.available_emulators.is_empty(),
            }
        })
        .collect();
    d.set_emu_systems(ModelRc::new(VecModel::from(systems)));
    d.set_emu_missing_folders(missing_folders);
    d.set_emu_missing_cores(missing_cores);
    d.set_emu_scanning(scanning);
}

/// saveEmulationConfig: modifică, salvează, reîncarcă
fn save_config(ui: &AppWindow, change: impl FnOnce(&mut EmulationConfig)) {
    let Some(mut cfg) = with_state(|s| s.emu.as_ref().map(|o| o.config.clone())).flatten() else { return };
    change(&mut cfg);
    if let Err(e) = emulation::save_config(&cfg) {
        dtoast(ui, &tv("toast.error_generic", &[("err", &e)]), 2);
    }
    reload(ui, |_| {});
}

/// Folderul ROM-urilor scris de mână: se salvează când se schimbă
fn commit_root(ui: &AppWindow) {
    let value = ui.global::<Desk>().get_emu_root().trim().to_string();
    let current = with_state(|s| s.emu.as_ref().map(|o| o.config.rom_root.clone())).flatten();
    if !value.is_empty() && current.is_some_and(|c| c != value) {
        save_config(ui, move |c| c.rom_root = value);
    }
}

pub fn action(ui: &AppWindow, action: &str) {
    let (verb, arg) = action.split_once(':').unwrap_or((action, ""));
    match verb {
        "close" => {
            commit_root(ui);
            ui.global::<Desk>().set_modal(SharedString::new());
        }
        "root" => commit_root(ui),
        "browse-root" => gamecfg::pick(ui, vec!["--getexistingdirectory".into(), gamecfg::home()], vec!["--file-selection".into(), "--directory".into()], |ui, path| {
            ui.global::<Desk>().set_emu_root(path.clone().into());
            save_config(ui, move |c| c.rom_root = path);
        }),
        "create-folders" => {
            stores::bg(ui, emulation::create_missing_rom_folders, |ui, res| {
                match res {
                    Ok(n) => dtoast(ui, &tv("emu.folders_created", &[("count", &n.to_string())]), 1),
                    Err(e) => dtoast(ui, &tv("toast.error_generic", &[("err", &e)]), 2),
                }
                reload(ui, |_| {});
            });
        }
        "all-cores" => {
            let ids: Vec<String> = with_state(|s| s.emu.as_ref().map(|o| o.systems.iter().filter(|x| x.has_retroarch_core == Some(false)).map(|x| x.id.clone()).collect())).flatten().unwrap_or_default();
            install_cores(ui, ids);
        }
        "core" => install_cores(ui, vec![arg.to_string()]),
        "bios" => import_bios(ui, arg.to_string()),
        "pick" => pick_emulator(ui, arg.to_string()),
        "unpick" => {
            let id = arg.to_string();
            save_config(ui, move |c| {
                c.emulator_paths.remove(&id);
            });
        }
        "install" => install_emulator(ui, arg.to_string()),
        "sys" => {
            // sys:<id>:<index în listă> (0: implicit)
            let (id, idx) = arg.rsplit_once(':').unwrap_or((arg, "0"));
            let idx: usize = idx.parse().unwrap_or(0);
            let emulator = with_state(|s| {
                s.emu.as_ref().and_then(|o| o.systems.iter().find(|x| x.id == id)).and_then(|x| idx.checked_sub(1).and_then(|i| x.available_emulators.get(i).cloned()))
            })
            .flatten();
            let id = id.to_string();
            save_config(ui, move |c| c.systems.entry(id).or_default().emulator = emulator);
        }
        "scan" => scan(ui),
        _ => {}
    }
}

fn pick_emulator(ui: &AppWindow, id: String) {
    gamecfg::pick(ui, vec!["--getopenfilename".into(), gamecfg::home()], vec!["--file-selection".into()], move |ui, path| {
        let Some(mut cfg) = with_state(|s| s.emu.as_ref().map(|o| o.config.clone())).flatten() else { return };
        cfg.emulator_paths.insert(id.clone(), path);
        if let Err(e) = emulation::save_config(&cfg) {
            dtoast(ui, &tv("toast.error_generic", &[("err", &e)]), 2);
            return;
        }
        reload(ui, move |ui| {
            let found = with_state(|s| s.emu.as_ref().is_some_and(|o| o.emulators.iter().any(|e| e.id == id && e.manual))).unwrap_or(false);
            if found {
                dtoast(ui, &tv("emu.pick_saved", &[("name", &emu_name(&id))]), 1);
            } else {
                dtoast(ui, &t("emu.pick_invalid"), 2);
            }
        });
    });
}

fn import_bios(ui: &AppWindow, system: String) {
    // Ca în aplicație: întâi verificăm că există un folder-țintă (emulatorul instalat)
    if let Err(e) = emulation::bios_target_dir(&system) {
        dtoast(ui, &tv("toast.error_generic", &[("err", &e)]), 2);
        return;
    }
    gamecfg::pick(ui, vec!["--getopenfilename".into(), gamecfg::home()], vec!["--file-selection".into()], move |ui, path| {
        let dest = match emulation::import_bios(&system, std::path::Path::new(&path)) {
            Ok(p) => p.to_string_lossy().to_string(),
            Err(e) => {
                dtoast(ui, &tv("toast.error_generic", &[("err", &e)]), 2);
                return;
            }
        };
        reload(ui, move |ui| {
            let sys = with_state(|s| s.emu.as_ref().and_then(|o| o.systems.iter().find(|x| x.id == system).map(|x| (x.bios_ok, x.bios_files.clone())))).flatten();
            match sys {
                Some((Some(false), files)) => dtoast(ui, &tv("emu.bios_wrong_name", &[("names", &files.join(", "))]), 3),
                _ => dtoast(ui, &tv("emu.bios_imported", &[("path", &dest)]), 1),
            }
        });
    });
}

/// installRetroarchCores: pe rând, cu primul core disponibil din listă
fn install_cores(ui: &AppWindow, ids: Vec<String>) {
    let todo: Vec<String> = with_state(|s| {
        let todo: Vec<String> = ids.into_iter().filter(|id| !s.desk.emus.cores.contains(id)).collect();
        s.desk.emus.cores.extend(todo.iter().cloned());
        todo
    })
    .unwrap_or_default();
    if todo.is_empty() {
        return;
    }
    render(ui);
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let post = |f: Box<dyn FnOnce(&AppWindow) + Send>| {
            let weak = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    f(&ui);
                }
            });
        };
        let mut ok = 0;
        let mut failed = Vec::new();
        for id in todo {
            let short = sys_short(&id);
            let msg = tv("emu.core_installing_for", &[("system", &short)]);
            post(Box::new(move |ui| status(ui, &msg)));
            match install_core(&id) {
                Ok(_) => ok += 1,
                Err(e) => failed.push(format!("{short}: {e}")),
            }
            let done_id = id.clone();
            post(Box::new(move |ui| {
                with_state(|s| s.desk.emus.cores.remove(&done_id));
                reload(ui, |_| {});
            }));
        }
        post(Box::new(move |ui| {
            let msg = tv("emu.cores_done", &[("ok", &ok.to_string()), ("failed", &failed.len().to_string())]);
            status(ui, &msg);
            if failed.is_empty() {
                dtoast(ui, &msg, 1);
            } else {
                dtoast(ui, &failed.join("\n"), 2);
            }
        }));
    });
}

/// install_retroarch_core din aplicație
fn install_core(system: &str) -> Result<String, String> {
    let dir = emulation::retroarch_cores_dir()?;
    let candidates = emulation::core_candidates(system);
    if candidates.is_empty() {
        return Err("Sistemul nu folosește core-uri RetroArch.".into());
    }
    let mut last = String::new();
    for core in candidates {
        let url = emulation::core_download_url(&core);
        let bytes = ureq::get(&url)
            .header("User-Agent", "NexusDeck-Launcher/1.0")
            .call()
            .map_err(|e| e.to_string())
            .and_then(|mut r| r.body_mut().with_config().limit(512 * 1024 * 1024).read_to_vec().map_err(|e| e.to_string()));
        match bytes {
            Ok(b) => match emulation::install_core_from_zip(&b, &core, &dir) {
                Ok(_) => return Ok(core),
                Err(e) => last = e,
            },
            Err(e) => last = format!("{core}: {e}"),
        }
    }
    Err(format!("Nu s-a putut instala niciun core: {last}"))
}

/// installEmulator (Flatpak), cu ultima linie a instalării în bara de jos
fn install_emulator(ui: &AppWindow, id: String) {
    if with_state(|s| s.desk.emus.installing.is_some()).unwrap_or(true) {
        return;
    }
    let name = emu_name(&id);
    with_state(|s| s.desk.emus.installing = Some(id.clone()));
    render(ui);
    status(ui, &tv("emu.installing", &[("name", &name)]));
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let w = weak.clone();
        let n = name.clone();
        let res = emulation::install_emulator_flatpak(&id, move |line| {
            let text: String = format!("{n}: {line}").chars().take(140).collect();
            let w = w.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = w.upgrade() {
                    status(&ui, &text);
                }
            });
        });
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            with_state(|s| s.desk.emus.installing = None);
            match res {
                Ok(_) => {
                    let msg = tv("emu.installed", &[("name", &name)]);
                    dtoast(&ui, &msg, 1);
                    crate::notify::send(&ui, &t("notify.installed"), &msg);
                    status(&ui, &msg);
                }
                Err(e) => {
                    dtoast(&ui, &e, 2);
                    status(&ui, "");
                }
            }
            reload(&ui, |_| {});
        });
    });
}

/// scanRomsIntoLibrary: jocurile noi se adaugă, cele existente își păstrează setările,
/// ROM-urile dispărute sunt marcate neinstalate (nu șterse)
pub fn scan(ui: &AppWindow) {
    if with_state(|s| std::mem::replace(&mut s.desk.emus.scanning, true)).unwrap_or(true) {
        return;
    }
    commit_root(ui);
    status(ui, &t("emu.scanning"));
    render(ui);
    stores::bg(ui, emulation::scan_all, |ui, scanned| {
        let total = scanned.len();
        let scanned = std::sync::Arc::new(scanned);
        let merge = move |games: &mut Vec<Game>| {
            let mut found = HashSet::new();
            let mut added = 0usize;
            for rom in scanned.iter() {
                found.insert(rom.id.clone());
                if let Some(g) = games.iter_mut().find(|g| g.id == rom.id) {
                    g.exe_path = rom.path.clone();
                    g.extra.insert("system".into(), json!(rom.system));
                    g.extra.insert("is_installed".into(), json!(true));
                    if g.cover_url.as_deref().unwrap_or("").is_empty() {
                        g.cover_url = Some(rom.cover_url.clone());
                    }
                } else {
                    let mut g = Game {
                        id: rom.id.clone(),
                        title: rom.title.clone(),
                        exe_path: rom.path.clone(),
                        source: Some("emulator".into()),
                        cover_url: Some(rom.cover_url.clone()),
                        favorite: Some(false),
                        hidden: Some(false),
                        tags: Some(Vec::new()),
                        playtime_minutes: Some(0),
                        ..Default::default()
                    };
                    g.extra.insert("system".into(), json!(rom.system));
                    g.extra.insert("is_installed".into(), json!(true));
                    games.push(g);
                    added += 1;
                }
            }
            let mut missing = 0usize;
            for g in games.iter_mut().filter(|g| is_emulated(g) && !found.contains(&g.id) && g.is_installed()) {
                g.extra.insert("is_installed".into(), json!(false));
                missing += 1;
            }
            (added, missing)
        };
        let (added, missing) = stores::mutate_library(merge).unwrap_or((0, 0));
        with_state(|s| s.desk.emus.scanning = false);
        let msg = tv("emu.scan_result", &[("added", &added.to_string()), ("total", &total.to_string()), ("missing", &missing.to_string())]);
        status(ui, &msg);
        refresh(ui);
        rebuild_rows(ui);
        render(ui);
        if ui.global::<Desk>().get_modal() != "emus" {
            dtoast(ui, &msg, if added > 0 { 1 } else { 0 });
        }
    });
}
