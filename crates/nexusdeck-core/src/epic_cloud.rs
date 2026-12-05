//! Jocuri Epic instalate prin NexusDeck: verificarea actualizărilor și sincronizarea salvărilor
//! cu cloud-ul Epic, ambele prin legendary (configurația lui implicită, nu cea a lui Heroic:
//! jocurile din Heroic își gestionează singure actualizările și salvările).

use serde::Serialize;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Folderul de configurare al legendary (`$LEGENDARY_CONFIG_PATH` sau `~/.config/legendary`)
pub fn legendary_config_dir() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("LEGENDARY_CONFIG_PATH").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    Some(dirs::config_dir()?.join("legendary"))
}

/// Rulează o comandă cu limită de timp; întoarce (reușită, stdout + stderr).
fn run_with_timeout(mut cmd: Command, timeout: Duration) -> Result<(bool, String), String> {
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("legendary nu a putut fi pornit: {}", e))?;
    // Ieșirea e citită pe thread-uri separate, ca un pipe plin să nu blocheze procesul
    let mut out = child.stdout.take();
    let mut err = child.stderr.take();
    let out_t = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(o) = out.as_mut() {
            let _ = o.read_to_string(&mut s);
        }
        s
    });
    let err_t = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(e) = err.as_mut() {
            let _ = e.read_to_string(&mut s);
        }
        s
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) if start.elapsed() > timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("legendary nu a răspuns în {} s", timeout.as_secs()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(200)),
            Err(e) => return Err(e.to_string()),
        }
    };
    let text = format!("{}{}", out_t.join().unwrap_or_default(), err_t.join().unwrap_or_default());
    Ok((status.success(), text))
}

// -----------------------------------------------------------------------------
// ACTUALIZĂRI
// -----------------------------------------------------------------------------

#[derive(Serialize, Debug, PartialEq)]
pub struct EpicUpdate {
    pub app_name: String,
    pub title: String,
    pub installed: String,
    pub available: String,
}

/// Desparte un rând CSV (câmpuri între ghilimele, cu `""` pentru ghilimea în text)
fn split_csv_line(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, quoted) {
            ('"', true) if chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            ('"', _) => quoted = !quoted,
            (',', false) => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out
}

/// Ieșirea `legendary list-installed --check-updates --csv`:
/// App name, App title, Installed version, Available version, Update available, …
pub fn parse_update_csv(text: &str) -> Vec<EpicUpdate> {
    text.lines()
        .map(split_csv_line)
        .filter(|cols| cols.len() >= 5 && cols[0] != "App name" && cols[4].trim() == "True")
        .map(|cols| EpicUpdate {
            app_name: cols[0].trim().to_string(),
            title: cols[1].trim().to_string(),
            installed: cols[2].trim().to_string(),
            available: cols[3].trim().to_string(),
        })
        .collect()
}

pub fn check_updates() -> Result<Vec<EpicUpdate>, String> {
    let mut cmd = Command::new("legendary");
    cmd.args(["list-installed", "--check-updates", "--csv"]);
    let (ok, text) = run_with_timeout(cmd, Duration::from_secs(90))?;
    if !ok {
        let tail: Vec<&str> = text.lines().rev().take(3).collect();
        return Err(format!(
            "Verificarea actualizărilor Epic a eșuat: {}",
            tail.into_iter().rev().collect::<Vec<_>>().join(" ")
        ));
    }
    Ok(parse_update_csv(&text))
}

// -----------------------------------------------------------------------------
// SALVĂRI ÎN CLOUD
// -----------------------------------------------------------------------------

#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum SyncOutcome {
    Downloaded,
    Uploaded,
    UpToDate,
    /// Jocul nu are salvări în cloud sau legendary nu le-a putut găsi locul
    Skipped,
    Failed(String),
}

/// Setează `wine_prefix` pentru joc în config.ini (fără să atingă restul fișierului): legendary
/// deduce locul salvărilor (`%APPDATA%` etc.) din prefixul Wine al jocului.
pub fn set_ini_value(content: &str, section: &str, key: &str, value: &str) -> String {
    let header = format!("[{}]", section);
    let mut lines: Vec<String> = content.lines().map(str::to_string).collect();
    let line_key = |l: &str| l.split('=').next().map(|k| k.trim().to_ascii_lowercase());
    if let Some(start) = lines.iter().position(|l| l.trim() == header) {
        let end = lines[start + 1..]
            .iter()
            .position(|l| l.trim_start().starts_with('['))
            .map(|i| start + 1 + i)
            .unwrap_or(lines.len());
        let new_line = format!("{} = {}", key, value);
        if let Some(i) = (start + 1..end).find(|&i| line_key(&lines[i]).as_deref() == Some(&key.to_ascii_lowercase())) {
            lines[i] = new_line;
        } else {
            lines.insert(start + 1, new_line);
        }
        let mut out = lines.join("\n");
        out.push('\n');
        out
    } else {
        let mut out = content.trim_end().to_string();
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(&format!("{}\n{} = {}\n", header, key, value));
        out
    }
}

