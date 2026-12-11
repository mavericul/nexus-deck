//! Dashboard: spațiul ocupat de jocuri / prefixuri / runneri, curățenie (prefixuri orfane,
//! runneri nefolosiți) și informațiile de sistem din fereastra About.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use sysinfo::{CpuRefreshKind, MemoryRefreshKind, RefreshKind, System};

// -----------------------------------------------------------------------------
// INFORMAȚII DE SISTEM
// -----------------------------------------------------------------------------

#[derive(Serialize, Debug, Clone, Default)]
pub struct GpuInfo {
    pub name: String,
    pub vram_bytes: Option<u64>,
    pub driver: Option<String>,
}

#[derive(Serialize, Debug, Clone)]
pub struct DiskInfo {
    pub mount: String,
    pub name: String,
    pub fs: String,
    pub kind: String,
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub removable: bool,
}

#[derive(Serialize, Debug, Clone)]
pub struct SystemInfo {
    pub os: String,
    pub kernel: Option<String>,
    pub arch: Option<String>,
    pub desktop: Option<String>,
    pub hostname: Option<String>,
    pub cpu: String,
    pub cpu_cores: Option<usize>,
    pub cpu_threads: usize,
    pub cpu_max_mhz: Option<u64>,
    pub gpus: Vec<GpuInfo>,
    pub ram_total_bytes: u64,
    pub ram_used_bytes: u64,
    pub swap_total_bytes: u64,
    pub disks: Vec<DiskInfo>,
}

pub fn system_info() -> SystemInfo {
    let sys = System::new_with_specifics(
        RefreshKind::new()
            .with_cpu(CpuRefreshKind::new().with_frequency())
            .with_memory(MemoryRefreshKind::everything()),
    );
    let cpu = sys
        .cpus()
        .first()
        .map(|c| c.brand().trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Unknown CPU".to_string());

    let os = System::long_os_version()
        .or_else(System::name)
        .unwrap_or_else(|| std::env::consts::OS.to_string());

    #[cfg(target_os = "linux")]
    let desktop = {
        let de = std::env::var("XDG_CURRENT_DESKTOP").ok().filter(|s| !s.is_empty());
        let session = std::env::var("XDG_SESSION_TYPE").ok().filter(|s| !s.is_empty());
        match (de, session) {
            (Some(d), Some(s)) => Some(format!("{} ({})", d.replace(':', " / "), capitalize(&s))),
            (Some(d), None) => Some(d.replace(':', " / ")),
            (None, Some(s)) => Some(capitalize(&s)),
            _ => None,
        }
    };
    #[cfg(not(target_os = "linux"))]
    let desktop: Option<String> = None;

    SystemInfo {
        os,
        kernel: System::kernel_version(),
        arch: System::cpu_arch(),
        desktop,
        hostname: System::host_name(),
        cpu,
        cpu_cores: sys.physical_core_count(),
        cpu_threads: sys.cpus().len(),
        cpu_max_mhz: cpu_max_mhz().or_else(|| sys.cpus().first().map(|c| c.frequency()).filter(|f| *f > 0)),
        gpus: gpus(),
        ram_total_bytes: sys.total_memory(),
        ram_used_bytes: sys.used_memory(),
        swap_total_bytes: sys.total_swap(),
        disks: disks(),
    }
}

#[cfg(target_os = "linux")]
fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

fn cpu_max_mhz() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let khz: u64 = fs::read_to_string("/sys/devices/system/cpu/cpu0/cpufreq/cpuinfo_max_freq")
            .ok()?
            .trim()
            .parse()
            .ok()?;
        return Some(khz / 1000).filter(|m| *m > 0);
    }
    #[allow(unreachable_code)]
    None
}

