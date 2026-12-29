// Setările jocului (#game-modal din aplicație: openEditModal și btn-save-game din src/main.js),
// cu backup-urile salvărilor, importul / exportul profilului și confirmarea generică (confirm.js).

use super::*;
use nexusdeck_core::profile;
use std::path::Path;

/// Cheile de mediu care au propriile controale în fereastră (nu apar în lista de variabile)
const IGNORED_ENV: [&str; 13] = [
    "DXVK_ENABLE",
    "DXVK_ENABLED",
    "NEXUS_DISABLE_VKD3D",
    "WINEESYNC",
    "WINEFSYNC",
    "WINE_FULLSCREEN_FSR",
    "BATTLEYE_RUNTIME",
    "EASY_ANTI_CHEAT_RUNTIME",
    "WINEDLLOVERRIDES",
    "MANGOHUD",
    "MANGOHUD_DLSYM",
    "MANGOHUD_VULKAN_DLSYM",
    "WINEPREFIX",
];

/// Variabile care pot încărca cod: la importul unui profil le semnalăm
const RISKY_ENV: [&str; 6] = ["LD_PRELOAD", "LD_AUDIT", "LD_LIBRARY_PATH", "PATH", "BASH_ENV", "ENV"];

const GS_MODES: [&str; 3] = ["fullscreen", "borderless", "windowed"];

/// Ce reține fereastra deschisă, în afara câmpurilor din Slint
#[derive(Default)]
pub struct GameCfg {
    /// None: joc nou
    pub id: Option<String>,
    runner_paths: Vec<String>,
    runner_names: Vec<String>,
    /// Runner-ele din instalatorul de .exe
    wiz_paths: Vec<String>,
}

fn runner_display(path: &str) -> String {
    if path == "steam" {
        t("runner.steam")
    } else if path == "native" {
        t(if crate::win_ui() { "runner.native" } else { "runner.linux_native" })
    } else if path.is_empty() || path == "/usr/bin/wine" {
        "System Wine".into()
    } else if path.contains("lutris") {
        "Lutris Wine".into()
    } else if path.contains("Proton") || path.contains("compatibilitytools") {
        "Proton GE".into()
    } else {
        "Custom Runner".into()
    }
}

fn kv_model(rows: Vec<(String, String)>) -> ModelRc<DKV> {
    ModelRc::new(VecModel::from(rows.into_iter().map(|(k, v)| DKV { key: k.into(), val: v.into() }).collect::<Vec<_>>()))
}

fn kv_rows(m: &ModelRc<DKV>) -> Vec<(String, String)> {
    m.iter().map(|r| (r.key.trim().to_string(), r.val.trim().to_string())).collect()
}

fn push_row(m: &ModelRc<DKV>, key: &str, val: &str) {
    if let Some(v) = m.as_any().downcast_ref::<VecModel<DKV>>() {
        v.push(DKV { key: key.into(), val: val.into() });
    }
}

