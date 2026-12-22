// Componentele Windows instalate cu Winetricks în prefixul jocului (Visual C++, .NET, DirectX,
// fonturi…), din setările jocului. Instalarea rulează în fundal; fereastra poate fi închisă între timp.
use super::*;
use nexusdeck_core::wine_tools::{self, COMMON_VERBS};

/// Ce înseamnă fiecare verb, pe scurt (nume de produse, nu se traduc)
fn describe(verb: &str) -> &'static str {
    match verb {
        "vcrun2022" => "Visual C++ 2015–2022",
        "vcrun2013" => "Visual C++ 2013",
        "vcrun2010" => "Visual C++ 2010",
        "vcrun2008" => "Visual C++ 2008",
        "dotnet48" => ".NET Framework 4.8",
        "dotnetdesktop6" => ".NET Desktop 6",
        "d3dcompiler_47" => "D3D shader compiler",
        "d3dx9" => "DirectX 9 (d3dx9)",
        "corefonts" => "Microsoft core fonts",
        "xact" => "XAudio / XACT",
        "physx" => "NVIDIA PhysX",
        "xna40" => "XNA 4.0",
        _ => "",
    }
}

/// Instalările în curs: prefixul → verbele
#[derive(Default)]
pub struct Tricks {
    running: HashMap<String, Vec<String>>,
    /// Bifate în fereastră, încă neinstalate
    selected: HashSet<String>,
}

fn prefix_key(p: &str) -> String {
    nexusdeck_core::launch::resolve_tilde(p.trim()).trim_end_matches('/').to_string()
}

/// Lista din fereastră, după prefixul scris acum în câmp
pub fn render(ui: &AppWindow) {
    let d = ui.global::<Desk>();
    let prefix = d.get_gm_prefix().to_string();
    let installed = wine_tools::winetricks_installed(&prefix);
    let (selected, busy) = with_state(|s| (s.desk.tricks.selected.clone(), s.desk.tricks.running.get(&prefix_key(&prefix)).cloned())).unwrap_or_default();
    let items: Vec<DTrick> = COMMON_VERBS
        .iter()
        .map(|v| DTrick {
            verb: (*v).into(),
            label: describe(v).into(),
            installed: installed.iter().any(|x| x == v),
            selected: selected.contains(*v),
            busy: busy.as_ref().is_some_and(|b| b.iter().any(|x| x == v)),
        })
        .collect();
    let others: Vec<&String> = installed.iter().filter(|v| !COMMON_VERBS.contains(&v.as_str())).collect();
    d.set_gm_tricks(ModelRc::new(VecModel::from(items)));
    d.set_gm_tricks_other(if others.is_empty() { SharedString::new() } else { tv("tricks.also_installed", &[("list", &others.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", "))]).into() });
    d.set_gm_tricks_busy(busy.map(|b| tv("tricks.installing", &[("list", &b.join(", "))])).unwrap_or_default().into());
    d.set_gm_tricks_ready(!prefix.trim().is_empty() && nexusdeck_core::launch::command_exists("winetricks"));
    d.set_gm_tricks_hint(if !nexusdeck_core::launch::command_exists("winetricks") { t("tricks.missing") } else if prefix.trim().is_empty() { t("tricks.no_prefix") } else { String::new() }.into());
}

/// La deschiderea ferestrei: nimic bifat
pub fn reset(ui: &AppWindow) {
    with_state(|s| s.desk.tricks.selected.clear());
    ui.global::<Desk>().set_gm_tricks_custom("".into());
    render(ui);
}

pub fn toggle(ui: &AppWindow, verb: &str) {
    with_state(|s| {
        let sel = &mut s.desk.tricks.selected;
        if !sel.remove(verb) {
            sel.insert(verb.to_string());
        }
    });
    render(ui);
}

/// Verbele de instalat: cele bifate, plus cele scrise (despărțite prin spații sau virgule)
fn wanted(selected: &HashSet<String>, custom: &str) -> Result<Vec<String>, String> {
    let mut v: Vec<String> = COMMON_VERBS.iter().filter(|x| selected.contains(**x)).map(|x| x.to_string()).collect();
    for w in custom.split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty()) {
        if !wine_tools::valid_verb(w) {
            return Err(w.to_string());
        }
        if !v.iter().any(|x| x == w) {
            v.push(w.to_string());
        }
    }
    Ok(v)
}

pub fn install(ui: &AppWindow, runner: String) {
    let d = ui.global::<Desk>();
    let prefix = d.get_gm_prefix().to_string();
    let key = prefix_key(&prefix);
    let selected = with_state(|s| s.desk.tricks.selected.clone()).unwrap_or_default();
    let verbs = match wanted(&selected, &d.get_gm_tricks_custom()) {
        Ok(v) if !v.is_empty() => v,
        Ok(_) => return,
        Err(bad) => {
            dtoast(ui, &tv("tricks.bad_verb", &[("verb", &bad)]), 2);
            return;
        }
    };
    if key.is_empty() || with_state(|s| s.desk.tricks.running.contains_key(&key)).unwrap_or(true) {
        return;
    }
    let (id, title) = with_state(|s| s.desk.gm.id.clone())
        .flatten()
        .and_then(|id| game_by_id(&id).map(|g| (id, g.title)))
        .unwrap_or_else(|| ("new-game".into(), d.get_gm_name().to_string()));
    with_state(|s| {
        s.desk.tricks.running.insert(key.clone(), verbs.clone());
        s.desk.tricks.selected.clear();
    });
    d.set_gm_tricks_custom("".into());
    render(ui);
    dtoast(ui, &tv("tricks.started", &[("list", &verbs.join(", ")), ("title", &title)]), 0);
    let log = nexusdeck_core::launch_log::tool_log_path(&id, "winetricks").unwrap_or_else(|| std::env::temp_dir().join("nexusdeck-winetricks.log"));
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let res = wine_tools::winetricks_install(&verbs, &prefix, &runner, &log);
        let _ = slint::invoke_from_event_loop(move || {
            with_state(|s| s.desk.tricks.running.remove(&key));
            let Some(ui) = weak.upgrade() else { return };
            let list = verbs.join(", ");
            match res {
                Ok(()) => {
                    let msg = tv("tricks.done", &[("list", &list), ("title", &title)]);
                    dtoast(&ui, &msg, 1);
                    crate::notify::send(&ui, &title, &msg);
                }
                Err(e) => {
                    let msg = tv("tricks.failed", &[("title", &title), ("err", &crate::core_msgs::localize(&e)), ("log", &log.to_string_lossy())]);
                    dtoast_for(&ui, &msg, 2, 12000);
                    crate::notify::send(&ui, &title, &msg);
                }
            }
            if ui.global::<Desk>().get_modal() == "game" {
                render(&ui);
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wanted_verbs() {
        let sel: HashSet<String> = ["corefonts".to_string(), "vcrun2022".to_string()].into();
        assert_eq!(wanted(&sel, " xinput, vcrun2022  win10").unwrap(), vec!["vcrun2022", "corefonts", "xinput", "win10"]);
        assert_eq!(wanted(&HashSet::new(), "ok; rm -rf").unwrap_err(), "ok;");
    }
}
