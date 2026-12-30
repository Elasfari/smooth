//! Everything the shell asks of the OS, one module per feature.
//!
//! Slow or blocking calls run on worker threads and report back through a `Post` closure.
//! Nothing here knows about the interface.
pub mod agents;
#[cfg_attr(not(windows), path = "linux/apps.rs")]
pub mod apps;
#[cfg_attr(not(windows), path = "linux/ask.rs")]
pub mod ask;
#[cfg_attr(not(windows), path = "linux/audio.rs")]
pub mod audio;
#[cfg_attr(not(windows), path = "linux/badges.rs")]
pub mod badges;
#[cfg_attr(not(windows), path = "linux/calendars.rs")]
pub mod calendars;
#[cfg_attr(not(windows), path = "linux/clipboard.rs")]
pub mod clipboard;
pub mod copilot;
#[cfg(windows)]
mod counters;
#[cfg_attr(not(windows), path = "linux/desks.rs")]
pub mod desks;
#[cfg_attr(not(windows), path = "linux/downloads.rs")]
pub mod downloads;
#[cfg_attr(not(windows), path = "linux/drives.rs")]
pub mod drives;
#[cfg_attr(not(windows), path = "linux/files.rs")]
pub mod files;
#[cfg(windows)]
mod gpu;
#[cfg(windows)]
mod headset;
#[cfg_attr(not(windows), path = "linux/hotspot.rs")]
pub mod hotspot;
#[cfg_attr(not(windows), path = "linux/image.rs")]
pub mod image;
#[cfg_attr(not(windows), path = "linux/indicator.rs")]
pub mod indicator;
#[cfg_attr(not(windows), path = "linux/jumps.rs")]
pub mod jumps;
#[cfg_attr(not(windows), path = "linux/keyboard.rs")]
pub mod keyboard;
#[cfg_attr(not(windows), path = "linux/keys.rs")]
pub mod keys;
#[cfg_attr(not(windows), path = "linux/media.rs")]
pub mod media;
#[cfg_attr(not(windows), path = "linux/net.rs")]
pub mod net;
#[cfg_attr(not(windows), path = "linux/night.rs")]
pub mod night;
#[cfg_attr(not(windows), path = "linux/notify.rs")]
pub mod notify;
#[cfg_attr(not(windows), path = "linux/ocr.rs")]
pub mod ocr;
pub mod opencode;
#[cfg_attr(not(windows), path = "linux/place.rs")]
pub mod place;
#[cfg_attr(not(windows), path = "linux/power.rs")]
pub mod power;
#[cfg_attr(not(windows), path = "linux/privacy.rs")]
pub mod privacy;
#[cfg_attr(not(windows), path = "linux/sqlite.rs")]
pub mod sqlite;
#[cfg_attr(not(windows), path = "linux/stats.rs")]
pub mod stats;
#[cfg_attr(not(windows), path = "linux/taskbar.rs")]
pub mod taskbar;
#[cfg_attr(not(windows), path = "linux/tray.rs")]
pub mod tray;
#[cfg_attr(not(windows), path = "linux/util.rs")]
pub mod util;
#[cfg_attr(not(windows), path = "linux/vault.rs")]
pub mod vault;
#[cfg_attr(not(windows), path = "linux/vpn.rs")]
pub mod vpn;
#[cfg_attr(not(windows), path = "linux/wallpaper.rs")]
pub mod wallpaper;
#[cfg_attr(not(windows), path = "linux/web.rs")]
pub mod web;
#[cfg_attr(not(windows), path = "linux/wins.rs")]
pub mod wins;

#[cfg(any(not(windows), test))]
#[path = "linux/parse.rs"]
pub mod linux_parse;

use std::sync::Arc;

/// How a worker thread reports back.
pub type Post<T> = Arc<dyn Fn(T) + Send + Sync>;

/// Cross-platform integer screen rectangle used by tray/taskbar APIs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IntRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[cfg(windows)]
impl From<IntRect> for windows::Win32::Foundation::RECT {
    fn from(r: IntRect) -> Self {
        Self { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
    }
}

#[cfg(windows)]
impl From<windows::Win32::Foundation::RECT> for IntRect {
    fn from(r: windows::Win32::Foundation::RECT) -> Self {
        Self { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
    }
}

#[cfg(windows)]
pub use windows::core::{Error, Result};

#[cfg(not(windows))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub code: u32,
    pub msg: String,
}

#[cfg(not(windows))]
impl Error {
    pub fn new(code: u32, msg: impl Into<String>) -> Self {
        Self { code, msg: msg.into() }
    }
    pub fn empty() -> Self {
        Self { code: 0, msg: String::new() }
    }
    pub fn message(&self) -> String {
        self.msg.clone()
    }
}

#[cfg(not(windows))]
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.msg.is_empty() {
            write!(f, "error {}", self.code)
        } else {
            f.write_str(&self.msg)
        }
    }
}

#[cfg(not(windows))]
impl std::error::Error for Error {}

#[cfg(not(windows))]
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self { code: e.raw_os_error().unwrap_or(0) as u32, msg: e.to_string() }
    }
}

#[cfg(not(windows))]
impl From<String> for Error {
    fn from(msg: String) -> Self {
        Self { code: 1, msg }
    }
}

#[cfg(not(windows))]
impl From<&str> for Error {
    fn from(msg: &str) -> Self {
        Self { code: 1, msg: msg.to_string() }
    }
}

#[cfg(not(windows))]
pub type Result<T> = std::result::Result<T, Error>;