/// applyEnvVarsToModal: bifele, override-urile DLL și restul variabilelor
fn apply_env(d: &Desk, env: &HashMap<String, String>) {
    let is = |k: &str, v: &str| env.get(k).is_some_and(|x| x == v);
    d.set_gm_dxvk(is("DXVK_ENABLE", "true") || is("DXVK_ENABLED", "1"));
    d.set_gm_vkd3d(!is("NEXUS_DISABLE_VKD3D", "1"));
    d.set_gm_esync(is("WINEESYNC", "1"));
    d.set_gm_fsync(is("WINEFSYNC", "1"));
    d.set_gm_fsr(is("WINE_FULLSCREEN_FSR", "1"));
    d.set_gm_battleye(is("BATTLEYE_RUNTIME", "1"));
    d.set_gm_eac(is("EASY_ANTI_CHEAT_RUNTIME", "1"));
    let dlls = env
        .get("WINEDLLOVERRIDES")
        .map(|s| {
            s.split(';')
                .filter_map(|item| {
                    let (a, b) = item.split_once('=')?;
                    Some((a.trim().to_string(), b.trim().to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    d.set_gm_dlls(kv_model(dlls));
    let mut rest: Vec<(String, String)> = env.iter().filter(|(k, _)| !IGNORED_ENV.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
    rest.sort();
    d.set_gm_envs(kv_model(rest));
}

/// applyGamescopeToModal (normalizeGamescope)
fn apply_gamescope(d: &Desk, v: Option<&Value>) {
    let empty = json!({});
    let v = v.filter(|v| v.is_object()).unwrap_or(&empty);
    d.set_gs_on(v["enabled"].as_bool().unwrap_or(false));
    d.set_gs_hdr(v["hdr"].as_bool().unwrap_or(false));
    let res = norm_res(v["resolution"].as_str().unwrap_or(""));
    d.set_gs_res(res.unwrap_or_else(|| "1920x1080".into()).into());
    let mode = v["window_mode"].as_str().and_then(|m| GS_MODES.iter().position(|x| *x == m)).unwrap_or(0);
    d.set_gs_mode(mode as i32);
    let fps = v["fps_limit"].as_u64().or_else(|| v["fps_limit"].as_str().and_then(|s| s.parse().ok())).filter(|f| (1..=1000).contains(f));
    d.set_gs_fps(fps.map(|f| f.to_string()).unwrap_or_default().into());
}

/// „1920 x 1080” → „1920x1080”; None dacă nu e o rezoluție
fn norm_res(s: &str) -> Option<String> {
    let r: String = s.trim().to_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    let (w, h) = r.split_once('x')?;
    let ok = |p: &str| (3..=5).contains(&p.len()) && p.chars().all(|c| c.is_ascii_digit());
    (ok(w) && ok(h)).then_some(r)
}

/// openEditModal
/// Fereastra „Add Game” (un joc nou) sau, pentru un joc existent, tab-ul Settings din pagina lui
pub fn open(ui: &AppWindow, id: Option<&str>) {
    if let Some(id) = id.filter(|i| game_by_id(i).is_some()) {
        super::open_settings(ui, id);
        return;
    }
    if load(ui, None) {
        play_sound("select");
        ui.global::<Desk>().set_modal("game".into());
    }
}

/// Încarcă formularul de setări (gm-*) pentru un joc existent sau pentru unul nou
pub fn load(ui: &AppWindow, id: Option<&str>) -> bool {
    let g = id.and_then(game_by_id);
    let Some((runners, emu)) = with_state(|s| {
        if s.runners.is_empty() {
            s.runners = runners::collect_available_runners();
        }
        (s.runners.iter().map(|r| (r.name.clone(), r.path.clone())).collect::<Vec<_>>(), s.emu.clone())
    }) else {
        return false;
    };
    let d = ui.global::<Desk>();
    d.set_ctx_open(false);
    d.set_add_menu(false);
    d.set_gm_for(g.as_ref().map(|g| g.id.clone()).unwrap_or_default().into());

    // Runner-ele: Wine-ul sistemului, cele găsite, apoi cel al jocului dacă lipsește din listă
    // „Linux Native” imediat după Wine-ul sistemului: jocul pornește direct, fără Wine
    let mut paths = vec!["/usr/bin/wine".to_string(), "native".to_string()];
    let mut labels = vec![t("modal.game.system_wine"), t("runner.linux_native")];
    let mut names = vec![String::new(), String::new()];
    for (name, path) in runners.iter().filter(|(_, p)| !p.is_empty() && p != "/usr/bin/wine" && p != "native") {
        paths.push(path.clone());
        labels.push(if name.is_empty() { runner_display(path) } else { name.clone() });
        names.push(name.clone());
    }
    let target = g.as_ref().map(|g| g.runner_path.clone()).filter(|p| !p.is_empty()).unwrap_or_else(|| "/usr/bin/wine".into());
    if !paths.contains(&target) {
        paths.push(target.clone());
        labels.push(runner_display(&target));
        names.push(String::new());
    }
    let mut ri = paths.iter().position(|p| *p == target).unwrap_or(0);
    // Jocurile native adăugate înainte de opțiunea „Linux Native” aveau Wine-ul sistemului
    // (porneau oricum direct): fereastra le arată ca native
    if target == "/usr/bin/wine" && g.as_ref().is_some_and(|g| source_tag(g) == "NATIVE") {
        ri = 1;
    }
    d.set_gm_runners(strings(labels));
    d.set_gm_runner_index(ri as i32);
    d.set_gm_native_index(if crate::win_ui() { -1 } else { 1 });

    let s = |v: Option<&String>| SharedString::from(v.map(String::as_str).unwrap_or(""));
    d.set_gm_new(g.is_none());
    d.set_gm_header(match &g {
        Some(g) => tv("modal.game.settings_title", &[("title", &g.title)]).into(),
        None => t("modal.game.add_title").into(),
    });
    d.set_gm_adv(false);
    d.set_gm_name(g.as_ref().map(|g| g.title.clone()).unwrap_or_default().into());
    d.set_gm_exe(g.as_ref().map(|g| g.exe_path.clone()).unwrap_or_default().into());
    d.set_gm_prefix(s(g.as_ref().and_then(|g| g.wine_prefix.as_ref())));
    d.set_gm_args(s(g.as_ref().and_then(|g| g.launch_args.as_ref())));
    d.set_gm_cover(s(g.as_ref().and_then(|g| g.cover_url.as_ref())));
    let ex = |k: &str| g.as_ref().map(|g| extra_str(g, k).to_string()).unwrap_or_default();
    d.set_gm_pre(ex("pre_launch_command").into());
    d.set_gm_post(ex("post_exit_command").into());
    let exb = |k: &str| g.as_ref().and_then(|g| g.extra.get(k)).and_then(|v| v.as_bool());
    // use_gamemode / use_mangohud: implicit pornite (la un joc nou)
    d.set_gm_gamemode(g.as_ref().map(|g| g.use_gamemode).unwrap_or(true));
    d.set_gm_mangohud(g.as_ref().map(|g| g.use_mangohud).unwrap_or(true));

    // Salvările în cloud: Epic, sau GOG pentru Windows instalat prin NexusDeck
    let gid = g.as_ref().map(|g| g.id.as_str()).unwrap_or("");
    let epic = gid.starts_with("epic_");
    let gog_cloud = gid.starts_with("gog_") && exb("gog_heroic") != Some(true) && ex("gog_platform") != "linux";
    d.set_gm_cloud_show(epic || gog_cloud);
    d.set_gm_cloud_label(t(if gog_cloud { "gog.cloud_saves" } else { "epic.cloud_saves" }).into());
    d.set_gm_cloud(if gog_cloud { exb("gog_cloud_saves") != Some(false) } else { !epic || exb("epic_cloud_saves") != Some(false) });

    apply_env(&d, &g.as_ref().and_then(|g| g.env_vars.clone()).unwrap_or_default());
    apply_gamescope(&d, g.as_ref().and_then(|g| g.extra.get("gamescope")));

    // Emularea
    let emulated = g.as_ref().is_some_and(is_emulated);
    d.set_gm_emu(emulated);
    d.set_gm_args_ph(if emulated { "" } else { "-dx11 -nogpu" }.into());
    if let Some(g) = g.as_ref().filter(|_| emulated) {
        let sys = system_of(g);
        let info = emu.as_ref().and_then(|o| o.systems.iter().find(|x| x.id == sys));
        let def = info.as_ref().and_then(|i| i.emulator.clone()).unwrap_or_default();
        let def_name = if def.is_empty() { t("emu.none") } else { emulator_name(&def) };
        let avail = info.as_ref().map(|i| i.available_emulators.clone()).unwrap_or_default();
        let mut ids = vec![String::new()];
        let mut opts = vec![tv("emu.default_option", &[("name", &def_name)])];
        for e in &avail {
            ids.push(e.clone());
            opts.push(emulator_name(e));
        }
        let chosen = extra_str(g, "emulator");
        let idx = ids.iter().position(|x| !chosen.is_empty() && x == chosen).unwrap_or(0);
        d.set_gm_system(sys_short(&sys).into());
        d.set_gm_emu_ids(strings(ids));
        d.set_gm_emu_options(strings(opts));
        d.set_gm_emu_default(def.into());
        d.set_gm_emu_index(idx as i32);
        d.set_gm_core(extra_str(g, "core").into());
        d.set_gm_core_ph(info.and_then(|i| i.cores.first().cloned()).unwrap_or_default().into());
    }

    with_state(|s| {
        s.desk.gm = GameCfg { id: g.as_ref().map(|g| g.id.clone()), runner_paths: paths, runner_names: names, ..Default::default() };
    });
    super::tricks::reset(ui);
    // amprenta formularului abia încărcat + jocul, pentru Undo
    let fp = fingerprint(&d);
    AUTO.with(|a| {
        let mut a = a.borrow_mut();
        let keep = a.as_ref().is_some_and(|a| g.as_ref().is_some_and(|g| g.id == a.id) && d.get_gm_saved());
        match (&g, keep) {
            (Some(_), true) => {
                if let Some(a) = a.as_mut() {
                    a.last = fp;
                    a.pending = None;
                }
            }
            (Some(g), false) => {
                d.set_gm_saved(false);
                *a = Some(Auto { id: g.id.clone(), last: fp, pending: None, base: g.clone() });
            }
            (None, _) => {}
        }
    });
    true
}

// ---------------------------------------------------------------------------------------------
// Salvarea automată în tab-ul Settings + Undo (revine la setările de la deschiderea tab-ului)
// ---------------------------------------------------------------------------------------------

struct Auto {
    id: String,
    last: String,
    pending: Option<(String, std::time::Instant)>,
    base: Game,
}

thread_local! {
    static AUTO: std::cell::RefCell<Option<Auto>> = const { std::cell::RefCell::new(None) };
    static AUTO_TIMER: slint::Timer = slint::Timer::default();
}

/// Tot ce poate schimba utilizatorul în formular, ca text (o schimbare = altă amprentă)
fn fingerprint(d: &Desk) -> String {
    format!(
        "{:?}",
        (
            (d.get_gm_name(), d.get_gm_exe(), d.get_gm_runner_index(), d.get_gm_prefix(), d.get_gm_args(), d.get_gm_cover(), d.get_gm_pre(), d.get_gm_post()),
            (d.get_gm_gamemode(), d.get_gm_mangohud(), d.get_gm_cloud(), d.get_gm_emu_index(), d.get_gm_core()),
            (d.get_gs_on(), d.get_gs_hdr(), d.get_gs_res(), d.get_gs_mode(), d.get_gs_fps()),
            (d.get_gm_dxvk(), d.get_gm_vkd3d(), d.get_gm_esync(), d.get_gm_fsync(), d.get_gm_fsr(), d.get_gm_battleye(), d.get_gm_eac()),
            (kv_rows(&d.get_gm_dlls()), kv_rows(&d.get_gm_envs())),
        )
    )
}

/// Pornește verificarea periodică (o dată, din wire)
pub fn start_autosave(ui: &AppWindow) {
    let weak = ui.as_weak();
    AUTO_TIMER.with(|t| {
        t.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(300), move || {
            if let Some(ui) = weak.upgrade() {
                autosave_tick(&ui);
            }
        })
    });
}

fn autosave_tick(ui: &AppWindow) {
    let d = ui.global::<Desk>();
    let id = d.get_p_id().to_string();
    if !d.get_page_open() || d.get_p_tab() != 2 || d.get_gm_for() != id || !d.get_modal().is_empty() {
        return;
    }
    let fp = fingerprint(&d);
    let due = AUTO.with(|a| {
        let mut a = a.borrow_mut();
        let Some(a) = a.as_mut().filter(|a| a.id == id) else { return false };
        if fp == a.last {
            a.pending = None;
            return false;
        }
        match &a.pending {
            // salvat după o pauză scurtă la scris
            Some((p, at)) if *p == fp && at.elapsed() >= std::time::Duration::from_millis(700) => {
                a.last = fp.clone();
                a.pending = None;
                true
            }
            Some((p, _)) if *p == fp => false,
            _ => {
                a.pending = Some((fp.clone(), std::time::Instant::now()));
                false
            }
        }
    });
    if due {
        save(ui, true);
        d.set_gm_saved(true);
    }
}

/// Undo: setările jocului de dinainte de modificările din tab
pub fn undo(ui: &AppWindow) {
    let Some(base) = AUTO.with(|a| a.borrow().as_ref().map(|a| a.base.clone())) else { return };
    let id = base.id.clone();
    let cover_changed = game_by_id(&id).is_some_and(|g| g.cover_url != base.cover_url);
    if cover_changed {
        with_state(|s| super::forget_art(s, &id));
    }
    let b = base.clone();
    update_game(&id, move |g| *g = b.clone());
    refresh(ui);
    ui.global::<Desk>().set_gm_saved(false);
    load(ui, Some(&id));
    dtoast(ui, &tv("toast.settings_reverted", &[("title", &base.title)]), 1);
}

fn editing() -> Option<Game> {
    with_state(|s| s.desk.gm.id.clone()).flatten().and_then(|id| game_by_id(&id))
}

// ---------------------------------------------------------------------------------------------
// Backup-urile salvărilor (renderGameBackups și butoanele lui)
// ---------------------------------------------------------------------------------------------

pub(super) fn backup_error(e: &str) -> String {
    let key = match e {
        "ERR_SAVE_DIR_MISSING" => "backup_err_dir_missing",
        "ERR_SAVE_DIR_EMPTY" => "backup_err_dir_empty",
        "ERR_BACKUP_NOT_FOUND" => "backup_err_not_found",
        "ERR_INVALID_ARCHIVE" => "backup_err_invalid_archive",
        "ERR_SAVE_DIR_UNSAFE" => "backup_err_unsafe_dir",
        "ERR_SAVE_DIR_TOO_LARGE" => "backup_err_too_large",
        "ERR_UNSAFE_PATH" => "backup_err_unsafe_link",
        "ERR_BACKUP_TOO_LARGE" => "backup_err_archive_too_large",
        _ => return format!("{} ({e})", t("backup_err_generic")),
    };
    t(key)
}

/// Rulează `job` pe un fir separat, apoi `done` cu rezultatul, pe firul interfeței
pub(super) fn background<T: Send + 'static>(ui: &AppWindow, job: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(&AppWindow, T) + Send + 'static) {
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let res = job();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak.upgrade() {
                done(&ui, res);
            }
        });
    });
}

/// Caută folderul de salvări al jocului (valorile date înlocuiesc pe cele salvate) și anunță rezultatul
pub(super) fn detect_save_for(
    ui: &AppWindow,
    g: &Game,
    prefix: Option<String>,
    emulator: Option<String>,
    title: Option<String>,
    exe: Option<String>,
    found: impl FnOnce(&AppWindow, String) + Send + 'static,
) {
    let prefix = prefix.or(g.wine_prefix.clone());
    let steam_id = g.steam_app_id.clone().or_else(|| g.id.strip_prefix("steam_").map(String::from));
    let emulated = is_emulated(g);
    let system = emulated.then(|| system_of(g));
    let emulator = emulated.then(|| emulator.or_else(|| Some(extra_str(g, "emulator").to_string()).filter(|e| !e.is_empty()))).flatten();
    let title = title.unwrap_or_else(|| g.title.clone());
    let exe = exe.or_else(|| Some(g.exe_path.clone()));
    dtoast(ui, &t("backup_detecting"), 0);
    background(
        ui,
        move || nexusdeck_core::events::block_on(backup::detect_game_save_path(prefix, steam_id, system, emulator, Some(title), exe)),
        move |ui, res| match res.ok().flatten() {
            Some(p) => {
                found(ui, p);
                dtoast(ui, &t("backup_toast_detected"), 1);
            }
            None => dtoast(ui, &t("backup_toast_not_detected"), 0),
        },
    );
}

// ---------------------------------------------------------------------------------------------
// Dialogurile de fișiere (kdialog pe KDE, altfel zenity)
// ---------------------------------------------------------------------------------------------

pub(super) fn home() -> String {
    dirs::home_dir().map(|h| h.to_string_lossy().to_string()).unwrap_or_else(|| "/".into())
}

fn dialog(kdialog: &[&str], zenity: &[&str]) -> Option<String> {
    let out = std::process::Command::new("kdialog")
        .args(kdialog)
        .output()
        .or_else(|_| std::process::Command::new("zenity").args(zenity).output())
        .ok()?;
    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !path.is_empty()).then_some(path)
}

