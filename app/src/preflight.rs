// Verificările de dinainte de pornirea unui joc: în loc ca jocul să eșueze fără explicații,
// spunem ce lipsește (executabilul, runner-ul) și avertizăm când discul e aproape plin.
use nexusdeck_core::library::Game;
use std::path::Path;

/// Ce oprește pornirea
#[derive(Debug, PartialEq)]
pub enum Blocker {
    /// Executabilul (sau ROM-ul) nu mai e pe disc
    ExeMissing(String),
    /// Runner-ul Wine / Proton ales pentru joc a fost șters
    RunnerMissing(String),
}

/// Sub acest prag de spațiu liber, avertizare (salvările și shaderele au nevoie de loc)
pub const LOW_DISK_BYTES: u64 = 1024 * 1024 * 1024;

fn tilde(p: &str) -> String {
    nexusdeck_core::launch::resolve_tilde(p.trim())
}

/// Jocurile pornite prin alt program (Steam, legendary, Lutris, URI-uri): executabilul e treaba lui
fn launched_by_other(g: &Game) -> bool {
    let src = g.source.as_deref().unwrap_or("").to_lowercase();
    let exe = g.exe_path.trim();
    exe.is_empty()
        || exe.contains("://")
        || exe.starts_with("lutris:")
        || matches!(src.as_str(), "steam" | "epic" | "amazon")
        || g.id.starts_with("steam_")
        || g.id.starts_with("epic_")
        || g.id.starts_with("amazon_")
}

fn is_windows_exe(exe: &str) -> bool {
    let e = exe.to_lowercase();
    e.ends_with(".exe") || e.ends_with(".msi") || e.ends_with(".bat") || e.ends_with(".lnk")
}

/// Runner-ul ales explicit (gol, „wine” sau cel de sistem = automat)
fn chosen_runner(g: &Game) -> Option<String> {
    let r = g.runner_path.trim();
    if r.is_empty() || r == "wine" || r == "/usr/bin/wine" || r.eq_ignore_ascii_case("auto") {
        return None;
    }
    Some(tilde(r))
}

/// Problema care oprește pornirea, dacă e vreuna. `windows_host`: pe Windows nu există runner.
pub fn blocker(g: &Game, windows_host: bool) -> Option<Blocker> {
    if !launched_by_other(g) {
        let exe = tilde(&g.exe_path);
        if !Path::new(&exe).exists() {
            return Some(Blocker::ExeMissing(exe));
        }
    }
    let windows_game = is_windows_exe(&g.exe_path) || g.source.as_deref() == Some("epic") || g.id.starts_with("epic_");
    if !windows_host && windows_game {
        if let Some(r) = chosen_runner(g) {
            // Căi absolute (Proton, GE-Proton, Wine din Lutris); un nume simplu e căutat în PATH
            let missing = if r.contains('/') { !Path::new(&r).exists() } else { !nexusdeck_core::launch::command_exists(&r) };
            if missing {
                return Some(Blocker::RunnerMissing(r));
            }
        }
    }
    None
}

/// Folderul al cărui disc contează: prefixul (salvări, shadere), altfel folderul jocului
pub fn disk_target(g: &Game) -> Option<String> {
    if let Some(p) = g.wine_prefix.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        return Some(tilde(p));
    }
    if launched_by_other(g) {
        return None;
    }
    Path::new(&tilde(&g.exe_path)).parent().map(|p| p.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(exe: &str, runner: &str, source: &str) -> Game {
        let mut g: Game = serde_json::from_value(serde_json::json!({
            "id": "custom_1", "title": "T", "exe_path": exe, "runner_path": runner,
            "use_gamemode": false, "use_mangohud": false
        }))
        .unwrap();
        g.source = Some(source.into());
        g
    }

    #[test]
    fn missing_exe_blocks() {
        let g = game("/nu/exista/joc.exe", "", "custom");
        assert_eq!(blocker(&g, false), Some(Blocker::ExeMissing("/nu/exista/joc.exe".into())));
    }

    #[test]
    fn store_launchers_are_not_checked() {
        assert_eq!(blocker(&game("steam://rungameid/1", "", "steam"), false), None);
        assert_eq!(blocker(&game("lutris:rungame/x", "", "lutris"), false), None);
        assert_eq!(blocker(&game("", "", "epic"), false), None);
    }

    #[test]
    fn missing_runner_blocks_only_on_linux() {
        let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned() + ".exe";
        std::fs::write(&exe, b"").unwrap();
        let g = game(&exe, "/nu/exista/GE-Proton9-1/proton", "custom");
        assert_eq!(blocker(&g, false), Some(Blocker::RunnerMissing("/nu/exista/GE-Proton9-1/proton".into())));
        assert_eq!(blocker(&g, true), None);
        // Automat sau Wine-ul de sistem: nimic de verificat
        assert_eq!(blocker(&game(&exe, "/usr/bin/wine", "custom"), false), None);
        assert_eq!(blocker(&game(&exe, "", "custom"), false), None);
        let _ = std::fs::remove_file(&exe);
    }

    #[test]
    fn disk_target_prefers_prefix() {
        let mut g = game("/jocuri/x/x.exe", "", "custom");
        assert_eq!(disk_target(&g).as_deref(), Some("/jocuri/x"));
        g.wine_prefix = Some("/pfx".into());
        assert_eq!(disk_target(&g).as_deref(), Some("/pfx"));
        assert_eq!(disk_target(&game("steam://rungameid/1", "", "steam")), None);
    }
}
