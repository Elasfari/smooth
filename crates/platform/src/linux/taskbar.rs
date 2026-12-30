//! Linux taskbar strip reservation forwarding to the display backend.
//! Explorer hiding/restoring are no-ops on Linux.
use crate::IntRect;
use smooth_core::config::Edge;
use smooth_core::layout::Sides;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

type ZoneCallback = Arc<dyn Fn(isize, Edge, i32) + Send + Sync>;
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

pub fn main_bar() -> isize {
    0
}

pub fn toggle_desktop() -> bool {
    false
}

pub fn close_start() {}
pub fn open_start() {}

pub fn run_dialog() -> bool {
    false
}

pub fn calm(_time: Duration) -> bool {
    true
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

pub fn strip_rect(m: &crate::util::Monitor, edge: Edge, deep: i32) -> IntRect {
    let d = deep.max(0);
    let all = IntRect { left: m.x, top: m.y, right: m.x + m.w, bottom: m.y + m.h };
    match edge {
        Edge::Bottom => IntRect { top: all.bottom - d, ..all },
        Edge::Top => IntRect { bottom: all.top + d, ..all },
        Edge::Left => IntRect { right: all.left + d, ..all },
        Edge::Right => IntRect { left: all.right - d, ..all },
    }
}

pub fn strip_uncovered(work: (i32, i32, i32, i32), m: &crate::util::Monitor, edge: Edge, deep: i32) -> bool {
    let s = strip_rect(m, edge, deep);
    deep > 0
        && match edge {
            Edge::Bottom => work.3 > s.top,
            Edge::Top => work.1 < s.bottom,
            Edge::Left => work.0 < s.right,
            Edge::Right => work.2 > s.left,
        }
}

pub fn work_area(monitor: isize) -> Option<(i32, i32, i32, i32)> {
    crate::util::monitors().into_iter().find(|m| m.id == monitor).map(|m| (m.x, m.y, m.x + m.w, m.y + m.h))
}

#[derive(Clone, Default)]
pub struct Rooms(Vec<(isize, Sides)>);

impl Rooms {
    pub fn now() -> Rooms {
        Rooms(crate::util::monitors().iter().filter_map(|m| work_area(m.id).map(|(l, t, r, b)| (m.id, [l, t, r, b]))).collect())
    }

    pub fn follow(&mut self) {
        let old = std::mem::replace(self, Rooms::now());
        let was = |m: isize| old.0.iter().find(|x| x.0 == m);
        crate::wins::follow(&self.0.iter().filter_map(|(m, new)| Some((*m, was(*m)?.1, *new))).collect::<Vec<_>>());
    }

    pub fn follow_soon(self) {}
}

pub struct Strip {
    hwnd: isize,
}

impl Strip {
    pub fn new(hwnd: isize, _message: u32) -> Strip {
        Strip { hwnd }
    }

    pub fn set(&self, _m: &crate::util::Monitor, edge: Edge, deep: i32) {
        if let Some(cb) = ZONE_CB.get().and_then(|c| c.lock().ok()).and_then(|g| g.clone()) {
            cb(self.hwnd, edge, deep);
        }
    }
}

impl Drop for Strip {
    fn drop(&mut self) {
        if let Some(cb) = ZONE_CB.get().and_then(|c| c.lock().ok()).and_then(|g| g.clone()) {
            cb(self.hwnd, Edge::Bottom, 0);
        }
    }
}
