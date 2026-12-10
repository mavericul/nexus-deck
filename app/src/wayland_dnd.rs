//! Fișierele trase peste fereastră pe Wayland.
//!
//! winit 0.30 trimite `DroppedFile` doar pe X11, Windows și macOS. Pe Wayland, aplicația deschide
//! o a doua conexiune peste același `wl_display` (cel al lui winit), cu propria coadă de evenimente,
//! și ascultă de `wl_data_device`: acceptă `text/uri-list` la intrarea cursorului, iar la drop
//! citește lista de fișiere și o dă mai departe. Coada e citită pe un fir separat.

use std::collections::HashMap;
use std::io::Read;
use std::os::fd::AsFd;
use std::path::PathBuf;

use wayland_client::backend::{Backend, ObjectId};
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{event_created_child, Connection, Dispatch, Proxy, QueueHandle};

const URI_LIST: &str = "text/uri-list";

#[derive(Default)]
struct State {
    seats: Vec<WlSeat>,
    manager: Option<WlDataDeviceManager>,
    /// câte un dispozitiv pentru fiecare seat (și pentru cele apărute după pornire)
    devices: Vec<WlDataDevice>,
    /// tipurile MIME anunțate de fiecare ofertă
    mimes: HashMap<ObjectId, Vec<String>>,
    /// oferta de sub cursor (acceptată)
    current: Option<WlDataOffer>,
    /// oferta lăsată peste fereastră, de citit după dispatch
    dropped: Option<WlDataOffer>,
}

impl Dispatch<WlRegistry, ()> for State {
    fn event(state: &mut Self, registry: &WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_registry::Event::Global { name, interface, version } = event {
            match interface.as_str() {
                "wl_seat" => state.seats.push(registry.bind::<WlSeat, _, _>(name, version.min(5), qh, ())),
                "wl_data_device_manager" => state.manager = Some(registry.bind::<WlDataDeviceManager, _, _>(name, version.min(3), qh, ())),
                _ => {}
            }
        }
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn event(_: &mut Self, _: &WlSeat, _: wayland_client::protocol::wl_seat::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlDataDeviceManager, ()> for State {
    fn event(_: &mut Self, _: &WlDataDeviceManager, _: wayland_client::protocol::wl_data_device_manager::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlDataOffer, ()> for State {
    fn event(state: &mut Self, offer: &WlDataOffer, event: wl_data_offer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            state.mimes.entry(offer.id()).or_default().push(mime_type);
        }
    }
}

impl Dispatch<WlDataDevice, ()> for State {
    fn event(state: &mut Self, _: &WlDataDevice, event: wl_data_device::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_data_device::Event::DataOffer { id } => {
                state.mimes.insert(id.id(), Vec::new());
            }
            wl_data_device::Event::Enter { serial, id, .. } => {
                let Some(offer) = id else { return };
                let files = state.mimes.get(&offer.id()).is_some_and(|m| m.iter().any(|t| t == URI_LIST));
                if files {
                    offer.accept(serial, Some(URI_LIST.into()));
                    if offer.version() >= 3 {
                        offer.set_actions(DndAction::Copy, DndAction::Copy);
                    }
                    state.current = Some(offer);
                } else {
                    offer.accept(serial, None);
                    forget(state, &offer);
                }
            }
            wl_data_device::Event::Leave => {
                if let Some(offer) = state.current.take() {
                    forget(state, &offer);
                }
            }
            wl_data_device::Event::Drop => {
                state.dropped = state.current.take();
            }
            // ofertele clipboard-ului nu ne trebuie (clipboard-ul îl are Slint)
            wl_data_device::Event::Selection { id: Some(offer) } => forget(state, &offer),
            _ => {}
        }
    }

    event_created_child!(State, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ()),
    ]);
}

fn forget(state: &mut State, offer: &WlDataOffer) {
    state.mimes.remove(&offer.id());
    offer.destroy();
}

/// Căile locale dintr-un `text/uri-list` (file:///…, cu %20 etc.)
fn parse_uri_list(text: &str) -> Vec<PathBuf> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| l.strip_prefix("file://"))
        // „file://host/cale”: calea începe la primul „/”
        .filter_map(|rest| rest.find('/').map(|i| &rest[i..]))
        .map(|p| PathBuf::from(percent_decode(p)))
        .collect()
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Pornește ascultarea pe `display` (pointerul `wl_display` al lui winit). `on_file` e apelat pe
/// firul de ascultare, pentru primul fișier din fiecare drop.
///
/// # Safety
/// `display` trebuie să fie un `wl_display` valid care trăiește cât aplicația.
pub unsafe fn start(display: *mut std::ffi::c_void, on_file: impl Fn(PathBuf) + Send + 'static) {
    let backend = unsafe { Backend::from_foreign_display(display.cast()) };
    let conn = Connection::from_backend(backend);
    std::thread::spawn(move || {
        let mut queue = conn.new_event_queue::<State>();
        let qh = queue.handle();
        conn.display().get_registry(&qh, ());
        let mut state = State::default();
        if queue.roundtrip(&mut state).is_err() {
            return;
        }
        let Some(manager) = state.manager.clone() else { return };
        loop {
            // seat-urile noi (inclusiv cele apărute după pornire) primesc un dispozitiv
            while state.devices.len() < state.seats.len() {
                let seat = state.seats[state.devices.len()].clone();
                state.devices.push(manager.get_data_device(&seat, &qh, ()));
            }
            let _ = conn.flush();
            if queue.blocking_dispatch(&mut state).is_err() {
                return;
            }
            let Some(offer) = state.dropped.take() else { continue };
            let Ok((mut reader, writer)) = std::io::pipe() else {
                forget(&mut state, &offer);
                continue;
            };
            offer.receive(URI_LIST.into(), writer.as_fd());
            drop(writer);
            let _ = conn.flush();
            let mut text = String::new();
            let _ = reader.read_to_string(&mut text);
            if offer.version() >= 3 {
                offer.finish();
            }
            forget(&mut state, &offer);
            let _ = conn.flush();
            if let Some(path) = parse_uri_list(&text).into_iter().next() {
                on_file(path);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_lists() {
        let list = "# comentariu\r\nfile:///home/a/Games/My%20Game/start.sh\r\nfile://host/tmp/x.exe\r\nhttps://example.com/a\r\n";
        assert_eq!(parse_uri_list(list), vec![PathBuf::from("/home/a/Games/My Game/start.sh"), PathBuf::from("/tmp/x.exe")]);
        assert_eq!(percent_decode("a%2"), "a%2");
        assert_eq!(percent_decode("%C8%98a"), "Șa");
    }
}
