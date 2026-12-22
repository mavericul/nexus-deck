// Sursele din bara laterală: resincronizarea Steam (syncExternalGames), login-ul Epic / GOG
// (#epic-login-modal, #gog-login-modal), resincronizarea GOG și scanarea Lutris.

use super::*;
use nexusdeck_core::{amazon, epic_store, gog, http, itch, launchers};

const ITCH_KEYS_URL: &str = "https://itch.io/user/settings/api-keys";

/// Datele login-ului Amazon în curs (de la `nile auth --login --non-interactive`)
static AMAZON_LOGIN: std::sync::Mutex<Option<amazon::LoginData>> = std::sync::Mutex::new(None);

const EPIC_AUTH_URL: &str = "https://www.epicgames.com/id/login?redirectUrl=https%3A%2F%2Fwww.epicgames.com%2Fid%2Fapi%2Fredirect%3FclientId%3D34a02cf8f4414e29b15921876da36f9a%26responseType%3Dcode";
const GOG_AUTH_URL: &str = "https://auth.gog.com/auth?client_id=46899977096215655&redirect_uri=https%3A%2F%2Fembed.gog.com%2Fon_login_success%3Forigin%3Dclient&response_type=code&layout=client2";

/// Aplică `change` bibliotecii din memorie și (în afara modului demo) celei din games.json.
/// Întoarce rezultatul aplicării pe biblioteca din memorie.
pub(super) fn mutate_library<R: Send + 'static>(change: impl Fn(&mut Vec<Game>) -> R + Send + Clone + 'static) -> Option<R> {
    let (res, demo) = with_state(|s| (change.clone()(&mut s.games), s.demo))?;
    if !demo {
        std::thread::spawn(move || {
            let mut games = library::load_games().unwrap_or_default();
            change(&mut games);
            let _ = library::save_games(&games);
        });
    }
    Some(res)
}

fn installed_flag(g: &mut Game, on: bool) {
    g.extra.insert("is_installed".into(), json!(on));
}

/// Rulează `job` pe alt fir, apoi `done` pe firul interfeței
pub(super) fn bg<T: Send + 'static>(ui: &AppWindow, job: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(&AppWindow, T) + Send + 'static) {
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let r = job();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak.upgrade() {
                done(&ui, r);
            }
        });
    });
}

fn library_changed(ui: &AppWindow) {
    refresh(ui);
    rebuild_rows(ui);
    // jocurile noi fără copertă (ex. din Lutris): căutate automat
    super::auto_covers(ui);
}

pub fn source_action(ui: &AppWindow, src: &str) {
    match src {
        "steam" => {
            dtoast(ui, &t("toast.steam_auto_detected"), 0);
            sync_external(ui);
        }
        "epic" => open_login(ui, "epic"),
        "gog" => {
            if gog::load_session().is_some() {
                resync_gog(ui);
            } else {
                open_login(ui, "gog");
            }
        }
        "itch" => {
            if itch::load_key().is_some() {
                resync_itch(ui);
            } else {
                open_login(ui, "itch");
            }
        }
        "amazon" => {
            if !amazon::available() {
                dtoast_for(ui, &t("amazon.no_nile"), 2, 12000);
                return;
            }
            bg(ui, amazon::status, |ui, st| if st.is_some() { resync_amazon(ui) } else { open_login(ui, "amazon") });
        }
        "ea" | "ubisoft" | "battlenet" => launcher_action(ui, src),
        "lutris" => scan_lutris(ui),
        "emulator" => emus::open(ui),
        _ => {}
    }
}

fn open_login(ui: &AppWindow, store: &str) {
    let d = ui.global::<Desk>();
    d.set_login_store(store.into());
    d.set_login_code(SharedString::new());
    d.set_login_busy(false);
    d.set_modal("login".into());
}

