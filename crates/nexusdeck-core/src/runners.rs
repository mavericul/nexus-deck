//! Runner-ele Wine / Proton găsite pe sistem (NexusDeck, Steam, Lutris, Heroic, sistem).
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Debug)]
pub struct RunnerInfo {
    pub name: String,
    pub path: String,
}

/// Un nume de runner / arhivă pentru alt procesor decât al acestui sistem
/// (GE-Proton publică și build-uri `-aarch64`, care pe x86_64 dau „Exec format error”)
pub fn foreign_arch(name: &str) -> bool {
    let n = name.to_lowercase();
    let arm = n.contains("aarch64") || n.contains("arm64");
    if cfg!(target_arch = "aarch64") {
        !arm && (n.contains("x86_64") || n.contains("amd64"))
    } else {
        arm
    }
}

pub fn collect_available_runners() -> Vec<RunnerInfo> {
    if cfg!(target_os = "windows") {
        return vec![RunnerInfo {
            name: "Native Windows".to_string(),
            path: "native".to_string(),
        }];
    }

    let mut runners = Vec::new();
    runners.push(RunnerInfo {
        name: "System Wine".to_string(),
                 path: "/usr/bin/wine".to_string(),
    });

    let home = std::env::var("HOME").unwrap_or_default();

    // 1. Runner-ii descărcați prin NexusDeck (~/.nexusdeck/runners)
    let nexus_runners_dir = PathBuf::from(format!("{}/.nexusdeck/runners", home));
    if let Ok(entries) = fs::read_dir(nexus_runners_dir) {
        for entry in entries.flatten() {
            let wine_bin = entry.path().join("files/bin/wine");
            if wine_bin.exists() && !foreign_arch(&entry.file_name().to_string_lossy()) {
                runners.push(RunnerInfo {
                    name: format!("NexusDeck GE: {}", entry.file_name().to_string_lossy()),
                             path: wine_bin.to_string_lossy().to_string(),
                });
            }
        }
    }

    // 2. Lutris runners
    let lutris_dir = PathBuf::from(format!("{}/.local/share/lutris/runners/wine", home));
    if let Ok(entries) = fs::read_dir(lutris_dir) {
        for entry in entries.flatten() {
            let path = entry.path().join("bin/wine");
            if path.exists() {
                runners.push(RunnerInfo {
                    name: format!("Lutris: {}", entry.file_name().to_string_lossy()),
                             path: path.to_string_lossy().to_string(),
                });
            }
        }
    }

    // 3. Steam compatibilitytools.d
    let proton_dir = PathBuf::from(format!("{}/.steam/root/compatibilitytools.d", home));
    if let Ok(entries) = fs::read_dir(proton_dir) {
        for entry in entries.flatten() {
            let path = entry.path().join("files/bin/wine");
            if path.exists() && !foreign_arch(&entry.file_name().to_string_lossy()) {
                runners.push(RunnerInfo {
                    name: format!("Proton GE: {}", entry.file_name().to_string_lossy()),
                             path: path.to_string_lossy().to_string(),
                });
            }
        }
    }

    runners
}