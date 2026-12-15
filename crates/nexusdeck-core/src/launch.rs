//! Lansarea jocurilor (nativ, Wine / Proton, Steam, Epic, GOG, emulatoare), urmărirea procesului
//! și oprirea lui. Schimbările de stare ajung la interfață prin `Events`.
use crate::events::Events;
use crate::epic::{heroic_legendary_config_for, sync_session_to_legendary};
#[cfg(not(target_os = "windows"))]
use crate::epic::{heroic_game_settings, umu_id_for_epic};
#[cfg(not(target_os = "windows"))]
use crate::library::{games_file_path as get_games_file_path, Game};
#[cfg(not(target_os = "windows"))]
use crate::runners::collect_available_runners;
use crate::{emulation, epic_cloud, gog_cloud, launch_log};
#[cfg(target_os = "linux")]
use crate::exit_combo;
#[cfg(target_os = "windows")]
use crate::exit_combo_windows;
use serde::Serialize;
use std::collections::HashMap;
#[cfg_attr(target_os = "windows", allow(unused_imports))]
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

#[derive(Clone, serde::Serialize)]
pub struct GameStatusPayload {
    pub game_id: String,
    pub status: String, // "starting", "playing", "stopped"
    pub playtime_seconds: u64,
}

#[derive(Clone, serde::Serialize)]
pub struct GameLaunchFailedPayload {
    pub game_id: String,
    pub message: String,
}

// Pentru fiecare joc lansat: momentul de start al sesiunii de joc + un număr de generație.
// Generația distinge două lansări succesive ale aceluiași joc: monitorul unei lansări vechi
// nu mai poate șterge intrarea sau emite „stopped” pentru lansarea nouă.
static LAUNCH_META: OnceLock<Mutex<HashMap<String, (Instant, u64)>>> = OnceLock::new();
static LAUNCH_COUNTER: AtomicU64 = AtomicU64::new(0);

// Un proces care pică în intervalul ăsta cu cod != 0 este considerat lansare eșuată
pub const QUICK_EXIT_WINDOW: std::time::Duration = std::time::Duration::from_secs(15);
// Cât așteptăm ca Steam/Lutris/etc. să pornească efectiv jocul după xdg-open
pub const URI_DETECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(300);
// Câți octeți din finalul stderr păstrăm pentru mesajul de eroare
pub const STDERR_TAIL_BYTES: usize = 8192;

pub fn launch_meta() -> &'static Mutex<HashMap<String, (Instant, u64)>> {
    LAUNCH_META.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn resolve_tilde(path_str: &str) -> String {
    if path_str.starts_with('~') {
        if let Ok(home) = std::env::var("HOME") {
            return path_str.replacen('~', &home, 1);
        }
    }
    path_str.to_string()
}

pub fn command_exists(bin: &str) -> bool {
    if bin.contains('/') || bin.contains('\\') {
        return Path::new(bin).exists();
    }
    // split_paths folosește separatorul corect (`:` pe Linux, `;` pe Windows). Pe Windows programele
    // au extensie (.exe/.cmd/.bat): înainte `legendary` nu era găsit niciodată, deci jocurile Epic
    // nu porneau deloc pe Windows.
    let exts: &[&str] = if cfg!(target_os = "windows") { &["", ".exe", ".cmd", ".bat"] } else { &[""] };
    std::env::var_os("PATH")
        .map(|paths| {
            std::env::split_paths(&paths).any(|dir| {
                exts.iter().any(|ext| dir.join(format!("{}{}", bin, ext)).is_file())
            })
        })
        .unwrap_or(false)
}

#[cfg(target_os = "linux")]
pub fn starts_with_ci(haystack: &[u8], prefix: &[u8]) -> bool {
    haystack.len() >= prefix.len() && haystack[..prefix.len()].eq_ignore_ascii_case(prefix)
}

// `appid=730` nu trebuie să se potrivească cu `appid=7300`: după needle nu poate urma o cifră.
#[cfg(target_os = "linux")]
pub fn contains_with_digit_boundary(haystack: &str, needle: &str) -> bool {
    let mut from = 0;
    while let Some(rel) = haystack[from..].find(needle) {
        let at = from + rel;
        let end = at + needle.len();
        match haystack[end..].chars().next() {
            Some(c) if c.is_ascii_digit() => {}
            _ => return true,
        }
        // needle începe cu un caracter ASCII, deci at + 1 e mereu la limită de caracter
        from = at + 1;
    }
    false
}

#[cfg(target_os = "linux")]
pub fn find_matching_game_pids(exe_path: &str, wine_prefix: &str) -> Vec<u32> {
    let mut matched_pids = Vec::new();
    let self_pid = std::process::id();

    let steam_app_id = exe_path
    .strip_prefix("steam://rungameid/")
    .or_else(|| exe_path.strip_prefix("steam://run/"))
    .map(|s| s.trim_matches('/').to_string());

    // Pregătite o singură dată (înainte, se alocau în interiorul buclei, pentru
    // fiecare variabilă de mediu a fiecărui proces din sistem)
    let steam_env_app = steam_app_id.as_ref().map(|id| format!("SteamAppId={}", id).into_bytes());
    let steam_env_game = steam_app_id.as_ref().map(|id| format!("SteamGameId={}", id).into_bytes());
    let steam_cmd = steam_app_id.as_ref().map(|id| format!("appid={}", id));

    let lutris_slug = exe_path
    .strip_prefix("lutris:rungame/")
    .or_else(|| exe_path.strip_prefix("lutris:rungameid/"))
    .map(|s| s.trim_matches('/').to_lowercase());

    let prefix_norm = wine_prefix.trim_end_matches('/').to_lowercase();
    let prefix_active = !prefix_norm.is_empty() && prefix_norm.len() > 4;

    // environ se citește doar dacă vreo verificare chiar are nevoie de el
    let need_environ = steam_app_id.is_some() || prefix_active;

    let Ok(entries) = fs::read_dir("/proc") else {
        return matched_pids;
    };

    for entry in entries.flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        if pid == self_pid {
            continue;
        }

        let proc_dir = entry.path();

        let cmdline = fs::read(proc_dir.join("cmdline"))
        .map(|bytes| {
            bytes
            .split(|&b| b == 0)
            .filter(|s| !s.is_empty())
            .map(|s| String::from_utf8_lossy(s).to_lowercase())
            .collect::<Vec<_>>()
            .join(" ")
        })
        .unwrap_or_default();

        if cmdline.is_empty()
            || cmdline.contains("xdg-open")
            || cmdline.contains("steamwebhelper")
            {
                continue;
            }

            // Octeți bruți, fără a construi un Vec<String> pentru tot mediul procesului
            let environ: Vec<u8> = if need_environ {
                fs::read(proc_dir.join("environ")).unwrap_or_default()
            } else {
                Vec::new()
            };

            if let (Some(env_app), Some(env_game), Some(cmd_needle)) =
                (&steam_env_app, &steam_env_game, &steam_cmd)
            {
                let env_match = environ
                    .split(|&b| b == 0)
                    .any(|var| var == env_app.as_slice() || var == env_game.as_slice());

                if env_match || contains_with_digit_boundary(&cmdline, cmd_needle.as_str()) {
                    matched_pids.push(pid);
                    continue;
                }
            }

            if prefix_active {
                // exe/cwd sunt folosite doar aici, deci nu le mai citim când nu avem prefix
                let exe_link = fs::read_link(proc_dir.join("exe"))
                .map(|p| p.to_string_lossy().to_lowercase())
                .unwrap_or_default();

                let cwd_link = fs::read_link(proc_dir.join("cwd"))
                .map(|p| p.to_string_lossy().to_lowercase())
                .unwrap_or_default();

                let env_prefix_match = environ.split(|&b| b == 0).any(|var| {
                    (starts_with_ci(var, b"wineprefix=")
                        || starts_with_ci(var, b"steam_compat_data_path="))
                    && String::from_utf8_lossy(var).to_lowercase().contains(&prefix_norm)
                });

                if env_prefix_match
                    || exe_link.starts_with(&prefix_norm)
                    || cwd_link.starts_with(&prefix_norm)
                    || cmdline.contains(&prefix_norm)
                    {
                        matched_pids.push(pid);
                        continue;
                    }
            }

            if let Some(ref slug) = lutris_slug {
                if !slug.is_empty() && cmdline.contains(slug) && !cmdline.ends_with("lutris") {
                    matched_pids.push(pid);
                }
            }
    }

    matched_pids
}

// Verificare ieftină (un singur fișier mic): procesul există și nu e zombie.
// Un zombie are cmdline gol, deci îl tratăm ca terminat, exact ca scanarea completă.
#[cfg(target_os = "linux")]
pub fn pid_is_alive(pid: u32) -> bool {
    fs::read(format!("/proc/{}/cmdline", pid))
    .map(|bytes| !bytes.is_empty())
    .unwrap_or(false)
}

#[cfg(not(target_os = "linux"))]
pub fn pid_is_alive(_pid: u32) -> bool {
    false
}

#[cfg(not(target_os = "linux"))]
pub fn find_matching_game_pids(_exe_path: &str, _wine_prefix: &str) -> Vec<u32> {
    Vec::new()
}

// ppid -> copii, dintr-o singură trecere prin /proc
#[cfg(target_os = "linux")]
pub fn build_children_map() -> HashMap<u32, Vec<u32>> {
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    let Ok(entries) = fs::read_dir("/proc") else {
        return children;
    };
    for entry in entries.flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        let Ok(bytes) = fs::read(entry.path().join("stat")) else {
            continue;
        };
        let stat = String::from_utf8_lossy(&bytes);
        // Formatul: `pid (comm) stare ppid ...`; comm poate conține spații și paranteze,
        // deci pornim de la ULTIMA paranteză închisă.
        let Some(idx) = stat.rfind(')') else {
            continue;
        };
        let mut fields = stat[idx + 1..].split_whitespace();
        let _state = fields.next();
        if let Some(ppid) = fields.next().and_then(|s| s.parse::<u32>().ok()) {
            children.entry(ppid).or_default().push(pid);
        }
    }
    children
}

#[cfg(target_os = "linux")]
pub fn descendants_of(children: &HashMap<u32, Vec<u32>>, root: u32) -> Vec<u32> {
    let mut result: Vec<u32> = Vec::new();
    let mut stack = vec![root];
    while let Some(parent) = stack.pop() {
        if let Some(kids) = children.get(&parent) {
            for &kid in kids {
                if kid != root && !result.contains(&kid) {
                    result.push(kid);
                    stack.push(kid);
                }
            }
        }
    }
    result
}

#[cfg(all(not(target_os = "linux"), not(target_os = "windows")))]
pub fn build_children_map() -> HashMap<u32, Vec<u32>> {
    HashMap::new()
}

#[cfg(all(not(target_os = "linux"), not(target_os = "windows")))]
pub fn descendants_of(_children: &HashMap<u32, Vec<u32>>, _root: u32) -> Vec<u32> {
    Vec::new()
}

// -----------------------------------------------------------------------------
// GAMESCOPE
// -----------------------------------------------------------------------------