pub fn login_action(ui: &AppWindow, action: &str) {
    let d = ui.global::<Desk>();
    let store = d.get_login_store().to_string();
    if store == "itch" || store == "amazon" {
        return store_login_action(ui, &store, action);
    }
    let epic = store == "epic";
    match action {
        "open" => {
            let _ = crate::opener().arg(if epic { EPIC_AUTH_URL } else { GOG_AUTH_URL }).spawn();
        }
        "submit" => {
            let code = d.get_login_code().trim().to_string();
            if code.is_empty() {
                dtoast(ui, &t(if epic { "toast.epic_auth_enter_code" } else { "gog.enter_code" }), 2);
                return;
            }
            if d.get_login_busy() {
                return;
            }
            d.set_login_busy(true);
            if epic {
                dtoast(ui, &t("toast.epic_authenticating"), 0);
                bg(
                    ui,
                    move || nexusdeck_core::events::block_on(epic_store::login(code)),
                    |ui, res| {
                        let d = ui.global::<Desk>();
                        d.set_login_busy(false);
                        match res {
                            Ok(r) => {
                                let count = r.games.len();
                                merge_epic(r.games);
                                library_changed(ui);
                                d.set_modal(SharedString::new());
                                dtoast(ui, &tv("toast.epic_connected", &[("name", &r.display_name), ("count", &count.to_string())]), 1);
                            }
                            Err(e) => dtoast(ui, &e, 2),
                        }
                    },
                );
            } else {
                dtoast(ui, &t("gog.connecting"), 0);
                bg(
                    ui,
                    move || {
                        nexusdeck_core::events::block_on(async move {
                            let session = gog::login(&http::api_client(), &code).await?;
                            let games = gog::library(&http::api_client()).await?;
                            Ok::<_, String>((session.username, games))
                        })
                    },
                    |ui, res| {
                        let d = ui.global::<Desk>();
                        d.set_login_busy(false);
                        match res {
                            Ok((name, games)) => {
                                let count = games.len();
                                merge_gog(games);
                                library_changed(ui);
                                d.set_modal(SharedString::new());
                                let name = if name.is_empty() { "GOG".to_string() } else { name };
                                dtoast(ui, &tv("gog.connected", &[("name", &name), ("count", &count.to_string())]), 1);
                            }
                            Err(e) => dtoast(ui, &e, 2),
                        }
                    },
                );
            }
        }
        _ => {}
    }
}

