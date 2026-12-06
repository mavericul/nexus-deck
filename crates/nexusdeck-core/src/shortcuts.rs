//! Scurtături pentru jocuri: pe desktop / în meniul de aplicații (.desktop pe Linux, .lnk pe
//! Windows) și ca joc non-Steam în Steam (shortcuts.vdf). Toate pornesc NexusDeck cu
//! `--launch <id>`, iar NexusDeck lansează jocul.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const LAUNCH_ARG: &str = "--launch";

/// ID-ul jocului din argumentele procesului: `--launch <id>` sau `--launch=<id>`.
pub fn launch_id_from_args<I: IntoIterator<Item = String>>(args: I) -> Option<String> {
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        if a == LAUNCH_ARG {
            return it.next().filter(|s| valid_game_id(s));
        }
        if let Some(v) = a.strip_prefix("--launch=") {
            return Some(v.to_string()).filter(|s| valid_game_id(s));
        }
    }
    None
}

/// ID-urile de joc NexusDeck: litere, cifre, `_`, `-`, `.` (ex. steam_570, epic_Fortnite, gog_1207658924).
pub fn valid_game_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 200 && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// Executabilul care trebuie pornit: AppImage-ul (dacă rulăm din unul), altfel binarul curent.
pub fn launcher_exe() -> Result<PathBuf, String> {
    if let Ok(appimage) = std::env::var("APPIMAGE") {
        let p = PathBuf::from(appimage);
        if p.is_file() {
            return Ok(p);
        }
    }
    std::env::current_exe().map_err(|e| e.to_string())
}

fn safe_file_name(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '(' | ')' | '\'') { c } else { ' ' })
        .collect();
    let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let cleaned = cleaned.trim_matches(['.', ' ']).to_string();
    if cleaned.is_empty() { "Game".into() } else { cleaned.chars().take(80).collect() }
}

// -----------------------------------------------------------------------------
// LINUX: .desktop
// -----------------------------------------------------------------------------

/// Câmpurile `.desktop` nu pot conține linii noi; în Exec, argumentele cu spații merg între ghilimele.
#[cfg_attr(windows, allow(dead_code))]
fn desktop_escape(s: &str) -> String {
    s.replace(['\n', '\r'], " ")
}

#[cfg_attr(windows, allow(dead_code))]
fn exec_quote(s: &str) -> String {
    let escaped = s.replace('\\', "\\\\").replace('"', "\\\"").replace('`', "\\`").replace('$', "\\$");
    format!("\"{}\"", escaped)
}

#[cfg_attr(windows, allow(dead_code))]
pub fn desktop_entry(title: &str, exe: &Path, game_id: &str, icon: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName={}\nComment=Play with NexusDeck\nExec={} {} {}\nIcon={}\nTerminal=false\nCategories=Game;\nStartupNotify=true\n",
        desktop_escape(title),
        exec_quote(&exe.to_string_lossy()),
        LAUNCH_ARG,
        game_id,
        desktop_escape(icon),
    )
}

#[cfg(not(windows))]
pub fn create_desktop_shortcut(game_id: &str, title: &str, icon: Option<PathBuf>) -> Result<Vec<String>, String> {
    use std::os::unix::fs::PermissionsExt;
    if !valid_game_id(game_id) {
        return Err("ID de joc invalid.".into());
    }
    let exe = launcher_exe()?;
    let icon_value = icon
        .filter(|p| p.is_file())
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| "nexus-deck".to_string());
    let content = desktop_entry(title, &exe, game_id, &icon_value);
    let file_name = format!("nexusdeck-{}.desktop", game_id);

    let mut written = Vec::new();
    let home = dirs::home_dir().ok_or("Folderul home nu a fost găsit.")?;
    let apps = home.join(".local/share/applications");
    let mut targets = vec![apps.join(&file_name)];
    if let Some(desk) = dirs::desktop_dir().filter(|d| d.is_dir()) {
        targets.push(desk.join(format!("{}.desktop", safe_file_name(title))));
    }
    for target in targets {
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(&target, &content).map_err(|e| format!("{}: {}", target.display(), e))?;
        // Executabil: KDE / GNOME nu pornesc altfel o scurtătură de pe desktop („untrusted”)
        let _ = fs::set_permissions(&target, fs::Permissions::from_mode(0o755));
        // GNOME: marchează fișierul ca de încredere (ignorat în rest)
        let _ = std::process::Command::new("gio")
            .args(["set", &target.to_string_lossy(), "metadata::trusted", "true"])
            .output();
        written.push(target.to_string_lossy().to_string());
    }
    let _ = std::process::Command::new("update-desktop-database").arg(&apps).output();
    Ok(written)
}

