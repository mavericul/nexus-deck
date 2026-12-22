// Notificări de sistem (descărcări, instalări, versiune nouă NexusDeck), doar cât fereastra nu e
// în prim-plan: cu NexusDeck deschis în față, ajunge notificarea din aplicație. Se pot opri din
// Launcher Config → General („sysNotify” în nexusdeck_ui_config).
use crate::AppWindow;

fn enabled() -> bool {
    crate::ui_settings::load().json("nexusdeck_ui_config").and_then(|c| c["sysNotify"].as_bool()).unwrap_or(true)
}

/// Trimite notificarea dacă e pornită și fereastra nu e în prim-plan
pub fn send(ui: &AppWindow, title: &str, body: &str) {
    if crate::window_active(ui) || !enabled() {
        return;
    }
    let (title, body) = (title.to_string(), crate::core_msgs::localize(body));
    std::thread::spawn(move || {
        if let Err(e) = show(&title, &body) {
            eprintln!("[nexusdeck] notificare: {e}");
        }
    });
}

#[cfg(target_os = "linux")]
fn show(title: &str, body: &str) -> Result<(), String> {
    use gtk::gio;
    use gtk::glib::{self, ToVariant};
    use std::collections::HashMap;
    let conn = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>).map_err(|e| e.to_string())?;
    let icon = crate::desktop::menuentry::icon_path()
        .filter(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "nexusdeck".into());
    let mut hints: HashMap<String, glib::Variant> = HashMap::new();
    hints.insert("desktop-entry".into(), "nexusdeck".to_variant());
    let params = ("NexusDeck", 0u32, icon, title, body, Vec::<String>::new(), hints, -1i32).to_variant();
    conn.call_sync(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        "org.freedesktop.Notifications",
        "Notify",
        Some(&params),
        None,
        gio::DBusCallFlags::NONE,
        5000,
        None::<&gio::Cancellable>,
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

#[cfg(windows)]
fn show(title: &str, body: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    // Toast prin WinRT din PowerShell (fără biblioteci în plus); textul trece prin variabile de
    // mediu, deci nu poate ieși din șirul scriptului
    const SCRIPT: &str = r#"
[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] > $null
[Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] > $null
$x = [Windows.UI.Notifications.ToastNotificationManager]::GetTemplateContent([Windows.UI.Notifications.ToastTemplateType]::ToastText02)
$t = $x.GetElementsByTagName('text')
$t.Item(0).AppendChild($x.CreateTextNode($env:ND_TITLE)) > $null
$t.Item(1).AppendChild($x.CreateTextNode($env:ND_BODY)) > $null
$id = '{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe'
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($id).Show([Windows.UI.Notifications.ToastNotification]::new($x))
"#;
    std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", SCRIPT])
        .env("ND_TITLE", title)
        .env("ND_BODY", body)
        .creation_flags(0x0800_0000)
        .status()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(not(any(target_os = "linux", windows)))]
fn show(_title: &str, _body: &str) -> Result<(), String> {
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    /// Manual: `dbus-run-session -- sh -c 'dbus-monitor & cargo test notify -- --ignored'`
    #[test]
    #[ignore]
    fn sends_on_session_bus() {
        let _ = super::show("Titlu", "Corp");
    }
}