/// Argumentele gamescope din setările jocului (aceleași opțiuni ca în Lutris), sau None dacă e oprit.
pub fn gamescope_args(cfg: &serde_json::Value) -> Option<Vec<String>> {
    if !cfg["enabled"].as_bool().unwrap_or(false) {
        return None;
    }
    let mut args: Vec<String> = Vec::new();

    // „Game Resolution” = rezoluția internă a jocului (-w/-h), ca în Lutris
    if let Some(res) = cfg["resolution"].as_str() {
        let lower = res.trim().to_lowercase();
        if let Some((w, h)) = lower.split_once('x') {
            let (w, h) = (w.trim(), h.trim());
            if let (Ok(w), Ok(h)) = (w.parse::<u32>(), h.parse::<u32>()) {
                if (320..=16384).contains(&w) && (200..=16384).contains(&h) {
                    args.extend(["-w".into(), w.to_string(), "-h".into(), h.to_string()]);
                }
            }
        }
    }

    match cfg["window_mode"].as_str().unwrap_or("fullscreen") {
        "borderless" => args.push("-b".into()),
        "windowed" => {}
        _ => args.push("-f".into()),
    }

    if let Some(fps) = cfg["fps_limit"].as_u64().filter(|f| (1..=1000).contains(f)) {
        args.extend(["-r".into(), fps.to_string()]);
    }

    if cfg["hdr"].as_bool().unwrap_or(false) {
        args.push("--hdr-enabled".into());
    }
    Some(args)
}

/// Pune comanda jocului „în interiorul” lui gamescope: `gamescope <opțiuni> -- <program> <argumente>`,
/// păstrând variabilele de mediu și folderul de lucru.
pub fn wrap_with_gamescope(cmd: Command, gs_args: Vec<String>, hdr: bool) -> Command {
    let mut wrapped = Command::new("gamescope");
    wrapped.args(&gs_args).arg("--").arg(cmd.get_program()).args(cmd.get_args());
    for (key, value) in cmd.get_envs() {
        match value {
            Some(v) => {
                wrapped.env(key, v);
            }
            None => {
                wrapped.env_remove(key);
            }
        }
    }
    if let Some(dir) = cmd.get_current_dir() {
        wrapped.current_dir(dir);
    }
    if hdr {
        // DXVK / vkd3d-proton expun HDR jocului doar cu aceste variabile
        wrapped.env("DXVK_HDR", "1");
        wrapped.env("ENABLE_HDR_WSI", "1");
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // gamescope rămâne procesul urmărit; oprirea lui oprește și jocul
        wrapped.process_group(0);
    }
    wrapped
}

// Prefixul efectiv al unui joc Epic: cel setat de utilizator sau cel implicit.
// Folosit și la lansare, și la oprire, ca să vorbească despre același director.
#[cfg(not(target_os = "windows"))]
pub fn epic_effective_prefix(game_id: &str, raw_prefix: &str) -> String {
    let raw = raw_prefix.trim();
    if !raw.is_empty() {
        resolve_tilde(raw)
    } else {
        format!(
            "{}/Games/Prefixes/Epic/{}",
            std::env::var("HOME").unwrap_or_default(),
            game_id.trim_start_matches("epic_")
        )
    }
}

// Împarte argumentele de lansare ca un shell simplu: spațiile separă, ghilimelele simple/duble
// grupează. Backslash scapă DOAR ghilimelele (`\"` și `\'`); în rest rămâne literal, ca
// să nu strice căi Windows de tip `C:\Games\x` date jocurilor rulate sub Wine.
pub fn split_launch_args(input: &str) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut has_token = false;
    let mut chars = input.chars().peekable();

    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.peek().copied() {
                Some(n) if n == '"' || n == '\'' => {
                    cur.push(n);
                    chars.next();
                    has_token = true;
                }
                _ => {
                    cur.push('\\');
                    has_token = true;
                }
            },
            '\'' if !in_double => {
                in_single = !in_single;
                has_token = true;
            }
            '"' if !in_single => {
                in_double = !in_double;
                has_token = true;
            }
            c if c.is_whitespace() && !in_single && !in_double => {
                if has_token {
                    args.push(std::mem::take(&mut cur));
                    has_token = false;
                }
            }
            c => {
                cur.push(c);
                has_token = true;
            }
        }
    }
    if has_token {
        args.push(cur);
    }
    args
}

// -----------------------------------------------------------------------------
// DXVK / VKD3D-PROTON PENTRU JOCURILE LANSATE PRIN WINE (ca în Lutris)
// -----------------------------------------------------------------------------

#[cfg(not(target_os = "windows"))]
pub const DXVK_DLLS: &[&str] = &["d3d9", "d3d10core", "d3d11", "dxgi"];
#[cfg(not(target_os = "windows"))]
pub const VKD3D_DLLS: &[&str] = &["d3d12", "d3d12core"];
#[cfg(not(target_os = "windows"))]
/// vkd3d-proton își face swapchain-ul doar prin dxgi.dll din DXVK (ca în Proton/Lutris).
/// Cu dxgi-ul încorporat în Wine, crearea swapchain-ului D3D12 pică (E_FAIL, ecran alb).
pub const VKD3D_DXGI_DLLS: &[&str] = &["dxgi"];

#[cfg(not(target_os = "windows"))]
/// Ce straturi de traducere grafică vrea jocul, din variabilele lui de mediu
/// (DXVK: bifa „Enable DXVK”; VKD3D: activ implicit, oprit cu NEXUS_DISABLE_VKD3D=1).
pub fn graphics_layers_wanted(env_vars: &Option<HashMap<String, String>>) -> (bool, bool) {
    let get = |k: &str| env_vars.as_ref().and_then(|e| e.get(k)).map(|v| v.trim().to_string());
    let dxvk = get("DXVK_ENABLE").as_deref() == Some("true") || get("DXVK_ENABLED").as_deref() == Some("1");
    let vkd3d = get("NEXUS_DISABLE_VKD3D").as_deref() != Some("1");
    (dxvk, vkd3d)
}

#[cfg(not(target_os = "windows"))]
/// WINEDLLOVERRIDES final: DLL-urile DXVK/VKD3D pe „native, apoi builtin”, plus ce a scris
/// utilizatorul. Un DLL pe care utilizatorul l-a setat explicit nu mai apare și la noi
/// (fără intrări duplicate, a căror prioritate în Wine nu e garantată).
pub fn build_dll_overrides(user: Option<&str>, dxvk: bool, vkd3d: bool) -> Option<String> {
    let user = user.map(str::trim).filter(|u| !u.is_empty());
    let user_dlls: std::collections::HashSet<String> = user
        .map(|u| {
            u.split(';')
                .filter_map(|entry| entry.split('=').next())
                .flat_map(|names| names.split(','))
                .map(|n| n.trim().to_lowercase())
                .filter(|n| !n.is_empty())
                .collect()
        })
        .unwrap_or_default();

    let mut ours: Vec<&str> = Vec::new();
    if dxvk {
        ours.extend(DXVK_DLLS);
    }
    if vkd3d {
        ours.extend(VKD3D_DLLS);
        for d in VKD3D_DXGI_DLLS {
            if !ours.contains(d) {
                ours.push(d);
            }
        }
    }
    ours.retain(|d| !user_dlls.contains(*d));

    let mut parts: Vec<String> = Vec::new();
    if !ours.is_empty() {
        parts.push(format!("{}=n,b", ours.join(",")));
    }
    if let Some(u) = user {
        parts.push(u.to_string());
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(";"))
    }
}

#[cfg(not(target_os = "windows"))]
/// true dacă fișierul e unul din DLL-urile „substitut” pe care Wine le pune în system32
/// pentru propriile implementări (nu un DLL real, ca vkd3d-proton sau DXVK).
pub fn is_wine_placeholder_dll(path: &Path) -> bool {
    use std::io::Read;
    let Ok(mut f) = fs::File::open(path) else {
        return false;
    };
    let mut head = [0u8; 512];
    let n = f.read(&mut head).unwrap_or(0);
    let head = &head[..n];
    let has = |needle: &[u8]| head.windows(needle.len()).any(|w| w == needle);
    has(b"Wine builtin DLL") || has(b"Wine placeholder DLL")
}

#[cfg(not(target_os = "windows"))]
/// Folderele cu DLL-urile unui strat (subdir = "vkd3d-proton" / "dxvk"), pe 64 și 32 de biți:
/// întâi din runner (GE-Proton le include), apoi din runtime-ul Lutris.
pub fn find_layer_dirs(runner_path: &str, subdir: &str, lutris_name: &str) -> Option<(PathBuf, Option<PathBuf>)> {
    let mut candidates: Vec<(PathBuf, PathBuf)> = Vec::new();
    // .../GE-Proton9-20/files/bin/wine -> .../files ; .../lutris/runners/wine/<ver>/bin/wine -> .../<ver>
    if let Some(root) = Path::new(runner_path).parent().and_then(|p| p.parent()) {
        candidates.push((
            root.join("lib/wine").join(subdir).join("x86_64-windows"),
            root.join("lib/wine").join(subdir).join("i386-windows"),
        ));
        candidates.push((root.join("lib64/wine").join(subdir), root.join("lib/wine").join(subdir)));
    }
    if let Some(home) = dirs::home_dir() {
        let rt = home.join(".local/share/lutris/runtime").join(lutris_name);
        if let Ok(entries) = fs::read_dir(&rt) {
            let mut versions: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
            versions.sort();
            if let Some(latest) = versions.pop() {
                candidates.push((latest.join("x64"), latest.join("x32")));
            }
        }
    }
    candidates.into_iter().find(|(x64, _)| x64.is_dir()).map(|(x64, x32)| {
        let x32 = if x32.is_dir() { Some(x32) } else { None };
        (x64, x32)
    })
}

#[cfg(not(target_os = "windows"))]
/// Bibliotecile vkd3d ale lui Wine (`libvkd3d-1.dll`, `libvkd3d-shader-1.dll`), cerute de wined3d, deci de
/// d3d9/d3d10/d3d11 fără DXVK. Proton le ține în `files/lib/vkd3d/<arch>-windows` și scriptul `proton` le
/// copiază în prefix; NexusDeck rulează direct Wine-ul din Proton, deci le copiem noi. Fără ele, jocurile
/// DirectX cu DXVK oprit picau cu c0000135 („d3d9.dll not found”).
pub const WINE_VKD3D_DLLS: &[&str] = &["libvkd3d-1", "libvkd3d-shader-1", "libvkd3d-utils-1"];

#[cfg(not(target_os = "windows"))]
pub fn ensure_wine_vkd3d_libs(runner_path: &str, prefix: &Path) {
    let Some(files) = Path::new(runner_path).parent().and_then(|p| p.parent()) else { return };
    let x64 = files.join("lib/vkd3d/x86_64-windows");
    if !x64.is_dir() {
        return;
    }
    let x32 = files.join("lib/vkd3d/i386-windows");
    install_layer_into_prefix(prefix, WINE_VKD3D_DLLS, &x64, x32.is_dir().then_some(x32.as_path()));
}

