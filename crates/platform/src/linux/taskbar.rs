//! Linux taskbar strip reservation forwarding to the display backend.
//! Explorer hiding/restoring are no-ops on Linux.
use crate::IntRect;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

type ZoneCallback = Arc<dyn Fn(isize, bool, i32) + Send + Sync>;
static ZONE_CB: OnceLock<Mutex<Option<ZoneCallback>>> = OnceLock::new();

pub fn register_zone_callback(cb: ZoneCallback) {
    let cell = ZONE_CB.get_or_init(|| Mutex::new(None));
    if let Ok(mut g) = cell.lock() {
        *g = Some(cb);
    }
}

pub fn explorer_bars() -> Vec<isize> {
    Vec::new()
}

pub fn toggle_desktop() -> bool {
    false
}

pub fn run_dialog() -> bool {
    false
}

pub fn finish(_time: Duration) -> bool {
    true
}

pub fn hidden() -> bool {
    false
}
pub fn hide() {}
pub fn cover() {}
pub fn cover_again() {}
pub fn give_back(_time: Duration) {}
pub fn restore() {}
pub fn settle() {}

pub fn strip_rect(m: &crate::util::Monitor, top: bool, height: i32) -> IntRect {
    let h = height.max(0);
    let (from, to) = if top { (m.y, m.y + h) } else { (m.y + m.h - h, m.y + m.h) };
    IntRect { left: m.x, top: from, right: m.x + m.w, bottom: to }
}

pub fn strip_uncovered(work: (i32, i32, i32, i32), m: &crate::util::Monitor, top: bool, height: i32) -> bool {
    if height <= 0 {
        return false;
    }
    if top {
        work.1 < m.y + height
    } else {
        work.3 > m.y + m.h - height
    }
}

pub fn work_area(monitor: isize) -> Option<(i32, i32, i32, i32)> {
    crate::util::monitors().into_iter().find(|m| m.id == monitor).map(|m| (m.x, m.y, m.x + m.w, m.y + m.h))
}

pub struct Strip {
    hwnd: isize,
}

impl Strip {
    pub fn new(hwnd: isize, _message: u32) -> Strip {
        Strip { hwnd }
    }

    pub fn set(&self, _m: &crate::util::Monitor, top: bool, height: i32) {
        if let Some(cb) = ZONE_CB.get().and_then(|c| c.lock().ok()).and_then(|g| g.clone()) {
            cb(self.hwnd, top, height);
        }
    }
}

impl Drop for Strip {
    fn drop(&mut self) {
        if let Some(cb) = ZONE_CB.get().and_then(|c| c.lock().ok()).and_then(|g| g.clone()) {
            cb(self.hwnd, false, 0);
        }
    }
}