/// Discurile reale: fără pseudo-sisteme de fișiere, iar pe btrfs (subvolume / și /home pe
/// aceeași partiție) fiecare dispozitiv apare o singură dată, la punctul de montare cel mai scurt.
fn disks() -> Vec<DiskInfo> {
    let list = sysinfo::Disks::new_with_refreshed_list();
    let mut by_device: HashMap<String, DiskInfo> = HashMap::new();
    for d in list.list() {
        let mount = d.mount_point().to_string_lossy().to_string();
        let fs_name = d.file_system().to_string_lossy().to_string();
        if d.total_space() < 1024 * 1024 * 1024 || is_pseudo_mount(&mount, &fs_name) {
            continue;
        }
        let info = DiskInfo {
            mount: mount.clone(),
            name: d.name().to_string_lossy().to_string(),
            fs: fs_name,
            kind: match d.kind() {
                sysinfo::DiskKind::SSD => "SSD".to_string(),
                sysinfo::DiskKind::HDD => "HDD".to_string(),
                _ => String::new(),
            },
            total_bytes: d.total_space(),
            available_bytes: d.available_space(),
            removable: d.is_removable(),
        };
        let key = if info.name.is_empty() { mount.clone() } else { info.name.clone() };
        match by_device.get(&key) {
            Some(prev) if prev.mount.len() <= mount.len() => {}
            _ => {
                by_device.insert(key, info);
            }
        }
    }
    let mut out: Vec<DiskInfo> = by_device.into_values().collect();
    out.sort_by(|a, b| a.mount.cmp(&b.mount));
    out
}

fn is_pseudo_mount(mount: &str, fs_name: &str) -> bool {
    const PSEUDO_FS: &[&str] = &["tmpfs", "devtmpfs", "squashfs", "overlay", "efivarfs", "ramfs", "fuse.portal", "proc", "sysfs"];
    if PSEUDO_FS.contains(&fs_name) {
        return true;
    }
    if cfg!(windows) {
        return false;
    }
    const SKIP_PREFIX: &[&str] = &["/boot", "/efi", "/snap", "/proc", "/sys", "/dev", "/run/user", "/var/lib", "/var/log", "/var/cache", "/var/tmp", "/tmp", "/nix"];
    SKIP_PREFIX
        .iter()
        .any(|p| mount == *p || mount.starts_with(&format!("{}/", p)))
}

#[cfg(target_os = "linux")]
fn gpus() -> Vec<GpuInfo> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/drm") else { return out };
    let mut cards: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            n.starts_with("card") && n[4..].chars().all(|c| c.is_ascii_digit()) && n.len() > 4
        })
        .collect();
    cards.sort();
    let pci_names = lspci_names();
    let mut seen = HashSet::new();
    for card in cards {
        let dev = card.join("device");
        let slot = fs::canonicalize(&dev)
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
            .unwrap_or_default();
        if !seen.insert(slot.clone()) {
            continue;
        }
        let read_hex = |f: &str| fs::read_to_string(dev.join(f)).ok().map(|s| s.trim().trim_start_matches("0x").to_lowercase());
        let vendor = read_hex("vendor").unwrap_or_default();
        let device = read_hex("device").unwrap_or_default();
        let driver = fs::read_link(dev.join("driver"))
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()));
        let name = short_slot(&slot)
            .and_then(|s| pci_names.get(&s).cloned())
            .or_else(|| pci_ids_name(&vendor, &device))
            .unwrap_or_else(|| format!("{} GPU [{}:{}]", vendor_name(&vendor), vendor, device));
        let vram_bytes = fs::read_to_string(dev.join("mem_info_vram_total"))
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .filter(|v| *v > 0);
        out.push(GpuInfo { name, vram_bytes, driver });
    }
    out
}

#[cfg(target_os = "linux")]
fn short_slot(slot: &str) -> Option<String> {
    // 0000:03:00.0 -> 03:00.0 (formatul din `lspci -mm`)
    slot.splitn(2, ':').nth(1).map(|s| s.to_string()).filter(|s| s.contains(':'))
}

#[cfg(target_os = "linux")]
fn vendor_name(vendor: &str) -> &'static str {
    match vendor {
        "1002" => "AMD",
        "10de" => "NVIDIA",
        "8086" => "Intel",
        _ => "Unknown",
    }
}

/// `lspci -mm`: "03:00.0" "VGA compatible controller" "Advanced Micro Devices, Inc. [AMD/ATI]" "Navi 31 [Radeon RX 7900 XT/7900 XTX]" ...
#[cfg(target_os = "linux")]
fn lspci_names() -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Ok(out) = Command::new("lspci").arg("-mm").output() else { return map };
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let fields: Vec<&str> = line.split('"').map(str::trim).filter(|s| !s.is_empty()).collect();
        if fields.len() < 4 {
            continue;
        }
        let class = fields[1].to_lowercase();
        if !(class.contains("vga") || class.contains("3d") || class.contains("display")) {
            continue;
        }
        let vendor = simplify_vendor(fields[2]);
        map.insert(fields[0].to_string(), format!("{} {}", vendor, fields[3]));
    }
    map
}