/// Alege un fișier pe un fir separat și dă calea înapoi pe firul interfeței
pub(super) fn pick(ui: &AppWindow, kdialog: Vec<String>, zenity: Vec<String>, done: impl FnOnce(&AppWindow, String) + Send + 'static) {
    background(
        ui,
        move || {
            let k: Vec<&str> = kdialog.iter().map(String::as_str).collect();
            let z: Vec<&str> = zenity.iter().map(String::as_str).collect();
            dialog(&k, &z)
        },
        move |ui, path| {
            if let Some(p) = path {
                done(ui, p);
            }
        },
    );
}

fn browse_exe(ui: &AppWindow) {
    pick(ui, vec!["--getopenfilename".into(), home()], vec!["--file-selection".into()], |ui, path| {
        let d = ui.global::<Desk>();
        d.set_gm_exe(path.clone().into());
        // Titlul din numele fișierului, dacă e gol
        if d.get_gm_name().trim().is_empty() {
            d.set_gm_name(title_from_file(&path).into());
        }
        // Un .exe merge prin Wine, orice altceva (binar Linux, .sh, AppImage) pornește nativ
        if !crate::win_ui() {
            let exe = path.to_lowercase().ends_with(".exe");
            let native = d.get_gm_runner_index() == d.get_gm_native_index();
            if !exe && !native {
                d.set_gm_runner_index(d.get_gm_native_index());
            } else if exe && native {
                d.set_gm_runner_index(0);
            }
        }
    });
}

