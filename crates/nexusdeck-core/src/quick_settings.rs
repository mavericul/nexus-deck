use serde::Serialize;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;

#[derive(Serialize, Debug, Clone)]
pub struct QuickSystemSettings {
    pub volume: u8,
    pub muted: bool,
    pub has_brightness: bool,
    pub brightness: u8,
    pub wifi_enabled: bool,
    pub wifi_ssid: String,
    pub bt_enabled: bool,
}

#[cfg(target_os = "linux")]
fn run_cmd(bin: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(bin).args(args).output().ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        None
    }
}

fn run_cmd_ok(bin: &str, args: &[&str]) -> bool {
    Command::new(bin)
    .args(args)
    .status()
    .map(|s| s.success())
    .unwrap_or(false)
}

// Comenzile de sistem pornesc procese externe (wpctl, nmcli, brightnessctl...). Rulate direct, un
// `#[tauri::command]` sincron blochează thread-ul principal (UI-ul îngheață cât ține un slider apăsat).
// Mutex-ul le execută pe rând, în ordinea apelurilor, ca două valori consecutive de volum să nu
// se suprapună și să ajungă în ordine inversă.
static SYS_CALL_LOCK: Mutex<()> = Mutex::new(());

async fn run_system_call<F>(f: F) -> Result<(), String>
where
    F: FnOnce() -> Result<(), String> + Send + 'static,
{
    tokio::task::spawn_blocking(move || {
        let _guard = SYS_CALL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        f()
    })
    .await
    .map_err(|e| e.to_string())?
}

// ==========================================
// AUDIO HELPERS (PipeWire -> PulseAudio -> ALSA)
// ==========================================
#[cfg(target_os = "linux")]
fn get_audio_state() -> (u8, bool) {
    // 1. PipeWire (wpctl) -> output ex: "Volume: 0.75" sau "Volume: 0.75 [MUTED]"
    if let Some(out) = run_cmd("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"]) {
        let muted = out.contains("[MUTED]");
        if let Some(val_str) = out
            .split_whitespace()
            .find_map(|tok| tok.parse::<f32>().ok())
            {
                let pct = (val_str * 100.0).round().clamp(0.0, 100.0) as u8;
                return (pct, muted);
            }
    }

    // 2. PulseAudio / pipewire-pulse (pactl)
    if let Some(vol_out) = run_cmd("pactl", &["get-sink-volume", "@DEFAULT_SINK@"]) {
        let muted = run_cmd("pactl", &["get-sink-mute", "@DEFAULT_SINK@"])
        .map(|m| m.to_lowercase().contains("yes"))
        .unwrap_or(false);

        if let Some(pct_tok) = vol_out
            .split_whitespace()
            .find(|t| t.ends_with('%'))
            .and_then(|t| t.trim_end_matches('%').parse::<u8>().ok())
            {
                return (pct_tok.min(100), muted);
            }
    }

    // 3. ALSA fallback (amixer)
    if let Some(out) = run_cmd("amixer", &["sget", "Master"]) {
        let muted = out.contains("[off]");
        for tok in out.split_whitespace() {
            if tok.starts_with('[') && tok.ends_with("%]") {
                let inner = &tok[1..tok.len() - 2];
                if let Ok(pct) = inner.parse::<u8>() {
                    return (pct.min(100), muted);
                }
            }
        }
    }

    (75, false)
}

// ==========================================
// BRIGHTNESS HELPERS
// ==========================================
// Ordinea: mediul desktop (Plasma, GNOME), apoi /sys/class/backlight. Pe Wayland, Plasma și GNOME
// gestionează luminozitatea: valoarea lor e cea din slider-ul sistemului, iar o scriere direct în
// sysfs poate fi suprascrisă. Pe laptopurile cu două plăci video, primul dispozitiv din sysfs era
// adesea unul care nu controlează nimic (acpi_video0, mereu la 100%).