#[cfg(not(target_os = "windows"))]
/// Copiază DLL-urile stratului în prefix doar unde lipsesc sau unde e substitutul lui Wine.
/// Un DLL real existent (pus de Lutris, de winetricks sau de utilizator) nu se atinge.
pub fn install_layer_into_prefix(prefix: &Path, dlls: &[&str], x64_src: &Path, x32_src: Option<&Path>) {
    let windows = prefix.join("drive_c/windows");
    if !windows.is_dir() {
        return; // prefix neinițializat încă: Wine îl creează la prima rulare, copiem data viitoare
    }
    let syswow64 = windows.join("syswow64");
    let is_64bit_prefix = syswow64.is_dir();
    let targets: Vec<(PathBuf, Option<&Path>)> = if is_64bit_prefix {
        vec![(windows.join("system32"), Some(x64_src)), (syswow64, x32_src)]
    } else {
        vec![(windows.join("system32"), x32_src)]
    };

    for (dest_dir, src_dir) in targets {
        let Some(src_dir) = src_dir else { continue };
        for dll in dlls {
            let src = src_dir.join(format!("{}.dll", dll));
            if !src.is_file() {
                continue;
            }
            let dest = dest_dir.join(format!("{}.dll", dll));
            if dest.exists() && !is_wine_placeholder_dll(&dest) {
                continue;
            }
            let tmp = dest_dir.join(format!(".{}.dll.nexusdeck-tmp", dll));
            if fs::copy(&src, &tmp).is_ok() && fs::rename(&tmp, &dest).is_err() {
                let _ = fs::remove_file(&tmp);
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
/// Pentru log: DLL-ul din system32 al prefixului e lipsă, substitutul Wine sau un DLL real.
pub fn describe_prefix_dll(prefix: &Path, dll: &str) -> &'static str {
    let path = prefix.join("drive_c/windows/system32").join(format!("{}.dll", dll));
    if !path.exists() {
        "lipsă"
    } else if is_wine_placeholder_dll(&path) {
        "substitut Wine (builtin)"
    } else {
        "nativ (vkd3d-proton/DXVK)"
    }
}

#[cfg(not(target_os = "windows"))]
pub fn ensure_graphics_layers(runner_path: &str, prefix: &Path, dxvk: bool, vkd3d: bool) {
    if vkd3d {
        if let Some((x64, x32)) = find_layer_dirs(runner_path, "vkd3d-proton", "vkd3d") {
            install_layer_into_prefix(prefix, VKD3D_DLLS, &x64, x32.as_deref());
        }
    }
    if dxvk || vkd3d {
        if let Some((x64, x32)) = find_layer_dirs(runner_path, "dxvk", "dxvk") {
            let dlls: &[&str] = if dxvk { DXVK_DLLS } else { VKD3D_DXGI_DLLS };
            install_layer_into_prefix(prefix, dlls, &x64, x32.as_deref());
        }
    }
}

#[cfg(unix)]
pub fn describe_exit(status: &std::process::ExitStatus) -> String {
    use std::os::unix::process::ExitStatusExt;
    if let Some(code) = status.code() {
        format!("cod de ieșire {}", code)
    } else if let Some(sig) = status.signal() {
        format!("oprit de semnalul {}", sig)
    } else {
        "terminat anormal".to_string()
    }
}

#[cfg(not(unix))]
pub fn describe_exit(status: &std::process::ExitStatus) -> String {
    match status.code() {
        Some(code) => format!("cod de ieșire {}", code),
        None => "terminat anormal".to_string(),
    }
}

// Ultimele rânduri utile din stderr (fără zgomotul `fixme:` al lui Wine)
pub fn stderr_tail_text(tail: &Arc<Mutex<Vec<u8>>>) -> String {
    let bytes = tail.lock().map(|t| t.clone()).unwrap_or_default();
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && !l.starts_with("fixme:") && !l.contains(":fixme:"))
        .collect();
    let start = lines.len().saturating_sub(6);
    lines[start..].join("\n")
}

// Lansarea mai este cea curentă pentru acest joc? (false după oprire manuală sau relansare)
pub fn launch_is_current(game_id: &str, generation: u64) -> bool {
    launch_meta()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(game_id)
        .map(|&(_, g)| g == generation)
        .unwrap_or(false)
}

// Acțiuni de rulat la închiderea unui joc (ex. urcarea salvărilor Epic în cloud), după ID-ul jocului
pub type SessionEndHook = Box<dyn FnOnce() + Send>;
pub fn session_end_hooks() -> &'static Mutex<HashMap<String, Vec<SessionEndHook>>> {
    static HOOKS: OnceLock<Mutex<HashMap<String, Vec<SessionEndHook>>>> = OnceLock::new();
    HOOKS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn add_session_end_hook(game_id: &str, hook: SessionEndHook) {
    session_end_hooks()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(game_id.to_string())
        .or_default()
        .push(hook);
}

pub fn run_session_end_hook(game_id: &str) {
    let hooks = session_end_hooks().lock().unwrap_or_else(|e| e.into_inner()).remove(game_id);
    for hook in hooks.unwrap_or_default() {
        std::thread::spawn(hook);
    }
}

/// Comenzile utilizatorului înainte de lansare / după închidere (prin `sh -c` sau `cmd /C`), cu
/// informații despre joc în variabile de mediu. Întoarce (reușită, ieșire).
pub fn run_user_hook_command(command: &str, env: &[(String, String)], timeout: std::time::Duration) -> (bool, String) {
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = Command::new("cmd");
        c.args(["/C", command]);
        c
    };
    #[cfg(not(target_os = "windows"))]
    let mut cmd = {
        use std::os::unix::process::CommandExt;
        let mut c = Command::new("sh");
        c.args(["-c", command]);
        // Grup de procese propriu: la depășirea timpului se opresc și programele pornite de comandă
        c.process_group(0);
        c
    };
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return (false, format!("nu a putut porni: {}", e)),
    };
    let (mut out, mut err) = (child.stdout.take(), child.stderr.take());
    let readers = std::thread::spawn(move || {
        use std::io::Read;
        let mut text = String::new();
        if let Some(o) = out.as_mut() {
            let _ = o.read_to_string(&mut text);
        }
        if let Some(e) = err.as_mut() {
            let _ = e.read_to_string(&mut text);
        }
        text
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) if start.elapsed() > timeout => {
                #[cfg(not(target_os = "windows"))]
                {
                    extern "C" {
                        fn kill(pid: i32, sig: i32) -> i32;
                    }
                    // pid negativ = tot grupul de procese (SIGKILL = 9)
                    unsafe {
                        kill(-(child.id() as i32), 9);
                    }
                }
                #[cfg(target_os = "windows")]
                let _ = Command::new("taskkill").args(["/F", "/T", "/PID", &child.id().to_string()]).output();
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(100)),
            Err(_) => break None,
        }
    };
    let mut text = readers.join().unwrap_or_default();
    match status {
        Some(st) if st.success() => (true, text),
        Some(st) => {
            text.push_str(&format!("\n(comanda s-a încheiat cu {})", describe_exit(&st)));
            (false, text)
        }
        None => {
            text.push_str(&format!("\n(comanda a fost oprită după {} s)", timeout.as_secs()));
            (false, text)
        }
    }
}

#[derive(Clone, Serialize)]
pub struct EpicCloudSyncPayload {
    pub game_id: String,
    /// "download" (înainte de lansare) sau "upload" (după închidere)
    pub direction: &'static str,
    pub outcome: epic_cloud::SyncOutcome,
}

// Încheie sesiunea doar dacă lansarea e încă cea curentă. Returnează true dacă a încheiat-o.
pub fn finish_launch(
    app: &Events,
    running: &Arc<Mutex<HashMap<String, u32>>>,
    game_id: &str,
    generation: u64,
    elapsed: u64,
) -> bool {
    let mut meta = launch_meta().lock().unwrap_or_else(|e| e.into_inner());
    let is_mine = meta.get(game_id).map(|&(_, g)| g == generation).unwrap_or(false);
    if !is_mine {
        return false;
    }
    meta.remove(game_id);
    running.lock().unwrap_or_else(|e| e.into_inner()).remove(game_id);
    drop(meta);
    run_session_end_hook(game_id);

    let _ = app.emit(
        "game-status-changed",
        GameStatusPayload {
            game_id: game_id.to_string(),
            status: "stopped".to_string(),
            playtime_seconds: elapsed,
        },
    );
    true
}

// Actualizează PID-ul urmărit doar dacă lansarea e încă cea curentă (altfel un kill manual
// ar fi „anulat” de monitorul care reinserează PID-ul).
pub fn update_tracked_pid(
    running: &Arc<Mutex<HashMap<String, u32>>>,
    game_id: &str,
    generation: u64,
    pid: u32,
    reset_play_start: bool,
) -> bool {
    let mut meta = launch_meta().lock().unwrap_or_else(|e| e.into_inner());
    match meta.get_mut(game_id) {
        Some(entry) if entry.1 == generation => {
            if reset_play_start {
                entry.0 = Instant::now();
            }
            running
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(game_id.to_string(), pid);
            true
        }
        _ => false,
    }
}


// Dacă lansarea eșuează înainte să existe un proces, UI-ul a primit deja „starting”:
// îl readucem la „stopped”, ca butonul să nu rămână blocat pe „Se pornește…”.
pub fn launch_game_blocking(
    app_handle: Events,
    game: serde_json::Value,
    running: Arc<Mutex<HashMap<String, u32>>>,
) -> Result<String, String> {
    let game_id = game["id"].as_str().unwrap_or("").to_string();
    let title = game["title"].as_str().unwrap_or("").to_string();
    let result = launch_game_inner(app_handle.clone(), game, running);
    if let Err(err) = &result {
        if !game_id.is_empty() {
            launch_log::write_failed_start(&game_id, &title, err);
        }
    }
    if result.is_err() && !game_id.is_empty() {
        let _ = app_handle.emit(
            "game-status-changed",
            GameStatusPayload {
                game_id,
                status: "stopped".to_string(),
                playtime_seconds: 0,
            },
        );
    }
    result
}

