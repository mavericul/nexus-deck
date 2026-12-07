// Intrarea din meniul de aplicații pentru AppImage (ca AppImageLauncher / Gear Lever).
//
// Un AppImage pornit direct nu are fișier .desktop, așa că meniul, bara de activități și System
// Monitor nu știu cum se numește și ce iconiță are. Când aplicația rulează din AppImage, la
// pornire se scrie ~/.local/share/applications/nexusdeck.desktop (cu Exec = calea AppImage-ului)
// și iconițele în ~/.local/share/icons/hicolor. Dacă AppImage-ul e mutat, calea se actualizează la
// următoarea pornire. Opțiunea „Adaugă în meniul de aplicații” din Launcher Config o oprește și
// șterge intrarea.
//
// Nu se atinge o intrare făcută de altcineva: se rescrie doar fișierul marcat de NexusDeck sau unul
// care pornește tot un AppImage. Dacă NexusDeck e instalat și ca pachet (/usr/share/applications),
// nu se mai adaugă nimic, ca meniul să nu aibă două intrări.

use super::*;
use std::path::{Path, PathBuf};

const MARK: &str = "X-NexusDeck-AppImage=true";
const TEMPLATE: &str = include_str!("../../packaging/nexusdeck.desktop");
const ICONS: [(&str, &[u8]); 5] = [
    ("32x32", include_bytes!("../../assets/icons/32x32.png")),
    ("64x64", include_bytes!("../../assets/icons/64x64.png")),
    ("128x128", include_bytes!("../../assets/icons/128x128.png")),
    ("256x256", include_bytes!("../../assets/icons/256x256.png")),
    ("512x512", include_bytes!("../../assets/icons/512x512.png")),
];
const SVG: &[u8] = include_bytes!("../../assets/icons/nexusdeck.svg");

/// Opțiunea din Launcher Config (nexusdeck_ui_config.appimageMenu), activă implicit
pub const SETTING: &str = "appimageMenu";

fn data_dir() -> Option<PathBuf> {
    dirs::data_dir()
}

fn desktop_file() -> Option<PathBuf> {
    Some(data_dir()?.join("applications").join("nexusdeck.desktop"))
}