/// `busctl --user ...` → numărul din răspuns ("i 4800", "u 100")
#[cfg(target_os = "linux")]
fn busctl_int(args: &[&str]) -> Option<i64> {
    let mut all = vec!["--user"];
    all.extend_from_slice(args);
    let out = run_cmd("busctl", &all)?;
    out.split_whitespace().nth(1)?.parse().ok()
}

#[cfg(target_os = "linux")]
fn pct_of(cur: i64, max: i64) -> Option<u8> {
    (max > 0 && cur >= 0).then(|| ((cur as f64 / max as f64) * 100.0).round().clamp(1.0, 100.0) as u8)
}

#[cfg(target_os = "linux")]
fn value_for(pct: u8, max: i64) -> String {
    ((pct as f64 / 100.0) * max as f64).round().max(1.0).to_string()
}

// Plasma 6.1+: org.kde.ScreenBrightness, câte un obiect pe ecran
#[cfg(target_os = "linux")]
const KDE_SB: &str = "org.kde.ScreenBrightness";

#[cfg(target_os = "linux")]
fn kde_display_path() -> Option<String> {
    let out = run_cmd("busctl", &["--user", "get-property", KDE_SB, "/org/kde/ScreenBrightness", KDE_SB, "DisplaysDBusNames"])?;
    // `as 1 "display0"`
    let name = out.split_whitespace().nth(2)?.trim_matches('"').to_string();
    (!name.is_empty()).then(|| format!("/org/kde/ScreenBrightness/{name}"))
}

#[cfg(target_os = "linux")]
fn kde_display_get() -> Option<(String, i64, i64)> {
    let path = kde_display_path()?;
    let iface = "org.kde.ScreenBrightness.Display";
    let cur = busctl_int(&["get-property", KDE_SB, &path, iface, "Brightness"])?;
    let max = busctl_int(&["get-property", KDE_SB, &path, iface, "MaxBrightness"])?;
    Some((path, cur, max))
}

// Plasma 5 / 6.0: interfața mai veche a PowerDevil
#[cfg(target_os = "linux")]
const KDE_PM: [&str; 3] = [
    "org.kde.Solid.PowerManagement",
    "/org/kde/Solid/PowerManagement/Actions/BrightnessControl",
    "org.kde.Solid.PowerManagement.Actions.BrightnessControl",
];

#[cfg(target_os = "linux")]
fn kde_legacy_get() -> Option<(i64, i64)> {
    let cur = busctl_int(&["call", KDE_PM[0], KDE_PM[1], KDE_PM[2], "brightness"])?;
    let max = busctl_int(&["call", KDE_PM[0], KDE_PM[1], KDE_PM[2], "brightnessMax"])?;
    Some((cur, max))
}

// GNOME: procent direct (-1 = fără control)
#[cfg(target_os = "linux")]
const GNOME_POWER: [&str; 3] = ["org.gnome.SettingsDaemon.Power", "/org/gnome/SettingsDaemon/Power", "org.gnome.SettingsDaemon.Power.Screen"];

#[cfg(target_os = "linux")]
fn gnome_get() -> Option<i64> {
    busctl_int(&["get-property", GNOME_POWER[0], GNOME_POWER[1], GNOME_POWER[2], "Brightness"]).filter(|v| *v >= 0)
}

/// Dispozitivul din /sys/class/backlight care controlează ecranul: fără acpi_video când există
/// unul nativ, apoi firmware > platform > raw (ordinea recomandată de kernel)
fn find_backlight_dir() -> Option<std::path::PathBuf> {
    let base = Path::new("/sys/class/backlight");
    let mut found: Vec<std::path::PathBuf> = fs::read_dir(base)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join("brightness").exists() && p.join("max_brightness").exists())
        .collect();
    let is_acpi = |p: &std::path::PathBuf| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("acpi_video"));
    if found.iter().any(|p| !is_acpi(p)) {
        found.retain(|p| !is_acpi(p));
    }
    let rank = |p: &std::path::PathBuf| match fs::read_to_string(p.join("type")).unwrap_or_default().trim() {
        "firmware" => 0,
        "platform" => 1,
        _ => 2,
    };
    found.sort_by_key(|p| (rank(p), p.clone()));
    found.into_iter().next()
}