pub fn launch_game_inner(
    app_handle: Events,
    game: serde_json::Value,
    running: Arc<Mutex<HashMap<String, u32>>>,
) -> Result<String, String> {
    let game_id = game["id"].as_str().unwrap_or("").to_string();
    let source = game["source"].as_str().unwrap_or("").to_lowercase();
    let raw_exe_path = game["exe_path"].as_str().unwrap_or("").trim();
    let raw_runner_path = game["runner_path"].as_str().unwrap_or("").trim();
    let raw_wine_prefix = game["wine_prefix"].as_str().unwrap_or("").trim();
    let use_gamemode = game["use_gamemode"].as_bool().unwrap_or(false);
    let use_mangohud = game["use_mangohud"].as_bool().unwrap_or(false);
    let env_vars: Option<HashMap<String, String>> = game.get("env_vars")
    .and_then(|v| serde_json::from_value(v.clone()).ok());

    if game_id.is_empty() {
        return Err("ID joc invalid!".to_string());
    }

    let _ = app_handle.emit(
        "game-status-changed",
        GameStatusPayload {
            game_id: game_id.clone(),
                            status: "starting".to_string(),
                            playtime_seconds: 0,
        },
    );

    let mut cmd;
    // Jocurile Rockstar (Epic): folderul jocului. Rockstar Launcher rămâne deschis după ce jocul se
    // închide, așa că urmărim executabilul jocului și oprim launcher-ul când acesta dispare.
    let mut rockstar_game_dir: Option<String> = None;
    // Emulatoarele fără combinație de ieșire proprie (toate în afară de RetroArch): Select + Start
    let mut watch_exit_combo = false;
    let is_emulated = source == "emulator" || game_id.starts_with("emu_");
    let is_epic = !is_emulated && (source == "epic" || game_id.starts_with("epic_"));

    // Salvările GOG în cloud (jocurile de Windows instalate prin NexusDeck; Heroic le sincronizează singur):
    // înainte de lansare se descarcă ce e mai nou în cloud, după închidere se urcă ce e mai nou pe disc.
    let is_gog = !is_emulated && (source == "gog" || game_id.starts_with("gog_"));
    if is_gog
        && game["gog_heroic"].as_bool() != Some(true)
        && game["gog_cloud_saves"].as_bool() != Some(false)
        && game["gog_platform"].as_str() != Some("linux")
    {
        #[cfg(target_os = "windows")]
        let cloud_prefix: Option<PathBuf> = None;
        #[cfg(not(target_os = "windows"))]
        let cloud_prefix: Option<PathBuf> = Some(if raw_wine_prefix.is_empty() {
            dirs::home_dir().unwrap_or_default().join(".wine")
        } else {
            PathBuf::from(resolve_tilde(raw_wine_prefix))
        });
        let install_path = game["gog_install_path"]
            .as_str()
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .or_else(|| Path::new(raw_exe_path).parent().map(Path::to_path_buf))
            .unwrap_or_default();
        let cloud = gog_cloud::CloudGame {
            product_id: game["gog_product_id"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| game_id.trim_start_matches("gog_").to_string()),
            install_path,
            wine_prefix: cloud_prefix,
        };
        let http = crate::http::client();
        let outcome = crate::events::block_on(gog_cloud::sync(&http, &cloud, false));
        let _ = app_handle.emit(
            "gog-cloud-sync",
            EpicCloudSyncPayload { game_id: game_id.clone(), direction: "download", outcome },
        );
        let hook_app = app_handle.clone();
        let hook_game = game_id.clone();
        add_session_end_hook(
            &game_id,
            Box::new(move || {
                std::thread::sleep(std::time::Duration::from_secs(3));
                let outcome = crate::events::block_on(gog_cloud::sync(&http, &cloud, true));
                let _ = hook_app.emit(
                    "gog-cloud-sync",
                    EpicCloudSyncPayload { game_id: hook_game, direction: "upload", outcome },
                );
            }),
        );
    }
    let mut is_uri = false;
    let exe_path;
    let wine_prefix;

    if is_emulated {
        // Joc emulat: ROM-ul pornit prin emulatorul sistemului (sau cel ales pentru joc)
        let system_id = game["system"].as_str().unwrap_or("").to_string();
        exe_path = resolve_tilde(raw_exe_path);
        wine_prefix = String::new();
        if !Path::new(&exe_path).exists() {
            return Err(format!("Fișierul jocului nu mai există: {}", exe_path));
        }
        let user_args = split_launch_args(game["launch_args"].as_str().unwrap_or(""));
        let (program, args, emu_name) = emulation::build_launch_command(
            &system_id,
            &exe_path,
            game["emulator"].as_str(),
            game["core"].as_str(),
            &user_args,
        )?;
        eprintln!("[NexusDeck] emulator {}: {} {}", emu_name, program, args.join(" "));
        watch_exit_combo = emu_name != "RetroArch";

        if use_gamemode && command_exists("gamemoderun") {
            cmd = Command::new("gamemoderun");
            cmd.arg(&program);
        } else {
            cmd = Command::new(&program);
        }
        cmd.args(&args);
        if let Some(parent) = Path::new(&exe_path).parent() {
            cmd.current_dir(parent);
        }
        if use_mangohud {
            cmd.env("MANGOHUD", "1");
            cmd.env("MANGOHUD_DLSYM", "1");
        }
        if let Some(envs) = &env_vars {
            for (key, value) in envs {
                cmd.env(key, value);
            }
        }
    } else if is_epic {
        let clean_app_name = game_id.trim_start_matches("epic_");
        if !command_exists("legendary") {
            return Err("`legendary` nu este instalat. Instalează-l (de ex. `pip install legendary-gl` sau din depozitele distribuției) ca să poți lansa jocuri Epic.".to_string());
        }
        let heroic_config = heroic_legendary_config_for(clean_app_name);
        if heroic_config.is_none() {
            let _ = sync_session_to_legendary();
        }

        // Salvări în cloud (doar jocurile instalate prin NexusDeck; Heroic le sincronizează singur):
        // înainte de lansare se descarcă salvarea din cloud dacă e mai nouă, după închidere se urcă.
        if heroic_config.is_none() && game["epic_cloud_saves"].as_bool() != Some(false) {
            #[cfg(target_os = "windows")]
            let sync_prefix: Option<String> = None;
            #[cfg(not(target_os = "windows"))]
            let sync_prefix: Option<String> = Some(epic_effective_prefix(&game_id, raw_wine_prefix));

            let outcome = epic_cloud::sync_saves(clean_app_name, sync_prefix.as_deref(), false);
            let _ = app_handle.emit(
                "epic-cloud-sync",
                EpicCloudSyncPayload { game_id: game_id.clone(), direction: "download", outcome },
            );

            let hook_app = app_handle.clone();
            let hook_game = game_id.clone();
            let hook_name = clean_app_name.to_string();
            add_session_end_hook(
                &game_id,
                Box::new(move || {
                    // Jocul poate scrie salvarea în ultimele momente: o mică pauză înainte de urcare
                    std::thread::sleep(std::time::Duration::from_secs(3));
                    let outcome = epic_cloud::sync_saves(&hook_name, sync_prefix.as_deref(), true);
                    let _ = hook_app.emit(
                        "epic-cloud-sync",
                        EpicCloudSyncPayload { game_id: hook_game, direction: "upload", outcome },
                    );
                }),
            );
        }

        #[cfg(target_os = "windows")]
        {
            // Windows: jocurile Epic rulează nativ, legendary le pornește direct (fără Wine/Proton)
            exe_path = resolve_tilde(raw_exe_path);
            wine_prefix = String::new();
            let _ = (use_gamemode, use_mangohud, raw_wine_prefix, raw_runner_path);
            cmd = Command::new("legendary");
            cmd.arg("launch").arg(clean_app_name);
            if let Some(dir) = &heroic_config {
                cmd.env("LEGENDARY_CONFIG_PATH", dir);
            }
            if let Some(envs) = &env_vars {
                for (key, value) in envs {
                    cmd.env(key, value);
                }
            }
        }

        #[cfg(not(target_os = "windows"))]
        {
            let home = std::env::var("HOME").unwrap_or_default();

            // Joc instalat prin Heroic: îl pornim exact ca Heroic (același runner și prefix). Jocurile
            // Rockstar verifică proprietatea prin Epic, iar cu alt runner Rockstar Launcher afișa „BUY NOW”.
            let heroic_settings = heroic_config
                .as_ref()
                .and_then(|dir| heroic_game_settings(dir, clean_app_name));
            let (heroic_prefix, heroic_runner) = match &heroic_settings {
                Some((prefix, Some(bin), kind)) => {
                    // Pentru Proton, Heroic salvează scriptul `proton`; restul codului lucrează cu files/bin/wine
                    let runner = if kind == "proton" {
                        Path::new(bin)
                            .parent()
                            .map(|d| d.join("files/bin/wine").to_string_lossy().to_string())
                            .unwrap_or_else(|| bin.clone())
                    } else {
                        bin.clone()
                    };
                    (prefix.clone(), Some(runner))
                }
                Some((prefix, None, _)) => (prefix.clone(), None),
                None => (None, None),
            };
            if heroic_config.is_some() {
                eprintln!(
                    "[NexusDeck] setări Heroic: runner={} | prefix={}",
                    heroic_runner.as_deref().unwrap_or("(nespecificat)"),
                    heroic_prefix.as_deref().unwrap_or("(nespecificat)")
                );
            }

            let effective_prefix = match &heroic_prefix {
                Some(p) => p.clone(),
                None => epic_effective_prefix(&game_id, raw_wine_prefix),
            };
            let _ = fs::create_dir_all(&effective_prefix);

            wine_prefix = effective_prefix.clone();
            exe_path = resolve_tilde(raw_exe_path);

            let exp_proton = format!(
                "{}/.local/share/Steam/steamapps/common/Proton - Experimental/files/bin/wine",
                home
            );
            let effective_runner = if let Some(r) = heroic_runner.clone() {
                r
            } else if !raw_runner_path.is_empty() && raw_runner_path != "/usr/bin/wine" {
                resolve_tilde(raw_runner_path)
            } else if Path::new(&exp_proton).exists() {
                exp_proton
            } else {
                collect_available_runners()
                .into_iter()
                .rev()
                .find(|r| r.name.starts_with("Proton GE") || r.name.starts_with("Lutris"))
                .map(|r| r.path)
                .unwrap_or_else(|| "/usr/bin/wine".to_string())
            };

            let pfx_sub = Path::new(&effective_prefix).join("pfx");
            let target_pfx = if pfx_sub.exists() {
                pfx_sub.to_string_lossy().to_string()
            } else {
                effective_prefix.clone()
            };
            // Prefixul unui joc Heroic e gestionat de Heroic: nu activăm overlay-ul EOS în el
            if heroic_config.is_none() {
                let _ = Command::new("legendary")
                    .args(["eos-overlay", "enable", "--prefix", &target_pfx])
                    .output();
            }

            if use_gamemode && command_exists("gamemoderun") {
                cmd = Command::new("gamemoderun");
                cmd.arg("legendary");
            } else {
                cmd = Command::new("legendary");
            }
            // Fără `--enable-eos`: legendary nu are o astfel de opțiune și o trimitea jocului ca argument,
            // împreună cu un `--`, ÎNAINTEA parametrilor Epic. Jocul ignora apoi -epicapp / -AUTH_PASSWORD
            // (RDR2/GTA V: „BUY NOW” în Rockstar Launcher sau „Unable to launch game”).
            cmd.arg("launch").arg(clean_app_name);
            if let Some(dir) = &heroic_config {
                eprintln!("[NexusDeck] joc instalat prin Heroic: LEGENDARY_CONFIG_PATH={}", dir.display());
                cmd.env("LEGENDARY_CONFIG_PATH", dir);
            }

            let install_dir_path = Path::new(&exe_path).parent();
            let is_rockstar = is_rockstar_epic_game(clean_app_name, install_dir_path);
            if is_rockstar {
                rockstar_game_dir = install_dir_path.map(|p| p.to_string_lossy().to_string());
            }

            let mut used_proton = false;
            let mut used_umu = false;
            if effective_runner.contains("compatibilitytools.d")
                || effective_runner.contains("steamapps/common/Proton")
                || effective_runner.contains(".nexusdeck/runners")
                {
                    if let Some(proton_root) = Path::new(&effective_runner)
                        .parent()
                        .and_then(|p| p.parent())
                        .and_then(|p| p.parent())
                        {
                            let proton_script = proton_root.join("proton");
                            if proton_script.exists() {
                                let steam_root = format!("{}/.local/share/Steam", home);

                                // Prefixul unui joc instalat prin Heroic e gestionat de Heroic (care nu are nevoie
                                // de Epic Games Launcher pentru Rockstar): nu instalăm nimic în el.
                                // Rockstar fără Heroic: stub-ul EpicGamesLauncher.exe în prefix (în loc de
                                // Epic Games Launcher-ul real, care trebuia descărcat și ținut pornit în fundal)
                                let mut rockstar_stub = false;
                                if is_rockstar && heroic_config.is_none() {
                                    let rgl_installed = Path::new(&effective_prefix)
                                    .join("pfx/drive_c/Program Files/Rockstar Games/Launcher/Launcher.exe")
                                    .exists();
                                    if !rgl_installed {
                                        if let Some(dir) = install_dir_path {
                                            let rgl_setup = dir.join("Redistributables/Rockstar-Games-Launcher.exe");
                                            if rgl_setup.exists() {
                                                let _ = Command::new(&proton_script)
                                                .args(["run"])
                                                .arg(&rgl_setup)
                                                .arg("/S")
                                                .env("STEAM_COMPAT_DATA_PATH", &effective_prefix)
                                                .env("STEAM_COMPAT_CLIENT_INSTALL_PATH", &steam_root)
                                                .status();
                                            }
                                        }
                                    }

                                    rockstar_stub = install_egl_stub(&Path::new(&effective_prefix).join("pfx"));
                                }

                                if heroic_config.is_some() && command_exists("umu-run") {
                                    // Ca Heroic: Proton pornit prin umu-run (Steam Linux Runtime + protonfixes),
                                    // cu prefixul și GE-Proton din Heroic. Fără variabilele proprii NexusDeck,
                                    // pe care Heroic nu le setează.
                                    let umu_id = umu_id_for_epic(clean_app_name);
                                    eprintln!(
                                        "[NexusDeck] umu-run: GAMEID={} | PROTONPATH={} | WINEPREFIX={} | INSTALL_PATH={}",
                                        umu_id,
                                        proton_root.display(),
                                        effective_prefix,
                                        install_dir_path.map(|p| p.display().to_string()).unwrap_or_else(|| "-".into())
                                    );
                                    // Heroic pornește jocul prin „EpicGamesLauncher.exe”, un program-stub pe care
                                    // îl pune în prefix (C:\windows\command). Rockstar Launcher verifică faptul că
                                    // jocul e pornit „din Epic”; fără stub afișa „BUY NOW” / „Unable to launch game”.
                                    let stub_win = EGL_STUB_WIN_PATH;
                                    let stub_exists = ["pfx/drive_c", "drive_c"].iter().any(|root| {
                                        Path::new(&effective_prefix)
                                            .join(root)
                                            .join("windows/command/EpicGamesLauncher.exe")
                                            .is_file()
                                    });
                                    // Ghilimele simple: legendary desparte wrapper-ul ca un shell și ar înlătura `\`
                                    let wrapper = if stub_exists {
                                        cmd.env("LEGENDARY_WRAPPER_EXE", stub_win);
                                        format!("umu-run '{}'", stub_win)
                                    } else {
                                        "umu-run".to_string()
                                    };
                                    eprintln!("[NexusDeck] wrapper legendary: {}", wrapper);
                                    cmd.arg("--no-wine").arg("--wrapper").arg(&wrapper);
                                    cmd.env("WINEPREFIX", &effective_prefix);
                                    cmd.env("PROTONPATH", proton_root);
                                    cmd.env("GAMEID", &umu_id);
                                    cmd.env("STORE", "egs");
                                    // Ca Heroic: folderul jocului pentru „game drive”-ul Proton. Fără el, Proton
                                    // cădea pe /home („unable to use parent for game drive”) și jocul nu pornea.
                                    if let Some(game_dir) = install_dir_path {
                                        cmd.env("STEAM_COMPAT_INSTALL_PATH", game_dir);
                                        cmd.current_dir(game_dir);
                                    }
                                    cmd.env("STEAM_COMPAT_CLIENT_INSTALL_PATH", &steam_root);
                                    cmd.env_remove("SteamAppId");
                                    cmd.env_remove("SteamGameId");
                                    cmd.env_remove("STEAM_COMPAT_DATA_PATH");
                                    used_proton = true;
                                    used_umu = true;
                                } else {
                                let wrapper = if rockstar_stub {
                                    cmd.env("LEGENDARY_WRAPPER_EXE", EGL_STUB_WIN_PATH);
                                    format!("'{}' run '{}'", proton_script.to_string_lossy(), EGL_STUB_WIN_PATH)
                                } else {
                                    format!("'{}' run", proton_script.to_string_lossy())
                                };
                                eprintln!("[NexusDeck] wrapper legendary: {}", wrapper);
                                cmd.arg("--no-wine").arg("--wrapper").arg(&wrapper);

                                if let Some(game_dir) = install_dir_path {
                                    cmd.env("STEAM_COMPAT_INSTALL_PATH", game_dir);
                                }
                                cmd.env("STEAM_COMPAT_DATA_PATH", &effective_prefix);
                                cmd.env("STEAM_COMPAT_CLIENT_INSTALL_PATH", &steam_root);
                                cmd.env_remove("SteamAppId");
                                cmd.env_remove("SteamGameId");
                                cmd.env(
                                    "WINEDLLOVERRIDES",
                                    if is_rockstar { "dxgi=n,b;lsteamclient=d" } else { "lsteamclient=d" },
                                );
                                cmd.env("PROTON_EAC_RUNTIME", "1");
                                cmd.env("PROTON_BATTLEYE_RUNTIME", "1");
                                used_proton = true;
                                }
                            }
                        }
                }

                if !used_proton {
                    if is_rockstar && heroic_config.is_none() && install_egl_stub(Path::new(&effective_prefix)) {
                        // Același stub și pentru Wine simplu: jocul pornit de „EpicGamesLauncher.exe”
                        let wrapper = format!("'{}' '{}'", effective_runner, EGL_STUB_WIN_PATH);
                        eprintln!("[NexusDeck] wrapper legendary: {}", wrapper);
                        cmd.arg("--no-wine").arg("--wrapper").arg(&wrapper);
                        cmd.env("LEGENDARY_WRAPPER_EXE", EGL_STUB_WIN_PATH);
                    } else {
                        cmd.arg("--wine").arg(&effective_runner);
                    }
                    cmd.env("WINEPREFIX", &effective_prefix);
                }

                if !used_umu {
                    cmd.env("EASY_ANTI_CHEAT_RUNTIME", "1");
                    cmd.env("WINEESYNC", "1");
                    cmd.env("WINEFSYNC", "1");
                }

                if use_mangohud {
                    cmd.env("MANGOHUD", "1");
                    cmd.env("MANGOHUD_DLSYM", "1");
                    cmd.env("MANGOHUD_VULKAN_DLSYM", "1");
                }

                if let Some(envs) = &env_vars {
                    for (key, value) in envs {
                        cmd.env(key, value);
                    }
                }
        }
    } else {
        if raw_exe_path.is_empty() {
            return Err("Cale executabil sau ID invalid!".to_string());
        }

        exe_path = resolve_tilde(raw_exe_path);
        #[cfg_attr(target_os = "windows", allow(unused_variables))]
        let runner_path = resolve_tilde(raw_runner_path);
        wine_prefix = resolve_tilde(raw_wine_prefix);
        is_uri = exe_path.contains("://") || exe_path.starts_with("lutris:");

        if is_uri || is_epic {
            #[cfg(target_os = "windows")]
            {
                cmd = Command::new("cmd");
                cmd.args(["/C", "start", "", &exe_path]);
            }

            #[cfg(not(target_os = "windows"))]
            {
                if !command_exists("xdg-open") {
                    return Err("Utilitarul 'xdg-open' lipsește de pe sistem.".to_string());
                }
                cmd = Command::new("xdg-open");
                cmd.arg(&exe_path);
            }
        } else {
            if !command_exists(&exe_path) {
                return Err(format!("Executabilul nu există pe disc: {}", exe_path));
            }

            #[cfg(target_os = "windows")]
            {
                cmd = Command::new(&exe_path);
                if let Some(parent) = Path::new(&exe_path).parent() {
                    if parent.exists() {
                        cmd.current_dir(parent);
                    }
                }
            }

            #[cfg(not(target_os = "windows"))]
            {
                let mut is_wine = false;
                let mut run_script = false;

                let runner = if exe_path.to_lowercase().ends_with(".exe") {
                    is_wine = true;
                    let explicit_runner = !runner_path.is_empty()
                        && runner_path != "native"
                        && runner_path != "/usr/bin/wine"
                        && !runner_path.starts_with("lutris_");
                    if explicit_runner && command_exists(&runner_path) {
                        runner_path.clone()
                    } else if explicit_runner {
                        // Înainte: fallback tăcut pe Wine-ul de sistem. Jocul pornea cu alt Wine decât
                        // cel ales (ex. wine-staging în loc de GE-Proton) și pica fără nicio explicație.
                        return Err(format!(
                            "Runner-ul ales pentru acest joc nu există pe disc:\n{}\nAlege alt runner în setările jocului (ex. o versiune GE-Proton instalată).",
                            runner_path
                        ));
                    } else if command_exists("wine") {
                        "wine".to_string()
                    } else if Path::new("/usr/bin/wine").exists() {
                        "/usr/bin/wine".to_string()
                    } else {
                        return Err("Nu s-a găsit niciun runner Wine/Proton valid.".to_string());
                    }
                } else if exe_path.to_lowercase().ends_with(".sh") && !is_executable_file(&exe_path) {
                    // Un script fără drept de execuție (ex. dezarhivat dintr-un .zip) pornește prin shell
                    run_script = true;
                    if command_exists("bash") { "bash".to_string() } else { "sh".to_string() }
                } else {
                    exe_path.clone()
                };

                if use_gamemode && command_exists("gamemoderun") {
                    cmd = Command::new("gamemoderun");
                    cmd.arg(&runner);
                } else {
                    cmd = Command::new(&runner);
                }

                if use_mangohud {
                    cmd.env("MANGOHUD", "1");
                    cmd.env("MANGOHUD_DLSYM", "1");
                    cmd.env("MANGOHUD_VULKAN_DLSYM", "1");
                }
                if is_wine && !wine_prefix.is_empty() {
                    cmd.env("WINEPREFIX", &wine_prefix);
                }

                if let Some(envs) = &env_vars {
                    for (key, value) in envs {
                        cmd.env(key, value);
                    }
                }

                if is_wine {
                    // DirectX prin Vulkan, ca în Lutris: fără override-uri, Wine folosea propriul
                    // d3d12 (limitat), iar jocuri DX12 ca EA FC picau cu E_INVALIDARG la încărcare.
                    let (want_dxvk, want_vkd3d) = graphics_layers_wanted(&env_vars);
                    let effective_prefix = if wine_prefix.is_empty() {
                        dirs::home_dir().map(|h| h.join(".wine")).unwrap_or_default()
                    } else {
                        PathBuf::from(&wine_prefix)
                    };
                    ensure_graphics_layers(&runner, &effective_prefix, want_dxvk, want_vkd3d);
                    ensure_wine_vkd3d_libs(&runner, &effective_prefix);

                    let user_overrides = env_vars.as_ref().and_then(|e| e.get("WINEDLLOVERRIDES")).map(|s| s.as_str());
                    let overrides = build_dll_overrides(user_overrides, want_dxvk, want_vkd3d);
                    // Diagnostic: ce rulează efectiv (vizibil în terminalul din care a pornit NexusDeck)
                    eprintln!(
                        "[NexusDeck] launch: runner={} | WINEPREFIX={} | WINEDLLOVERRIDES={} | d3d12 în prefix: {} | dxgi în prefix: {}",
                        runner,
                        effective_prefix.display(),
                        overrides.as_deref().unwrap_or("-"),
                        describe_prefix_dll(&effective_prefix, "d3d12"),
                        describe_prefix_dll(&effective_prefix, "dxgi")
                    );
                    if let Some(overrides) = overrides {
                        cmd.env("WINEDLLOVERRIDES", overrides);
                    }
                    cmd.env_remove("NEXUS_DISABLE_VKD3D");
                    cmd.arg(&exe_path);
                }

                if run_script {
                    cmd.arg(&exe_path);
                }

                if let Some(parent) = Path::new(&exe_path).parent() {
                    if parent.exists() {
                        cmd.current_dir(parent);
                    }
                }
            }
        }
    }

    if let Some(args) = game["launch_args"].as_str() {
        if !args.trim().is_empty() {
            if is_uri {
                // `xdg-open steam://… -foo` nu transmite -foo jocului (xdg-open ar eșua sau l-ar ignora).
                // Opțiunile de lansare ale jocurilor Steam/Lutris se setează în clientul respectiv.
                eprintln!("Argumentele de lansare sunt ignorate pentru {}", exe_path);
            } else if !is_emulated {
                // (la emulatoare, argumentele sunt puse înaintea ROM-ului de build_launch_command)
                if is_epic {
                    cmd.arg("--");
                }
                cmd.args(split_launch_args(args));
            }
        }
    }

    // URI-uri care doar deschid o pagină/acțiune în client (instalare, magazin): nu pornesc un joc
    // care să poată fi detectat, deci nu are sens să le urmărim minute întregi.
    let is_action_uri = is_uri
        && ["steam://install/", "steam://nav/", "steam://open/", "steam://store/"]
            .iter()
            .any(|prefix| exe_path.starts_with(prefix));

    // Mediul procesului NexusDeck nu trebuie să ajungă în joc: în `tauri dev` LD_LIBRARY_PATH conține
    // bibliotecile de build Rust, iar în AppImage bibliotecile (și eventual Python-ul) din AppImage.
    // Wine/umu/legendary (Python) le-ar încărca în locul celor de sistem. Variabilele setate explicit
    // de utilizator pentru joc au prioritate.
    {
        let user_set = |k: &str| env_vars.as_ref().map(|e| e.contains_key(k)).unwrap_or(false);
        for key in [
            "LD_LIBRARY_PATH",
            "PYTHONHOME",
            "PYTHONPATH",
            "GST_PLUGIN_PATH",
            "GST_PLUGIN_SYSTEM_PATH",
            "GST_PLUGIN_SCANNER",
            "GIO_MODULE_DIR",
            "GDK_PIXBUF_MODULE_FILE",
            "APPDIR",
            "APPIMAGE",
            "ARGV0",
            "OWD",
        ] {
            if !user_set(key) {
                cmd.env_remove(key);
            }
        }
    }

    // Gamescope: doar când NexusDeck pornește chiar jocul (nu și pentru steam:// / lutris:,
    // unde ar porni doar clientul în compozitor)
    if !is_uri {
        if let Some(gs_args) = gamescope_args(&game["gamescope"]) {
            if !command_exists("gamescope") {
                return Err("Gamescope este activat pentru acest joc, dar `gamescope` nu este instalat.".to_string());
            }
            let hdr = game["gamescope"]["hdr"].as_bool().unwrap_or(false);
            eprintln!("[NexusDeck] gamescope {}", gs_args.join(" "));
            cmd = wrap_with_gamescope(cmd, gs_args, hdr);
        }
    }

    // stderr merge printr-un pipe drenat continuu (altfel jocul s-ar bloca când pipe-ul se umple):
    // păstrăm coada ca să putem explica de ce a eșuat o lansare care pică imediat.
    cmd.stderr(Stdio::piped());

    // Comenzile utilizatorului: înainte de lansare (se așteaptă, cel mult 2 minute) și după închidere
    let hook_env: Vec<(String, String)> = vec![
        ("NEXUSDECK_GAME_ID".into(), game_id.clone()),
        ("NEXUSDECK_GAME_TITLE".into(), game["title"].as_str().unwrap_or("").to_string()),
        ("NEXUSDECK_GAME_EXE".into(), exe_path.clone()),
        ("NEXUSDECK_WINEPREFIX".into(), wine_prefix.clone()),
    ];
    let pre_hook_report = game["pre_launch_command"]
        .as_str()
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .map(|pre| {
            eprintln!("[NexusDeck] comandă înainte de lansare: {}", pre);
            let (ok, output) = run_user_hook_command(pre, &hook_env, std::time::Duration::from_secs(120));
            format!(
                "--- comandă înainte de lansare ({}) ---\n$ {}\n{}\n",
                if ok { "reușită" } else { "eșuată" },
                pre,
                output.trim_end()
            )
        });
    if let Some(post) = game["post_exit_command"].as_str().map(str::trim).filter(|c| !c.is_empty()) {
        let post = post.to_string();
        let env = hook_env.clone();
        add_session_end_hook(
            &game_id,
            Box::new(move || {
                eprintln!("[NexusDeck] comandă după închidere: {}", post);
                let (ok, output) = run_user_hook_command(&post, &env, std::time::Duration::from_secs(300));
                if !ok {
                    eprintln!("[NexusDeck] comanda după închidere a eșuat: {}", output.trim_end());
                }
            }),
        );
    }

    let launch_log: Option<Arc<launch_log::LaunchLog>> =
        launch_log::LaunchLog::start(&game_id, game["title"].as_str().unwrap_or(""), &cmd, pre_hook_report.as_deref())
            .map(Arc::new);

    let start_time = Instant::now();
    let mut child = cmd.spawn().map_err(|e| format!("Eroare la lansare: {}", e))?;
    let pid = child.id();

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    let _ = watch_exit_combo;
    #[cfg(target_os = "windows")]
    if watch_exit_combo {
        exit_combo_windows::watch(pid, move || exit_combo_windows::stop_tree(pid));
    }
    #[cfg(target_os = "linux")]
    if watch_exit_combo {
        exit_combo::watch(pid, move || {
            exit_combo::stop_tree(pid, || {
                let mut tree = descendants_of(&build_children_map(), pid);
                tree.push(pid);
                tree
            });
        });
    }

    let stderr_tail: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));
    if let Some(mut err_pipe) = child.stderr.take() {
        let tail = stderr_tail.clone();
        let log = launch_log.clone();
        std::thread::spawn(move || {
            use std::io::{Read, Write};
            let mut chunk = [0u8; 4096];
            loop {
                match err_pipe.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => {
                        let _ = std::io::stderr().write_all(&chunk[..n]);
                        if let Some(log) = &log {
                            log.append(&chunk[..n]);
                        }
                        if let Ok(mut t) = tail.lock() {
                            t.extend_from_slice(&chunk[..n]);
                            if t.len() > STDERR_TAIL_BYTES {
                                let excess = t.len() - STDERR_TAIL_BYTES;
                                t.drain(..excess);
                            }
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        });
    }

    let launch_gen = LAUNCH_COUNTER.fetch_add(1, Ordering::Relaxed) + 1;
    {
        let mut meta = launch_meta().lock().unwrap_or_else(|e| e.into_inner());
        meta.insert(game_id.clone(), (start_time, launch_gen));
        running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(game_id.clone(), pid);
    }

    let _ = app_handle.emit(
        "game-status-changed",
        GameStatusPayload {
            game_id: game_id.clone(),
                            status: "playing".to_string(),
                            playtime_seconds: 0,
        },
    );

    let state_arc = running.clone();
    let game_id_clone = game_id.clone();
    let handle_clone = app_handle.clone();
    let exe_path_clone = exe_path.clone();
    let wine_prefix_clone = wine_prefix.clone();

    std::thread::spawn(move || {
        let exit_status = child.wait().ok();

        if let Some(log) = launch_log.clone() {
            let summary = match exit_status.as_ref() {
                Some(st) => format!(
                    "Procesul pornit de NexusDeck s-a încheiat după {} s: {}",
                    start_time.elapsed().as_secs(),
                    describe_exit(st)
                ),
                None => "Procesul pornit de NexusDeck s-a încheiat".to_string(),
            };
            // Ultimele rânduri de pe stderr pot ajunge cu puțină întârziere
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(400));
                log.finish(&summary);
            });
        }

        // Proces care pică imediat cu cod != 0 = lansare eșuată (runner lipsă, prefix stricat,
        // legendary neautentificat etc.). O oprire manuală nu ajunge aici: kill-ul a invalidat
        // deja generația, deci `finish_launch` întoarce false.
        if let Some(status) = exit_status.as_ref() {
            if !status.success() && start_time.elapsed() < QUICK_EXIT_WINDOW {
                if launch_is_current(&game_id_clone, launch_gen) {
                    // lăsăm thread-ului de stderr un moment să citească ultimele rânduri
                    std::thread::sleep(std::time::Duration::from_millis(300));
                    let tail = stderr_tail_text(&stderr_tail);
                    let mut message = format!("Lansarea a eșuat ({})", describe_exit(status));
                    if !tail.is_empty() {
                        message.push_str(":\n");
                        message.push_str(&tail);
                    }
                    if finish_launch(&handle_clone, &state_arc, &game_id_clone, launch_gen, 0) {
                        let _ = handle_clone.emit(
                            "game-launch-failed",
                            GameLaunchFailedPayload {
                                game_id: game_id_clone.clone(),
                                message,
                            },
                        );
                    }
                }
                return;
            }
        }

        // Instalarea unui joc Steam trece tot prin launch_game, dar nu există un joc de urmărit:
        // sesiunea se încheie imediat ce xdg-open a predat URI-ul clientului.
        if is_action_uri {
            finish_launch(&handle_clone, &state_arc, &game_id_clone, launch_gen, 0);
            return;
        }

        // Timpul de joc se măsoară de la pornirea reală a jocului, nu de la xdg-open
        let mut play_start = start_time;

        // Procesul pornit de NexusDeck nu e mereu jocul: la jocurile Epic, `legendary` iese imediat
        // ce PlayRDR2.exe & co. pornesc launcher-ul, iar acesta pornește jocul abia apoi. Înainte,
        // sesiunea se încheia după ~1 s. Dacă mai rulează procese în prefixul jocului, le urmărim
        // în continuare (ca la jocurile pornite prin Steam/Lutris).
        let lingering_pid = if is_uri {
            None
        } else {
            let mut found = find_matching_game_pids(&exe_path_clone, &wine_prefix_clone).first().copied();
            if found.is_none() && !wine_prefix_clone.trim().is_empty() {
                // launcher-ul poate porni jocul cu o mică întârziere
                std::thread::sleep(std::time::Duration::from_secs(3));
                found = find_matching_game_pids(&exe_path_clone, &wine_prefix_clone).first().copied();
            }
            found
        };
        if let Some(pid) = lingering_pid {
            if !update_tracked_pid(&state_arc, &game_id_clone, launch_gen, pid, false) {
                return;
            }
        }

        if is_uri || lingering_pid.is_some() {
            let detect_start = Instant::now();
            let mut detected_pid: Option<u32> = lingering_pid;

            // Primele ~40 s scanăm des, apoi mai rar: Steam poate avea de făcut update-uri
            // sau de pornit clientul de la zero, iar scanarea /proc nu e gratuită.
            while detected_pid.is_none() && detect_start.elapsed() < URI_DETECT_TIMEOUT {
                let waited = detect_start.elapsed();
                std::thread::sleep(std::time::Duration::from_secs(if waited.as_secs() < 40 {
                    2
                } else {
                    5
                }));

                if !launch_is_current(&game_id_clone, launch_gen) {
                    return;
                }

                let pids = find_matching_game_pids(&exe_path_clone, &wine_prefix_clone);
                if let Some(&real_pid) = pids.first() {
                    if !update_tracked_pid(&state_arc, &game_id_clone, launch_gen, real_pid, true) {
                        return;
                    }
                    detected_pid = Some(real_pid);
                    play_start = Instant::now();
                }
            }

            let Some(first_pid) = detected_pid else {
                if finish_launch(&handle_clone, &state_arc, &game_id_clone, launch_gen, 0) {
                    let _ = handle_clone.emit(
                        "game-launch-failed",
                        GameLaunchFailedPayload {
                            game_id: game_id_clone.clone(),
                            message: "Nu am detectat pornirea jocului în 5 minute; starea de rulare a fost resetată.".to_string(),
                        },
                    );
                }
                return;
            };

            // O scanare completă citește cmdline/environ/exe/cwd pentru TOATE procesele din
            // sistem. Cât timp PID-ul urmărit trăiește, ne mulțumim să verificăm doar pe el;
            // rescanăm când dispare (ca să aflăm dacă mai există alte procese ale jocului)
            // și, ca plasă de siguranță, la fiecare 30 s.
            let mut tracked_pid = first_pid;
            let mut last_scan = Instant::now();
            // Jocurile își schimbă uneori procesul (launcher -> executabil real, update, redistribuibile):
            // sesiunea se încheie abia după 3 scanări consecutive fără niciun proces.
            let mut misses = 0u32;
            // Rockstar: executabilul jocului a fost văzut / de câte verificări lipsește
            let mut rockstar_seen = false;
            let mut rockstar_gone = 0u32;

            loop {
                std::thread::sleep(std::time::Duration::from_secs(2));

                if !launch_is_current(&game_id_clone, launch_gen) {
                    return;
                }

                if let Some(dir) = rockstar_game_dir.as_deref() {
                    if rockstar_game_running(dir) {
                        rockstar_seen = true;
                        rockstar_gone = 0;
                    } else if rockstar_seen {
                        rockstar_gone += 1;
                        if rockstar_gone >= 3 {
                            eprintln!("[NexusDeck] jocul Rockstar s-a închis; opresc Rockstar Launcher și procesele din prefix");
                            kill_pids(&find_matching_game_pids(&exe_path_clone, &wine_prefix_clone));
                            break;
                        }
                    }
                }

                if last_scan.elapsed() < std::time::Duration::from_secs(30) && pid_is_alive(tracked_pid) {
                    continue;
                }

                let pids = find_matching_game_pids(&exe_path_clone, &wine_prefix_clone);
                last_scan = Instant::now();
                if let Some(&active_pid) = pids.first() {
                    misses = 0;
                    tracked_pid = active_pid;
                    if !update_tracked_pid(&state_arc, &game_id_clone, launch_gen, active_pid, false) {
                        return;
                    }
                } else {
                    misses += 1;
                    if misses >= 3 {
                        break;
                    }
                }
            }
        }

        let elapsed = play_start.elapsed().as_secs();
        finish_launch(&handle_clone, &state_arc, &game_id_clone, launch_gen, elapsed);
    });
    Ok(format!("Joc lansat cu PID {}", pid))
}