// -----------------------------------------------------------------------------
// WINDOWS: .lnk prin WScript.Shell
// -----------------------------------------------------------------------------

#[cfg(windows)]
pub fn create_desktop_shortcut(game_id: &str, title: &str, icon: Option<PathBuf>) -> Result<Vec<String>, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    if !valid_game_id(game_id) {
        return Err("ID de joc invalid.".into());
    }
    let exe = launcher_exe()?;
    let desk = dirs::desktop_dir().ok_or("Folderul Desktop nu a fost găsit.")?;
    let lnk = desk.join(format!("{}.lnk", safe_file_name(title)));
    // .lnk acceptă doar iconițe .ico / .exe: altfel folosim iconița aplicației
    let icon_loc = icon
        .filter(|p| p.extension().map_or(false, |e| e.eq_ignore_ascii_case("ico")))
        .unwrap_or_else(|| exe.clone());
    let ps_quote = |s: &str| format!("'{}'", s.replace('\'', "''"));
    let script = format!(
        "$s=(New-Object -ComObject WScript.Shell).CreateShortcut({});$s.TargetPath={};$s.Arguments={};$s.WorkingDirectory={};$s.IconLocation={};$s.Save()",
        ps_quote(&lnk.to_string_lossy()),
        ps_quote(&exe.to_string_lossy()),
        ps_quote(&format!("{} {}", LAUNCH_ARG, game_id)),
        ps_quote(&exe.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default()),
        ps_quote(&icon_loc.to_string_lossy()),
    );
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(vec![lnk.to_string_lossy().to_string()])
}

// -----------------------------------------------------------------------------
// STEAM: shortcuts.vdf (VDF binar)
// -----------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum Vdf {
    Map(Vec<(Vec<u8>, Vdf)>),
    Str(Vec<u8>),
    Int(i32),
    Float(f32),
    U64(u64),
}

impl Vdf {
    fn get(&self, key: &str) -> Option<&Vdf> {
        match self {
            Vdf::Map(items) => items
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key.as_bytes()))
                .map(|(_, v)| v),
            _ => None,
        }
    }
    fn as_str(&self) -> Option<String> {
        match self {
            Vdf::Str(b) => Some(String::from_utf8_lossy(b).to_string()),
            _ => None,
        }
    }
}

struct Reader<'a> {
    d: &'a [u8],
    p: usize,
}

impl<'a> Reader<'a> {
    fn byte(&mut self) -> Result<u8, String> {
        let b = *self.d.get(self.p).ok_or("VDF trunchiat")?;
        self.p += 1;
        Ok(b)
    }
    fn cstr(&mut self) -> Result<Vec<u8>, String> {
        let start = self.p;
        let end = self.d[start..].iter().position(|b| *b == 0).ok_or("VDF trunchiat")? + start;
        self.p = end + 1;
        Ok(self.d[start..end].to_vec())
    }
    fn bytes<const N: usize>(&mut self) -> Result<[u8; N], String> {
        let s = self.d.get(self.p..self.p + N).ok_or("VDF trunchiat")?;
        self.p += N;
        Ok(s.try_into().unwrap())
    }
    fn map(&mut self) -> Result<Vdf, String> {
        let mut items = Vec::new();
        loop {
            let t = self.byte()?;
            if t == 0x08 {
                return Ok(Vdf::Map(items));
            }
            let key = self.cstr()?;
            let v = match t {
                0x00 => self.map()?,
                0x01 => Vdf::Str(self.cstr()?),
                0x02 => Vdf::Int(i32::from_le_bytes(self.bytes::<4>()?)),
                0x03 => Vdf::Float(f32::from_le_bytes(self.bytes::<4>()?)),
                0x07 => Vdf::U64(u64::from_le_bytes(self.bytes::<8>()?)),
                // Un tip necunoscut: nu riscăm să rescriem (și să stricăm) fișierul utilizatorului
                other => return Err(format!("Tip VDF necunoscut: {}", other)),
            };
            items.push((key, v));
        }
    }
}

