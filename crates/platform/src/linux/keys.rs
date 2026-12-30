//! Keyboard shortcut dispatch on Linux via IPC (`smooth --key <action>`) and optional X11 grabs.
use crate::Post;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU8};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    Win,
    App(usize, bool),
    Quick,
    System,
    Notifications,
    Tray,
    Search,
    Clips,
    Sound,
    Switch(bool),
    SwitchApp(bool),
    SwitchDone,
    SwitchKey(u16),
    VolumeUp,
    VolumeDown,
    Mute,
    Language,
    Lock(bool, bool),
    Native(u16, bool),
}

pub static WIN_ONLY: AtomicBool = AtomicBool::new(false);
pub static WIN: AtomicBool = AtomicBool::new(false);
pub static THEIR_START: AtomicBool = AtomicBool::new(false);
pub static ALT_TAB: AtomicBool = AtomicBool::new(false);
pub static SAME_APP: AtomicBool = AtomicBool::new(false);
pub static VOLUME: AtomicBool = AtomicBool::new(false);
pub static CLIPS: AtomicBool = AtomicBool::new(false);
pub static SEARCH: AtomicBool = AtomicBool::new(false);
pub static NOTES: AtomicBool = AtomicBool::new(false);
pub static LANGUAGE: AtomicU8 = AtomicU8::new(0);
pub static LOCKS: AtomicBool = AtomicBool::new(false);
pub static SWITCHING: AtomicBool = AtomicBool::new(false);

static POST: OnceLock<Mutex<Option<Post<Key>>>> = OnceLock::new();

pub fn since_snip() -> Option<u64> {
    None
}

pub fn paste() {
    crate::util::thread("paste", || {
        std::thread::sleep(std::time::Duration::from_millis(60));
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            let _ = Command::new("wtype").args(["-M", "ctrl", "v", "-m", "ctrl"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        } else {
            let _ = Command::new("xdotool").args(["key", "--clearmodifiers", "ctrl+v"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        }
    });
}

pub struct Right;

impl Right {
    pub fn earn() -> Right {
        Right
    }
}

pub fn busy() -> bool {
    false
}

pub fn pasting_by_hand() -> bool {
    false
}

pub fn send_key(k: Key) {
    if let Some(cell) = POST.get() {
        if let Ok(g) = cell.lock() {
            if let Some(p) = g.as_ref() {
                p(k);
            }
        }
    }
}

pub fn dispatch_action(name: &str) -> bool {
    let k = match name.trim().to_ascii_lowercase().as_str() {
        "start" | "win" => Key::Win,
        "search" => Key::Search,
        "quick" => Key::Quick,
        "notes" | "notifications" => Key::Notifications,
        "clips" | "clipboard" => Key::Clips,
        "sound" | "volume" => Key::Sound,
        "switch" | "switcher" => Key::Switch(false),
        "tray" => Key::Tray,
        _ => return false,
    };
    send_key(k);
    true
}

pub fn start(post: Post<Key>) {
    let cell = POST.get_or_init(|| Mutex::new(None));
    if let Ok(mut g) = cell.lock() {
        *g = Some(post);
    }
}

pub fn stop() {
    if let Some(cell) = POST.get() {
        if let Ok(mut g) = cell.lock() {
            *g = None;
        }
    }
}