#[cfg(target_os = "linux")]
fn simplify_vendor(v: &str) -> String {
    let l = v.to_lowercase();
    if l.contains("advanced micro devices") || l.contains("amd") {
        "AMD".into()
    } else if l.contains("nvidia") {
        "NVIDIA".into()
    } else if l.contains("intel") {
        "Intel".into()
    } else {
        v.to_string()
    }
}

/// Fallback fără lspci: baza de date pci.ids din hwdata.
#[cfg(target_os = "linux")]
fn pci_ids_name(vendor: &str, device: &str) -> Option<String> {
    if vendor.is_empty() || device.is_empty() {
        return None;
    }
    let raw = ["/usr/share/hwdata/pci.ids", "/usr/share/misc/pci.ids", "/usr/share/pci.ids"]
        .iter()
        .find_map(|p| fs::read_to_string(p).ok())?;
    let mut in_vendor = false;
    for line in raw.lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if !line.starts_with('\t') {
            in_vendor = line.to_lowercase().starts_with(vendor);
            continue;
        }
        if in_vendor && !line.starts_with("\t\t") {
            let l = line.trim_start();
            if l.to_lowercase().starts_with(device) {
                return Some(format!("{} {}", vendor_name(vendor), l[device.len()..].trim()));
            }
        }
    }
    None
}

#[cfg(windows)]
fn gpus() -> Vec<GpuInfo> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-CimInstance Win32_VideoController | Select-Object Name,AdapterRAM,DriverVersion | ConvertTo-Json -Compress",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    let Ok(out) = out else { return Vec::new() };
    let Ok(json) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else { return Vec::new() };
    let items = match json {
        serde_json::Value::Array(a) => a,
        v @ serde_json::Value::Object(_) => vec![v],
        _ => Vec::new(),
    };
    items
        .into_iter()
        .filter_map(|v| {
            let name = v["Name"].as_str()?.trim().to_string();
            // AdapterRAM e un uint32: plafonat la 4 GB, deci nesigur peste; îl arătăm doar sub plafon
            let vram = v["AdapterRAM"].as_u64().filter(|r| *r > 0 && *r < 0xFFFF_0000);
            Some(GpuInfo { name, vram_bytes: vram, driver: v["DriverVersion"].as_str().map(|s| s.to_string()) })
        })
        .collect()
}

#[cfg(not(any(target_os = "linux", windows)))]
fn gpus() -> Vec<GpuInfo> {
    Vec::new()
}

// -----------------------------------------------------------------------------
// SPAȚIU PE DISC
// -----------------------------------------------------------------------------

#[derive(Deserialize, Debug, Clone)]
pub struct DiskGameRequest {
    pub id: String,
    pub title: String,
    /// Folderul jocului, când îl știe interfața (GOG, jocuri custom instalate de NexusDeck)
    pub install_dir: Option<String>,
    pub wine_prefix: Option<String>,
    pub runner_path: Option<String>,
}

#[derive(Serialize, Debug, Clone)]
pub struct GameUsage {
    pub id: String,
    pub title: String,
    pub install_dir: Option<String>,
    pub game_bytes: u64,
    pub prefix: Option<String>,
    /// Prefixul fără folderul jocului, când jocul e instalat în prefix (în drive_c)
    pub prefix_bytes: u64,
    /// Mărimea întreagă a prefixului (cu tot cu jocurile instalate în el)
    pub prefix_total_bytes: u64,
    pub game_in_prefix: bool,
}

#[derive(Serialize, Debug, Clone)]
pub struct CleanupItem {
    pub path: String,
    pub name: String,
    pub bytes: u64,
    pub in_use: bool,
    /// "nexusdeck" / "steam" pentru runneri; "prefix" pentru prefixuri
    pub location: String,
}

#[derive(Serialize, Debug, Clone)]
pub struct DiskReport {
    pub games: Vec<GameUsage>,
    pub runners: Vec<CleanupItem>,
    pub prefixes: Vec<CleanupItem>,
    /// steamapps/shadercache/<appid>; location = "installed" / "uninstalled"
    pub shader_caches: Vec<CleanupItem>,
    /// steamapps/compatdata/<appid> ale jocurilor Steam dezinstalate (pot conține salvări)
    pub steam_compat: Vec<CleanupItem>,
    pub total_bytes: u64,
}

