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