/// Numele jocului din numele fișierului: „Hollow_Knight-v1.5.exe” → „Hollow Knight v1.5”
fn title_from_file(path: &str) -> String {
    let file = path.rsplit(['/', '\\']).next().unwrap_or("");
    let stem = match file.rsplit_once('.') {
        Some((s, ext)) if !s.is_empty() && ext.len() <= 8 => s,
        _ => file,
    };
    stem.replace(['_', '-'], " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
}
#[cfg(not(unix))]
fn is_executable(_: &Path) -> bool {
    false
}

/// Un fișier tras peste fereastră: „Add Game” cu executabilul și numele completate. Jocurile
/// Windows (.exe, .bat) rămân pe Wine; scripturile și binarele Linux primesc runner-ul nativ.
pub fn add_dropped(ui: &AppWindow, path: &Path) {
    let p = path.to_string_lossy().into_owned();
    let lower = p.to_lowercase();
    let windows = lower.ends_with(".exe") || lower.ends_with(".bat");
    let linux = !crate::win_ui() && path.is_file() && (lower.ends_with(".sh") || lower.ends_with(".appimage") || lower.ends_with(".x86_64") || is_executable(path));
    if !path.is_file() || !(windows || linux) {
        dtoast(ui, &t("toast.drop_unsupported"), 0);
        return;
    }
    let d = ui.global::<Desk>();
    // fereastra unui joc nou deja deschisă: doar se completează; altfel se deschide una nouă
    let open_new = !(d.get_modal() == "game" && d.get_gm_new());
    if open_new {
        if !d.get_modal().is_empty() {
            return;
        }
        open(ui, None);
    }
    d.set_gm_exe(p.clone().into());
    if open_new || d.get_gm_name().trim().is_empty() {
        d.set_gm_name(title_from_file(&p).into());
    }
    if linux && !windows {
        if let Some(i) = with_state(|s| s.desk.gm.runner_paths.iter().position(|r| r == "native")).flatten() {
            d.set_gm_runner_index(i as i32);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Profilul jocului (.nexusprofile.json)
// ---------------------------------------------------------------------------------------------

fn export_profile(ui: &AppWindow) {
    let Some(g) = editing() else { return };
    let runner_name = with_state(|s| {
        let gm = &s.desk.gm;
        gm.runner_paths.iter().position(|p| *p == g.runner_path).map(|i| gm.runner_names[i].clone()).filter(|n| !n.is_empty())
    })
    .flatten()
    .unwrap_or_else(|| runner_display(&g.runner_path));
    let dest = format!("{}/{}", home(), profile::default_file_name(&g.title));
    let filter = "*.json|NexusDeck profile (*.json)".to_string();
    pick(
        ui,
        vec!["--getsavefilename".into(), dest.clone(), filter],
        vec!["--file-selection".into(), "--save".into(), format!("--filename={dest}")],
        move |ui, path| match profile::export(g.clone(), Some(runner_name), &app_version(), Path::new(&path)) {
            Ok(()) => dtoast(ui, &tv("toast.profile_exported", &[("title", &g.title)]), 1),
            Err(e) => dtoast(ui, &e, 2),
        },
    );
}

fn import_profile(ui: &AppWindow) {
    pick(
        ui,
        vec!["--getopenfilename".into(), home(), "*.json|NexusDeck profile (*.json)".into()],
        vec!["--file-selection".into(), "--file-filter=*.json".into()],
        |ui, path| {
            let p = match profile::import(Path::new(&path)) {
                Ok(p) => p,
                Err(e) => return dtoast(ui, &e, 2),
            };
            let d = ui.global::<Desk>();
            // Runner-ul local cu același nume
            if let Some(name) = p.runner_name.as_ref().map(|n| n.to_lowercase()) {
                let idx = with_state(|s| s.desk.gm.runner_names.iter().position(|n| !n.is_empty() && n.to_lowercase() == name)).flatten();
                if let Some(i) = idx {
                    d.set_gm_runner_index(i as i32);
                }
            }
            if d.get_gm_name().trim().is_empty() {
                d.set_gm_name(p.title.clone().into());
            }
            d.set_gm_args(p.launch_args.clone().unwrap_or_default().into());
            if d.get_gm_cover().trim().is_empty() {
                if let Some(c) = &p.cover_url {
                    d.set_gm_cover(c.clone().into());
                }
            }
            d.set_gm_gamemode(p.use_gamemode);
            d.set_gm_mangohud(p.use_mangohud);
            let env = p.env_vars.clone().unwrap_or_default();
            apply_env(&d, &env);
            if p.gamescope.is_some() {
                apply_gamescope(&d, p.gamescope.as_ref());
            }
            dtoast(ui, &tv("toast.profile_applied_modal", &[("title", &p.title)]), 1);
            let mut risky: Vec<&str> = env.keys().map(String::as_str).filter(|k| RISKY_ENV.contains(&k.to_uppercase().as_str())).collect();
            risky.sort();
            if !risky.is_empty() {
                // a doua notificare o înlocuiește pe prima după o clipă (o singură notificare pe ecran)
                let msg = tv("toast.profile_risky_env", &[("vars", &risky.join(", "))]);
                let weak = ui.as_weak();
                Timer::single_shot(Duration::from_millis(1800), move || {
                    if let Some(ui) = weak.upgrade() {
                        dtoast(&ui, &msg, 3);
                    }
                });
            }
        },
    );
}

// ---------------------------------------------------------------------------------------------
// Salvarea (btn-save-game)
// ---------------------------------------------------------------------------------------------

/// silent: salvarea automată din tab-ul Settings (fără toast, formularul rămâne deschis)
fn save(ui: &AppWindow, silent: bool) {
    let d = ui.global::<Desk>();
    let title = d.get_gm_name().trim().to_string();
    if title.is_empty() {
        if !silent {
            dtoast(ui, &t("toast.fill_game_title"), 2);
        }
        return;
    }
    let gs_on = d.get_gs_on();
    let res_input = d.get_gs_res().trim().to_string();
    if gs_on && !res_input.is_empty() && norm_res(&res_input).is_none() {
        if !silent {
            dtoast(ui, &t("gamescope.invalid_res"), 2);
        }
        return;
    }
    let fps: Option<u64> = d.get_gs_fps().trim().parse().ok().filter(|f| (1..=1000).contains(f));
    let gamescope = json!({
        "enabled": gs_on,
        "hdr": d.get_gs_hdr(),
        "resolution": norm_res(&res_input).unwrap_or_else(|| "1920x1080".into()),
        "window_mode": GS_MODES[(d.get_gs_mode().max(0) as usize).min(2)],
        "fps_limit": fps,
    });

    let native = !crate::win_ui() && d.get_gm_runner_index() == d.get_gm_native_index();
    let mut env: HashMap<String, String> = HashMap::new();
    // Ajustările Wine nu se aplică unui joc nativ
    let mut flag = |on: bool, k: &str, v: &str| {
        if on && !native {
            env.insert(k.into(), v.into());
        }
    };
    flag(d.get_gm_dxvk(), "DXVK_ENABLE", "true");
    flag(!d.get_gm_vkd3d(), "NEXUS_DISABLE_VKD3D", "1");
    flag(d.get_gm_esync(), "WINEESYNC", "1");
    flag(d.get_gm_fsync(), "WINEFSYNC", "1");
    flag(d.get_gm_fsr(), "WINE_FULLSCREEN_FSR", "1");
    flag(d.get_gm_battleye(), "BATTLEYE_RUNTIME", "1");
    flag(d.get_gm_eac(), "EASY_ANTI_CHEAT_RUNTIME", "1");
    let dlls: Vec<String> = kv_rows(&d.get_gm_dlls())
        .into_iter()
        .filter(|(k, _)| !k.is_empty())
        .map(|(k, v)| if v.is_empty() { k } else { format!("{k}={v}") })
        .collect();
    if !dlls.is_empty() && !native {
        env.insert("WINEDLLOVERRIDES".into(), dlls.join(";"));
    }
    for (k, v) in kv_rows(&d.get_gm_envs()) {
        if !k.is_empty() {
            env.insert(k, v);
        }
    }

    let Some(gm_id) = with_state(|s| s.desk.gm.id.clone()) else { return };
    let runner = with_state(|s| s.desk.gm.runner_paths.get(d.get_gm_runner_index().max(0) as usize).cloned()).flatten().unwrap_or_else(|| "/usr/bin/wine".into());
    let opt = |s: SharedString| Some(s.trim().to_string()).filter(|s| !s.is_empty());
    let exe = d.get_gm_exe().trim().to_string();
    let prefix = if native { None } else { opt(d.get_gm_prefix()) };
    let args = d.get_gm_args().trim().to_string();
    let pre = d.get_gm_pre().trim().to_string();
    let post = d.get_gm_post().trim().to_string();
    let cover = d.get_gm_cover().trim().to_string();
    let (gamemode, mangohud, cloud) = (d.get_gm_gamemode(), d.get_gm_mangohud(), d.get_gm_cloud());
    let emu_choice = d.get_gm_emu_ids().row_data(d.get_gm_emu_index().max(0) as usize).map(|s| s.to_string()).unwrap_or_default();
    let core = d.get_gm_core().trim().to_string();

    match gm_id {
        Some(id) => {
            let title2 = title.clone();
            // O copertă nouă: imaginea veche (sau lipsa ei) nu mai rămâne în cache
            let cover_changed = with_state(|s| s.game(&id).map(|g| g.cover_url.as_deref().unwrap_or("").trim() != cover)).flatten().unwrap_or(false);
            if cover_changed {
                with_state(|s| super::forget_art(s, &id));
            }
            update_game(&id, move |g| {
                g.title = title2.clone();
                g.exe_path = exe.clone();
                g.runner_path = runner.clone();
                g.wine_prefix = prefix.clone();
                g.launch_args = Some(args.clone());
                g.cover_url = Some(cover.clone());
                g.use_gamemode = gamemode;
                g.use_mangohud = mangohud;
                g.env_vars = Some(env.clone());
                let x = &mut g.extra;
                x.insert("pre_launch_command".into(), json!(pre));
                x.insert("post_exit_command".into(), json!(post));
                x.insert("gamescope".into(), gamescope.clone());
                if g.id.starts_with("epic_") {
                    x.insert("epic_cloud_saves".into(), json!(cloud));
                } else if g.id.starts_with("gog_") {
                    x.insert("gog_cloud_saves".into(), json!(cloud));
                }
                if is_emulated(g) {
                    let x = &mut g.extra;
                    if emu_choice.is_empty() {
                        x.remove("emulator");
                    } else {
                        x.insert("emulator".into(), json!(emu_choice));
                    }
                    if core.is_empty() {
                        x.remove("core");
                    } else {
                        x.insert("core".into(), json!(core));
                    }
                }
            });
        }
        None => {
            let mut g = Game {
                id: now_ms().to_string(),
                title: title.clone(),
                exe_path: exe,
                runner_path: runner,
                wine_prefix: prefix,
                launch_args: Some(args),
                env_vars: Some(env),
                use_gamemode: gamemode,
                use_mangohud: mangohud,
                cover_url: Some(cover.clone()),
                banner_url: Some(cover),
                genre: Some("Action".into()),
                source: Some("custom".into()),
                favorite: Some(false),
                hidden: Some(false),
                tags: Some(Vec::new()),
                ..Default::default()
            };
            g.extra.insert("pre_launch_command".into(), json!(pre));
            g.extra.insert("post_exit_command".into(), json!(post));
            g.extra.insert("gamescope".into(), gamescope);
            add_game(g);
        }
    }
    if silent {
        refresh(ui);
        return;
    }
    d.set_modal(SharedString::new());
    with_state(|s| s.desk.gm = GameCfg::default());
    // pagina jocului își reîncarcă formularul (vezi Timer-ul din tab-ul Settings)
    d.set_gm_for(SharedString::new());
    refresh(ui);
    rebuild_rows(ui);
    dtoast(ui, &tv("toast.settings_saved", &[("title", &title)]), 1);
    // un joc nou adăugat fără copertă: căutată automat
    super::auto_covers(ui);
}

/// Un joc nou în bibliotecă (și în games.json, în afara modului demo)
fn add_game(g: Game) {
    let demo = with_state(|s| {
        s.games.push(g.clone());
        s.demo
    })
    .unwrap_or(true);
    if demo {
        return;
    }
    std::thread::spawn(move || {
        let mut games = library::load_games().unwrap_or_default();
        games.push(g);
        let _ = library::save_games(&games);
    });
}

// ---------------------------------------------------------------------------------------------
// Legăturile cu interfața
// ---------------------------------------------------------------------------------------------

pub fn action(ui: &AppWindow, action: &str) {
    let d = ui.global::<Desk>();
    match action {
        "save" => save(ui, false),
        "browse-exe" => browse_exe(ui),
        "add-dll" => push_row(&d.get_gm_dlls(), "", "n,b"),
        "add-env" => push_row(&d.get_gm_envs(), "", ""),
        "import" => import_profile(ui),
        "export" => export_profile(ui),
        "wiz-browse" => wiz_browse(ui),
        "wiz-start" => wiz_start(ui),
        "tricks-render" => super::tricks::render(ui),
        "tricks-install" => {
            let ri = d.get_gm_runner_index().max(0) as usize;
            let runner = with_state(|s| s.desk.gm.runner_paths.get(ri).cloned()).flatten().unwrap_or_default();
            super::tricks::install(ui, runner);
        }
        a if a.starts_with("trick:") => super::tricks::toggle(ui, &a["trick:".len()..]),
        _ => {}
    }
}

pub fn row_remove(ui: &AppWindow, kind: &str, idx: i32) {
    let d = ui.global::<Desk>();
    let m = if kind == "dll" { d.get_gm_dlls() } else { d.get_gm_envs() };
    if let Some(v) = m.as_any().downcast_ref::<VecModel<DKV>>() {
        if (idx as usize) < v.row_count() {
            v.remove(idx as usize);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Confirmarea generică (confirmDialog): `danger` = buton roșu „Șterge”
// ---------------------------------------------------------------------------------------------

pub type Pending = Box<dyn FnOnce(&AppWindow)>;

pub fn confirm(ui: &AppWindow, msg: &str, danger: bool, ok: Option<String>, then: impl FnOnce(&AppWindow) + 'static) {
    let d = ui.global::<Desk>();
    d.set_confirm_title(t(if danger { "dialog.title_delete" } else { "dialog.title" }).into());
    d.set_confirm_msg(msg.into());
    d.set_confirm_ok(ok.unwrap_or_else(|| t(if danger { "dialog.delete" } else { "dialog.yes" })).into());
    d.set_confirm_danger(danger);
    with_state(|s| s.desk.confirm = Some(Box::new(then)));
    d.set_confirm_open(true);
}

pub fn confirm_done(ui: &AppWindow, ok: bool) {
    ui.global::<Desk>().set_confirm_open(false);
    // câmpul de text e doar pentru prompt-ul care l-a cerut; îl ascundem după ce citim valoarea
    let weak = ui.as_weak();
    slint::Timer::single_shot(std::time::Duration::from_millis(250), move || {
        if let Some(ui) = weak.upgrade() {
            if !ui.global::<Desk>().get_confirm_open() {
                ui.global::<Desk>().set_confirm_input(false);
            }
        }
    });
    let then = with_state(|s| s.desk.confirm.take()).flatten();
    if let (true, Some(f)) = (ok, then) {
        f(ui);
    }
}

// ---------------------------------------------------------------------------------------------
// Instalatorul de .exe (installer-modal: Adaugă Joc → Install)
// ---------------------------------------------------------------------------------------------

pub fn wizard_open(ui: &AppWindow) {
    let Some(runners) = with_state(|s| {
        if s.runners.is_empty() {
            s.runners = runners::collect_available_runners();
        }
        s.runners.iter().map(|r| (r.name.clone(), r.path.clone())).collect::<Vec<_>>()
    }) else {
        return;
    };
    let mut runners = runners;
    if runners.is_empty() {
        runners.push((t("modal.game.system_wine"), "/usr/bin/wine".into()));
    }
    let labels: Vec<String> = runners.iter().map(|(n, p)| if n.is_empty() { runner_display(p) } else { n.clone() }).collect();
    with_state(|s| s.desk.gm.wiz_paths = runners.into_iter().map(|(_, p)| p).collect());
    let d = ui.global::<Desk>();
    d.set_ctx_open(false);
    d.set_add_menu(false);
    d.set_wiz_runners(strings(labels));
    d.set_wiz_runner_index(0);
    d.set_wiz_args(SharedString::new());
    d.set_modal("wizard".into());
}

fn wiz_browse(ui: &AppWindow) {
    pick(ui, vec!["--getopenfilename".into(), home(), "*.exe *.msi".into()], vec!["--file-selection".into()], |ui, path| {
        let d = ui.global::<Desk>();
        d.set_wiz_exe(path.clone().into());
        if d.get_wiz_title().trim().is_empty() {
            // Ca în aplicație: fără „setup”, „installer”, „_” și „.exe”
            let file = path.rsplit('/').next().unwrap_or("");
            let mut clean = String::new();
            let mut i = 0;
            'outer: while i < file.len() {
                for w in ["setup", "installer", ".exe"] {
                    if file.get(i..i + w.len()).is_some_and(|x| x.eq_ignore_ascii_case(w)) {
                        clean.push(' ');
                        i += w.len();
                        continue 'outer;
                    }
                }
                let c = file[i..].chars().next().unwrap_or(' ');
                clean.push(c);
                i += c.len_utf8();
            }
            let clean = clean.replace('_', " ").split_whitespace().collect::<Vec<_>>().join(" ");
            d.set_wiz_title(if clean.is_empty() { "New Game".into() } else { clean.into() });
        }
    });
}

fn wiz_start(ui: &AppWindow) {
    let d = ui.global::<Desk>();
    let title = d.get_wiz_title().trim().to_string();
    let installer = d.get_wiz_exe().trim().to_string();
    if title.is_empty() || installer.is_empty() {
        dtoast(ui, &t("toast.installer_missing_fields"), 2);
        return;
    }
    if super::instlog::running() {
        // un singur instalator odată: arătăm jurnalul celui care rulează
        super::instlog::reopen(ui);
        return;
    }
    let Some((runner, prefix_base)) = with_state(|s| {
        (s.desk.gm.wiz_paths.get(d.get_wiz_runner_index().max(0) as usize).cloned().unwrap_or_default(), s.prefix_dir.clone())
    }) else {
        return;
    };
    let args = nexusdeck_core::launch::split_launch_args(&d.get_wiz_args());
    // ID-ul jocului se alege de acum, ca jurnalul să rămână legat de el
    let id = now_ms().to_string();
    let log = super::instlog::log_path_for(&id).unwrap_or_else(|| std::env::temp_dir().join("nexusdeck-install.log"));
    let prefix = nexusdeck_core::wine_tools::installer_prefix(&title, prefix_base.as_deref()).display().to_string();
    super::instlog::begin(ui, &title, log.clone(), prefix, runner.clone());
    let (t2, r2) = (title.clone(), runner.clone());
    background(
        ui,
        move || nexusdeck_core::events::block_on(nexusdeck_core::wine_tools::run_game_installer_logged(installer, t2, r2, prefix_base, args, Some(log))),
        move |ui, res| {
            let ok = matches!(&res, Ok(r) if r.success && r.detected_exe.is_some());
            if super::instlog::finish(ui, ok) {
                dtoast(ui, &t("toast.installer_cancelled"), 0);
                return;
            }
            match res {
            Ok(r) if r.success && r.detected_exe.is_some() => {
                let g = Game {
                    id: id.clone(),
                    title: title.clone(),
                    exe_path: r.detected_exe.unwrap_or_default(),
                    runner_path: runner,
                    wine_prefix: Some(r.wine_prefix),
                    launch_args: Some(String::new()),
                    use_gamemode: true,
                    use_mangohud: true,
                    cover_url: Some(String::new()),
                    banner_url: Some(String::new()),
                    genre: Some("Action".into()),
                    source: Some("custom".into()),
                    favorite: Some(false),
                    hidden: Some(false),
                    tags: Some(Vec::new()),
                    ..Default::default()
                };
                add_game(g.clone());
                refresh(ui);
                rebuild_rows(ui);
                let msg = tv("toast.installer_success", &[("title", &title)]);
                dtoast(ui, &msg, 1);
                crate::notify::send(ui, &t("notify.installed"), &msg);
                super::fetch_cover(ui, g);
            }
            Ok(r) => dtoast(ui, &if r.message.is_empty() { t("toast.installer_cancelled") } else { r.message }, 0),
            Err(e) => dtoast(ui, &tv("toast.error_generic", &[("err", &e)]), 2),
            }
        },
    );
}

#[cfg(test)]
mod drop_tests {
    #[test]
    fn titles_from_files() {
        assert_eq!(super::title_from_file("/games/Hollow_Knight/hollow_knight.x86_64"), "hollow knight");
        assert_eq!(super::title_from_file("/g/Celeste-Linux.sh"), "Celeste Linux");
        assert_eq!(super::title_from_file("C:\\Games\\Hades.exe"), "Hades");
        assert_eq!(super::title_from_file("/g/start"), "start");
    }
}