/// Login-ul itch.io (cheia API) și Amazon (adresa la care ajungi după login, prin nile)
fn store_login_action(ui: &AppWindow, store: &str, action: &str) {
    let d = ui.global::<Desk>();
    let is_itch = store == "itch";
    match action {
        "open" if is_itch => {
            let _ = crate::opener().arg(ITCH_KEYS_URL).spawn();
        }
        "open" => {
            if d.get_login_busy() {
                return;
            }
            d.set_login_busy(true);
            bg(ui, amazon::login_start, |ui, res| {
                ui.global::<Desk>().set_login_busy(false);
                match res {
                    Ok(data) => {
                        let _ = crate::opener().arg(&data.url).spawn();
                        *AMAZON_LOGIN.lock().unwrap_or_else(|e| e.into_inner()) = Some(data);
                    }
                    Err(e) => dtoast(ui, &crate::core_msgs::localize(&e), 2),
                }
            });
        }
        "submit" => {
            let code = d.get_login_code().trim().to_string();
            if code.is_empty() {
                dtoast(ui, &t(if is_itch { "itch.enter_key" } else { "amazon.enter_url" }), 2);
                return;
            }
            if d.get_login_busy() {
                return;
            }
            let pending = AMAZON_LOGIN.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if !is_itch && pending.is_none() {
                dtoast(ui, &t("amazon.open_first"), 2);
                return;
            }
            d.set_login_busy(true);
            dtoast(ui, &t(if is_itch { "itch.connecting" } else { "amazon.connecting" }), 0);
            let itch_job = is_itch;
            bg(
                ui,
                move || -> Result<(String, usize), String> {
                    if itch_job {
                        nexusdeck_core::events::block_on(async {
                            let name = itch::login(&http::api_client(), &code).await?;
                            let games = itch::library(&http::api_client()).await?;
                            Ok((name, merge_itch(games)))
                        })
                    } else {
                        let name = amazon::login_finish(&pending.unwrap_or_default(), &code)?;
                        let games = amazon_with_launch(amazon::library()?);
                        Ok((name, merge_amazon(games)))
                    }
                },
                move |ui, res| {
                    let d = ui.global::<Desk>();
                    d.set_login_busy(false);
                    match res {
                        Ok((name, count)) => {
                            if !itch_job {
                                *AMAZON_LOGIN.lock().unwrap_or_else(|e| e.into_inner()) = None;
                            }
                            library_changed(ui);
                            d.set_modal(SharedString::new());
                            let key = if itch_job { "itch.connected" } else { "amazon.connected" };
                            dtoast(ui, &tv(key, &[("name", &name), ("count", &count.to_string())]), 1);
                        }
                        Err(e) => dtoast(ui, &crate::core_msgs::localize(&e), 2),
                    }
                },
            );
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------------------------
// EA app, Ubisoft Connect și Battle.net: aplicația oficială într-un prefix propriu (pe Linux), jocurile ei detectate
// ---------------------------------------------------------------------------------------------

fn launcher_prefix(store: &str) -> std::path::PathBuf {
    let base = with_state(|s| s.prefix_dir.clone()).flatten();
    launchers::prefix_for(store, base.as_deref())
}

/// Butonul din bara laterală: instalează aplicația (prima dată), altfel caută jocurile instalate
pub fn launcher_action(ui: &AppWindow, store: &str) {
    if cfg!(windows) || launchers::launcher_exe(store, &launcher_prefix(store)).is_some() {
        scan_launcher(ui, store, false);
        return;
    }
    let id = launchers::launcher_id(store);
    if with_state(|s| s.installs.contains_key(&id)).unwrap_or(false) {
        return;
    }
    let st = store.to_string();
    let msg = tv("launcher.install_confirm", &[("app", launchers::display_name(store))]);
    gamecfg::confirm(ui, &msg, false, Some(t("launcher.install_btn")), move |ui| install_launcher(ui, &st));
}

fn install_launcher(ui: &AppWindow, store: &str) {
    let id = launchers::launcher_id(store);
    let name = launchers::display_name(store);
    // Aplicația apare în bibliotecă și în panoul de descărcări cât se instalează
    let (id2, st) = (id.clone(), store.to_string());
    mutate_library(move |games| {
        if !games.iter().any(|g| g.id == id2) {
            let mut g = Game { id: id2.clone(), title: name.to_string(), source: Some(st.clone()), ..Default::default() };
            installed_flag(&mut g, false);
            games.push(g);
        }
    });
    with_state(|s| s.installs.insert(id.clone(), 0.0));
    library_changed(ui);
    dtoast_for(ui, &tv(if store == "ea" || store == "battlenet" { "launcher.installing_ea" } else { "launcher.installing" }, &[("app", name)]), 0, 9000);
    let Some((events, base)) = with_state(|s| (s.events.clone(), s.prefix_dir.clone())) else { return };
    let st = store.to_string();
    std::thread::spawn(move || {
        let _ = launchers::install_launcher(&events, &st, base.as_deref());
    });
}

/// Progresul instalării aplicației (evenimentul launcher-install-progress)
pub fn launcher_progress(ui: &AppWindow, p: &Value) {
    let store = p["store"].as_str().unwrap_or("").to_string();
    let id = launchers::launcher_id(&store);
    let name = launchers::display_name(&store);
    match p["status"].as_str().unwrap_or("") {
        "completed" => {
            with_state(|s| s.installs.remove(&id));
            let r = p["result"].clone();
            mutate_library(move |games| {
                if let Some(g) = games.iter_mut().find(|g| g.id == id) {
                    g.exe_path = r["exe_path"].as_str().unwrap_or("").to_string();
                    g.wine_prefix = r["wine_prefix"].as_str().map(str::to_string);
                    g.runner_path = r["runner_path"].as_str().unwrap_or("").to_string();
                    installed_flag(g, true);
                }
            });
            library_changed(ui);
            let msg = tv("launcher.installed", &[("app", name)]);
            dtoast_for(ui, &msg, 1, 12000);
            crate::notify::send(ui, &t("notify.installed"), &msg);
            // Prima pornire: te conectezi în aplicație
            crate::launch(ui, &launchers::launcher_id(&store));
        }
        "error" => {
            with_state(|s| s.installs.remove(&id));
            let id2 = id.clone();
            mutate_library(move |games| games.retain(|g| g.id != id2 || g.is_installed()));
            library_changed(ui);
            dtoast_for(ui, &crate::core_msgs::localize(p["message"].as_str().unwrap_or("")), 2, 10000);
        }
        _ => {
            let pct = p["percent"].as_f64().unwrap_or(0.0) as f32;
            with_state(|s| s.installs.insert(id, pct));
            super::refresh(ui);
        }
    }
}

/// Jocurile instalate de EA app / Ubisoft Connect / Battle.net: cele noi intră în bibliotecă, cele dezinstalate
/// din aplicație ies. `quiet`: la pornire, fără mesaje.
pub fn scan_launcher(ui: &AppWindow, store: &str, quiet: bool) {
    let prefix = launcher_prefix(store);
    if !cfg!(windows) && launchers::launcher_exe(store, &prefix).is_none() {
        return;
    }
    let st = store.to_string();
    let runner = with_state(|s| s.game(&launchers::launcher_id(store)).map(|g| g.runner_path.clone())).flatten().filter(|r| !r.is_empty());
    bg(
        ui,
        {
            let st = st.clone();
            move || (launchers::scan_games(&st, &prefix), launchers::launcher_exe(&st, &prefix))
        },
        move |ui, (found, app_exe)| {
            let n = found.len();
            let store = st.clone();
            let prefix = launcher_prefix(&store);
            let added = mutate_library(move |games| {
                let mut added = 0;
                for x in &found {
                    match games.iter_mut().find(|g| g.id == x.id) {
                        Some(g) => {
                            if !g.is_installed() {
                                g.exe_path = x.exe_path.clone();
                                installed_flag(g, true);
                            }
                        }
                        None => {
                            let mut g = Game { id: x.id.clone(), title: x.title.clone(), source: Some(store.clone()), exe_path: x.exe_path.clone(), launch_args: x.launch_args.clone(), ..Default::default() };
                            if !cfg!(windows) {
                                g.wine_prefix = Some(prefix.to_string_lossy().into_owned());
                                g.runner_path = runner.clone().unwrap_or_else(launchers::best_runner);
                            }
                            g.extra.insert(format!("{store}_install_path"), json!(x.install_dir));
                            installed_flag(&mut g, true);
                            games.push(g);
                            added += 1;
                        }
                    }
                }
                // Aplicația însăși (instalată în prefix, dar lipsă din bibliotecă)
                let launcher = launchers::launcher_id(&store);
                if let Some(exe) = app_exe.as_ref().filter(|_| !games.iter().any(|g| g.id == launcher)) {
                    let mut g = Game { id: launcher.clone(), title: launchers::display_name(&store).into(), source: Some(store.clone()), exe_path: exe.to_string_lossy().into_owned(), wine_prefix: Some(prefix.to_string_lossy().into_owned()), runner_path: runner.clone().unwrap_or_else(launchers::best_runner), ..Default::default() };
                    installed_flag(&mut g, true);
                    games.push(g);
                }
                // Dezinstalate din aplicație între timp
                for g in games.iter_mut().filter(|g| g.source.as_deref() == Some(store.as_str()) && g.id != launcher && g.is_installed()) {
                    if !found.iter().any(|x| x.id == g.id) {
                        installed_flag(g, false);
                    }
                }
                added
            })
            .unwrap_or(0);
            library_changed(ui);
            if !quiet || added > 0 {
                let app = launchers::display_name(&st);
                dtoast(ui, &tv("launcher.scanned", &[("app", app), ("count", &n.to_string()), ("new", &added.to_string())]), 1);
            }
        },
    );
}

/// Pornește aplicația oficială (meniul din bara laterală)
pub fn open_launcher(ui: &AppWindow, store: &str) {
    let id = launchers::launcher_id(store);
    if with_state(|s| s.game(&id).is_some_and(|g| g.is_installed())).unwrap_or(false) {
        crate::launch(ui, &id);
    } else if cfg!(windows) {
        let url = match store {
            "ea" => "https://www.ea.com/ea-app",
            "battlenet" => "https://download.battle.net/",
            _ => "https://ubisoftconnect.com",
        };
        let _ = crate::opener().arg(url).spawn();
    } else {
        launcher_action(ui, store);
    }
}

/// Jocurile itch.io: noi în bibliotecă (neinstalate), iar cele existente își păstrează setările
fn merge_itch(list: Vec<itch::ItchGame>) -> usize {
    mutate_library(move |games| {
        let mut added = 0;
        for x in &list {
            match games.iter_mut().find(|g| g.id == x.id) {
                None => {
                    let mut g = Game { id: x.id.clone(), title: x.title.clone(), source: Some("itch".into()), cover_url: x.cover_url.clone(), ..Default::default() };
                    g.extra.insert("itch_key_id".into(), json!(x.key_id));
                    g.extra.insert("itch_url".into(), json!(x.url));
                    installed_flag(&mut g, false);
                    games.push(g);
                    added += 1;
                }
                Some(ex) => {
                    ex.extra.insert("itch_key_id".into(), json!(x.key_id));
                    if ex.cover_url.as_deref().unwrap_or("").is_empty() && x.cover_url.is_some() {
                        ex.cover_url = x.cover_url.clone();
                    }
                }
            }
        }
        added
    })
    .unwrap_or(0)
}

/// Pentru jocurile instalate prin nile (și din afara NexusDeck): comanda de pornire
fn amazon_with_launch(list: Vec<amazon::AmazonGame>) -> Vec<(amazon::AmazonGame, Option<Value>)> {
    let prefix_base = with_state(|s| s.prefix_dir.clone()).flatten();
    list.into_iter()
        .map(|g| {
            let info = g.install_path.as_ref().and_then(|path| {
                let (exe, args, env) = amazon::launch_info(&g.product_id).ok()?;
                let (prefix, runner) = amazon::default_wine(&g.product_id, prefix_base.as_deref());
                let env: serde_json::Map<String, Value> = env.into_iter().map(|(k, v)| (k, Value::String(v))).collect();
                Some(json!({ "exe_path": exe, "launch_args": amazon::join_args(&args), "env": env, "install_path": path, "wine_prefix": prefix, "runner_path": runner }))
            });
            (g, info)
        })
        .collect()
}

fn merge_amazon(list: Vec<(amazon::AmazonGame, Option<Value>)>) -> usize {
    mutate_library(move |games| {
        let mut added = 0;
        for (x, info) in &list {
            let pos = games.iter().position(|g| g.id == x.id);
            let g = match pos {
                Some(p) => &mut games[p],
                None => {
                    let mut g = Game { id: x.id.clone(), title: x.title.clone(), source: Some("amazon".into()), banner_url: x.banner_url.clone(), ..Default::default() };
                    if !x.genres.is_empty() {
                        g.genre = Some(x.genres.join(", "));
                    }
                    installed_flag(&mut g, false);
                    games.push(g);
                    added += 1;
                    games.last_mut().expect("just pushed")
                }
            };
            match info {
                // Instalat prin nile, dar încă nu pornit din NexusDeck: comanda, prefixul și runner-ul
                Some(i) if !g.is_installed() => {
                    g.exe_path = i["exe_path"].as_str().unwrap_or("").to_string();
                    g.launch_args = i["launch_args"].as_str().filter(|a| !a.is_empty()).map(str::to_string);
                    let env = g.env_vars.get_or_insert_with(Default::default);
                    for (k, v) in i["env"].as_object().into_iter().flatten() {
                        if let Some(v) = v.as_str() {
                            env.insert(k.clone(), v.to_string());
                        }
                    }
                    g.extra.insert("amazon_install_path".into(), i["install_path"].clone());
                    if g.wine_prefix.as_deref().unwrap_or("").is_empty() {
                        g.wine_prefix = i["wine_prefix"].as_str().map(str::to_string);
                    }
                    if g.runner_path.is_empty() {
                        g.runner_path = i["runner_path"].as_str().unwrap_or("").to_string();
                    }
                    installed_flag(g, true);
                }
                // Dezinstalat din nile între timp
                None if g.is_installed() => {
                    g.exe_path.clear();
                    installed_flag(g, false);
                }
                _ => {}
            }
        }
        added
    })
    .unwrap_or(0)
}

fn resync_itch(ui: &AppWindow) {
    dtoast(ui, &t("itch.resyncing"), 0);
    bg(
        ui,
        || nexusdeck_core::events::block_on(itch::library(&http::api_client())),
        |ui, res| match res {
            Ok(list) => {
                let added = merge_itch(list);
                library_changed(ui);
                dtoast(ui, &tv("store.resynced", &[("store", "itch.io"), ("count", &added.to_string())]), 1);
            }
            Err(e) => {
                dtoast(ui, &crate::core_msgs::localize(&e), 2);
                if itch::load_key().is_none() || e.contains("Cheia API") {
                    open_login(ui, "itch");
                }
            }
        },
    );
}

fn resync_amazon(ui: &AppWindow) {
    dtoast(ui, &t("amazon.resyncing"), 0);
    bg(
        ui,
        || amazon::library().map(amazon_with_launch),
        |ui, res| match res {
            Ok(list) => {
                let added = merge_amazon(list);
                library_changed(ui);
                dtoast(ui, &tv("store.resynced", &[("store", "Amazon"), ("count", &added.to_string())]), 1);
            }
            Err(e) => {
                dtoast(ui, &crate::core_msgs::localize(&e), 2);
                if e.contains("Conectează") {
                    open_login(ui, "amazon");
                }
            }
        },
    );
}

/// mergeEpicSyncResult
fn merge_epic(list: Vec<Game>) -> usize {
    mutate_library(move |games| {
        let mut added = 0;
        for eg in &list {
            let inst = !eg.exe_path.is_empty();
            match games.iter_mut().find(|g| g.id == eg.id) {
                None => {
                    let mut g = eg.clone();
                    installed_flag(&mut g, inst);
                    games.push(g);
                    added += 1;
                }
                Some(ex) => {
                    if ex.exe_path.is_empty() && inst {
                        ex.exe_path = eg.exe_path.clone();
                        installed_flag(ex, true);
                    }
                }
            }
        }
        added
    })
    .unwrap_or(0)
}

/// gogInstallFields
fn gog_install_fields(g: &mut Game, x: &gog::GogGame) {
    g.exe_path = x.exe_path.clone().unwrap_or_default();
    g.runner_path = x.runner_path.clone().unwrap_or_default();
    g.wine_prefix = x.wine_prefix.clone();
    g.launch_args = x.launch_args.clone();
    installed_flag(g, true);
    g.extra.insert("gog_install_path".into(), json!(x.install_path.clone().unwrap_or_default()));
    g.extra.insert("gog_platform".into(), json!(x.platform.clone().unwrap_or_default()));
    g.extra.insert("gog_heroic".into(), json!(x.heroic));
    if let Some(v) = &x.version {
        g.extra.insert("gog_version".into(), json!(v));
    }
}

/// mergeGogSyncResult
fn merge_gog(list: Vec<gog::GogGame>) -> usize {
    mutate_library(move |games| {
        let mut added = 0;
        for x in &list {
            match games.iter_mut().find(|g| g.id == x.id) {
                None => {
                    let mut g = Game {
                        id: x.id.clone(),
                        title: x.title.clone(),
                        source: Some("gog".into()),
                        cover_url: x.cover_url.clone(),
                        banner_url: x.banner_url.clone(),
                        ..Default::default()
                    };
                    g.extra.insert("gog_product_id".into(), json!(x.product_id));
                    if x.installed {
                        gog_install_fields(&mut g, x);
                    } else {
                        installed_flag(&mut g, false);
                    }
                    games.push(g);
                    added += 1;
                }
                Some(ex) => {
                    ex.extra.insert("gog_product_id".into(), json!(x.product_id));
                    if ex.cover_url.as_deref().unwrap_or("").is_empty() && x.cover_url.is_some() {
                        ex.cover_url = x.cover_url.clone();
                    }
                    if ex.banner_url.as_deref().unwrap_or("").is_empty() && x.banner_url.is_some() {
                        ex.banner_url = x.banner_url.clone();
                    }
                    let heroic = ex.extra.get("gog_heroic").and_then(|v| v.as_bool()) == Some(true);
                    if x.installed && !ex.is_installed() {
                        gog_install_fields(ex, x);
                    } else if !x.installed && heroic && ex.is_installed() {
                        // Dezinstalat din Heroic între timp
                        ex.exe_path.clear();
                        installed_flag(ex, false);
                        ex.extra.insert("gog_install_path".into(), json!(""));
                        ex.extra.insert("gog_heroic".into(), json!(false));
                    }
                }
            }
        }
        added
    })
    .unwrap_or(0)
}

fn resync_gog(ui: &AppWindow) {
    dtoast(ui, &t("gog.resyncing"), 0);
    bg(
        ui,
        || nexusdeck_core::events::block_on(gog::library(&http::api_client())),
        |ui, res| match res {
            Ok(list) => {
                let added = merge_gog(list);
                library_changed(ui);
                dtoast(ui, &tv("gog.resynced", &[("count", &added.to_string())]), 1);
                super::check_gog_updates(ui);
            }
            Err(e) => {
                dtoast(ui, &e, 2);
                // Sesiune expirată sau lipsă: din nou la login
                if e.contains("conectat") || e.contains("Conectează") {
                    open_login(ui, "gog");
                }
            }
        },
    );
}

/// syncExternalGames: Steam și celelalte launchere găsite pe disc
fn sync_external(ui: &AppWindow) {
    bg(ui, nexusdeck_core::steam::scan_launchers, |ui, scanned| {
        let res = mutate_library(move |games| {
            let (mut added, mut updated) = (0usize, 0usize);
            for sc in &scanned {
                let key = sc.title.to_lowercase();
                let pos = games.iter().position(|g| g.id == sc.id).map(|p| (p, true)).or_else(|| games.iter().position(|g| g.title.to_lowercase() == key).map(|p| (p, false)));
                let Some((p, same_id)) = pos else {
                    games.push(sc.clone());
                    added += 1;
                    continue;
                };
                let ex = &mut games[p];
                if same_id {
                    // Istoricul din Steam: valoarea mai mare
                    let pt = sc.playtime_minutes.unwrap_or(0);
                    if pt > ex.playtime_minutes.unwrap_or(0) {
                        ex.playtime_minutes = Some(pt);
                    }
                    let lp = sc.extra.get("last_played").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    if lp > ex.extra.get("last_played").and_then(|v| v.as_f64()).unwrap_or(0.0) {
                        ex.extra.insert("last_played".into(), json!(lp));
                    }
                }
                let was = ex.is_installed();
                let now = sc.is_installed();
                if !was && now {
                    installed_flag(ex, true);
                    if !sc.exe_path.is_empty() {
                        ex.exe_path = sc.exe_path.clone();
                    }
                    updated += 1;
                } else if was && !now && same_id && sc.id.starts_with("steam_") && ex.exe_path.starts_with("steam://") {
                    // Dezinstalat din clientul Steam
                    installed_flag(ex, false);
                    ex.exe_path = format!("steam://install/{}", sc.id.trim_start_matches("steam_"));
                    updated += 1;
                }
            }
            (added, updated)
        });
        let (added, updated) = res.unwrap_or((0, 0));
        library_changed(ui);
        if added > 0 || updated > 0 {
            dtoast(ui, &tv("toast.sync_complete", &[("added", &added.to_string()), ("updated", &updated.to_string())]), 1);
        } else {
            dtoast(ui, &t("toast.sync_uptodate"), 0);
        }
    });
}

fn scan_lutris(ui: &AppWindow) {
    dtoast(ui, &t("toast.lutris_scanning"), 0);
    bg(ui, nexusdeck_core::steam::scan_launchers, |ui, scanned| {
        let lutris: Vec<Game> = scanned.into_iter().filter(|g| g.source.as_deref() == Some("lutris")).collect();
        let added = mutate_library(move |games| {
            let mut added = 0;
            for sc in &lutris {
                let key = sc.title.to_lowercase();
                if !games.iter().any(|g| g.id == sc.id || g.title.to_lowercase() == key) {
                    games.push(sc.clone());
                    added += 1;
                }
            }
            added
        })
        .unwrap_or(0);
        if added > 0 {
            library_changed(ui);
            dtoast(ui, &tv("toast.lutris_imported", &[("count", &added.to_string())]), 1);
        } else {
            dtoast(ui, &t("toast.lutris_none"), 0);
        }
    });
}

// ---------------------------------------------------------------------------------------------
// Meniul contextual al surselor (#source-context-menu): Resync Library / Disconnect & Remove
// ---------------------------------------------------------------------------------------------

pub fn source_ctx_action(ui: &AppWindow, src: &str, action: &str) {
    match action {
        "resync" => match src {
            "emulator" => emus::scan(ui),
            "gog" => resync_gog(ui),
            "itch" => resync_itch(ui),
            "ea" | "ubisoft" | "battlenet" => scan_launcher(ui, src, false),
            "amazon" => resync_amazon(ui),
            "epic" => {
                dtoast(ui, &t("toast.epic_resyncing"), 0);
                bg(
                    ui,
                    || nexusdeck_core::events::block_on(epic_store::sync()),
                    |ui, res| match res {
                        Ok(r) => {
                            let name = r.display_name.clone();
                            let added = merge_epic(r.games);
                            library_changed(ui);
                            dtoast(ui, &tv("toast.epic_resynced", &[("name", &name), ("count", &added.to_string())]), 1);
                            super::check_epic_updates(ui);
                        }
                        Err(e) => dtoast(ui, &e, 2),
                    },
                );
            }
            _ => sync_external(ui),
        },
        "open-app" => open_launcher(ui, src),
        "disconnect" => {
            let src = src.to_lowercase();
            let name = match src.as_str() {
                "itch" => "itch.io".to_string(),
                "ea" => "EA app".to_string(),
                "ubisoft" => "Ubisoft Connect".to_string(),
                "battlenet" => "Battle.net".to_string(),
                "amazon" => "Amazon".to_string(),
                s => s.to_uppercase(),
            };
            let msg = tv("lib.disconnect_confirm", &[("source", &name)]);
            gamecfg::confirm(ui, &msg, true, None, move |ui| {
                let tag = src.clone();
                mutate_library(move |games| games.retain(|g| source_tag(g).to_lowercase() != tag));
                if src == "gog" {
                    std::thread::spawn(gog::logout);
                }
                if src == "itch" {
                    itch::logout();
                }
                if src == "amazon" {
                    std::thread::spawn(|| {
                        let _ = amazon::logout();
                    });
                }
                let reset = with_state(|s| s.desk.nav.to_lowercase() == src).unwrap_or(false);
                if reset {
                    with_state(|s| s.desk.nav = "installed".into());
                }
                library_changed(ui);
                dtoast(ui, &tv("toast.source_disconnected", &[("source", &name)]), 0);
            });
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------------------------
// Colecțiile din bara laterală: renameGlobalTag / deleteGlobalTag
// ---------------------------------------------------------------------------------------------

pub fn tag_action(ui: &AppWindow, action: &str, tag: &str) {
    let old = tag.to_string();
    match action {
        "rename" => {
            let d = ui.global::<Desk>();
            d.set_confirm_text(old.as_str().into());
            d.set_confirm_input(true);
            let msg = tv("lib.rename_tag_prompt", &[("tag", &old)]);
            gamecfg::confirm(ui, &msg, false, Some(t("modal.game.save")), move |ui| {
                let new = ui.global::<Desk>().get_confirm_text().trim().to_string();
                if new.is_empty() || new == old {
                    return;
                }
                let (o, n) = (old.clone(), new.clone());
                mutate_library(move |games| {
                    for g in games.iter_mut() {
                        if let Some(tags) = g.tags.as_mut() {
                            let mut out: Vec<String> = Vec::new();
                            for x in tags.iter() {
                                let x = if *x == o { n.clone() } else { x.clone() };
                                if !out.contains(&x) {
                                    out.push(x);
                                }
                            }
                            *tags = out;
                        }
                    }
                });
                with_state(|s| {
                    if s.desk.nav == format!("tag:{old}") {
                        s.desk.nav = format!("tag:{new}");
                    }
                });
                library_changed(ui);
                dtoast(ui, &tv("toast.tag_renamed", &[("oldTag", &old), ("newTag", &new)]), 1);
            });
            ui.global::<Desk>().set_confirm_title(t("lib.edit_tag_title").into());
        }
        "delete" => {
            let msg = tv("lib.delete_tag_confirm", &[("tag", &old)]);
            gamecfg::confirm(ui, &msg, true, None, move |ui| {
                let o = old.clone();
                mutate_library(move |games| {
                    for g in games.iter_mut() {
                        if let Some(tags) = g.tags.as_mut() {
                            tags.retain(|x| *x != o);
                        }
                    }
                });
                with_state(|s| {
                    if s.desk.nav == format!("tag:{old}") {
                        s.desk.nav = "installed".into();
                    }
                });
                library_changed(ui);
                dtoast(ui, &tv("toast.tag_deleted", &[("tag", &old)]), 0);
            });
            ui.global::<Desk>().set_confirm_title(t("lib.delete_tag_title").into());
        }
        _ => {}
    }
}