pub fn parse_vdf(data: &[u8]) -> Result<Vdf, String> {
    let mut r = Reader { d: data, p: 0 };
    let root = r.map()?;
    Ok(root)
}

fn write_map(out: &mut Vec<u8>, items: &[(Vec<u8>, Vdf)]) {
    for (k, v) in items {
        let (t, body): (u8, Vec<u8>) = match v {
            Vdf::Map(m) => {
                let mut b = Vec::new();
                write_map(&mut b, m);
                (0x00, b)
            }
            Vdf::Str(s) => (0x01, [s.as_slice(), &[0]].concat()),
            Vdf::Int(i) => (0x02, i.to_le_bytes().to_vec()),
            Vdf::Float(f) => (0x03, f.to_le_bytes().to_vec()),
            Vdf::U64(u) => (0x07, u.to_le_bytes().to_vec()),
        };
        out.push(t);
        out.extend_from_slice(k);
        out.push(0);
        out.extend_from_slice(&body);
    }
    out.push(0x08);
}

pub fn serialize_vdf(root: &Vdf) -> Vec<u8> {
    let mut out = Vec::new();
    if let Vdf::Map(items) = root {
        write_map(&mut out, items);
    }
    out
}

/// AppID-ul pe care Steam îl calculează pentru un joc non-Steam (folosit și la numele imaginilor din grid).
pub fn shortcut_app_id(exe_quoted: &str, name: &str) -> u32 {
    let mut crc = flate2::Crc::new();
    crc.update(exe_quoted.as_bytes());
    crc.update(name.as_bytes());
    crc.sum() | 0x8000_0000
}

fn s(v: &str) -> Vdf {
    Vdf::Str(v.as_bytes().to_vec())
}

fn shortcut_entry(app_id: u32, name: &str, exe_quoted: &str, start_dir: &str, icon: &str, launch_options: &str) -> Vdf {
    Vdf::Map(vec![
        (b"appid".to_vec(), Vdf::Int(app_id as i32)),
        (b"AppName".to_vec(), s(name)),
        (b"Exe".to_vec(), s(exe_quoted)),
        (b"StartDir".to_vec(), s(start_dir)),
        (b"icon".to_vec(), s(icon)),
        (b"ShortcutPath".to_vec(), s("")),
        (b"LaunchOptions".to_vec(), s(launch_options)),
        (b"IsHidden".to_vec(), Vdf::Int(0)),
        (b"AllowDesktopConfig".to_vec(), Vdf::Int(1)),
        (b"AllowOverlay".to_vec(), Vdf::Int(1)),
        (b"OpenVR".to_vec(), Vdf::Int(0)),
        (b"Devkit".to_vec(), Vdf::Int(0)),
        (b"DevkitGameID".to_vec(), s("")),
        (b"DevkitOverrideAppID".to_vec(), Vdf::Int(0)),
        (b"LastPlayTime".to_vec(), Vdf::Int(0)),
        (b"FlatpakAppID".to_vec(), s("")),
        (b"tags".to_vec(), Vdf::Map(vec![(b"0".to_vec(), s("NexusDeck"))])),
    ])
}

/// Adaugă (sau actualizează) scurtătura jocului în shortcuts.vdf. Întoarce AppID-ul Steam.
pub fn upsert_shortcut(
    data: Option<&[u8]>,
    name: &str,
    exe: &Path,
    game_id: &str,
    icon: &str,
) -> Result<(Vec<u8>, u32), String> {
    let mut root = match data {
        Some(d) if !d.is_empty() => parse_vdf(d)?,
        _ => Vdf::Map(vec![(b"shortcuts".to_vec(), Vdf::Map(Vec::new()))]),
    };
    let exe_quoted = format!("\"{}\"", exe.to_string_lossy());
    let start_dir = format!("\"{}\"", exe.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default());
    let launch_options = format!("{} {}", LAUNCH_ARG, game_id);
    let app_id = shortcut_app_id(&exe_quoted, name);
    let entry = shortcut_entry(app_id, name, &exe_quoted, &start_dir, icon, &launch_options);

    let Vdf::Map(top) = &mut root else { return Err("shortcuts.vdf invalid".into()) };
    if !top.iter().any(|(k, _)| k.eq_ignore_ascii_case(b"shortcuts")) {
        top.push((b"shortcuts".to_vec(), Vdf::Map(Vec::new())));
    }
    let list = top
        .iter_mut()
        .find(|(k, _)| k.eq_ignore_ascii_case(b"shortcuts"))
        .map(|(_, v)| v)
        .unwrap();
    let Vdf::Map(items) = list else { return Err("shortcuts.vdf invalid".into()) };

    // Aceeași scurtătură NexusDeck există deja: o înlocuim (numele sau calea s-au putut schimba)
    let existing = items.iter().position(|(_, v)| {
        v.get("LaunchOptions").and_then(Vdf::as_str).map_or(false, |o| o.trim() == launch_options)
            && v.get("Exe").and_then(Vdf::as_str).map_or(false, |e| e.to_lowercase().contains("nexus"))
    });
    match existing {
        Some(i) => items[i].1 = entry,
        None => {
            let next = items
                .iter()
                .filter_map(|(k, _)| String::from_utf8_lossy(k).parse::<u32>().ok())
                .max()
                .map_or(0, |m| m + 1);
            items.push((next.to_string().into_bytes(), entry));
        }
    }
    Ok((serialize_vdf(&root), app_id))
}

