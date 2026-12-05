//! Dependențele de sistem (Wine, GameMode, MangoHud...): verificare și instalare.

use serde::Serialize;
use std::collections::HashMap;
#[cfg(target_os = "linux")]
use std::fs;
#[cfg(target_os = "linux")]
use std::path::Path;
#[cfg(target_os = "linux")]
use std::process::Command;

#[cfg(target_os = "linux")]
use crate::launch::command_exists;

#[derive(Serialize)]
pub struct SystemDependency {
    pub id: String,
    pub name: String,
    pub installed: bool,
    pub required_for: String,
    pub packages: HashMap<String, String>, // distro_family -> package_name
}

#[derive(Serialize)]
pub struct DependenciesCheckResult {
    pub is_linux: bool,
    pub distro_id: String,
    pub distro_name: String,
    pub pkg_manager: String, // "pacman" | "apt" | "dnf" | "zypper" | "unknown"
    pub all_installed: bool,
    pub dependencies: Vec<SystemDependency>,
}

#[cfg(target_os = "linux")]
pub fn detect_linux_distro() -> (String, String, String) {
    let content = fs::read_to_string("/etc/os-release").unwrap_or_default();
    let mut id = String::new();
    let mut id_like = String::new();
    let mut pretty_name = String::from("Linux");

    for line in content.lines() {
        if let Some(val) = line.strip_prefix("ID=") {
            id = val.trim_matches('"').to_lowercase();
        } else if let Some(val) = line.strip_prefix("ID_LIKE=") {
            id_like = val.trim_matches('"').to_lowercase();
        } else if let Some(val) = line.strip_prefix("PRETTY_NAME=") {
            pretty_name = val.trim_matches('"').to_string();
        }
    }

    let combined = format!("{} {}", id, id_like);
    let pkg_manager = if combined.contains("arch")
    || combined.contains("cachyos")
    || combined.contains("endeavouros")
    || combined.contains("manjaro")
    || combined.contains("steamos")
    {
        "pacman"
    } else if combined.contains("debian")
        || combined.contains("ubuntu")
        || combined.contains("mint")
        || combined.contains("pop")
        {
            "apt"
        } else if combined.contains("fedora") || combined.contains("rhel") || combined.contains("nobara") {
            "dnf"
        } else if combined.contains("suse") || combined.contains("opensuse") {
            "zypper"
        } else if command_exists("pacman") {
            "pacman"
        } else if command_exists("apt-get") {
            "apt"
        } else if command_exists("dnf") {
            "dnf"
        } else if command_exists("zypper") {
            "zypper"
        } else {
            "unknown"
        };

        (id, pretty_name, pkg_manager.to_string())
}

pub async fn check_system_dependencies() -> Result<DependenciesCheckResult, String> {
    #[cfg(not(target_os = "linux"))]
    {
        return Ok(DependenciesCheckResult {
            is_linux: false,
            distro_id: "windows".to_string(),
                  distro_name: "Windows".to_string(),
                  pkg_manager: "none".to_string(),
                  all_installed: true,
                  dependencies: Vec::new(),
        });
    }

    #[cfg(target_os = "linux")]
    {
        tokio::task::spawn_blocking(|| {
            let (distro_id, distro_name, pkg_manager) = detect_linux_distro();

            let deps_spec = vec![
                (
                    "wine",
                 "Wine",
                 command_exists("wine") || Path::new("/usr/bin/wine").exists(),
                 "Windows Games & Installers",
                 [("pacman", "wine"), ("apt", "wine"), ("dnf", "wine"), ("zypper", "wine")],
                ),
                (
                    "winetricks",
                 "Winetricks",
                 command_exists("winetricks"),
                 "Prefix DLLs & Dependencies",
                 [("pacman", "winetricks"), ("apt", "winetricks"), ("dnf", "winetricks"), ("zypper", "winetricks")],
                ),
                (
                    "gamemode",
                 "Feral GameMode",
                 command_exists("gamemoderun"),
                 "CPU & GPU Performance Boost",
                 [("pacman", "gamemode"), ("apt", "gamemode"), ("dnf", "gamemode"), ("zypper", "gamemode")],
                ),
                (
                    "mangohud",
                 "MangoHud",
                 command_exists("mangohud"),
                 "In-Game FPS & Hardware Overlay",
                 [("pacman", "mangohud"), ("apt", "mangohud"), ("dnf", "mangohud"), ("zypper", "mangohud")],
                ),
                (
                    "legendary",
                 "Legendary CLI",
                 command_exists("legendary"),
                 "Epic Games Downloads & Launch",
                 [("pacman", "legendary"), ("apt", "legendary"), ("dnf", "legendary"), ("zypper", "legendary")],
                ),
            ];

            let mut dependencies = Vec::new();
            let mut all_installed = true;

            for (id, name, installed, required_for, pkg_pairs) in deps_spec {
                if !installed {
                    all_installed = false;
                }
                let mut packages = HashMap::new();
                for (mgr, pkg) in pkg_pairs {
                    packages.insert(mgr.to_string(), pkg.to_string());
                }

                dependencies.push(SystemDependency {
                    id: id.to_string(),
                                  name: name.to_string(),
                                  installed,
                                  required_for: required_for.to_string(),
                                  packages,
                });
            }

            Ok(DependenciesCheckResult {
                is_linux: true,
                distro_id,
                distro_name,
                pkg_manager,
                all_installed,
                dependencies,
            })
        })
        .await
        .map_err(|e| e.to_string())?
    }
}