/// Procesul jocului Rockstar (nu launcher-ul, Social Club sau bootstrap-ul Play*.exe) rulează?
/// Wine scrie calea Windows în cmdline („Z:\\home\\…\\RDR2\\RDR2.exe”), deci comparăm după
/// numele folderului jocului și numele executabilului.
#[cfg(target_os = "linux")]
pub fn rockstar_game_running(game_dir: &str) -> bool {
    const KNOWN: [&str; 4] = ["rdr2.exe", "gta5.exe", "gta5_enhanced.exe", "gtaiv.exe"];
    let dir_name = Path::new(game_dir)
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let Ok(entries) = fs::read_dir("/proc") else { return false };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().parse::<u32>().is_err() {
            continue;
        }
        let Ok(raw) = fs::read(entry.path().join("cmdline")) else { continue };
        let cmd = String::from_utf8_lossy(raw.split(|&b| b == 0).next().unwrap_or(&[])).to_lowercase().replace('\\', "/");
        let exe = cmd.rsplit('/').next().unwrap_or("");
        if !exe.ends_with(".exe") {
            continue;
        }
        if KNOWN.contains(&exe) {
            return true;
        }
        let in_game_dir = !dir_name.is_empty() && cmd.contains(&format!("/{dir_name}/"));
        let helper = exe.starts_with("play")
            || ["launcher", "socialclub", "crash", "redist", "setup", "vc_redist", "unins", "epicgameslauncher"]
                .iter()
                .any(|h| exe.contains(h));
        if in_game_dir && !helper {
            return true;
        }
    }
    false
}

