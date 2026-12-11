//! Discord Rich Presence prin IPC-ul local al clientului Discord (fără cont sau rețea):
//! un socket Unix `discord-ipc-N` pe Linux (și în variantele Flatpak / Snap / Vesktop),
//! un named pipe `\\.\pipe\discord-ipc-N` pe Windows.
//!
//! Cadrul: opcode (u32 LE), lungime (u32 LE), JSON. 0 = handshake, 1 = comandă.
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::sync::Mutex;
#[cfg(unix)]
use std::time::Duration;

/// Ce se arată pe Discord în timp ce rulează un joc
#[derive(Debug, Clone, PartialEq)]
pub struct Presence {
    pub title: String,
    /// Începutul sesiunii, în secunde Unix (Discord numără timpul de acolo)
    pub start: u64,
    /// O imagine (URL https) pentru joc; altfel se folosește iconița aplicației
    pub image: Option<String>,
}

#[cfg(unix)]
type Conn = std::os::unix::net::UnixStream;
#[cfg(windows)]
type Conn = std::fs::File;

struct Client {
    conn: Conn,
    client_id: String,
}

static CLIENT: Mutex<Option<Client>> = Mutex::new(None);

#[cfg(unix)]
fn candidates() -> Vec<std::path::PathBuf> {
    let mut bases: Vec<std::path::PathBuf> = Vec::new();
    for var in ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"] {
        if let Ok(v) = std::env::var(var) {
            bases.push(v.into());
        }
    }
    bases.push("/tmp".into());
    let subs = ["", "app/com.discordapp.Discord", "app/com.discordapp.DiscordCanary", "snap.discord", "app/dev.vencord.Vesktop", ".flatpak/dev.vencord.Vesktop/xdg-run"];
    let mut out = Vec::new();
    for b in &bases {
        for s in subs {
            for i in 0..10 {
                out.push(b.join(s).join(format!("discord-ipc-{i}")));
            }
        }
    }
    out
}

#[cfg(unix)]
fn open() -> Option<Conn> {
    candidates().into_iter().find_map(|p| {
        let c = std::os::unix::net::UnixStream::connect(p).ok()?;
        c.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
        c.set_write_timeout(Some(Duration::from_secs(3))).ok()?;
        Some(c)
    })
}

#[cfg(windows)]
fn open() -> Option<Conn> {
    (0..10).find_map(|i| std::fs::OpenOptions::new().read(true).write(true).open(format!(r"\\.\pipe\discord-ipc-{i}")).ok())
}

fn send(conn: &mut Conn, op: u32, payload: &Value) -> std::io::Result<Value> {
    let body = payload.to_string().into_bytes();
    let mut frame = Vec::with_capacity(8 + body.len());
    frame.extend_from_slice(&op.to_le_bytes());
    frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
    frame.extend_from_slice(&body);
    conn.write_all(&frame)?;
    // Răspunsul (READY după handshake, ecoul comenzii după SET_ACTIVITY)
    let mut head = [0u8; 8];
    conn.read_exact(&mut head)?;
    let op_in = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
    let len = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
    if len > 1 << 20 {
        return Err(std::io::Error::other("frame too large"));
    }
    let mut buf = vec![0u8; len];
    conn.read_exact(&mut buf)?;
    if op_in == 2 {
        // CLOSE: Discord a refuzat (ex. client_id greșit)
        return Err(std::io::Error::other(String::from_utf8_lossy(&buf).to_string()));
    }
    Ok(serde_json::from_slice(&buf).unwrap_or(Value::Null))
}

fn connect(client_id: &str) -> Option<Client> {
    let mut conn = open()?;
    send(&mut conn, 0, &json!({ "v": 1, "client_id": client_id })).ok()?;
    Some(Client { conn, client_id: client_id.to_string() })
}