fn steam_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    #[cfg(not(windows))]
    if let Some(home) = dirs::home_dir() {
        for p in [
            home.join(".steam/root"),
            home.join(".local/share/Steam"),
            home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
        ] {
            if p.join("userdata").is_dir() {
                let c = fs::canonicalize(&p).unwrap_or(p);
                if !roots.contains(&c) {
                    roots.push(c);
                }
            }
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        if let Ok(out) = std::process::Command::new("reg")
            .args(["query", r"HKCU\Software\Valve\Steam", "/v", "SteamPath"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            if let Some(line) = text.lines().find(|l| l.contains("SteamPath")) {
                if let Some(idx) = line.find("REG_SZ") {
                    let p = PathBuf::from(line[idx + 6..].trim().replace('/', "\\"));
                    if p.join("userdata").is_dir() {
                        roots.push(p);
                    }
                }
            }
        }
        let fallback = PathBuf::from(r"C:\Program Files (x86)\Steam");
        if roots.is_empty() && fallback.join("userdata").is_dir() {
            roots.push(fallback);
        }
    }
    roots
}

/// Folderele config ale conturilor Steam de pe acest calculator (userdata/<id>/config).
fn steam_user_configs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for root in steam_roots() {
        let Ok(entries) = fs::read_dir(root.join("userdata")) else { continue };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name == "0" || name == "anonymous" || !name.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let cfg = e.path().join("config");
            if cfg.is_dir() {
                out.push(cfg);
            }
        }
    }
    out
}

pub fn steam_is_running() -> bool {
    use sysinfo::{ProcessRefreshKind, RefreshKind, System};
    let sys = System::new_with_specifics(RefreshKind::new().with_processes(ProcessRefreshKind::new()));
    let running = sys.processes().values().any(|p| {
        let n = p.name().to_string_lossy().to_lowercase();
        n == "steam" || n == "steam.exe"
    });
    running
}

pub struct SteamArtwork {
    pub cover: Option<(Vec<u8>, String)>,
    pub hero: Option<(Vec<u8>, String)>,
}

/// Scrie scurtătura pentru fiecare cont Steam. Steam trebuie să fie închis: altfel își
/// rescrie lista din memorie la ieșire și scurtătura s-ar pierde.
pub fn add_to_steam(game_id: &str, title: &str, art: SteamArtwork) -> Result<usize, String> {
    if !valid_game_id(game_id) {
        return Err("ID de joc invalid.".into());
    }
    if steam_is_running() {
        return Err("ERR_STEAM_RUNNING".into());
    }
    let configs = steam_user_configs();
    if configs.is_empty() {
        return Err("ERR_STEAM_NOT_FOUND".into());
    }
    let exe = launcher_exe()?;
    let mut count = 0;
    for cfg in configs {
        let vdf_path = cfg.join("shortcuts.vdf");
        let existing = fs::read(&vdf_path).ok();
        let grid = cfg.join("grid");
        let (bytes, app_id) = upsert_shortcut(existing.as_deref(), title, &exe, game_id, "")?;
        // Copie de siguranță a fișierului original (o singură dată)
        let backup = cfg.join("shortcuts.vdf.nexusdeck.bak");
        if existing.is_some() && !backup.exists() {
            let _ = fs::copy(&vdf_path, &backup);
        }
        let tmp = cfg.join("shortcuts.vdf.nexusdeck.tmp");
        {
            let mut f = fs::File::create(&tmp).map_err(|e| e.to_string())?;
            f.write_all(&bytes).map_err(|e| e.to_string())?;
            f.sync_all().ok();
        }
        fs::rename(&tmp, &vdf_path).map_err(|e| e.to_string())?;

        // Imaginile din bibliotecă: <appid>p (copertă verticală), <appid>_hero (banner)
        let _ = fs::create_dir_all(&grid);
        if let Some((data, ext)) = &art.cover {
            let _ = fs::write(grid.join(format!("{}p.{}", app_id, ext)), data);
        }
        if let Some((data, ext)) = &art.hero {
            let _ = fs::write(grid.join(format!("{}_hero.{}", app_id, ext)), data);
            let _ = fs::write(grid.join(format!("{}.{}", app_id, ext)), data);
        }
        count += 1;
    }
    Ok(count)
}