#[cfg(target_os = "linux")]
fn sysfs_brightness() -> Option<u8> {
    let dir = find_backlight_dir()?;
    let read = |f: &str| fs::read_to_string(dir.join(f)).ok().and_then(|s| s.trim().parse::<i64>().ok());
    // actual_brightness e valoarea reală a panoului; brightness e ultima valoare cerută
    let cur = read("actual_brightness").or_else(|| read("brightness"))?;
    pct_of(cur, read("max_brightness")?)
}

#[cfg(target_os = "linux")]
fn get_brightness_state() -> (bool, u8) {
    let desktop = kde_display_get()
        .and_then(|(_, c, m)| pct_of(c, m))
        .or_else(|| kde_legacy_get().and_then(|(c, m)| pct_of(c, m)))
        .or_else(|| gnome_get().map(|v| v.clamp(1, 100) as u8));
    match desktop.or_else(sysfs_brightness) {
        Some(pct) => (true, pct),
        None => (false, 100),
    }
}

// ==========================================
// NETWORK & BLUETOOTH HELPERS
// ==========================================
#[cfg(target_os = "linux")]
fn get_wifi_state() -> (bool, String) {
    let enabled = run_cmd("nmcli", &["radio", "wifi"])
    .map(|s| s.eq_ignore_ascii_case("enabled"))
    .unwrap_or(true);

    // Un singur apel instant (fără scanare Wi-Fi) pentru conexiunea activă
    if let Some(out) = run_cmd("nmcli", &["-t", "-f", "TYPE,STATE,CONNECTION", "dev"]) {
        for line in out.lines() {
            let mut parts = line.splitn(3, ':');
            let dev_type = parts.next().unwrap_or("");
            let state = parts.next().unwrap_or("");
            let conn = parts.next().unwrap_or("").trim();

            if dev_type == "wifi" && state == "connected" && !conn.is_empty() {
                return (true, conn.to_string());
            }
            if dev_type == "ethernet" && state == "connected" {
                return (enabled, if conn.is_empty() { "Ethernet".to_string() } else { conn.to_string() });
            }
        }
    }

    if !enabled {
        (false, "Off".to_string())
    } else {
        (true, "Disconnected".to_string())
    }
}

#[cfg(target_os = "linux")]
fn get_bluetooth_state() -> bool {
    // Citire instantă (<0.05ms) din sysfs rfkill, fără a porni bluetoothctl
    if let Ok(entries) = fs::read_dir("/sys/class/rfkill") {
        let mut found_bt = false;
        for entry in entries.flatten() {
            let p = entry.path();
            if let Ok(kind) = fs::read_to_string(p.join("type")) {
                if kind.trim() == "bluetooth" {
                    found_bt = true;
                    let soft = fs::read_to_string(p.join("soft")).unwrap_or_default();
                    let hard = fs::read_to_string(p.join("hard")).unwrap_or_default();
                    if soft.trim() == "0" && hard.trim() == "0" {
                        return true;
                    }
                }
            }
        }
        if found_bt {
            return false;
        }
    }

    // Fallback doar dacă sistemul nu expune rfkill
    if let Some(out) = run_cmd("bluetoothctl", &["show"]) {
        if let Some(line) = out.lines().find(|l| l.trim().starts_with("Powered:")) {
            return line.contains("yes");
        }
    }
    false
}

// ==========================================
// TAURI COMMANDS
// ==========================================

