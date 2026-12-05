//! Starea dispozitivului pentru bara din Big Picture: rețea, baterie, controller.

use serde::Serialize;

#[derive(Serialize)]
pub struct BpDeviceStatus {
    pub network_type: String, // "wifi" | "ethernet" | "offline"
    pub network_name: String, // SSID-ul Wi-Fi, "Ethernet" sau "Offline"
    pub wifi_signal: u8,
    pub has_battery: bool,
    pub battery_percent: u8,
    pub is_charging: bool,
    /// Bateria controllerului, dacă driverul o raportează (interfața o arată doar cu un controller conectat)
    pub controller_battery: Option<u8>,
    pub controller_charging: bool,
}

/// Bateria primului controller găsit: (procent, se încarcă).
#[cfg(target_os = "linux")]
pub fn controller_battery() -> (Option<u8>, bool) {
    // Driverele de controller își numesc bateria după ele: ps-controller-battery-* (DualSense / DS4),
    // sony_controller_battery_*, nintendo_switch_controller_battery_*, xpadneo / xone, hid-*-battery (Bluetooth).
    // Mouse-urile Logitech (hidpp_battery_*) au și ele scope=Device, așa că le sărim.
    const NAMES: &[&str] = &["controller", "gamepad", "xpadneo", "xbox", "gip", "dualsense", "wiimote", "hid-"];
    let Ok(entries) = std::fs::read_dir("/sys/class/power_supply") else { return (None, false) };
    let mut found: Vec<(String, u8, bool)> = Vec::new();
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_lowercase();
        if name.starts_with("bat") || name.contains("hidpp") || !NAMES.iter().any(|n| name.contains(n)) {
            continue;
        }
        let base = e.path();
        let read = |f: &str| std::fs::read_to_string(base.join(f)).map(|s| s.trim().to_string()).unwrap_or_default();
        if read("scope") != "Device" {
            continue;
        }
        let pct = read("capacity").parse::<u8>().ok().or_else(|| match read("capacity_level").as_str() {
            "Full" => Some(100),
            "High" => Some(80),
            "Normal" => Some(55),
            "Low" => Some(20),
            "Critical" => Some(5),
            _ => None,
        });
        if let Some(pct) = pct {
            let status = read("status").to_lowercase();
            found.push((name, pct.min(100), status == "charging" || status == "full"));
        }
    }
    found.sort();
    found.into_iter().next().map_or((None, false), |(_, p, c)| (Some(p), c))
}