/// Extensia imaginii după primii octeți (Steam acceptă png / jpg).
pub fn image_ext(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some("png")
    } else if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_id_is_read_from_args() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(launch_id_from_args(a(&["nd", "--launch", "steam_570"])), Some("steam_570".into()));
        assert_eq!(launch_id_from_args(a(&["nd", "--launch=gog_1"])), Some("gog_1".into()));
        assert_eq!(launch_id_from_args(a(&["nd", "--launch", "a;rm -rf"])), None);
        assert_eq!(launch_id_from_args(a(&["nd"])), None);
    }

    #[test]
    fn desktop_entry_quotes_the_exec_path() {
        let e = desktop_entry("My\nGame", Path::new("/opt/Nexus Deck/nd"), "gog_1", "nexus-deck");
        assert!(e.contains("Name=My Game\n"));
        assert!(e.contains("Exec=\"/opt/Nexus Deck/nd\" --launch gog_1\n"));
    }

    #[test]
    fn vdf_roundtrip_and_upsert() {
        // Un fișier existent cu o scurtătură străină
        let original = Vdf::Map(vec![(
            b"shortcuts".to_vec(),
            Vdf::Map(vec![(
                b"0".to_vec(),
                Vdf::Map(vec![
                    (b"appid".to_vec(), Vdf::Int(-123)),
                    (b"AppName".to_vec(), s("Other")),
                    (b"Exe".to_vec(), s("\"/usr/bin/other\"")),
                    (b"LastPlayTime".to_vec(), Vdf::Int(5)),
                    (b"tags".to_vec(), Vdf::Map(vec![])),
                ]),
            )]),
        )]);
        let bytes = serialize_vdf(&original);
        assert_eq!(parse_vdf(&bytes).unwrap(), original);

        let exe = Path::new("/opt/nexus-deck/nexus-deck");
        let (out, id) = upsert_shortcut(Some(&bytes), "Game", exe, "gog_1", "").unwrap();
        assert!(id & 0x8000_0000 != 0);
        let parsed = parse_vdf(&out).unwrap();
        let list = parsed.get("shortcuts").unwrap();
        let Vdf::Map(items) = list else { panic!() };
        assert_eq!(items.len(), 2);
        assert_eq!(items[1].0, b"1".to_vec());
        assert_eq!(items[1].1.get("LaunchOptions").and_then(Vdf::as_str).unwrap(), "--launch gog_1");

        // A doua oară: aceeași intrare e actualizată, nu duplicată
        let (out2, _) = upsert_shortcut(Some(&out), "Game Renamed", exe, "gog_1", "").unwrap();
        let parsed2 = parse_vdf(&out2).unwrap();
        let Vdf::Map(items2) = parsed2.get("shortcuts").unwrap() else { panic!() };
        assert_eq!(items2.len(), 2);
        assert_eq!(items2[1].1.get("AppName").and_then(Vdf::as_str).unwrap(), "Game Renamed");
    }

    #[test]
    fn unknown_vdf_types_are_refused() {
        let data = [0x00, b's', 0, 0x09, b'x', 0, 0x08, 0x08];
        assert!(parse_vdf(&data).is_err());
    }

    #[test]
    fn steam_shortcut_app_id_matches_known_value() {
        // Formula Steam: crc32(exe + nume) | 0x80000000
        let mut crc = flate2::Crc::new();
        crc.update(b"\"/bin/x\"Game");
        assert_eq!(shortcut_app_id("\"/bin/x\"", "Game"), crc.sum() | 0x8000_0000);
    }
}