#[cfg(not(target_os = "linux"))]
pub fn rockstar_game_running(_game_dir: &str) -> bool {
    true
}

/// SIGKILL pentru procesele date (launcher-ul rămas, wineserver), fără procesul NexusDeck
#[cfg(not(target_os = "windows"))]
pub fn kill_pids(pids: &[u32]) {
    extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    let me = std::process::id();
    for &pid in pids {
        if pid > 1 && pid != me {
            unsafe {
                kill(pid as i32, 9);
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub fn kill_pids(pids: &[u32]) {
    for pid in pids {
        let _ = Command::new("taskkill").args(["/F", "/T", "/PID", &pid.to_string()]).output();
    }
}

#[cfg(not(target_os = "windows"))]
/// Stub-ul EpicGamesLauncher.exe al NexusDeck (sursa e pe branch-ul tauri-legacy: src-tauri/stub/egl_stub.c). Jocurile Rockstar
/// de pe Epic verifică faptul că au fost pornite de un proces numit EpicGamesLauncher.exe; stub-ul
/// doar pornește jocul și așteaptă (aceeași abordare ca Heroic). Înlocuiește instalarea
/// Epic Games Launcher-ului real în prefix.
pub const EGL_STUB_BYTES: &[u8] = include_bytes!("../resources/EpicGamesLauncher.exe");
#[cfg(not(target_os = "windows"))]
pub const EGL_STUB_WIN_PATH: &str = r"C:\windows\command\EpicGamesLauncher.exe";

#[cfg(not(target_os = "windows"))]
/// Pune stub-ul în `<wineprefix>/drive_c/windows/command/`. `wineprefix` e prefixul Wine propriu-zis
/// (pentru Proton: `<compatdata>/pfx`). Întoarce false dacă prefixul nu e încă inițializat.
pub fn install_egl_stub(wineprefix: &Path) -> bool {
    let drive_c = wineprefix.join("drive_c");
    if !drive_c.is_dir() {
        return false;
    }
    let dir = drive_c.join("windows/command");
    if fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let dest = dir.join("EpicGamesLauncher.exe");
    let up_to_date = fs::metadata(&dest)
        .map(|m| m.len() == EGL_STUB_BYTES.len() as u64)
        .unwrap_or(false);
    if up_to_date {
        return true;
    }
    let tmp = dir.join(".EpicGamesLauncher.exe.nexusdeck-tmp");
    fs::write(&tmp, EGL_STUB_BYTES).is_ok() && fs::rename(&tmp, &dest).is_ok()
}

#[cfg(not(target_os = "windows"))]
pub fn is_rockstar_epic_game(app_name: &str, install_dir: Option<&Path>) -> bool {
    let known_rockstar_ids = [
        "Heather",                          // Red Dead Redemption 2
        "9d2d0eb64d5c44529cece33fe2a46482", // GTA V Legacy
        "0584d2013f0149a791e7b9bad0eec102", // GTA V Enhanced
    ];
    if known_rockstar_ids.iter().any(|&id| id.eq_ignore_ascii_case(app_name)) {
        return true;
    }

    if let Some(dir) = install_dir {
        if dir.join("Redistributables").join("Rockstar-Games-Launcher.exe").exists() {
            return true;
        }
    }

    false
}


pub fn kill_game_process_blocking(
    app_handle: Events,
    game_id: String,
    running: Arc<Mutex<HashMap<String, u32>>>,
) -> Result<String, String> {
    // Invalidăm lansarea (monitorul se retrage singur) și scoatem PID-ul, sub același lock,
    // ca să nu apară două „stopped” sau un PID reinserat după kill.
    let (removed_pid, elapsed) = {
        let mut meta = launch_meta().lock().unwrap_or_else(|e| e.into_inner());
        let elapsed = meta
            .remove(&game_id)
            .map(|(start, _)| start.elapsed().as_secs())
            .unwrap_or(0);
        let pid = running.lock().unwrap_or_else(|e| e.into_inner()).remove(&game_id);
        (pid, elapsed)
    };

    run_session_end_hook(&game_id);

    #[allow(unused_mut)]
    let mut killed_any = removed_pid.is_some();

    #[cfg(target_os = "windows")]
    {
        if let Some(pid) = removed_pid {
            // /T oprește tot arborele de procese, nu doar launcher-ul
            let _ = Command::new("taskkill")
            .args(&["/F", "/T", "/PID", &pid.to_string()])
            .output();
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let self_pid = std::process::id();
        let children = build_children_map();
        let mut to_kill: Vec<u32> = Vec::new();

        // PID-ul urmărit poate fi învechit (xdg-open terminat, număr refolosit de alt proces):
        // îl atingem doar dacă mai există în /proc.
        if let Some(pid) = removed_pid {
            if pid > 1 && Path::new(&format!("/proc/{}", pid)).exists() {
                to_kill.extend(descendants_of(&children, pid));
                to_kill.push(pid);
            }
        }

        // Procesele care aparțin jocului după steam appid / lutris slug / prefix Wine.
        // Pentru Epic prefixul poate fi cel implicit (nesalvat în games.json): îl calculăm
        // exact ca la lansare, altfel procesele Wine/Proton rămâneau pornite.
        if let Ok(content) = fs::read_to_string(get_games_file_path()) {
            if let Ok(games) = serde_json::from_str::<Vec<Game>>(&content) {
                if let Some(g) = games.iter().find(|g| g.id == game_id) {
                    let is_epic = g.source.as_deref().map(|s| s.eq_ignore_ascii_case("epic")).unwrap_or(false)
                        || g.id.starts_with("epic_");
                    let raw_prefix = g.wine_prefix.as_deref().unwrap_or("");
                    let prefix = if is_epic {
                        epic_effective_prefix(&g.id, raw_prefix)
                    } else {
                        resolve_tilde(raw_prefix)
                    };
                    for pid in find_matching_game_pids(&g.exe_path, &prefix) {
                        to_kill.extend(descendants_of(&children, pid));
                        to_kill.push(pid);
                    }
                }
            }
        }

        to_kill.retain(|&p| p > 1 && p != self_pid);
        to_kill.sort_unstable();
        to_kill.dedup();

        if !to_kill.is_empty() {
            killed_any = true;
            let _ = Command::new("kill")
            .arg("-9")
            .args(to_kill.iter().map(|p| p.to_string()))
            .output();
        }
    }

    // Timpul jucat până la oprirea manuală se contorizează (înainte se trimitea mereu 0)
    let _ = app_handle.emit(
        "game-status-changed",
        GameStatusPayload {
            game_id,
            status: "stopped".to_string(),
                            playtime_seconds: elapsed,
        },
    );

    if killed_any {
        match removed_pid {
            Some(pid) => Ok(format!("Procesul {} a fost oprit.", pid)),
            None => Ok("Procesele jocului au fost oprite.".to_string()),
        }
    } else {
        Err("Procesul nu a fost găsit.".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(unix)]
    fn user_hook_commands_get_the_game_info_and_report_failures() {
        let env = vec![("NEXUSDECK_GAME_TITLE".to_string(), "Fall Guys".to_string())];
        let (ok, out) = run_user_hook_command("echo \"pornește $NEXUSDECK_GAME_TITLE\"", &env, std::time::Duration::from_secs(5));
        assert!(ok);
        assert!(out.contains("pornește Fall Guys"));
        let (ok, out) = run_user_hook_command("echo eroare >&2; exit 3", &env, std::time::Duration::from_secs(5));
        assert!(!ok);
        assert!(out.contains("eroare") && out.contains("3"));
        let started = Instant::now();
        let (ok, out) = run_user_hook_command("sleep 30", &env, std::time::Duration::from_millis(300));
        assert!(!ok && out.contains("oprită"));
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn proton_vkd3d_libraries_are_copied_into_the_prefix() {
        let d = std::env::temp_dir().join(format!("nd_vkd3d_{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let files = d.join("GE-Proton/files");
        fs::create_dir_all(files.join("bin")).unwrap();
        fs::write(files.join("bin/wine"), b"").unwrap();
        for arch in ["x86_64-windows", "i386-windows"] {
            fs::create_dir_all(files.join("lib/vkd3d").join(arch)).unwrap();
            fs::write(files.join("lib/vkd3d").join(arch).join("libvkd3d-1.dll"), arch.as_bytes()).unwrap();
        }
        let prefix = d.join("pfx");
        fs::create_dir_all(prefix.join("drive_c/windows/system32")).unwrap();
        fs::create_dir_all(prefix.join("drive_c/windows/syswow64")).unwrap();
        ensure_wine_vkd3d_libs(&files.join("bin/wine").to_string_lossy(), &prefix);
        let x64 = fs::read_to_string(prefix.join("drive_c/windows/system32/libvkd3d-1.dll")).unwrap();
        let x32 = fs::read_to_string(prefix.join("drive_c/windows/syswow64/libvkd3d-1.dll")).unwrap();
        let _ = fs::remove_dir_all(&d);
        assert_eq!((x64.as_str(), x32.as_str()), ("x86_64-windows", "i386-windows"));
    }

    #[test]
    fn dll_overrides_merge_with_user_entries() {
        assert_eq!(build_dll_overrides(None, false, true).as_deref(), Some("d3d12,d3d12core,dxgi=n,b"));
        assert_eq!(build_dll_overrides(None, false, false), None);
        assert_eq!(
            build_dll_overrides(Some("d3d12=b;mscoree=d"), true, true).as_deref(),
            Some("d3d9,d3d10core,d3d11,dxgi,d3d12core=n,b;d3d12=b;mscoree=d")
        );
    }

    #[test]
    fn layers_are_copied_only_over_placeholders() {
        let base = std::env::temp_dir().join(format!("nexusdeck_layers_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let src64 = base.join("src/x86_64-windows");
        let src32 = base.join("src/i386-windows");
        let sys32 = base.join("pfx/drive_c/windows/system32");
        let wow = base.join("pfx/drive_c/windows/syswow64");
        for d in [&src64, &src32, &sys32, &wow] {
            fs::create_dir_all(d).unwrap();
        }
        fs::write(src64.join("d3d12.dll"), b"vkd3d-proton 64").unwrap();
        fs::write(src64.join("d3d12core.dll"), b"vkd3d-proton core 64").unwrap();
        fs::write(src32.join("d3d12.dll"), b"vkd3d-proton 32").unwrap();
        let mut placeholder = vec![0u8; 0x40];
        placeholder.extend_from_slice(b"Wine builtin DLL");
        fs::write(sys32.join("d3d12.dll"), &placeholder).unwrap(); // substitut Wine: se înlocuiește
        fs::write(sys32.join("d3d12core.dll"), b"real dll from lutris").unwrap(); // real: rămâne

        install_layer_into_prefix(&base.join("pfx"), VKD3D_DLLS, &src64, Some(&src32));

        assert_eq!(fs::read(sys32.join("d3d12.dll")).unwrap(), b"vkd3d-proton 64");
        assert_eq!(fs::read(sys32.join("d3d12core.dll")).unwrap(), b"real dll from lutris");
        assert_eq!(fs::read(wow.join("d3d12.dll")).unwrap(), b"vkd3d-proton 32");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn gamescope_args_follow_lutris_options() {
        let off = serde_json::json!({ "enabled": false, "resolution": "1920x1080" });
        assert_eq!(gamescope_args(&off), None);
        let on = serde_json::json!({ "enabled": true, "hdr": true, "resolution": "2560x1440", "window_mode": "borderless", "fps_limit": 120 });
        assert_eq!(
            gamescope_args(&on).unwrap(),
            vec!["-w", "2560", "-h", "1440", "-b", "-r", "120", "--hdr-enabled"]
        );
        let bad = serde_json::json!({ "enabled": true, "resolution": "abc", "window_mode": "x" });
        assert_eq!(gamescope_args(&bad).unwrap(), vec!["-f"]);
    }

    #[test]
    fn gamescope_wraps_program_args_env_and_cwd() {
        let mut cmd = Command::new("wine");
        cmd.arg("C:\\game.exe").env("WINEPREFIX", "/p").current_dir("/tmp");
        let w = wrap_with_gamescope(cmd, vec!["-f".into()], false);
        assert_eq!(w.get_program(), "gamescope");
        let args: Vec<_> = w.get_args().map(|a| a.to_string_lossy().to_string()).collect();
        assert_eq!(args, vec!["-f", "--", "wine", "C:\\game.exe"]);
        assert!(w.get_envs().any(|(k, v)| k == "WINEPREFIX" && v.map(|v| v == "/p").unwrap_or(false)));
        assert_eq!(w.get_current_dir().map(|d| d.to_path_buf()), Some(PathBuf::from("/tmp")));
    }

    #[test]
    fn reads_runner_and_prefix_from_heroic_games_config() {
        let base = std::env::temp_dir().join(format!("nexusdeck_heroic_{}", std::process::id()));
        let legendary = base.join("heroic/legendaryConfig/legendary");
        let games_cfg = base.join("heroic/GamesConfig");
        fs::create_dir_all(&legendary).unwrap();
        fs::create_dir_all(&games_cfg).unwrap();
        fs::write(
            games_cfg.join("Heather.json"),
            r#"{"Heather":{"winePrefix":"/home/u/Games/Heroic/Prefixes/default/Red Dead Redemption 2","wineVersion":{"bin":"/usr/bin/wine","name":"Wine - wine-staging 11.0","type":"wine"}}}"#,
        )
        .unwrap();
        let (prefix, bin, kind) = heroic_game_settings(&legendary, "Heather").unwrap();
        assert_eq!(prefix.as_deref(), Some("/home/u/Games/Heroic/Prefixes/default/Red Dead Redemption 2"));
        assert_eq!(bin.as_deref(), Some("/usr/bin/wine"));
        assert_eq!(kind, "wine");
        assert!(heroic_game_settings(&legendary, "Missing").is_none());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn egl_stub_is_installed_into_initialized_prefix_only() {
        let base = std::env::temp_dir().join(format!("nexusdeck_eglstub_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        assert!(!install_egl_stub(&base)); // fără drive_c: neinițializat
        fs::create_dir_all(base.join("drive_c/windows")).unwrap();
        assert!(install_egl_stub(&base));
        let dest = base.join("drive_c/windows/command/EpicGamesLauncher.exe");
        assert_eq!(fs::read(&dest).unwrap(), EGL_STUB_BYTES);
        assert!(EGL_STUB_BYTES.starts_with(b"MZ")); // executabil Windows (PE)
        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn rockstar_game_is_told_apart_from_its_launcher() {
        let spawn = |argv0: &str| {
            Command::new("bash").arg("-c").arg(format!("exec -a '{argv0}' sleep 20")).spawn().unwrap()
        };
        let dir = "/home/x/Games/NdTestRDR2";
        // doar launcher-ul și bootstrap-ul: jocul nu rulează
        let mut launcher = spawn(r"C:\Program Files\Rockstar Games\Launcher\Launcher.exe");
        let mut play = spawn(r"Z:\home\x\Games\NdTestRDR2\PlayRDR2.exe");
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(!rockstar_game_running(dir));
        // executabilul jocului din folderul lui
        let mut game = spawn(r"Z:\home\x\Games\NdTestRDR2\NdGame.exe");
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(rockstar_game_running(dir));
        for c in [&mut launcher, &mut play, &mut game] {
            let _ = c.kill();
            let _ = c.wait();
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(!rockstar_game_running(dir));
    }

    #[test]
    fn split_launch_args_keeps_windows_paths() {
        assert_eq!(
            split_launch_args(r#"-a "b c" C:\Games\x"#),
            vec!["-a", "b c", r"C:\Games\x"]
        );
    }
}

/// Fișierul are drept de execuție (Unix)
#[cfg(unix)]
fn is_executable_file(path: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}
#[cfg(not(unix))]
#[allow(dead_code)]
fn is_executable_file(_: &str) -> bool {
    true
}