pub async fn get_quick_system_settings() -> Result<QuickSystemSettings, String> {
    tokio::task::spawn_blocking(move || {
        #[cfg(target_os = "linux")]
        {
            let (volume, muted) = get_audio_state();
            let (has_brightness, brightness) = get_brightness_state();
            let (wifi_enabled, wifi_ssid) = get_wifi_state();
            let bt_enabled = get_bluetooth_state();

            Ok(QuickSystemSettings {
                volume,
                muted,
                has_brightness,
                brightness,
                wifi_enabled,
                wifi_ssid,
                bt_enabled,
            })
        }

        #[cfg(not(target_os = "linux"))]
        {
            Ok(QuickSystemSettings {
                volume: 80,
                muted: false,
                has_brightness: false,
                brightness: 100,
                wifi_enabled: true,
                wifi_ssid: "Connected".to_string(),
               bt_enabled: true,
            })
        }
    })
    .await
    .map_err(|e| e.to_string())?
}
fn set_system_volume_blocking(percent: u8) -> Result<(), String> {
    let clamped = percent.min(100);
    let wp_arg = format!("{}%", clamped);

    if run_cmd_ok("wpctl", &["set-volume", "@DEFAULT_AUDIO_SINK@", &wp_arg]) {
        let _ = run_cmd_ok("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", "0"]);
        return Ok(());
    }
    if run_cmd_ok("pactl", &["set-sink-volume", "@DEFAULT_SINK@", &wp_arg]) {
        let _ = run_cmd_ok("pactl", &["set-sink-mute", "@DEFAULT_SINK@", "0"]);
        return Ok(());
    }
    if run_cmd_ok("amixer", &["sset", "Master", &wp_arg, "unmute"]) {
        return Ok(());
    }

    Err("No supported audio mixer found (wpctl, pactl, amixer)".into())
}

fn toggle_system_mute_blocking(muted: bool) -> Result<(), String> {
    let wp_flag = if muted { "1" } else { "0" };
    if run_cmd_ok("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", wp_flag]) {
        return Ok(());
    }

    let pa_flag = if muted { "1" } else { "0" };
    if run_cmd_ok("pactl", &["set-sink-mute", "@DEFAULT_SINK@", pa_flag]) {
        return Ok(());
    }

    let alsa_flag = if muted { "mute" } else { "unmute" };
    if run_cmd_ok("amixer", &["sset", "Master", alsa_flag]) {
        return Ok(());
    }

    Err("Failed to toggle mute".into())
}

fn set_screen_brightness_blocking(percent: u8) -> Result<(), String> {
    let clamped = percent.clamp(5, 100);

    // 1. Mediul desktop (Plasma, GNOME), care pe Wayland deține luminozitatea
    #[cfg(target_os = "linux")]
    {
        if let Some((path, _, max)) = kde_display_get() {
            // SetBrightness(brightness, flags); flags 0 = cu OSD-ul obișnuit
            if run_cmd_ok("busctl", &["--user", "call", KDE_SB, &path, "org.kde.ScreenBrightness.Display", "SetBrightness", "iu", &value_for(clamped, max), "0"]) {
                return Ok(());
            }
        }
        if let Some((_, max)) = kde_legacy_get() {
            if run_cmd_ok("busctl", &["--user", "call", KDE_PM[0], KDE_PM[1], KDE_PM[2], "setBrightness", "i", &value_for(clamped, max)]) {
                return Ok(());
            }
        }
        if gnome_get().is_some()
            && run_cmd_ok("busctl", &["--user", "set-property", GNOME_POWER[0], GNOME_POWER[1], GNOME_POWER[2], "Brightness", "i", &clamped.to_string()])
        {
            return Ok(());
        }
    }

    let dir = find_backlight_dir();
    let device = dir.as_ref().and_then(|d| d.file_name()).and_then(|n| n.to_str()).map(str::to_string);
    let pct_arg = format!("{}%", clamped);

    // 2. brightnessctl, pe același dispozitiv din care citim (fără -d alegea uneori altul)
    match &device {
        Some(dev) => {
            if run_cmd_ok("brightnessctl", &["-c", "backlight", "-d", dev, "set", &pct_arg]) {
                return Ok(());
            }
        }
        None => {
            if run_cmd_ok("brightnessctl", &["set", &pct_arg]) {
                return Ok(());
            }
        }
    }

    // 3. xbacklight (X11 fallback)
    if run_cmd_ok("xbacklight", &["-set", &clamped.to_string()]) {
        return Ok(());
    }

    // 4. Scriere directă în sysfs dacă userul este în grupul `video`
    if let Some(dir) = dir {
        if let Ok(max_str) = fs::read_to_string(dir.join("max_brightness")) {
            if let Ok(max_val) = max_str.trim().parse::<f32>() {
                let target = ((clamped as f32 / 100.0) * max_val).round() as u32;
                if fs::write(dir.join("brightness"), target.to_string()).is_ok() {
                    return Ok(());
                }
            }
        }
    }

    Err("Could not set brightness (install brightnessctl or check video permissions)".into())
}

