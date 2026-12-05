//! Operații pe fișiere comune: ștergere sigură (nu ia niciodată mai mult decât un joc),
//! folderul prefixurilor, spațiul liber pe disc, dezinstalarea fișierelor unui joc.

use std::fs;
use std::path::{Path, PathBuf};

use crate::launch::resolve_tilde;

/// Nume de foldere care adună MAI MULTE jocuri/prefixe (sau sunt foldere de sistem/utilizator).
/// Nu le ștergem niciodată ca întreg, chiar dacă o cale salvată greșit (ex. exe direct în ~/Games)
/// ar indica spre ele.
pub const PROTECTED_DIR_NAMES: &[&str] = &[
    "games", "prefixes", "epic", "gog", "heroic", "lutris", "steam", ".steam", "steamapps",
    "common", "compatdata", "shadercache", "wine", ".wine", "bottles", "runners", ".nexusdeck",
    "drive_c", "pfx", "program files", "program files (x86)", "users", "windows",
    "desktop", "documents", "downloads", ".local", "share", ".config", ".var",
];

/// true dacă ștergerea recursivă a lui `dir` ar putea lua cu ea mai mult decât un singur joc:
/// rădăcina, home-ul sau un strămoș al lui, un folder direct din home, un punct de montare
/// tipic sau un folder-colecție (vezi PROTECTED_DIR_NAMES).
pub fn is_unsafe_delete_target(dir: &Path) -> bool {
    let canon = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    if !canon.is_absolute() {
        return true;
    }
    let depth = canon.components().count(); // `/` numără ca o componentă
    if depth <= 3 {
        return true; // /, /home, /mnt/disk, /opt/x ...
    }
    if let Some(home) = dirs::home_dir() {
        let home = fs::canonicalize(&home).unwrap_or(home);
        if home.starts_with(&canon) || canon.parent() == Some(home.as_path()) {
            return true;
        }
        // /run/media/<user>/<disc>, /media/<user>/<disc>: rădăcina unui disc montat
        if !canon.starts_with(&home)
            && (canon.starts_with("/run/media") || canon.starts_with("/media"))
            && depth <= 5
        {
            return true;
        }
    }
    let name = canon
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    PROTECTED_DIR_NAMES.contains(&name.as_str())
}

/// remove_dir_all doar dacă ținta trece de verificările de mai sus.
pub fn remove_dir_if_safe(dir: &Path) {
    if dir.is_dir() && !is_unsafe_delete_target(dir) {
        let _ = fs::remove_dir_all(dir);
    }
}

/// Folderul de bază pentru prefixurile noi: cel ales în Launcher Config sau `~/Games/Prefixes`
pub fn prefix_base_dir(custom: Option<&str>) -> PathBuf {
    match custom.map(str::trim).filter(|c| !c.is_empty()) {
        Some(c) => PathBuf::from(resolve_tilde(c)),
        None => dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")).join("Games").join("Prefixes"),
    }
}

/// Spațiul liber (bytes) pe discul pe care se află (sau s-ar afla) `target_dir`
pub fn available_disk_bytes(target_dir: &str) -> u64 {
    let resolved = resolve_tilde(target_dir);
    let mut check_path = PathBuf::from(&resolved);
    while !check_path.exists() {
        if let Some(parent) = check_path.parent() {
            check_path = parent.to_path_buf();
        } else {
            break;
        }
    }
    let canon = fs::canonicalize(&check_path).unwrap_or(check_path);

    let disks = sysinfo::Disks::new_with_refreshed_list();
    let mut best_match: Option<(usize, u64)> = None;

    for disk in disks.list() {
        let mount = disk.mount_point();
        if canon.starts_with(mount) {
            let len = mount.as_os_str().len();
            if best_match.map_or(true, |(best_len, _)| len > best_len) {
                best_match = Some((len, disk.available_space()));
            }
        }
    }

    best_match.map(|(_, space)| space).unwrap_or(0)
}

/// Șterge folderul jocului (dacă arată ca unul de joc) și prefixul lui
pub fn uninstall_game_files_blocking(exe_path: String, wine_prefix: Option<String>) -> Result<(), String> {
    if !exe_path.is_empty() && !exe_path.starts_with("steam://") {
        let path = std::path::Path::new(&exe_path);
        if let Some(parent) = path.parent() {
            let path_str = parent.to_string_lossy();
            if path_str.len() > 10 && (path_str.contains("Games") || path_str.contains("wine") || path_str.contains("prefix") || path_str.contains("lutris")) {
                remove_dir_if_safe(parent);
            }
        }
    }

    if let Some(prefix) = wine_prefix {
        let prefix = resolve_tilde(prefix.trim());
        if !prefix.is_empty() && prefix.len() > 5 {
            remove_dir_if_safe(std::path::Path::new(&prefix));
        }
    }

    Ok(())
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsafe_delete_targets_are_refused() {
        let home = dirs::home_dir().unwrap();
        for p in ["/", "/home", "/mnt/disk", "/run/media/u/disk"] {
            assert!(is_unsafe_delete_target(Path::new(p)), "{}", p);
        }
        assert!(is_unsafe_delete_target(&home));
        assert!(is_unsafe_delete_target(&home.join("Games")));
        assert!(is_unsafe_delete_target(&home.join("Downloads")));
        assert!(is_unsafe_delete_target(&home.join("Games/Prefixes")));
        assert!(is_unsafe_delete_target(&home.join(".local/share/Steam/steamapps/common")));
        assert!(!is_unsafe_delete_target(&home.join("Games/Prefixes/Epic/Fortnite")));
        assert!(!is_unsafe_delete_target(&home.join(".local/share/Steam/steamapps/common/Portal 2")));
        assert!(!is_unsafe_delete_target(Path::new("/mnt/disk/Games/Witcher3")));
    }
}
