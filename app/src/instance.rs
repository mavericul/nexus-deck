// O singură instanță, ca tauri_plugin_single_instance din aplicație: a doua pornire trimite
// cererea primei instanțe (un socket Unix în XDG_RUNTIME_DIR) și se închide. O scurtătură de joc
// (`--launch <id>`) pornește doar jocul; altfel fereastra existentă revine în față.

use crate::*;

/// Ce cere a doua pornire
fn request() -> String {
    match nexusdeck_core::shortcuts::launch_id_from_args(std::env::args()) {
        Some(id) => format!("launch {id}\n"),
        // Acțiunea „Big Picture” din meniul aplicației (nexusdeck.desktop)
        None if std::env::args().any(|a| a == "--bp") => "bp\n".into(),
        None => "show\n".into(),
    }
}

#[cfg(unix)]
fn socket_path() -> std::path::PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    dir.join("nexusdeck-slint.sock")
}

/// Pe Windows (fără socket Unix): un port TCP pe 127.0.0.1, scris într-un fișier din configurare
#[cfg(not(unix))]
fn port_path() -> std::path::PathBuf {
    library::config_dir().join("instance.port")
}

/// true: există deja o instanță, căreia i s-a trimis cererea (procesul acesta se oprește)
#[cfg(unix)]
pub fn forward() -> bool {
    use std::io::Write;
    match std::os::unix::net::UnixStream::connect(socket_path()) {
        Ok(mut s) => s.write_all(request().as_bytes()).is_ok(),
        Err(_) => false,
    }
}

#[cfg(not(unix))]
pub fn forward() -> bool {
    use std::io::Write;
    let Some(port) = std::fs::read_to_string(port_path()).ok().and_then(|p| p.trim().parse::<u16>().ok()) else { return false };
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    match std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(400)) {
        Ok(mut s) => s.write_all(request().as_bytes()).is_ok(),
        Err(_) => false,
    }
}

/// Citește o cerere (cel mult o linie scurtă, un id de joc) și o execută pe firul UI
fn serve(weak: &slint::Weak<AppWindow>, stream: impl std::io::Read) {
    use std::io::BufRead;
    let mut line = String::new();
    if std::io::BufReader::new(stream.take(512)).read_line(&mut line).is_err() {
        return;
    }
    let line = line.trim().to_string();
    let weak = weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        let Some(ui) = weak.upgrade() else { return };
        match line.split_once(' ') {
            Some(("launch", id)) => launch_by_id(&ui, id),
            _ if line == "bp" => {
                show_window(&ui);
                if ui.global::<Desk>().get_active() {
                    crate::desktop::enter_big_picture(&ui);
                }
            }
            _ => show_window(&ui),
        }
    });
}

/// Ascultă cererile instanțelor următoare
#[cfg(unix)]
pub fn listen(ui: &AppWindow) {
    let path = socket_path();
    // Un socket rămas de la o pornire care s-a oprit brusc
    let _ = std::fs::remove_file(&path);
    let Ok(listener) = std::os::unix::net::UnixListener::bind(&path) else { return };
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            serve(&weak, stream);
        }
    });
}

#[cfg(not(unix))]
pub fn listen(ui: &AppWindow) {
    let Ok(listener) = std::net::TcpListener::bind(("127.0.0.1", 0)) else { return };
    let Ok(addr) = listener.local_addr() else { return };
    let _ = std::fs::create_dir_all(library::config_dir());
    let _ = std::fs::write(port_path(), addr.port().to_string());
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            serve(&weak, stream);
        }
    });
}

#[cfg(unix)]
pub fn cleanup() {
    let _ = std::fs::remove_file(socket_path());
}

#[cfg(not(unix))]
pub fn cleanup() {
    let _ = std::fs::remove_file(port_path());
}

/// Fereastra iese din tray / din minimizare
pub fn show_window(ui: &AppWindow) {
    let _ = ui.show();
    ui.window().set_minimized(false);
}

/// launchGameById: jocul cerut de o scurtătură
pub fn launch_by_id(ui: &AppWindow, id: &str) {
    if id.is_empty() {
        return;
    }
    if with_state(|s| s.game(id).is_some()).unwrap_or(false) {
        launch(ui, id);
    } else {
        let msg = trv("shortcut.not_found", &[("id", id)]);
        if desktop::is_active() {
            desktop::dtoast(ui, &msg, 2);
        } else {
            toast(ui, &msg);
        }
    }
}

/// Jocul din `--launch <id>` al primei porniri, după ce s-a încărcat biblioteca
pub fn pending_launch(ui: &AppWindow) {
    if let Some(id) = nexusdeck_core::shortcuts::launch_id_from_args(std::env::args()) {
        launch_by_id(ui, &id);
    }
}