/// Activitatea trimisă la Discord (`None` o șterge)
pub fn activity_json(p: Option<&Presence>) -> Value {
    let Some(p) = p else { return Value::Null };
    let image = p.image.clone().filter(|u| u.starts_with("https://")).unwrap_or_else(|| "nexusdeck".into());
    json!({
        "type": 0,
        "details": p.title,
        "state": "NexusDeck",
        // În lista de membri apare titlul jocului, nu numele aplicației
        "status_display_type": 2,
        "timestamps": { "start": p.start },
        "assets": {
            "large_image": image,
            "large_text": p.title,
            "small_image": "nexusdeck",
            "small_text": "NexusDeck"
        }
    })
}

fn set_blocking(client_id: &str, p: Option<&Presence>) -> Result<(), String> {
    let mut guard = CLIENT.lock().map_err(|e| e.to_string())?;
    if guard.as_ref().is_some_and(|c| c.client_id != client_id) {
        *guard = None;
    }
    // A doua încercare reconectează (Discord a fost repornit între timp)
    for _ in 0..2 {
        if guard.is_none() {
            if p.is_none() {
                return Ok(());
            }
            *guard = connect(client_id);
        }
        let Some(c) = guard.as_mut() else { return Err("Discord is not running".into()) };
        let nonce = format!("{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
        let cmd = json!({ "cmd": "SET_ACTIVITY", "args": { "pid": std::process::id(), "activity": activity_json(p) }, "nonce": nonce });
        match send(&mut c.conn, 1, &cmd) {
            Ok(_) => return Ok(()),
            Err(_) => *guard = None,
        }
    }
    Err("Discord did not answer".into())
}

/// Actualizează prezența pe un fir separat (Discord poate lipsi sau răspunde greu)
pub fn set(client_id: &str, p: Option<Presence>) {
    if client_id.is_empty() {
        return;
    }
    let id = client_id.to_string();
    std::thread::spawn(move || {
        let _ = set_blocking(&id, p.as_ref());
    });
}

/// Închide legătura (Discord șterge singur prezența)
pub fn disconnect() {
    if let Ok(mut g) = CLIENT.lock() {
        *g = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_shape() {
        let p = Presence { title: "Hades II".into(), start: 100, image: Some("https://x/y.jpg".into()) };
        let a = activity_json(Some(&p));
        assert_eq!(a["details"], "Hades II");
        assert_eq!(a["timestamps"]["start"], 100);
        assert_eq!(a["assets"]["large_image"], "https://x/y.jpg");
        let local = Presence { image: Some("/home/me/cover.png".into()), ..p };
        assert_eq!(activity_json(Some(&local))["assets"]["large_image"], "nexusdeck");
        assert!(activity_json(None).is_null());
    }

    /// Un server IPC de test: handshake + SET_ACTIVITY
    #[cfg(unix)]
    #[test]
    fn talks_to_ipc_socket() {
        use std::os::unix::net::UnixListener;
        let dir = std::env::temp_dir().join(format!("nd_discord_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("discord-ipc-0");
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut got = Vec::new();
            for _ in 0..2 {
                let mut head = [0u8; 8];
                s.read_exact(&mut head).unwrap();
                let len = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
                let mut buf = vec![0u8; len];
                s.read_exact(&mut buf).unwrap();
                got.push((u32::from_le_bytes([head[0], head[1], head[2], head[3]]), serde_json::from_slice::<Value>(&buf).unwrap()));
                let reply = br#"{"evt":"READY"}"#;
                s.write_all(&1u32.to_le_bytes()).unwrap();
                s.write_all(&(reply.len() as u32).to_le_bytes()).unwrap();
                s.write_all(reply).unwrap();
            }
            got
        });
        let mut conn = std::os::unix::net::UnixStream::connect(&path).unwrap();
        send(&mut conn, 0, &json!({ "v": 1, "client_id": "123" })).unwrap();
        let p = Presence { title: "Celeste".into(), start: 5, image: None };
        send(&mut conn, 1, &json!({ "cmd": "SET_ACTIVITY", "args": { "pid": 1, "activity": activity_json(Some(&p)) }, "nonce": "1" })).unwrap();
        let got = server.join().unwrap();
        assert_eq!(got[0].0, 0);
        assert_eq!(got[0].1["client_id"], "123");
        assert_eq!(got[1].1["args"]["activity"]["details"], "Celeste");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
