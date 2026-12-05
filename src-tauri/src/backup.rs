//! Backup-urile salvărilor.
//! Logica e în `nexusdeck_core::backup`; aici sunt doar comenzile Tauri.
use nexusdeck_core::backup as core;
#[allow(unused_imports)]
use nexusdeck_core::backup::*;

#[tauri::command]
pub async fn create_game_backup(
    game_id: String,
    save_path: String,
    label: Option<String>,
) -> Result<BackupEntry, String> {
    core::create_game_backup(game_id, save_path, label).await
}

#[tauri::command]
pub async fn auto_backup_before_launch(
    game_id: String,
    save_path: String,
    keep: Option<usize>,
) -> Result<Option<BackupEntry>, String> {
    core::auto_backup_before_launch(game_id, save_path, keep).await
}

#[tauri::command]
pub async fn list_game_backups(game_id: String) -> Result<Vec<BackupEntry>, String> {
    core::list_game_backups(game_id).await
}

#[tauri::command]
pub async fn restore_game_backup(
    game_id: String,
    backup_id: String,
    save_path: String,
) -> Result<(), String> {
    core::restore_game_backup(game_id, backup_id, save_path).await
}

#[tauri::command]
pub async fn delete_game_backup(game_id: String, backup_id: String) -> Result<(), String> {
    core::delete_game_backup(game_id, backup_id).await
}

#[tauri::command]
pub fn get_backup_folder() -> BackupFolderInfo {
    core::get_backup_folder()
}

#[tauri::command]
pub async fn set_backup_folder(path: Option<String>) -> Result<BackupFolderChange, String> {
    core::set_backup_folder(path).await
}

#[tauri::command]
pub async fn detect_game_save_path(
    wine_prefix: Option<String>,
    steam_app_id: Option<String>,
    system: Option<String>,
    emulator: Option<String>,
) -> Result<Option<String>, String> {
    core::detect_game_save_path(wine_prefix, steam_app_id, system, emulator).await
}