fn dir_size(path: &Path) -> u64 {
    walkdir::WalkDir::new(path)
        .follow_links(false)
        .into_iter()
        .flatten()
        .filter_map(|e| e.metadata().ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .sum()
}

fn canon(p: &Path) -> PathBuf {
    fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

fn expand(p: &str) -> PathBuf {
    let p = p.trim();
    if let Some(rest) = p.strip_prefix("~/") {
        if let Some(h) = dirs::home_dir() {
            return h.join(rest);
        }
    }
    PathBuf::from(p)
}

/// Folderul runner-ului (…/GE-Proton9-20) din calea binarului (…/files/bin/wine sau …/proton).
fn runner_root(runner_path: &str, bases: &[PathBuf]) -> Option<PathBuf> {
    let p = canon(&expand(runner_path));
    bases.iter().find_map(|b| {
        let b = canon(b);
        p.ancestors().find(|a| a.parent() == Some(b.as_path())).map(|a| a.to_path_buf())
    })
}

fn runner_bases() -> Vec<(PathBuf, &'static str)> {
    let Some(home) = dirs::home_dir() else { return Vec::new() };
    vec![
        (home.join(".nexusdeck").join("runners"), "nexusdeck"),
        (home.join(".steam").join("root").join("compatibilitytools.d"), "steam"),
    ]
}

/// Numele tool-urilor de compatibilitate alese în Steam (config.vdf → CompatToolMapping).
fn steam_compat_tool_names() -> HashSet<String> {
    let mut set = HashSet::new();
    let Some(home) = dirs::home_dir() else { return set };
    let Ok(raw) = fs::read_to_string(home.join(".steam/root/config/config.vdf")) else { return set };
    let Some(start) = raw.find("\"CompatToolMapping\"") else { return set };
    for line in raw[start..].lines().take(20_000) {
        let parts: Vec<&str> = line.split('"').collect();
        if parts.len() >= 4 && parts[1] == "name" && !parts[3].is_empty() {
            set.insert(parts[3].to_string());
        }
    }
    set
}

/// Folderele de prefixuri create de NexusDeck: <bază>/*, <bază>/GOG/*, <bază>/Epic/*.
fn prefix_candidates(prefix_base: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut scan = |dir: &Path| {
        if let Ok(entries) = fs::read_dir(dir) {
            for e in entries.flatten() {
                let p = e.path();
                if p.is_dir() && looks_like_prefix(&p) {
                    out.push(p);
                }
            }
        }
    };
    scan(prefix_base);
    scan(&prefix_base.join("GOG"));
    scan(&prefix_base.join("Epic"));
    out
}

fn looks_like_prefix(p: &Path) -> bool {
    p.join("drive_c").is_dir() || p.join("pfx").join("drive_c").is_dir() || p.join("system.reg").is_file()
}

fn prefix_base(custom: Option<&str>) -> PathBuf {
    match custom.map(str::trim).filter(|c| !c.is_empty()) {
        Some(c) => expand(c),
        None => dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")).join("Games").join("Prefixes"),
    }
}

/// Mărimea instalărilor Epic din installed.json al legendary (fără să parcurgem folderele).
fn legendary_installs() -> HashMap<String, (String, u64)> {
    let mut map = HashMap::new();
    // Configurația folosită de NexusDeck, apoi cele ale lui Heroic (jocurile instalate din Heroic)
    let mut dirs_: Vec<PathBuf> = crate::epic_cloud::legendary_config_dir().into_iter().collect();
    if let Some(home) = dirs::home_dir() {
        dirs_.push(home.join(".config/legendary"));
    }
    dirs_.extend(crate::epic::heroic_legendary_dirs());
    for dir in dirs_ {
        let Ok(raw) = fs::read_to_string(dir.join("installed.json")) else { continue };
        let Ok(json) = serde_json::from_str::<serde_json::Value>(&raw) else { continue };
        let Some(obj) = json.as_object() else { continue };
        for (app, rec) in obj {
            let path = rec["install_path"].as_str().unwrap_or_default().to_string();
            if path.is_empty() || map.contains_key(app) {
                continue;
            }
            let size = rec["install_size"].as_u64().unwrap_or(0);
            map.insert(app.clone(), (path, size));
        }
    }
    map
}

/// O cale Windows (`C:\Games\X`) devine calea din prefix (`<prefix>/drive_c/Games/X`).
fn win_path_in_prefix(p: &str, prefix: Option<&Path>) -> Option<PathBuf> {
    let b = p.as_bytes();
    if b.len() < 3 || !b[0].is_ascii_alphabetic() || b[1] != b':' || !(b[2] == b'\\' || b[2] == b'/') {
        return None;
    }
    let prefix = prefix?;
    let drive = format!("drive_{}", (b[0] as char).to_ascii_lowercase());
    let root = [prefix.join("pfx").join(&drive), prefix.join(&drive)].into_iter().find(|r| r.is_dir())?;
    let rest: PathBuf = p[3..].split(['\\', '/']).filter(|s| !s.is_empty()).collect();
    Some(root.join(rest))
}

/// SizeOnDisk din appmanifest_<id>.acf (folderul jocului e <steamapps>/common/<installdir>).
fn steam_size(install_dir: &Path, app_id: &str) -> Option<u64> {
    let steamapps = install_dir.parent()?.parent()?;
    let raw = fs::read_to_string(steamapps.join(format!("appmanifest_{}.acf", app_id))).ok()?;
    raw.lines().find_map(|l| {
        let parts: Vec<&str> = l.split('"').collect();
        (parts.len() >= 4 && parts[1] == "SizeOnDisk").then(|| parts[3].parse().ok()).flatten()
    })
}

/// Folderele steamapps ale tuturor bibliotecilor Steam (rădăcina + libraryfolders.vdf).
fn steamapps_dirs() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let Some(home) = dirs::home_dir() else { return out };
    let mut add = |p: PathBuf| {
        if p.is_dir() {
            let c = canon(&p);
            if !out.contains(&c) {
                out.push(c);
            }
        }
    };
    for root in [
        home.join(".steam/root"),
        home.join(".local/share/Steam"),
        home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
    ] {
        let sa = root.join("steamapps");
        add(sa.clone());
        if let Ok(raw) = fs::read_to_string(sa.join("libraryfolders.vdf")) {
            for line in raw.lines() {
                let parts: Vec<&str> = line.split('"').collect();
                if parts.len() >= 4 && parts[1] == "path" {
                    add(PathBuf::from(parts[3]).join("steamapps"));
                }
            }
        }
    }
    out
}

/// appid → numele jocului, pentru jocurile instalate (appmanifest_<id>.acf).
fn steam_installed(steamapps: &[PathBuf]) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for sa in steamapps {
        let Ok(entries) = fs::read_dir(sa) else { continue };
        for e in entries.flatten() {
            let file = e.file_name().to_string_lossy().to_string();
            let Some(id) = file.strip_prefix("appmanifest_").and_then(|f| f.strip_suffix(".acf")) else { continue };
            let name = fs::read_to_string(e.path())
                .ok()
                .and_then(|raw| {
                    raw.lines().find_map(|l| {
                        let parts: Vec<&str> = l.split('"').collect();
                        (parts.len() >= 4 && parts[1] == "name").then(|| parts[3].to_string())
                    })
                })
                .unwrap_or_default();
            map.insert(id.to_string(), name);
        }
    }
    map
}

