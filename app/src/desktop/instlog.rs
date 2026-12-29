// Jurnalul de instalare (ca în Lutris): ce scriu instalatorul și Wine se vede în timp ce rulează,
// în fereastra „instlog”, și rămâne în `<date>/nexusdeck/logs/<joc>.install.log` pentru pagina
// jocului. Fereastra se poate ascunde (instalarea continuă) și se poate opri instalarea.

use super::*;
use std::cell::RefCell;
use std::path::PathBuf;

/// Cât din jurnal se arată: finalul, unde sunt de obicei erorile (Text-ul Slint încetinește la
/// texte foarte lungi, iar Wine scrie mult)
const VIEW_BYTES: u64 = 96 * 1024;

/// 0 rulează, 1 terminat, 2 eșuat, 3 oprit
pub const RUNNING: i32 = 0;
pub const DONE: i32 = 1;
pub const FAILED: i32 = 2;
pub const STOPPED: i32 = 3;

struct Run {
    log: PathBuf,
    prefix: String,
    runner: String,
    running: bool,
    stopped: bool,
    /// lungimea fișierului la ultima citire, ca să nu recitim degeaba
    seen: u64,
    timer: Option<Timer>,
}

thread_local! {
    static RUN: RefCell<Option<Run>> = const { RefCell::new(None) };
}

/// Finalul fișierului, de la începutul unui rând
fn tail(path: &std::path::Path) -> (String, bool) {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(path) else { return (String::new(), false) };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let clipped = len > VIEW_BYTES;
    if clipped {
        let _ = f.seek(SeekFrom::Start(len - VIEW_BYTES));
    }
    let mut buf = Vec::new();
    let _ = f.read_to_end(&mut buf);
    let mut text = String::from_utf8_lossy(&buf).into_owned();
    if clipped {
        if let Some(i) = text.find('\n') {
            text.drain(..=i);
        }
    }
    (text, clipped)
}

fn show_text(ui: &AppWindow, path: &std::path::Path) {
    let (text, clipped) = tail(path);
    let d = ui.global::<Desk>();
    let mut meta = path.display().to_string();
    if clipped {
        meta.push_str(" · ");
        meta.push_str(&t("log.clipped"));
    }
    d.set_inst_meta(meta.into());
    d.set_inst_text(if text.trim().is_empty() { t("inst.waiting") } else { text }.into());
}

fn set_state(ui: &AppWindow, st: i32) {
    let d = ui.global::<Desk>();
    d.set_inst_state(st);
    d.set_inst_status(
        t(match st {
            RUNNING => "inst.running",
            DONE => "inst.done",
            STOPPED => "inst.stopped",
            _ => "inst.failed",
        })
        .into(),
    );
}

/// Pornește urmărirea jurnalului și deschide fereastra
pub fn begin(ui: &AppWindow, title: &str, log: PathBuf, prefix: String, runner: String) {
    let d = ui.global::<Desk>();
    d.set_inst_title(title.into());
    d.set_inst_text(t("inst.waiting").into());
    d.set_inst_meta(log.display().to_string().into());
    d.set_inst_has_run(true);
    set_state(ui, RUNNING);
    let timer = Timer::default();
    let weak = ui.as_weak();
    timer.start(TimerMode::Repeated, std::time::Duration::from_millis(500), move || {
        if let Some(ui) = weak.upgrade() {
            refresh_view(&ui);
        }
    });
    RUN.with(|r| *r.borrow_mut() = Some(Run { log, prefix, runner, running: true, stopped: false, seen: u64::MAX, timer: Some(timer) }));
    d.set_modal("instlog".into());
}

/// Recitește fișierul dacă s-a schimbat și fereastra e deschisă
fn refresh_view(ui: &AppWindow) {
    if ui.global::<Desk>().get_modal() != "instlog" {
        return;
    }
    let path = RUN.with(|r| {
        let mut r = r.borrow_mut();
        let run = r.as_mut()?;
        let len = std::fs::metadata(&run.log).map(|m| m.len()).unwrap_or(0);
        if len == run.seen {
            return None;
        }
        run.seen = len;
        Some(run.log.clone())
    });
    if let Some(p) = path {
        show_text(ui, &p);
    }
}

/// Instalatorul s-a terminat: ultima citire și starea finală. Întoarce true dacă a fost oprit.
pub fn finish(ui: &AppWindow, ok: bool) -> bool {
    let (path, stopped) = RUN.with(|r| {
        let mut r = r.borrow_mut();
        match r.as_mut() {
            Some(run) => {
                run.running = false;
                run.timer = None;
                (Some(run.log.clone()), run.stopped)
            }
            None => (None, false),
        }
    });
    if let Some(p) = path {
        show_text(ui, &p);
    }
    set_state(ui, if stopped { STOPPED } else if ok { DONE } else { FAILED });
    stopped
}

pub fn running() -> bool {
    RUN.with(|r| r.borrow().as_ref().is_some_and(|run| run.running))
}

/// Redeschide fereastra pentru instalarea curentă sau ultima
pub fn reopen(ui: &AppWindow) {
    let path = RUN.with(|r| r.borrow().as_ref().map(|run| run.log.clone()));
    if let Some(p) = path {
        show_text(ui, &p);
        ui.global::<Desk>().set_modal("instlog".into());
    }
}

/// Jurnalul salvat al unui joc instalat cu instalatorul de .exe (pagina jocului)
pub fn open_saved(ui: &AppWindow, g: &Game) {
    let Some(path) = saved_path(&g.id) else { return };
    let d = ui.global::<Desk>();
    d.set_inst_title(g.title.clone().into());
    d.set_inst_has_run(false);
    set_state(ui, DONE);
    show_text(ui, &path);
    with_state(|s| s.desk.log_path = Some(path.display().to_string()));
    d.set_modal("instlog".into());
}

pub fn log_path_for(id: &str) -> Option<PathBuf> {
    nexusdeck_core::launch_log::tool_log_path(id, "install")
}

/// Jurnalul de instalare al jocului, dacă există
pub fn saved_path(id: &str) -> Option<PathBuf> {
    log_path_for(id).filter(|p| p.is_file())
}

fn current_path(ui: &AppWindow) -> Option<PathBuf> {
    if ui.global::<Desk>().get_inst_has_run() {
        RUN.with(|r| r.borrow().as_ref().map(|run| run.log.clone()))
    } else {
        with_state(|s| s.desk.log_path.clone()).flatten().map(PathBuf::from)
    }
}

pub fn action(ui: &AppWindow, a: &str) {
    let d = ui.global::<Desk>();
    match a {
        "inst-hide" => {
            d.set_modal(SharedString::new());
            if running() {
                dtoast(ui, &t("inst.hidden"), 0);
            }
        }
        "inst-stop" => {
            let target = RUN.with(|r| {
                let mut r = r.borrow_mut();
                let run = r.as_mut().filter(|run| run.running)?;
                run.stopped = true;
                Some((run.runner.clone(), run.prefix.clone()))
            });
            if let Some((runner, prefix)) = target {
                std::thread::spawn(move || nexusdeck_core::wine_tools::kill_prefix(&runner, &prefix));
            }
        }
        "inst-copy" => {
            if super::copy_text(&d.get_inst_text()) {
                dtoast(ui, &t("log.copied"), 1);
            } else {
                dtoast(ui, &tv("toast.error_generic", &[("err", "wl-copy / xclip")]), 2);
            }
        }
        "inst-open" => {
            if let Some(p) = current_path(ui) {
                let _ = crate::opener().arg(p).spawn();
            }
        }
        _ => {}
    }
}