#[cfg(target_os = "windows")]
pub fn controller_battery() -> (Option<u8>, bool) {
    // XInput (controllerele Xbox), încărcat dinamic: fără dependențe noi la link
    #[repr(C)]
    struct BatteryInfo {
        battery_type: u8,
        battery_level: u8,
    }
    type GetBattery = unsafe extern "system" fn(u32, u8, *mut BatteryInfo) -> u32;
    extern "system" {
        fn LoadLibraryW(name: *const u16) -> *mut std::ffi::c_void;
        fn GetProcAddress(module: *mut std::ffi::c_void, name: *const u8) -> *mut std::ffi::c_void;
    }
    unsafe {
        let dll: Vec<u16> = "xinput1_4.dll\0".encode_utf16().collect();
        let module = LoadLibraryW(dll.as_ptr());
        if module.is_null() {
            return (None, false);
        }
        let proc = GetProcAddress(module, b"XInputGetBatteryInformation\0".as_ptr());
        if proc.is_null() {
            return (None, false);
        }
        let get: GetBattery = std::mem::transmute(proc);
        for user in 0..4u32 {
            let mut info = BatteryInfo { battery_type: 0, battery_level: 0 };
            // 0 = ERROR_SUCCESS; tipul 0 = deconectat, 1 = cu fir (fără baterie de arătat)
            if get(user, 0, &mut info) == 0 && info.battery_type >= 2 {
                let pct = match info.battery_level {
                    0 => 5,
                    1 => 30,
                    2 => 65,
                    _ => 100,
                };
                return (Some(pct), false);
            }
        }
        (None, false)
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn controller_battery() -> (Option<u8>, bool) {
    (None, false)
}

pub async fn get_bp_device_status() -> BpDeviceStatus {
    tokio::task::spawn_blocking(move || {
        // Pe Windows nu citim încă starea reală a rețelei/bateriei (valori neutre)
        #[cfg(target_os = "windows")]
        let (network_type, network_name, wifi_signal, has_battery, battery_percent, is_charging) =
            ("ethernet".to_string(), "Online".to_string(), 0u8, false, 0u8, false);

        #[cfg(not(target_os = "windows"))]
        let mut network_type = "offline".to_string();
        #[cfg(not(target_os = "windows"))]
        let mut network_name = "Offline".to_string();
        #[cfg(not(target_os = "windows"))]
        let mut wifi_signal: u8 = 0;
        #[cfg(not(target_os = "windows"))]
        let mut has_battery = false;
        #[cfg(not(target_os = "windows"))]
        let mut battery_percent: u8 = 0;
        #[cfg(not(target_os = "windows"))]
        let mut is_charging = false;

        #[cfg(target_os = "linux")]
        {
            if let Ok(entries) = std::fs::read_dir("/sys/class/net") {
                for entry in entries.flatten() {
                    let iface = entry.file_name().to_string_lossy().to_string();
                    if iface == "lo"
                        || iface.starts_with("docker")
                        || iface.starts_with("br-")
                        || iface.starts_with("veth")
                        || iface.starts_with("virbr")
                        || iface.starts_with("tun")
                        || iface.starts_with("wg")
                        {
                            continue;
                        }

                        let operstate = std::fs::read_to_string(format!("/sys/class/net/{}/operstate", iface))
                        .unwrap_or_default()
                        .trim()
                        .to_string();

                        if operstate == "up" {
                            let is_wireless = std::path::Path::new(&format!("/sys/class/net/{}/wireless", iface)).exists();
                            if is_wireless {
                                network_type = "wifi".to_string();

                                // 1. Citire instantă a semnalului din /proc/net/wireless (< 0.1ms)
                                if let Ok(wireless_info) = std::fs::read_to_string("/proc/net/wireless") {
                                    for line in wireless_info.lines().skip(2) {
                                        let trimmed = line.trim();
                                        if let Some(rest) = trimmed.strip_prefix(&format!("{}:", iface)) {
                                            let cols: Vec<&str> = rest.split_whitespace().collect();
                                            if let Some(link_str) = cols.get(1) {
                                                let link_val = link_str.trim_end_matches('.').parse::<f32>().unwrap_or(0.0);
                                                wifi_signal = ((link_val / 70.0) * 100.0).round().clamp(0.0, 100.0) as u8;
                                            }
                                            break;
                                        }
                                    }
                                }

                                // 2. Citire instantă SSID cu `iw dev <iface> link` (fără D-Bus / nmcli)
                                let ssid = std::process::Command::new("iw")
                                .args(["dev", &iface, "link"])
                                .output()
                                .ok()
                                .and_then(|o| String::from_utf8(o.stdout).ok())
                                .and_then(|out| {
                                    out.lines()
                                    .find_map(|l| l.trim().strip_prefix("SSID:").map(|s| s.trim().to_string()))
                                })
                                .filter(|s| !s.is_empty())
                                .or_else(|| {
                                    std::process::Command::new("iwgetid")
                                    .args(["-r", &iface])
                                    .output()
                                    .ok()
                                    .and_then(|o| String::from_utf8(o.stdout).ok())
                                    .map(|s| s.trim().to_string())
                                    .filter(|s| !s.is_empty())
                                })
                                .unwrap_or_else(|| "Wi-Fi".to_string());

                                network_name = ssid;
                                break;
                            } else {
                                network_type = "ethernet".to_string();
                                network_name = "Ethernet".to_string();
                            }
                        }
                }
            }

            if let Ok(entries) = std::fs::read_dir("/sys/class/power_supply") {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if name.starts_with("BAT") {
                        let base = format!("/sys/class/power_supply/{}", name);
                        if let Ok(cap_str) = std::fs::read_to_string(format!("{}/capacity", base)) {
                            if let Ok(cap) = cap_str.trim().parse::<u8>() {
                                has_battery = true;
                                battery_percent = cap.min(100);
                                let status = std::fs::read_to_string(format!("{}/status", base))
                                .unwrap_or_default()
                                .trim()
                                .to_lowercase();
                                is_charging = status == "charging" || status == "full";
                                break;
                            }
                        }
                    }
                }
            }
        }


        let (controller_battery, controller_charging) = controller_battery();
        BpDeviceStatus {
            network_type,
            network_name,
            wifi_signal,
            has_battery,
            battery_percent,
            is_charging,
            controller_battery,
            controller_charging,
        }
    })
    .await
    .unwrap_or(BpDeviceStatus {
        network_type: "offline".to_string(),
               network_name: "Offline".to_string(),
               wifi_signal: 0,
               has_battery: false,
               battery_percent: 0,
               is_charging: false,
               controller_battery: None,
               controller_charging: false,
    })
}