/// Doar appid-uri Steam reale: scurtăturile non-Steam au id-uri ≥ 2^31 și nu au appmanifest,
/// deci ar părea mereu „dezinstalate”.
fn is_steam_appid(name: &str) -> bool {
    !name.is_empty() && name != "0" && name.bytes().all(|b| b.is_ascii_digit()) && name.parse::<u64>().map_or(false, |n| n < 2_147_483_648)
}

/// Folderul jocului, mărimea lui și prefixul (pentru Steam: compatdata)
fn locate_game(
    g: &DiskGameRequest,
    legendary: &HashMap<String, (String, u64)>,
    sized: &mut dyn FnMut(&Path) -> u64,
) -> (Option<PathBuf>, u64, Option<PathBuf>) {
    let mut install_dir: Option<PathBuf> = None;
    let mut game_bytes = 0u64;
    let mut prefix: Option<PathBuf> = None;

    if let Some(app_id) = g.id.strip_prefix("steam_") {
        // Pentru Steam, wine_prefix conține de fapt folderul jocului
        if let Some(dir) = g.wine_prefix.as_deref().filter(|s| !s.is_empty()).map(expand) {
            if dir.is_dir() {
                game_bytes = steam_size(&dir, app_id).unwrap_or_else(|| sized(&dir));
                let compat = dir.parent().and_then(Path::parent).map(|sa| sa.join("compatdata").join(app_id));
                prefix = compat.filter(|c| c.is_dir());
                install_dir = Some(dir);
            }
        }
    } else {
        if let Some(app) = g.id.strip_prefix("epic_") {
            if let Some((path, size)) = legendary.get(app) {
                let p = PathBuf::from(path);
                if p.is_dir() {
                    game_bytes = if *size > 0 { *size } else { sized(&p) };
                    install_dir = Some(p);
                }
            }
        }
        prefix = g
            .wine_prefix
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(expand)
            .filter(|p| p.is_dir() && is_measurable_dir(p));
        if install_dir.is_none() {
            let dir = g
                .install_dir
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(|d| win_path_in_prefix(d, prefix.as_deref()).unwrap_or_else(|| expand(d)))
                .map(unreal_root);
            if let Some(dir) = dir {
                if dir.is_dir() && is_measurable_dir(&dir) {
                    game_bytes = sized(&dir);
                    install_dir = Some(dir);
                }
            }
        }
    }
    (install_dir, game_bytes, prefix)
}