fn toggle_wifi_blocking(enabled: bool) -> Result<(), String> {
    let state = if enabled { "on" } else { "off" };
    if run_cmd_ok("nmcli", &["radio", "wifi", state]) {
        return Ok(());
    }

    let rf_action = if enabled { "unblock" } else { "block" };
    if run_cmd_ok("rfkill", &[rf_action, "wifi"]) {
        return Ok(());
    }

    Err("Failed to toggle Wi-Fi (nmcli / rfkill unavailable)".into())
}

fn toggle_bluetooth_blocking(enabled: bool) -> Result<(), String> {
    let rf_action = if enabled { "unblock" } else { "block" };
    let rf_ok = run_cmd_ok("rfkill", &[rf_action, "bluetooth"]);

    let bt_power = if enabled { "on" } else { "off" };
    let bt_ok = run_cmd_ok("bluetoothctl", &["power", bt_power]);

    // Înainte se întorcea Ok chiar dacă nici una dintre comenzi nu mergea, iar UI-ul afișa o stare falsă
    if rf_ok || bt_ok {
        Ok(())
    } else {
        Err("Failed to toggle Bluetooth (rfkill / bluetoothctl unavailable)".into())
    }
}

fn system_power_action_blocking(action: String) -> Result<(), String> {
    // Windows: comenzile native (systemctl/loginctl nu există acolo)
    #[cfg(target_os = "windows")]
    {
        let ok = match action.as_str() {
            "sleep" | "suspend" => run_cmd_ok("rundll32.exe", &["powrprof.dll,SetSuspendState", "0,1,0"]),
            "reboot" => run_cmd_ok("shutdown", &["/r", "/t", "0"]),
            "shutdown" | "poweroff" => run_cmd_ok("shutdown", &["/s", "/t", "0"]),
            _ => return Err(format!("Unknown power action: {}", action)),
        };
        return if ok {
            Ok(())
        } else {
            Err(format!("Failed to execute system power action: {}", action))
        };
    }

    #[cfg(not(target_os = "windows"))]
    let sys_arg = match action.as_str() {
        "sleep" | "suspend" => "suspend",
        "reboot" => "reboot",
        "shutdown" | "poweroff" => "poweroff",
        _ => return Err(format!("Unknown power action: {}", action)),
    };

    #[cfg(not(target_os = "windows"))]
    {
        if run_cmd_ok("systemctl", &[sys_arg]) {
            return Ok(());
        }
        if run_cmd_ok("loginctl", &[sys_arg]) {
            return Ok(());
        }
        Err(format!("Failed to execute system power action: {}", sys_arg))
    }
}

// ==========================================
// COMENZI (async, rulează în afara thread-ului principal)
// ==========================================

pub async fn set_system_volume(percent: u8) -> Result<(), String> {
    run_system_call(move || set_system_volume_blocking(percent)).await
}

pub async fn toggle_system_mute(muted: bool) -> Result<(), String> {
    run_system_call(move || toggle_system_mute_blocking(muted)).await
}

pub async fn set_screen_brightness(percent: u8) -> Result<(), String> {
    run_system_call(move || set_screen_brightness_blocking(percent)).await
}

pub async fn toggle_wifi(enabled: bool) -> Result<(), String> {
    run_system_call(move || toggle_wifi_blocking(enabled)).await
}

pub async fn toggle_bluetooth(enabled: bool) -> Result<(), String> {
    run_system_call(move || toggle_bluetooth_blocking(enabled)).await
}

pub async fn system_power_action(action: String) -> Result<(), String> {
    run_system_call(move || system_power_action_blocking(action)).await
}