fn icon_files() -> Vec<(PathBuf, &'static [u8])> {
    let Some(base) = data_dir().map(|d| d.join("icons").join("hicolor")) else { return Vec::new() };
    let mut v: Vec<(PathBuf, &'static [u8])> = ICONS.iter().map(|(size, bytes)| (base.join(size).join("apps").join("nexusdeck.png"), *bytes)).collect();
    v.push((base.join("scalable").join("apps").join("nexusdeck.svg"), SVG));
    v
}

/// Iconița pusă în intrare (PNG 256 din hicolor-ul utilizatorului)
fn icon_path() -> Option<PathBuf> {
    Some(data_dir()?.join("icons").join("hicolor").join("256x256").join("apps").join("nexusdeck.png"))
}

/// NexusDeck e instalat și ca pachet: intrarea sistemului e deja în meniu
fn system_entry_exists() -> bool {
    let dirs = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    dirs.split(':').filter(|d| !d.is_empty()).any(|d| Path::new(d).join("applications").join("nexusdeck.desktop").is_file())
}

/// Calea pusă în Exec: între ghilimele, cu caracterele speciale escapate (specificația .desktop)
fn exec_arg(path: &Path) -> String {
    let s = path.to_string_lossy();
    let mut out = String::from("\"");
    for c in s.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    // în fișierele .desktop, % introduce un câmp (%f, %u...)
    out.replace('%', "%%")
}

/// Conținutul intrării pentru AppImage-ul dat
pub(crate) fn entry_for(appimage: &Path) -> String {
    let exec = exec_arg(appimage);
    let mut out = String::new();
    for line in TEMPLATE.lines() {
        if let Some(rest) = line.strip_prefix("Exec=nexusdeck") {
            out.push_str(&format!("Exec={exec}{rest}\n"));
        } else if let (Some(icon), true) = (icon_path(), line == "Icon=nexusdeck") {
            // cale absolută: meniul KDE poate ține minte că „nexusdeck” nu există în tema de
            // iconițe (cache) și ar arăta „?” până la relogare
            out.push_str(&format!("Icon={}\n", icon.to_string_lossy()));
        } else {
            out.push_str(line);
            out.push('\n');
        }
        // după [Desktop Entry]: TryExec, ca intrarea să dispară din meniu dacă AppImage-ul e șters
        if line == "Type=Application" {
            out.push_str(&format!("TryExec={}\n", appimage.to_string_lossy()));
            out.push_str(MARK);
            out.push('\n');
        }
    }
    out
}

/// Fișierul existent e al nostru (sau pornește tot un AppImage) și poate fi rescris / șters
fn ours(existing: &str) -> bool {
    // .AppImage sau .appimage (Gear Lever și alții scriu numele cu litere mici)
    existing.contains(MARK) || existing.lines().any(|l| l.starts_with("Exec=") && l.to_lowercase().contains(".appimage"))
}

/// Reîmprospătează meniul (KDE: kbuildsycoca; în rest update-desktop-database), fără să aștepte
fn refresh_menu() {
    std::thread::spawn(|| {
        for (cmd, args) in [("kbuildsycoca6", vec![]), ("kbuildsycoca5", vec![]), ("update-desktop-database", vec!["-q"])] {
            let mut c = std::process::Command::new(cmd);
            c.args(&args).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
            if cmd == "update-desktop-database" {
                if let Some(d) = data_dir() {
                    c.arg(d.join("applications"));
                }
            }
            if let Ok(mut child) = c.spawn() {
                let _ = child.wait();
            }
        }
    });
}

fn install(appimage: &Path) -> Result<bool, String> {
    let file = desktop_file().ok_or("no data dir")?;
    let content = entry_for(appimage);
    let existing = std::fs::read_to_string(&file).ok();
    let mut changed = false;
    match existing.as_deref() {
        Some(e) if e == content => {}
        Some(e) if !ours(e) => return Ok(false),
        _ => {
            std::fs::create_dir_all(file.parent().unwrap()).map_err(|e| e.to_string())?;
            let tmp = file.with_extension("desktop.tmp");
            std::fs::write(&tmp, &content).map_err(|e| e.to_string())?;
            std::fs::rename(&tmp, &file).map_err(|e| e.to_string())?;
            changed = true;
        }
    }
    for (path, bytes) in icon_files() {
        if std::fs::read(&path).ok().as_deref() != Some(bytes) {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
            changed = true;
        }
    }
    Ok(changed)
}

fn uninstall() -> Result<bool, String> {
    let Some(file) = desktop_file() else { return Ok(false) };
    let Ok(existing) = std::fs::read_to_string(&file) else { return Ok(false) };
    if !ours(&existing) {
        return Ok(false);
    }
    std::fs::remove_file(&file).map_err(|e| e.to_string())?;
    for (path, _) in icon_files() {
        let _ = std::fs::remove_file(path);
    }
    Ok(true)
}

/// Opțiunea e activă (implicit da)
pub fn enabled() -> bool {
    crate::ui_settings::load().json("nexusdeck_ui_config").and_then(|c| c.get(SETTING).and_then(Value::as_bool)).unwrap_or(true)
}

/// Aduce intrarea din meniu la zi cu opțiunea și cu calea AppImage-ului (la pornire și la schimbare)
pub fn sync() -> Result<(), String> {
    let Some(appimage) = appupdate::appimage_path() else { return Ok(()) };
    let changed = if enabled() && !system_entry_exists() { install(&appimage)? } else { uninstall()? };
    if changed {
        refresh_menu();
    }
    Ok(())
}

/// La pornire, pe un fir separat (scrie câteva fișiere mici)
pub fn startup() {
    if appupdate::appimage_path().is_none() {
        return;
    }
    std::thread::spawn(|| {
        if let Err(e) = sync() {
            eprintln!("[nexusdeck] intrarea din meniu: {e}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_points_to_the_appimage() {
        let e = entry_for(Path::new("/home/u/My Apps/NexusDeck-x86_64.AppImage"));
        assert!(e.contains("Exec=\"/home/u/My Apps/NexusDeck-x86_64.AppImage\"\n"));
        assert!(e.contains("Exec=\"/home/u/My Apps/NexusDeck-x86_64.AppImage\" --bp\n"));
        assert!(e.contains("TryExec=/home/u/My Apps/NexusDeck-x86_64.AppImage\n"));
        let icon = icon_path().unwrap();
        assert!(e.contains(&format!("Icon={}\n", icon.to_string_lossy())));
        assert!(icon_files().iter().any(|(p, _)| *p == icon));
        assert!(e.contains("StartupWMClass=nexusdeck\n"));
        assert!(ours(&e));
        // TryExec și marcajul stau în grupul [Desktop Entry], nu în acțiune
        let main = e.split("[Desktop Action").next().unwrap();
        assert!(main.contains(MARK) && main.contains("TryExec="));
    }

    #[test]
    fn takes_over_entries_of_other_appimage_tools() {
        assert!(ours("[Desktop Entry]\nExec=\"/home/u/Apps/NexusDeck-2.0.0-beta.3-x86_64.appimage\"\n"));
        assert!(ours("[Desktop Entry]\nExec=/home/u/NexusDeck.AppImage --bp\n"));
        assert!(!ours("[Desktop Entry]\nExec=/usr/bin/nexusdeck\n"));
    }

    #[test]
    fn special_characters_are_escaped() {
        assert_eq!(exec_arg(Path::new("/a/100% $x.AppImage")), "\"/a/100%% \\$x.AppImage\"");
    }

    #[test]
    fn foreign_entries_are_left_alone() {
        assert!(!ours("[Desktop Entry]\nExec=/usr/bin/nexusdeck\n"));
        assert!(ours("[Desktop Entry]\nExec=\"/home/u/NexusDeck.AppImage\"\n"));
    }
}