/// Mărimea pe disc a unui singur joc instalat (`None` dacă folderul lui nu se găsește)
pub fn game_size(g: DiskGameRequest) -> Option<u64> {
    let legendary = if g.id.starts_with("epic_") { legendary_installs() } else { HashMap::new() };
    let mut sized = |p: &Path| dir_size(&canon(p));
    let (dir, bytes, _) = locate_game(&g, &legendary, &mut sized);
    dir.map(|_| bytes)
}

pub fn disk_report(games: Vec<DiskGameRequest>, prefix_base_custom: Option<String>) -> DiskReport {
    let legendary = legendary_installs();
    let mut size_cache: HashMap<PathBuf, u64> = HashMap::new();
    let mut sized = |p: &Path| -> u64 {
        let c = canon(p);
        *size_cache.entry(c.clone()).or_insert_with(|| dir_size(&c))
    };

    let mut used_prefixes: Vec<PathBuf> = Vec::new();
    let mut out_games = Vec::new();
    for g in &games {
        let (install_dir, game_bytes, prefix) = locate_game(g, &legendary, &mut sized);
        let prefix_total_bytes = match &prefix {
            Some(p) => {
                used_prefixes.push(canon(p));
                sized(p)
            }
            None => 0,
        };
        // Jocul instalat în prefix: e numărat la joc, nu și la prefix
        let game_in_prefix = match (&install_dir, &prefix) {
            (Some(d), Some(p)) => canon(d).starts_with(canon(p)),
            _ => false,
        };
        let prefix_bytes = if game_in_prefix {
            prefix_total_bytes.saturating_sub(game_bytes)
        } else {
            prefix_total_bytes
        };
        if install_dir.is_none() && prefix.is_none() {
            continue;
        }
        out_games.push(GameUsage {
            id: g.id.clone(),
            title: g.title.clone(),
            install_dir: install_dir.map(|p| p.to_string_lossy().to_string()),
            game_bytes,
            prefix: prefix.map(|p| p.to_string_lossy().to_string()),
            prefix_bytes,
            prefix_total_bytes,
            game_in_prefix,
        });
    }
    out_games.sort_by(|a, b| (b.game_bytes + b.prefix_bytes).cmp(&(a.game_bytes + a.prefix_bytes)));

    // Runneri
    let bases = runner_bases();
    let base_paths: Vec<PathBuf> = bases.iter().map(|(b, _)| b.clone()).collect();
    let used_runners: HashSet<PathBuf> = games
        .iter()
        .filter_map(|g| g.runner_path.as_deref())
        .filter_map(|r| runner_root(r, &base_paths))
        .collect();
    let steam_tools = steam_compat_tool_names();
    let mut runners = Vec::new();
    for (base, location) in &bases {
        let Ok(entries) = fs::read_dir(base) else { continue };
        for e in entries.flatten() {
            let p = e.path();
            if !p.is_dir() {
                continue;
            }
            let name = e.file_name().to_string_lossy().to_string();
            let in_use = used_runners.contains(&canon(&p)) || steam_tools.contains(&name);
            runners.push(CleanupItem {
                path: p.to_string_lossy().to_string(),
                bytes: sized(&p),
                name,
                in_use,
                location: location.to_string(),
            });
        }
    }
    runners.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));

    // Prefixuri create de NexusDeck
    let base = prefix_base(prefix_base_custom.as_deref());
    let mut prefixes = Vec::new();
    for p in prefix_candidates(&base) {
        let c = canon(&p);
        let in_use = used_prefixes.iter().any(|u| u.starts_with(&c) || c.starts_with(u));
        let rel = p.strip_prefix(&base).unwrap_or(&p).to_string_lossy().to_string();
        prefixes.push(CleanupItem {
            path: p.to_string_lossy().to_string(),
            bytes: sized(&p),
            name: rel,
            in_use,
            location: "prefix".to_string(),
        });
    }
    prefixes.sort_by(|a, b| b.bytes.cmp(&a.bytes));

    // Steam: shader cache și prefixele (compatdata) rămase după jocurile dezinstalate
    let steamapps = steamapps_dirs();
    let installed = steam_installed(&steamapps);
    let titles: HashMap<&str, &str> =
        games.iter().filter_map(|g| g.id.strip_prefix("steam_").map(|id| (id, g.title.as_str()))).collect();
    let steam_name = |id: &str| -> String {
        installed
            .get(id)
            .filter(|n| !n.is_empty())
            .map(String::as_str)
            .or_else(|| titles.get(id).copied().filter(|t| !t.is_empty()))
            .map(str::to_string)
            .unwrap_or_else(|| format!("App {}", id))
    };
    let mut shader_caches = Vec::new();
    let mut steam_compat = Vec::new();
    for sa in &steamapps {
        for (sub, out) in [("shadercache", &mut shader_caches), ("compatdata", &mut steam_compat)] {
            let Ok(entries) = fs::read_dir(sa.join(sub)) else { continue };
            for e in entries.flatten() {
                let id = e.file_name().to_string_lossy().to_string();
                let p = e.path();
                if !is_steam_appid(&id) || !p.is_dir() {
                    continue;
                }
                let is_installed = installed.contains_key(&id);
                if sub == "compatdata" && is_installed {
                    continue;
                }
                let bytes = dir_size(&p);
                if bytes == 0 {
                    continue;
                }
                out.push(CleanupItem {
                    path: p.to_string_lossy().to_string(),
                    name: steam_name(&id),
                    bytes,
                    in_use: false,
                    location: if is_installed { "installed" } else { "uninstalled" }.to_string(),
                });
            }
        }
    }
    shader_caches.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    steam_compat.sort_by(|a, b| b.bytes.cmp(&a.bytes));

    let total_bytes = size_cache.values().sum();
    DiskReport { games: out_games, runners, prefixes, shader_caches, steam_compat, total_bytes }
}

