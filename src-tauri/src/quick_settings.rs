//! Setările rapide din Big Picture (volum, luminozitate, Wi-Fi, Bluetooth, power).
//! Logica e în `nexusdeck_core::quick_settings`; aici sunt doar comenzile Tauri.
use nexusdeck_core::quick_settings as core;
#[allow(unused_imports)]
use nexusdeck_core::quick_settings::*;

#[tauri::command]
pub async fn get_quick_system_settings() -> Result<QuickSystemSettings, String> {
    core::get_quick_system_settings().await
}

#[tauri::command]
pub async fn set_system_volume(percent: u8) -> Result<(), String> {
    core::set_system_volume(percent).await
}

#[tauri::command]
pub async fn toggle_system_mute(muted: bool) -> Result<(), String> {
    core::toggle_system_mute(muted).await
}

#[tauri::command]
pub async fn set_screen_brightness(percent: u8) -> Result<(), String> {
    core::set_screen_brightness(percent).await
}

#[tauri::command]
pub async fn toggle_wifi(enabled: bool) -> Result<(), String> {
    core::toggle_wifi(enabled).await
}

#[tauri::command]
pub async fn toggle_bluetooth(enabled: bool) -> Result<(), String> {
    core::toggle_bluetooth(enabled).await
}

#[tauri::command]
pub async fn system_power_action(action: String) -> Result<(), String> {
    core::system_power_action(action).await
}
