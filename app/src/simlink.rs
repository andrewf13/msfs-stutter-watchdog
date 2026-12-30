//! Asks the sim whether you're flying or in a menu, and which aircraft you're in.
//! Without an answer the watchdog still works; it just can't leave menus out.

use crate::win::wide;
use std::ffi::{c_char, c_void, CString};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

#[derive(Clone, Debug, Default)]
pub struct Answer {
    pub flying: Option<bool>,
    pub aircraft: String,
}

pub struct SimLink {
    answer: Arc<Mutex<Answer>>,
    stop: Arc<AtomicBool>,
}

type Handle = *mut c_void;
type Open = unsafe extern "system" fn(*mut Handle, *const c_char, Handle, u32, Handle, u32) -> i32;
type Close = unsafe extern "system" fn(Handle) -> i32;
type Define = unsafe extern "system" fn(Handle, u32, *const c_char, *const c_char, u32, f32, u32) -> i32;
type Request = unsafe extern "system" fn(Handle, u32, u32, u32, u32, u32, u32, u32, u32) -> i32;
type Next = unsafe extern "system" fn(Handle, *mut *const u8, *mut u32) -> i32;

#[derive(Clone, Copy)]
struct Library {
    open: Open,
    close: Close,
    define: Define,
    request: Request,
    next: Next,
}

fn load(dll: &Path) -> Option<Library> {
    unsafe {
        let module = LoadLibraryW(wide(dll.to_str()?).as_ptr());
        if module.is_null() {
            return None;
        }
        let find = |name: &[u8]| GetProcAddress(module, name.as_ptr());
        Some(Library {
            open: std::mem::transmute::<_, Open>(find(b"SimConnect_Open\0")?),
            close: std::mem::transmute::<_, Close>(find(b"SimConnect_Close\0")?),
            define: std::mem::transmute::<_, Define>(find(b"SimConnect_AddToDataDefinition\0")?),
            request: std::mem::transmute::<_, Request>(find(b"SimConnect_RequestDataOnSimObject\0")?),
            next: std::mem::transmute::<_, Next>(find(b"SimConnect_GetNextDispatch\0")?),
        })
    }
}

pub fn loads(dll: &Path) -> bool {
    load(dll).is_some()
}

// From SimConnect.h.
const FLOAT64: u32 = 4;
const STRING256: u32 = 9;
const EVERY_SECOND: u32 = 4;
const UNUSED: u32 = u32::MAX;
const RECV_QUIT: u32 = 3;
const RECV_DATA: u32 = 8;
const DATA_AT: usize = 40;

/// The sim's CAMERA STATE. Menus, the world map, hangars, loading and cutscenes aren't flying.
fn is_flying(camera: f64) -> bool {
    matches!(camera as i32, 1..=8 | 15..=18 | 20..=26 | 28 | 31)
}

impl SimLink {
    pub fn start(dll: &Path) -> Self {
        let link = SimLink { answer: Arc::default(), stop: Arc::default() };
        let (answer, stop, dll) = (link.answer.clone(), link.stop.clone(), dll.to_path_buf());
        // Its own thread: connecting can hang for a while when the sim is busy loading.
        std::thread::spawn(move || {
            let Some(lib) = load(&dll) else { return };
            while !stop.load(Ordering::Relaxed) {
                talk(lib, &answer, &stop);
                *answer.lock().unwrap() = Answer::default();
                for _ in 0..20 {
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(250));
                }
            }
        });
        link
    }

    pub fn answer(&self) -> Answer {
        self.answer.lock().unwrap().clone()
    }
}

impl Drop for SimLink {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Connects and listens until the sim quits.
fn talk(lib: Library, answer: &Mutex<Answer>, stop: &AtomicBool) {
    let null = std::ptr::null_mut();
    let text = |s: &str| CString::new(s).unwrap();
    unsafe {
        let mut sim: Handle = null;
        if (lib.open)(&mut sim, text("Stutter Watchdog").as_ptr(), null, 0, null, 0) != 0 {
            return;
        }
        (lib.define)(sim, 0, text("CAMERA STATE").as_ptr(), text("Enum").as_ptr(), FLOAT64, 0.0, UNUSED);
        (lib.define)(sim, 0, text("TITLE").as_ptr(), std::ptr::null(), STRING256, 0.0, UNUSED);
        (lib.request)(sim, 0, 0, 0, EVERY_SECOND, 0, 0, 0, 0);
        'listening: while !stop.load(Ordering::Relaxed) {
            let (mut message, mut size) = (std::ptr::null::<u8>(), 0u32);
            while (lib.next)(sim, &mut message, &mut size) == 0 && !message.is_null() {
                let id = message.add(8).cast::<u32>().read_unaligned();
                if id == RECV_QUIT {
                    break 'listening;
                }
                if id == RECV_DATA && size as usize >= DATA_AT + 8 + 256 {
                    let camera = message.add(DATA_AT).cast::<f64>().read_unaligned();
                    let title = std::slice::from_raw_parts(message.add(DATA_AT + 8), 256);
                    let title = String::from_utf8_lossy(&title[..title.iter().position(|b| *b == 0).unwrap_or(256)]).trim().to_string();
                    *answer.lock().unwrap() = Answer { flying: Some(is_flying(camera)), aircraft: title };
                }
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        (lib.close)(sim);
    }
}
