//! Windows: Select (Back / View) + Start ținute ~1,5 s închid emulatorul, ca pe Linux.
//!
//! Controller-ul e citit prin XInput: controllere Xbox și cele prezentate ca Xbox (Steam Input,
//! DS4Windows etc.). Biblioteca e încărcată la rulare, ca aplicația să pornească și fără ea.

use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::time::{Duration, Instant};

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct XInputGamepad {
    buttons: u16,
    left_trigger: u8,
    right_trigger: u8,
    thumb_lx: i16,
    thumb_ly: i16,
    thumb_rx: i16,
    thumb_ry: i16,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct XInputState {
    packet_number: u32,
    gamepad: XInputGamepad,
}

const XINPUT_GAMEPAD_START: u16 = 0x0010;
const XINPUT_GAMEPAD_BACK: u16 = 0x0020;
const ERROR_SUCCESS: u32 = 0;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const STILL_ACTIVE: u32 = 259;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const HOLD: Duration = Duration::from_millis(1500);
const POLL: Duration = Duration::from_millis(25);

type XInputGetState = unsafe extern "system" fn(u32, *mut XInputState) -> u32;

#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn GetExitCodeProcess(process: *mut c_void, code: *mut u32) -> i32;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

fn load_xinput() -> Option<XInputGetState> {
    for dll in ["xinput1_4.dll", "xinput1_3.dll", "xinput9_1_0.dll"] {
        let wide: Vec<u16> = dll.encode_utf16().chain(std::iter::once(0)).collect();
        let module = unsafe { LoadLibraryW(wide.as_ptr()) };
        if module.is_null() {
            continue;
        }
        let proc_addr = unsafe { GetProcAddress(module, b"XInputGetState\0".as_ptr()) };
        if !proc_addr.is_null() {
            return Some(unsafe { std::mem::transmute::<*mut c_void, XInputGetState>(proc_addr) });
        }
    }
    None
}

fn process_alive(pid: u32) -> bool {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return false;
        }
        let mut code = 0u32;
        let ok = GetExitCodeProcess(handle, &mut code) != 0;
        CloseHandle(handle);
        ok && code == STILL_ACTIVE
    }
}

/// Select + Start apăsate pe oricare dintre cele 4 controllere XInput
fn combo_pressed(get_state: XInputGetState) -> bool {
    (0..4).any(|user| {
        let mut state = XInputState::default();
        let rc = unsafe { get_state(user, &mut state) };
        rc == ERROR_SUCCESS
            && state.gamepad.buttons & XINPUT_GAMEPAD_BACK != 0
            && state.gamepad.buttons & XINPUT_GAMEPAD_START != 0
    })
}

/// Urmărește controllerele cât timp procesul `pid` rulează; la combinație apelează `on_combo` o dată.
pub fn watch(pid: u32, on_combo: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        let Some(get_state) = load_xinput() else {
            eprintln!("[NexusDeck] XInput indisponibil: combinația Select + Start nu e activă");
            return;
        };
        let mut held_since: Option<Instant> = None;
        while process_alive(pid) {
            if combo_pressed(get_state) {
                let since = *held_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= HOLD {
                    eprintln!("[NexusDeck] Select + Start: închid emulatorul (pid {})", pid);
                    on_combo();
                    return;
                }
            } else {
                held_since = None;
            }
            std::thread::sleep(POLL);
        }
    });
}

fn taskkill(args: &[&str]) {
    let _ = Command::new("taskkill").args(args).creation_flags(CREATE_NO_WINDOW).output();
}

/// Închide emulatorul politicos (`taskkill` fără /F trimite ferestrelor cererea de închidere, ca
/// butonul X: își salvează memory card-ul și setările), iar dacă nu iese în 8 s, forțat.
pub fn stop_tree(pid: u32) {
    let pid_text = pid.to_string();
    taskkill(&["/T", "/PID", &pid_text]);
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        if !process_alive(pid) {
            return;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    eprintln!("[NexusDeck] emulatorul nu s-a închis în 8 s; îl opresc forțat");
    taskkill(&["/F", "/T", "/PID", &pid_text]);
}