/// Jocurile Unreal Engine: executabilul e în <joc>/<proiect>/Binaries/Win64, iar folderul jocului
/// e cel de deasupra proiectului (lângă `Engine`).
fn unreal_root(dir: PathBuf) -> PathBuf {
    match dir.parent() {
        Some(parent) if parent.join("Engine").is_dir() && dir.file_name().map_or(false, |n| n != "Engine") => {
            parent.to_path_buf()
        }
        _ => dir,
    }
}

/// Nu parcurgem foldere uriașe primite greșit (home, ~/Games, rădăcina unui disc).
fn is_measurable_dir(p: &Path) -> bool {
    let c = canon(p);
    if c.components().count() <= 3 {
        return false;
    }
    if let Some(home) = dirs::home_dir() {
        let home = canon(&home);
        if home.starts_with(&c) || c == home.join("Games") || c == home.join("Games").join("GOG") {
            return false;
        }
    }
    true
}

/// Șterge un prefix orfan sau un runner. Acceptă doar folderele pe care le-ar lista raportul:
/// copii direcți ai folderelor de runneri, sau prefixuri din <bază>, <bază>/GOG, <bază>/Epic.
pub fn delete_item(path: &str, kind: &str, prefix_base_custom: Option<String>) -> Result<(), String> {
    let target = PathBuf::from(path);
    if target.components().any(|c| matches!(c, Component::ParentDir)) || !target.is_dir() {
        return Err("ERR_NOT_ALLOWED".into());
    }
    let parent = canon(target.parent().ok_or("ERR_NOT_ALLOWED")?);
    let allowed: Vec<PathBuf> = match kind {
        "runner" => runner_bases().into_iter().map(|(b, _)| canon(&b)).collect(),
        "shadercache" | "compatdata" => {
            let name = target.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if !is_steam_appid(&name) {
                return Err("ERR_NOT_ALLOWED".into());
            }
            let libs = steamapps_dirs();
            // Prefixul unui joc instalat nu se șterge de aici
            if kind == "compatdata" && steam_installed(&libs).contains_key(&name) {
                return Err("ERR_NOT_ALLOWED".into());
            }
            libs.iter().map(|sa| canon(&sa.join(kind))).collect()
        }
        "prefix" => {
            if !looks_like_prefix(&target) {
                return Err("ERR_NOT_ALLOWED".into());
            }
            let b = prefix_base(prefix_base_custom.as_deref());
            vec![canon(&b), canon(&b.join("GOG")), canon(&b.join("Epic"))]
        }
        _ => return Err("ERR_NOT_ALLOWED".into()),
    };
    // Calea reală (symlink-urile nu trebuie să ne scoată din folderul permis)
    let real = canon(&target);
    if !allowed.contains(&parent) || real.parent().map(canon).map_or(true, |p| !allowed.contains(&p)) {
        return Err("ERR_NOT_ALLOWED".into());
    }
    if real.components().count() <= 4 {
        return Err("ERR_NOT_ALLOWED".into());
    }
    fs::remove_dir_all(&real).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_paths_map_into_prefix() {
        let tmp = std::env::temp_dir().join(format!("nd_winpath_{}", std::process::id()));
        let game = tmp.join("pfx/drive_c/Program Files/Rockstar Games/Red Dead Redemption 2");
        fs::create_dir_all(&game).unwrap();
        let got = win_path_in_prefix(r"C:\Program Files\Rockstar Games\Red Dead Redemption 2", Some(&tmp));
        assert_eq!(got, Some(game));
        assert_eq!(win_path_in_prefix("/home/x/Games", Some(&tmp)), None);
        assert_eq!(win_path_in_prefix(r"D:\Games", Some(&tmp)), None);
        assert_eq!(win_path_in_prefix(r"C:\Games", None), None);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn only_real_steam_appids_are_listed() {
        assert!(is_steam_appid("620"));
        assert!(!is_steam_appid("0"));
        assert!(!is_steam_appid("3221225472")); // scurtătură non-Steam
        assert!(!is_steam_appid("620.bak"));
        assert!(!is_steam_appid(""));
    }

    #[test]
    fn delete_refuses_steam_folders_outside_the_libraries() {
        let tmp = std::env::temp_dir().join(format!("nd-dash-steam-{}", std::process::id()));
        let fake = tmp.join("steamapps").join("shadercache").join("620");
        fs::create_dir_all(&fake).unwrap();
        assert!(delete_item(&fake.to_string_lossy(), "shadercache", None).is_err());
        assert!(fake.is_dir());
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn pseudo_mounts_are_skipped() {
        assert!(is_pseudo_mount("/boot/efi", "vfat"));
        assert!(is_pseudo_mount("/run/user/1000/doc", "fuse.portal"));
        assert!(is_pseudo_mount("/tmp", "tmpfs"));
        if !cfg!(windows) {
            assert!(!is_pseudo_mount("/", "btrfs"));
            assert!(!is_pseudo_mount("/home", "btrfs"));
            assert!(!is_pseudo_mount("/run/media/user/Games", "ext4"));
        }
    }

    #[test]
    fn runner_root_finds_the_runner_folder() {
        let tmp = std::env::temp_dir().join(format!("nd-dash-{}", std::process::id()));
        let base = tmp.join("runners");
        let bin = base.join("GE-Proton9-20").join("files").join("bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join("wine"), b"").unwrap();
        let root = runner_root(&bin.join("wine").to_string_lossy(), &[base.clone()]).unwrap();
        assert_eq!(root, canon(&base.join("GE-Proton9-20")));
        assert!(runner_root("/usr/bin/wine", &[base]).is_none());
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn delete_refuses_paths_outside_the_prefix_base() {
        let tmp = std::env::temp_dir().join(format!("nd-dash-del-{}", std::process::id()));
        let base = tmp.join("Prefixes");
        let pfx = base.join("GOG").join("123");
        fs::create_dir_all(pfx.join("drive_c")).unwrap();
        let outside = tmp.join("Other").join("pfx");
        fs::create_dir_all(outside.join("drive_c")).unwrap();
        let b = Some(base.to_string_lossy().to_string());
        assert!(delete_item(&outside.to_string_lossy(), "prefix", b.clone()).is_err());
        assert!(delete_item(&base.join("GOG").join("..").join("GOG").join("123").to_string_lossy(), "prefix", b.clone()).is_err());
        assert!(delete_item(&pfx.to_string_lossy(), "runner", b.clone()).is_err());
        delete_item(&pfx.to_string_lossy(), "prefix", b).unwrap();
        assert!(!pfx.exists());
        let _ = fs::remove_dir_all(&tmp);
    }
}
