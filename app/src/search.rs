// Căutarea din Big Picture (Y) și tastatura virtuală, ca în aplicație: filtrează fila curentă după
// titlu, sursă și etichete. B pe bibliotecă șterge căutarea.

use super::*;

/// Aceleași taste ca tastatura virtuală din aplicație (și ca `osk-rows` din app.slint)
const OSK_ROWS: [&[&str]; 5] = [
    &["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "⌫"],
    &["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P"],
    &["A", "S", "D", "F", "G", "H", "J", "K", "L", "-"],
    &["Z", "X", "C", "V", "B", "N", "M", ":", "'"],
    &["SPACE", "CLEAR", "DONE"],
];

pub fn matches(g: &Game, q: &str) -> bool {
    g.title.to_lowercase().contains(q)
        || g.source.as_deref().is_some_and(|s| s.to_lowercase().contains(q))
        || g.tags.as_ref().is_some_and(|t| t.iter().any(|t| t.to_lowercase().contains(q)))
}

/// Rândul filei curente cu o căutare activă: o singură bandă, fără niveluri (sisteme / „Neinstalate”)
pub fn search_rows(state: &State, all: &[usize], q: &str) -> Vec<Entry> {
    let games = &state.games;
    let mut v: Vec<usize> = all
        .iter()
        .copied()
        .filter(|&i| {
            let g = &games[i];
            match TABS[state.tab] {
                "installed" => g.is_installed(),
                "favorites" => g.favorite == Some(true),
                "emulator" => is_emulated(g) && g.is_installed(),
                "sideloaded" => is_sideloaded(g) && g.is_installed(),
                // Dashboard: toată biblioteca
                "dashboard" => true,
                // Stores: toate magazinele, sau doar cel deschis
                _ => match state.store.as_deref() {
                    Some(st) => store_of(g) == Some(st),
                    None => store_of(g).is_some(),
                },
            }
        })
        .filter(|&i| matches(&games[i], q))
        .collect();
    // În fila magazinelor: instalatele întâi (ordinea din aplicație)
    if TABS[state.tab] == "stores" {
        v.sort_by_key(|&i| (!games[i].is_installed(), games[i].title.to_lowercase()));
    }
    v.into_iter().map(Entry::Game).collect()
}

pub fn active(state: &State) -> bool {
    !state.search.trim().is_empty()
}

/// Bara de sus (textul căutat) și eticheta lui B
pub fn sync_bar(ui: &AppWindow, state: &State) {
    ui.set_search_query(state.search.trim().into());
    ui.set_hint_back(state.tr.t(if active(state) { "bp.hint.clear_search" } else { "bp.hint.back" }).into());
}

fn sync_osk(ui: &AppWindow) {
    with_state(|s| {
        ui.set_osk_open(s.osk.is_some());
        if let Some((r, c)) = s.osk {
            ui.set_osk_row(r as i32);
            ui.set_osk_col(c as i32);
        }
        ui.set_osk_query(s.osk_args.clone().unwrap_or_else(|| s.search.clone()).into());
    });
}

/// Textul pe care îl editează tastatura: argumentele de lansare sau căutarea
fn current(s: &State) -> String {
    s.osk_args.clone().unwrap_or_else(|| s.search.clone())
}

fn set_text(ui: &AppWindow, q: String) {
    let args = with_state(|s| match s.osk_args.as_mut() {
        Some(a) => {
            *a = q.clone();
            true
        }
        None => false,
    })
    .unwrap_or(false);
    if args {
        sync_osk(ui);
    } else {
        set_query(ui, q);
    }
}

/// Închiderea tastaturii în modul argumente: DONE păstrează textul, B îl renunță (Cancel)
fn finish_args(ui: &AppWindow, keep: bool) -> bool {
    let Some(Some(text)) = with_state(|s| s.osk_args.take()) else { return false };
    with_state(|s| {
        if keep {
            if let Some(p) = s.props.as_mut() {
                p.draft.launch_args = text.trim().to_string();
            }
        }
        ui.set_osk_placeholder(s.tr.t("bp.search.placeholder").into());
    });
    true
}

pub fn set_query(ui: &AppWindow, q: String) {
    with_state(|s| {
        if s.search == q {
            return;
        }
        s.search = q;
        rebuild_rows_in(ui, s, true, None);
        sync_bar(ui, s);
    });
    sync_osk(ui);
}

pub fn open(ui: &AppWindow) {
    with_state(|s| {
        sound(s, "select");
        s.osk = Some((1, 0));
    });
    sync_osk(ui);
}

pub fn close(ui: &AppWindow) {
    close_with(ui, false);
}

fn close_with(ui: &AppWindow, done: bool) {
    with_state(|s| {
        sound(s, "back");
        s.osk = None;
    });
    let args = finish_args(ui, done);
    sync_osk(ui);
    if args {
        show_props(ui);
    }
}

pub fn nav(ui: &AppWindow, dx: i32, dy: i32) {
    with_state(|s| {
        let Some((mut r, mut c)) = s.osk else { return };
        if dy != 0 {
            r = (r as i32 + dy.signum()).rem_euclid(OSK_ROWS.len() as i32) as usize;
            c = c.min(OSK_ROWS[r].len() - 1);
        }
        if dx != 0 {
            c = (c as i32 + dx.signum()).rem_euclid(OSK_ROWS[r].len() as i32) as usize;
        }
        s.osk = Some((r, c));
        sound(s, "move");
    });
    sync_osk(ui);
}

pub fn key(ui: &AppWindow, key: &str) {
    let Some(mut q) = with_state(|s| current(s)) else { return };
    let args = with_state(|s| s.osk_args.is_some()).unwrap_or(false);
    match key {
        "⌫" => {
            q.pop();
        }
        "SPACE" => q.push(' '),
        "CLEAR" => q.clear(),
        "DONE" => return close_with(ui, true),
        "CANCEL" => return close(ui),
        k if args => q.push_str(k),
        k => q.push_str(&k.to_lowercase()),
    }
    play_sound("move");
    set_text(ui, q);
}

/// A pe tasta selectată
pub fn press_focused(ui: &AppWindow) {
    let Some(Some((r, c))) = with_state(|s| s.osk) else { return };
    key(ui, OSK_ROWS[r][c]);
}

pub fn clicked(ui: &AppWindow, r: usize, c: usize) {
    if r < OSK_ROWS.len() && c < OSK_ROWS[r].len() {
        with_state(|s| s.osk = Some((r, c)));
        key(ui, OSK_ROWS[r][c]);
    }
}

/// Scrierea de la tastatura fizică (tastele speciale din Slint sunt în zona Private Use)
pub fn typed(ui: &AppWindow, text: &str) {
    let chars: String = text.chars().filter(|c| !c.is_control() && !('\u{E000}'..='\u{F8FF}').contains(c)).collect();
    if chars.is_empty() {
        return;
    }
    let Some(mut q) = with_state(|s| current(s)) else { return };
    q.push_str(&chars);
    set_text(ui, q);
}
