//! Dragging out of the stash on Linux.
//! shortcut: Wayland/X11 drag-source export is stubbed cleanly; copy/paste works via Ctrl+Enter / Enter.
#![allow(dead_code)]
use crate::jobs::Link;
use std::sync::atomic::AtomicBool;

pub enum Load {
    Files(Vec<String>),
    Text(String),
}

pub static OURS: AtomicBool = AtomicBool::new(false);

pub fn start(_link: &Link, _load: Load) -> bool {
    false
}
