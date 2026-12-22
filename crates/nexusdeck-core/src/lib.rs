//! Logica NexusDeck fără interfață: biblioteca, Steam / Epic / GOG, emulare, Dashboard,
//! scurtături, info despre jocuri, sunete. Folosită de aplicația Tauri (1.x) și, mai târziu,
//! de interfața nativă (2.0). Nimic de aici nu depinde de Tauri sau de WebView.

pub mod appdata;
pub mod backup;
pub mod covers;
pub mod dashboard;
pub mod device;
pub mod discord;
pub mod emulation;
pub mod epic;
pub mod epic_cloud;
pub mod epic_install;
pub mod epic_store;
pub mod events;
pub mod fsutil;
pub mod gameinfo;
pub mod gog;
pub mod itch;
pub mod amazon;
pub mod launchers;
pub mod gog_cloud;
pub mod hltb;
pub mod http;
pub mod launch;
pub mod launch_log;
pub mod library;
pub mod metadata;
pub mod profile;
pub mod quick_settings;
pub mod runner_install;
pub mod runners;
pub mod savepaths;
pub mod shortcuts;
pub mod steam;
pub mod steam_history;
pub mod sysdeps;
pub mod throttle;
pub mod uisound;
pub mod wine_tools;

#[cfg(target_os = "linux")]
pub mod exit_combo;
#[cfg(target_os = "windows")]
pub mod exit_combo_windows;
