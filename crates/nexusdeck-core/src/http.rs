//! Clientul HTTP comun (aceleași setări ca al aplicației Tauri), pentru codul care nu primește
//! unul din afară (ex. sincronizarea salvărilor GOG la lansare).
use std::sync::OnceLock;
use std::time::Duration;

pub fn client() -> reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .user_agent("NexusDeck-Launcher/1.0")
                .connect_timeout(Duration::from_secs(15))
                .timeout(Duration::from_secs(300))
                .build()
                .unwrap_or_default()
        })
        .clone()
}

static APP_VERSION: OnceLock<String> = OnceLock::new();

/// Versiunea aplicației, pentru User-Agent (o setează aplicația la pornire)
pub fn set_app_version(version: &str) {
    let _ = APP_VERSION.set(version.to_string());
}

/// Clientul pentru cereri scurte către API-uri (Steam, ProtonDB, PCGamingWiki, GOG, coperți):
/// timeout de 10 s, User-Agent cu versiunea aplicației
pub fn api_client() -> reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            let version = APP_VERSION.get().map(String::as_str).unwrap_or(env!("CARGO_PKG_VERSION"));
            reqwest::Client::builder()
                .user_agent(format!("NexusDeck/{} (Linux Game Launcher)", version))
                .timeout(Duration::from_secs(10))
                .build()
                .unwrap_or_default()
        })
        .clone()
}
