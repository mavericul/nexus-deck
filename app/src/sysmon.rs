// Monitorul de sistem (CPU, RAM, spațiul liber), același pe Linux și Windows, prin sysinfo.
// Îl folosesc bara de sus a vederii desktop și bara de jos din Big Picture.

use std::cell::RefCell;
use std::time::Instant;

pub struct Snapshot {
    /// Procent 0..100; None până la a doua citire (CPU-ul se măsoară între două citiri)
    pub cpu: Option<f32>,
    pub ram_used: u64,
    pub ram_total: u64,
    /// Discul folderului de jocuri: (liber, total)
    pub disk: Option<(u64, u64)>,
}

struct Mon {
    sys: sysinfo::System,
    primed: bool,
    disks: sysinfo::Disks,
    disk_at: Option<Instant>,
    disk: Option<(u64, u64)>,
}

thread_local! {
    static MON: RefCell<Option<Mon>> = const { RefCell::new(None) };
}

/// Discul pe care se află `dir` (sau primul părinte care există): (liber, total)
fn disk_for(disks: &sysinfo::Disks, dir: &std::path::Path) -> Option<(u64, u64)> {
    let mut p = dir.to_path_buf();
    while !p.exists() {
        if !p.pop() {
            break;
        }
    }
    let canon = std::fs::canonicalize(&p).unwrap_or(p);
    disks
        .list()
        .iter()
        .filter(|d| canon.starts_with(d.mount_point()) && d.total_space() > 0)
        .max_by_key(|d| d.mount_point().as_os_str().len())
        .map(|d| (d.available_space(), d.total_space()))
}

/// O citire nouă; `games_dir` e folderul de jocuri din Launcher Config (altfel ~/Games)
pub fn sample(games_dir: Option<&str>) -> Snapshot {
    MON.with(|m| {
        let mut m = m.borrow_mut();
        let m = m.get_or_insert_with(|| Mon {
            sys: sysinfo::System::new(),
            primed: false,
            disks: sysinfo::Disks::new_with_refreshed_list(),
            disk_at: None,
            disk: None,
        });
        m.sys.refresh_cpu_usage();
        m.sys.refresh_memory();
        let cpu = if m.primed { Some(m.sys.global_cpu_usage().clamp(0.0, 100.0)) } else { None };
        m.primed = true;
        // Spațiul liber se schimbă încet: o dată la 15 s (lista discurilor, la 2 minute)
        let now = Instant::now();
        let stale = m.disk_at.map_or(true, |t| now.duration_since(t).as_secs() >= 15);
        if stale {
            if m.disk_at.is_some_and(|t| now.duration_since(t).as_secs() >= 120) {
                m.disks.refresh_list();
            } else {
                m.disks.refresh();
            }
            let dir = match games_dir.map(str::trim).filter(|d| !d.is_empty()) {
                Some(d) => std::path::PathBuf::from(nexusdeck_core::launch::resolve_tilde(d)),
                None => dirs::home_dir().unwrap_or_default().join("Games"),
            };
            m.disk = disk_for(&m.disks, &dir);
            m.disk_at = Some(now);
        }
        let total = m.sys.total_memory();
        Snapshot { cpu, ram_used: total.saturating_sub(m.sys.available_memory()), ram_total: total, disk: m.disk }
    })
}

/// GB cu o zecimală
pub fn gb(bytes: u64) -> f64 {
    (bytes as f64 / 1024.0 / 1024.0 / 1024.0 * 10.0).round() / 10.0
}

/// Spațiul liber, scurt: „412 GB” sau „1.8 TB”
pub fn short_size(bytes: u64) -> String {
    let g = bytes as f64 / 1024.0 / 1024.0 / 1024.0;
    if g >= 1000.0 {
        format!("{:.1} TB", g / 1024.0)
    } else if g >= 10.0 {
        format!("{} GB", g.round() as u64)
    } else {
        format!("{g:.1} GB")
    }
}

/// Discurile reale (fără /boot, /snap, sisteme de fișiere virtuale, sub 1 GB): (montare, liber, total)
pub fn disks() -> Vec<(String, u64, u64)> {
    let list = sysinfo::Disks::new_with_refreshed_list();
    let mut out: Vec<(String, String, u64, u64)> = Vec::new();
    for d in list.list() {
        let mount = d.mount_point().to_string_lossy().to_string();
        let fs = d.file_system().to_string_lossy().to_lowercase();
        let skip_mount = ["/boot", "/snap", "/run", "/var/lib", "/tmp", "/proc", "/sys", "/dev"].iter().any(|p| mount.starts_with(p));
        let skip_fs = ["squashfs", "overlay", "tmpfs", "devtmpfs", "efivarfs", "ramfs", "fuse.portal"].iter().any(|f| fs == *f);
        if d.total_space() < 1 << 30 || skip_mount || skip_fs {
            continue;
        }
        let name = d.name().to_string_lossy().to_string();
        // același dispozitiv montat de mai multe ori (subvolume btrfs): montarea cea mai scurtă
        match out.iter_mut().find(|x| !name.is_empty() && x.1 == name) {
            Some(x) if mount.len() < x.0.len() => x.0 = mount,
            Some(_) => {}
            None => out.push((mount, name, d.available_space(), d.total_space())),
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out.into_iter().take(4).map(|(m, _, f, t)| (m, f, t)).collect()
}