// Scriptul rulat sub pkexec: instalează fiecare pachet separat și raportează ce a eșuat pe ultima
// linie de stdout (`NEXUS_FAILED:pkg1 pkg2`). Numele de pachete sunt deja validate (doar
// litere, cifre, `-`, `_`, `.`), deci pot intra în script fără ghilimele suplimentare.
#[cfg(target_os = "linux")]
pub fn build_dependency_install_script(pkg_manager: &str, packages: &[String]) -> Option<String> {
    let (pre, install_cmd) = match pkg_manager {
        "pacman" => ("", "pacman -S --noconfirm --needed"),
        "apt" => ("apt-get update >&2 || true\n", "DEBIAN_FRONTEND=noninteractive apt-get install -y"),
        "dnf" => ("", "dnf install -y"),
        "zypper" => ("", "zypper --non-interactive install"),
        _ => return None,
    };
    Some(format!(
        "{pre}failed=\"\"\nfor p in {pkgs}; do\n  {cmd} \"$p\" >&2 || failed=\"$failed $p\"\ndone\nprintf 'NEXUS_FAILED:%s\\n' \"$failed\"\n",
        pre = pre,
        pkgs = packages.join(" "),
        cmd = install_cmd
    ))
}

#[cfg(target_os = "linux")]
pub fn parse_failed_packages(stdout: &str) -> Option<Vec<String>> {
    stdout
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix("NEXUS_FAILED:"))
        .map(|rest| rest.split_whitespace().map(String::from).collect())
}

pub async fn install_system_dependencies(
    pkg_manager: String,
    packages: Vec<String>,
) -> Result<String, String> {
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (pkg_manager, packages);
        return Err("Această funcție este disponibilă doar pe Linux.".to_string());
    }

    #[cfg(target_os = "linux")]
    {
        if packages.is_empty() {
            return Ok("Nu există pachete selectate pentru instalare.".to_string());
        }

        // Validare strictă a numelor de pachete (prevenim injectarea de comenzi)
        let safe_packages: Vec<String> = packages
        .into_iter()
        .filter(|p| {
            // primul caracter alfanumeric: un nume de tip `-R` ar fi interpretat de managerul de pachete ca opțiune
            p.chars().next().map_or(false, |c| c.is_ascii_alphanumeric())
                && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        })
        .collect();

        if safe_packages.is_empty() {
            return Err("Lista de pachete este invalidă.".to_string());
        }

        if !command_exists("pkexec") {
            return Err("Utilitarul 'pkexec' (Polkit) nu este instalat. Rulează comanda manual în terminal.".to_string());
        }

        let Some(script) = build_dependency_install_script(&pkg_manager, &safe_packages) else {
            return Err("Manager de pachete nesuportat pentru instalare automată.".to_string());
        };

        tokio::task::spawn_blocking(move || {
            // Un singur pkexec (o singură parolă), dar fiecare pachet se instalează separat:
            // un pachet care nu există în depozitele distribuției nu mai anulează restul.
            let output = Command::new("pkexec")
                .args(["sh", "-c", &script])
                .output()
                .map_err(|e| format!("Eroare la lansarea pkexec: {}", e))?;

            let stderr = String::from_utf8_lossy(&output.stderr);

            if !output.status.success() {
                if output.status.code() == Some(126) || output.status.code() == Some(127) || stderr.contains("dismissed") {
                    return Err("Autentificarea a fost anulată de utilizator.".to_string());
                }
                let detail = stderr.lines().last().unwrap_or("Eroare necunoscută");
                return Err(format!("Instalarea a eșuat: {}", detail));
            }

            let stdout = String::from_utf8_lossy(&output.stdout);
            match parse_failed_packages(&stdout) {
                Some(failed) if failed.is_empty() => {
                    Ok("Toate dependențele selectate au fost instalate cu succes!".to_string())
                }
                Some(failed) => {
                    let mut msg = format!(
                        "Nu s-au putut instala: {}. Restul pachetelor selectate au fost instalate.",
                        failed.join(", ")
                    );
                    if failed.iter().any(|p| p == "legendary") {
                        msg.push_str(" legendary nu există în toate depozitele; instalează-l cu `pipx install legendary-gl`.");
                    }
                    Err(msg)
                }
                None => {
                    let detail = stderr.lines().last().unwrap_or("Eroare necunoscută");
                    Err(format!("Instalarea a eșuat: {}", detail))
                }
            }
        })
        .await
        .map_err(|e| e.to_string())?
    }
}
