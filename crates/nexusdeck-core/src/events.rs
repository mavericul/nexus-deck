//! Legătura dintre logica din core și interfață. Core-ul trimite evenimente cu un nume și date
//! serializabile (ex. "game-status-changed"); cine îl folosește decide unde ajung: aplicația Tauri
//! le trimite la WebView cu aceleași nume ca înainte, o interfață nativă le poate trata direct.
use serde::Serialize;
use std::sync::Arc;

type Sink = dyn Fn(&str, serde_json::Value) + Send + Sync;

#[derive(Clone)]
pub struct Events(Arc<Sink>);

impl Events {
    pub fn new(sink: impl Fn(&str, serde_json::Value) + Send + Sync + 'static) -> Self {
        Events(Arc::new(sink))
    }

    /// Fără destinatar (teste, unelte în linia de comandă)
    pub fn none() -> Self {
        Events::new(|_, _| {})
    }

    /// Aceeași formă ca `AppHandle::emit` din Tauri, ca apelurile existente să rămână la fel.
    pub fn emit<S: Serialize>(&self, event: &str, payload: S) -> Result<(), String> {
        let value = serde_json::to_value(payload).map_err(|e| e.to_string())?;
        (self.0)(event, value);
        Ok(())
    }
}

/// Rulează un future din cod sincron. Pe un fir al runtime-ului tokio (ex. `spawn_blocking`)
/// folosește runtime-ul existent; pe un fir obișnuit (monitorul unui joc) pornește unul mic.
pub fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => handle.block_on(fut),
        Err(_) => tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime")
            .block_on(fut),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn emit_passes_name_and_json() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let s = seen.clone();
        let ev = Events::new(move |name, v| s.lock().unwrap().push((name.to_string(), v)));
        #[derive(Serialize)]
        struct P {
            game_id: String,
        }
        ev.emit("game-status-changed", P { game_id: "x".into() }).unwrap();
        let got = seen.lock().unwrap();
        assert_eq!(got[0].0, "game-status-changed");
        assert_eq!(got[0].1["game_id"], "x");
    }

    #[test]
    fn block_on_without_runtime() {
        assert_eq!(block_on(async { 2 + 2 }), 4);
    }
}