/// Locul salvărilor e deja cunoscut de legendary (din installed.json)
fn save_path_known(cfg_dir: &Path, app_name: &str) -> bool {
    fs::read_to_string(cfg_dir.join("installed.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get(app_name)?.get("save_path")?.as_str().map(|s| !s.is_empty()))
        .unwrap_or(false)
}

/// Interpretează ce a făcut `legendary sync-saves` după mesajele lui
pub fn parse_sync_output(ok: bool, text: &str) -> SyncOutcome {
    if text.contains("Downloading remote savegame") {
        SyncOutcome::Downloaded
    } else if text.contains("Uploading local savegame") {
        SyncOutcome::Uploaded
    } else if !ok {
        let tail: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).rev().take(2).collect();
        SyncOutcome::Failed(tail.into_iter().rev().collect::<Vec<_>>().join(" "))
    } else if text.contains("is up to date") || text.contains("No cloud or local savegame") {
        SyncOutcome::UpToDate
    } else {
        SyncOutcome::Skipped
    }
}

/// Sincronizează salvările unui joc: înainte de lansare doar descărcarea (`upload = false`),
/// după închidere doar urcarea (`upload = true`). Ce e mai nou decide legendary, după dată.
pub fn sync_saves(app_name: &str, wine_prefix: Option<&str>, upload: bool) -> SyncOutcome {
    let Some(cfg_dir) = legendary_config_dir() else {
        return SyncOutcome::Skipped;
    };
    if let Some(prefix) = wine_prefix.filter(|p| !p.trim().is_empty()) {
        if !save_path_known(&cfg_dir, app_name) {
            let ini = cfg_dir.join("config.ini");
            let current = fs::read_to_string(&ini).unwrap_or_default();
            let updated = set_ini_value(&current, app_name, "wine_prefix", prefix);
            if updated != current {
                let _ = fs::create_dir_all(&cfg_dir);
                let _ = fs::write(&ini, updated);
            }
        }
    }
    let mut cmd = Command::new("legendary");
    cmd.args(["-y", "sync-saves", app_name, "--accept-path"]);
    cmd.arg(if upload { "--skip-download" } else { "--skip-upload" });
    match run_with_timeout(cmd, Duration::from_secs(120)) {
        Ok((ok, text)) => {
            eprintln!(
                "[NexusDeck] salvări Epic ({}, {}): {}",
                app_name,
                if upload { "urcare" } else { "descărcare" },
                text.lines().filter(|l| !l.trim().is_empty()).last().unwrap_or("")
            );
            parse_sync_output(ok, &text)
        }
        Err(e) => SyncOutcome::Failed(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_updates_from_csv() {
        let csv = "App name,App title,Installed version,Available version,Update available,Install size,Install path,Platform\n\
Fortnite,Fortnite,1.0,1.0,False,100,/g/f,Windows\n\
Sugar,\"Fall Guys, Ultimate\",++Fall+1.2,++Fall+1.3,True,200,/g/fg,Windows\n";
        let ups = parse_update_csv(csv);
        assert_eq!(ups.len(), 1);
        assert_eq!(ups[0].app_name, "Sugar");
        assert_eq!(ups[0].title, "Fall Guys, Ultimate");
        assert_eq!(ups[0].available, "++Fall+1.3");
    }

    #[test]
    fn ini_value_is_added_or_replaced_without_touching_the_rest() {
        let base = "[Legendary]\nlocale = en-US\n\n[Sugar]\nlaunch_parameters = -x\n";
        let added = set_ini_value(base, "Sugar", "wine_prefix", "/p/a");
        assert!(added.contains("[Sugar]\nwine_prefix = /p/a\nlaunch_parameters = -x"));
        assert!(added.contains("locale = en-US"));
        let replaced = set_ini_value(&added, "Sugar", "wine_prefix", "/p/b");
        assert!(replaced.contains("wine_prefix = /p/b") && !replaced.contains("/p/a"));
        let new_section = set_ini_value("[Legendary]\nlocale = en-US\n", "Other", "wine_prefix", "/p");
        assert!(new_section.ends_with("[Other]\nwine_prefix = /p\n"));
        assert_eq!(set_ini_value("", "A", "k", "v"), "[A]\nk = v\n");
    }

    #[test]
    fn sync_output_is_interpreted() {
        assert_eq!(parse_sync_output(true, "[cli] INFO: Downloading remote savegame..."), SyncOutcome::Downloaded);
        assert_eq!(parse_sync_output(true, "Uploading local savegame..."), SyncOutcome::Uploaded);
        assert_eq!(parse_sync_output(true, "Save game for \"X\" is up to date, skipping..."), SyncOutcome::UpToDate);
        assert_eq!(parse_sync_output(true, "Got 0 remote save game(s)"), SyncOutcome::Skipped);
        assert!(matches!(parse_sync_output(false, "ERROR: Login failed"), SyncOutcome::Failed(_)));
    }
}
