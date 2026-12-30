//! Linux windowing, 3-tier display backend (Wayland wlr-layer-shell -> X11/XWayland ARGB32 -> Wayland xdg-shell),
//! Unix socket IPC (`--quit`, `--show`, `--key <action>`), wake pipe, and evdev/X11 input translation.
#![allow(dead_code)]
use smooth_compose::visual::{rgba_to_bgra, DesktopWindowTarget};
use smooth_core::config::Edge;
use smooth_platform::util::{self, Monitor};
use smooth_platform::{Error, Result};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::ffi::CString;
use std::io::{Read, Write};
use std::os::fd::BorrowedFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;

pub mod vk {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    #[allow(non_camel_case_types)]
    pub struct VIRTUAL_KEY(pub u16);

    pub const VK_LBUTTON: VIRTUAL_KEY = VIRTUAL_KEY(0x01);
    pub const VK_RBUTTON: VIRTUAL_KEY = VIRTUAL_KEY(0x02);
    pub const VK_BACK: VIRTUAL_KEY = VIRTUAL_KEY(0x08);
    pub const VK_TAB: VIRTUAL_KEY = VIRTUAL_KEY(0x09);
    pub const VK_RETURN: VIRTUAL_KEY = VIRTUAL_KEY(0x0D);
    pub const VK_SHIFT: VIRTUAL_KEY = VIRTUAL_KEY(0x10);
    pub const VK_CONTROL: VIRTUAL_KEY = VIRTUAL_KEY(0x11);
    pub const VK_MENU: VIRTUAL_KEY = VIRTUAL_KEY(0x12);
    pub const VK_ESCAPE: VIRTUAL_KEY = VIRTUAL_KEY(0x1B);
    pub const VK_SPACE: VIRTUAL_KEY = VIRTUAL_KEY(0x20);
    pub const VK_PRIOR: VIRTUAL_KEY = VIRTUAL_KEY(0x21);
    pub const VK_NEXT: VIRTUAL_KEY = VIRTUAL_KEY(0x22);
    pub const VK_END: VIRTUAL_KEY = VIRTUAL_KEY(0x23);
    pub const VK_HOME: VIRTUAL_KEY = VIRTUAL_KEY(0x24);
    pub const VK_LEFT: VIRTUAL_KEY = VIRTUAL_KEY(0x25);
    pub const VK_UP: VIRTUAL_KEY = VIRTUAL_KEY(0x26);
    pub const VK_RIGHT: VIRTUAL_KEY = VIRTUAL_KEY(0x27);
    pub const VK_DOWN: VIRTUAL_KEY = VIRTUAL_KEY(0x28);
    pub const VK_INSERT: VIRTUAL_KEY = VIRTUAL_KEY(0x2D);
    pub const VK_DELETE: VIRTUAL_KEY = VIRTUAL_KEY(0x2E);
    pub const VK_0: VIRTUAL_KEY = VIRTUAL_KEY(0x30);
    pub const VK_1: VIRTUAL_KEY = VIRTUAL_KEY(0x31);
    pub const VK_A: VIRTUAL_KEY = VIRTUAL_KEY(0x41);
    pub const VK_C: VIRTUAL_KEY = VIRTUAL_KEY(0x43);
    pub const VK_D: VIRTUAL_KEY = VIRTUAL_KEY(0x44);
    pub const VK_E: VIRTUAL_KEY = VIRTUAL_KEY(0x45);
    pub const VK_G: VIRTUAL_KEY = VIRTUAL_KEY(0x47);
    pub const VK_I: VIRTUAL_KEY = VIRTUAL_KEY(0x49);
    pub const VK_L: VIRTUAL_KEY = VIRTUAL_KEY(0x4C);
    pub const VK_M: VIRTUAL_KEY = VIRTUAL_KEY(0x4D);
    pub const VK_P: VIRTUAL_KEY = VIRTUAL_KEY(0x50);
    pub const VK_R: VIRTUAL_KEY = VIRTUAL_KEY(0x52);
    pub const VK_S: VIRTUAL_KEY = VIRTUAL_KEY(0x53);
    pub const VK_V: VIRTUAL_KEY = VIRTUAL_KEY(0x56);
    pub const VK_X: VIRTUAL_KEY = VIRTUAL_KEY(0x58);
    pub const VK_APPS: VIRTUAL_KEY = VIRTUAL_KEY(0x5D);
    pub const VK_F10: VIRTUAL_KEY = VIRTUAL_KEY(0x79);
    pub const VK_PROCESSKEY: VIRTUAL_KEY = VIRTUAL_KEY(0xE5);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touch {
    Down,
    Move,
    Up,
    Lost,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wheel {
    pub delta: i32,
    pub fine: bool,
}
impl Wheel {
    pub fn distance(self, lines: u32, h: f32) -> f32 {
        -(self.delta as f32) / 120.0 * (lines as f32 * (92.0 / 3.0)).min(h)
    }
}
pub fn wheel_lines() -> u32 {
    3
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ime {
    Preedit(String, usize),
    Commit(String),
    End,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ev {
    Move(isize, i32, i32),
    Leave(isize),
    Press(isize, Button, i32, i32),
    Release(isize, Button, i32, i32),
    Lost,
    Wheel(isize, Wheel, i32, i32),
    Touch(isize, Touch, i32, i32),
    Keyboard(isize, Option<(i32, i32, i32, i32)>),
    Key(u16),
    Char(char),
    Ime(Ime),
    Active(isize, bool),
    Shell(u32, isize),
    Clipboard,
    Settings(u32),
    Display,
    Plugged,
    Resumed,
    Visible(bool),
    Power,
    Plan,
    Saver(u8, bool),
    Brightness(u8),
    Explorer,
    Strip,
    Ending,
    Call(Call),
    Drag(isize, crate::drop::Load, Option<(i32, i32)>),
    Drop(isize, crate::drop::Load, (i32, i32), Vec<String>, Vec<Vec<u8>>, Option<String>),
    Ask(isize, usize, crate::uia::Ask),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    Show = 1,
    Quit = 2,
}

pub const WAKE: u32 = 1;
pub const STRIP: u32 = 2;

const FRAME_INTERVAL: Duration = Duration::from_millis(16);

thread_local! {
    static QUEUE: RefCell<VecDeque<Ev>> = const { RefCell::new(VecDeque::new()) };
    static TARGETS: RefCell<HashMap<isize, DesktopWindowTarget>> = RefCell::new(HashMap::new());
    static CAPTURE: Cell<Option<isize>> = const { Cell::new(None) };
    static BACKEND: RefCell<Option<Backend>> = const { RefCell::new(None) };
    static LAST_PRESENT: Cell<Option<Instant>> = const { Cell::new(None) };
}

static WAKE_PIPE: OnceLock<[i32; 2]> = OnceLock::new();
static IPC_LISTENER: OnceLock<Mutex<Option<UnixListener>>> = OnceLock::new();
static IPC_BOUND: AtomicBool = AtomicBool::new(false);

type PendingRegion = Vec<(i32, i32, i32, i32, i32)>;

// Linux keeps one full-monitor window (`place` is a no-op), so monitor-local boxes already match window coords.
fn region_rects(boxes: &[(i32, i32, i32, i32, i32)]) -> Vec<(i32, i32, i32, i32)> {
    boxes
        .iter()
        .filter_map(|&(l, t, r, b, _)| {
            let w = r - l + 1;
            let h = b - t + 1;
            (w > 0 && h > 0).then_some((l, t, w, h))
        })
        .collect()
}

// Merge changed rows separated by <= 16 rows so each island/panel uploads in one tight request.
fn dirty_rects(prev: &[u8], cur: &[u8], pw: u32, ph: u32) -> Vec<(u32, u32, u32, u32)> {
    if pw == 0 || ph == 0 {
        return Vec::new();
    }
    let stride = (pw * 4) as usize;
    if cur.len() < stride * ph as usize {
        return Vec::new();
    }
    if prev.len() != cur.len() {
        return vec![(0, 0, pw, ph)];
    }
    let mut bands: Vec<(u32, u32)> = Vec::new();
    for y in 0..ph {
        let s = y as usize * stride;
        if prev[s..s + stride] != cur[s..s + stride] {
            if let Some(last) = bands.last_mut() {
                if y <= last.1 + 16 {
                    last.1 = y + 1;
                    continue;
                }
            }
            bands.push((y, y + 1));
        }
    }
    let mut rects = Vec::with_capacity(bands.len());
    for (y0, y1) in bands {
        let (mut min_x, mut max_x) = (pw, 0u32);
        for y in y0..y1 {
            let s = y as usize * stride;
            let pr = &prev[s..s + stride];
            let cr = &cur[s..s + stride];
            if pr == cr {
                continue;
            }
            let mut lx = 0u32;
            while lx < min_x && pr[lx as usize * 4..lx as usize * 4 + 4] == cr[lx as usize * 4..lx as usize * 4 + 4] {
                lx += 1;
            }
            min_x = min_x.min(lx);
            let mut rx = pw;
            while rx > max_x && pr[(rx - 1) as usize * 4..rx as usize * 4] == cr[(rx - 1) as usize * 4..rx as usize * 4] {
                rx -= 1;
            }
            max_x = max_x.max(rx);
        }
        if max_x > min_x {
            rects.push((min_x, y0, max_x - min_x, y1 - y0));
        }
    }
    rects
}

fn wake_fds() -> [i32; 2] {
    *WAKE_PIPE.get_or_init(|| unsafe {
        let mut fds = [-1i32; 2];
        if libc::pipe2(fds.as_mut_ptr(), libc::O_NONBLOCK | libc::O_CLOEXEC) != 0 && libc::pipe(fds.as_mut_ptr()) == 0 {
            for fd in fds {
                let flags = libc::fcntl(fd, libc::F_GETFL);
                if flags >= 0 {
                    let _ = libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
                }
            }
        }
        fds
    })
}

pub fn wakeup() {
    let fds = wake_fds();
    if fds[1] >= 0 {
        let b = [1u8];
        unsafe {
            let _ = libc::write(fds[1], b.as_ptr().cast(), 1);
        }
    }
}

fn drain_wake_pipe() {
    let fds = wake_fds();
    if fds[0] >= 0 {
        let mut buf = [0u8; 64];
        unsafe { while libc::read(fds[0], buf.as_mut_ptr().cast(), buf.len()) > 0 {} }
    }
}

pub fn push(e: Ev) {
    QUEUE.with_borrow_mut(|q| {
        if let (Ev::Move(a, ..), Some(Ev::Move(b, ..))) = (&e, q.back()) {
            if a == b {
                q.pop_back();
            }
        }
        q.push_back(e);
    });
}

pub fn next() -> Option<Ev> {
    QUEUE.with_borrow_mut(|q| q.pop_front())
}

pub fn text_cursor(_on: bool) {}

fn sock_path() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").filter(|s| !s.is_empty()).map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let data = util::data_dir().to_string_lossy().into_owned();
    let hash = data.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    dir.join(format!("smooth-{hash:016x}.sock"))
}

pub fn there() -> bool {
    UnixStream::connect(sock_path()).is_ok()
}

pub fn call(c: Call) -> Option<u32> {
    let mut s = UnixStream::connect(sock_path()).ok()?;
    let msg = match c {
        Call::Show => "SHOW\n",
        Call::Quit => "QUIT\n",
    };
    s.write_all(msg.as_bytes()).ok()?;
    let mut resp = String::new();
    let _ = s.read_to_string(&mut resp);
    resp.trim().parse::<u32>().ok().or(Some(1))
}

pub fn key_call(action: &str) -> bool {
    let Ok(mut s) = UnixStream::connect(sock_path()) else {
        return false;
    };
    let line = format!("KEY {}\n", action.trim());
    s.write_all(line.as_bytes()).is_ok()
}

pub fn evdev_to_vk(code: u32) -> Option<vk::VIRTUAL_KEY> {
    use vk::*;
    Some(match code {
        1 => VK_ESCAPE,
        2 => VK_1,
        3..=10 => VIRTUAL_KEY(0x30 + (code as u16 - 1)),
        11 => VK_0,
        14 => VK_BACK,
        15 => VK_TAB,
        16 => VIRTUAL_KEY(b'Q' as u16),
        17 => VIRTUAL_KEY(b'W' as u16),
        18 => VK_E,
        19 => VK_R,
        20 => VIRTUAL_KEY(b'T' as u16),
        21 => VIRTUAL_KEY(b'Y' as u16),
        22 => VIRTUAL_KEY(b'U' as u16),
        23 => VK_I,
        24 => VIRTUAL_KEY(b'O' as u16),
        25 => VK_P,
        28 => VK_RETURN,
        29 | 97 => VK_CONTROL,
        30 => VK_A,
        31 => VK_S,
        32 => VK_D,
        33 => VIRTUAL_KEY(b'F' as u16),
        34 => VK_G,
        35 => VIRTUAL_KEY(b'H' as u16),
        36 => VIRTUAL_KEY(b'J' as u16),
        37 => VIRTUAL_KEY(b'K' as u16),
        38 => VK_L,
        42 | 54 => VK_SHIFT,
        44 => VIRTUAL_KEY(b'Z' as u16),
        45 => VK_X,
        46 => VK_C,
        47 => VK_V,
        48 => VIRTUAL_KEY(b'B' as u16),
        49 => VIRTUAL_KEY(b'N' as u16),
        50 => VK_M,
        56 | 100 => VK_MENU,
        57 => VK_SPACE,
        68 => VK_F10,
        102 => VK_HOME,
        103 => VK_UP,
        104 => VK_PRIOR,
        105 => VK_LEFT,
        106 => VK_RIGHT,
        107 => VK_END,
        108 => VK_DOWN,
        109 => VK_NEXT,
        110 => VK_INSERT,
        111 => VK_DELETE,
        127 => VK_APPS,
        _ => return None,
    })
}

pub fn evdev_to_char(code: u32, shift: bool) -> Option<char> {
    let ch = match code {
        2..=10 => {
            let n = b'1' + (code as u8 - 2);
            let s = b"!@#$%^&*("[(code - 2) as usize];
            if shift {
                s as char
            } else {
                n as char
            }
        }
        11 => {
            if shift {
                ')'
            } else {
                '0'
            }
        }
        12 => {
            if shift {
                '_'
            } else {
                '-'
            }
        }
        13 => {
            if shift {
                '+'
            } else {
                '='
            }
        }
        16 => 'q',
        17 => 'w',
        18 => 'e',
        19 => 'r',
        20 => 't',
        21 => 'y',
        22 => 'u',
        23 => 'i',
        24 => 'o',
        25 => 'p',
        26 => {
            if shift {
                '{'
            } else {
                '['
            }
        }
        27 => {
            if shift {
                '}'
            } else {
                ']'
            }
        }
        30 => 'a',
        31 => 's',
        32 => 'd',
        33 => 'f',
        34 => 'g',
        35 => 'h',
        36 => 'j',
        37 => 'k',
        38 => 'l',
        39 => {
            if shift {
                ':'
            } else {
                ';'
            }
        }
        40 => {
            if shift {
                '"'
            } else {
                '\''
            }
        }
        41 => {
            if shift {
                '~'
            } else {
                '`'
            }
        }
        43 => {
            if shift {
                '|'
            } else {
                '\\'
            }
        }
        44 => 'z',
        45 => 'x',
        46 => 'c',
        47 => 'v',
        48 => 'b',
        49 => 'n',
        50 => 'm',
        51 => {
            if shift {
                '<'
            } else {
                ','
            }
        }
        52 => {
            if shift {
                '>'
            } else {
                '.'
            }
        }
        53 => {
            if shift {
                '?'
            } else {
                '/'
            }
        }
        57 => ' ',
        _ => return None,
    };
    Some(if shift && ch.is_ascii_alphabetic() { ch.to_ascii_uppercase() } else { ch })
}

pub fn vk_to_char(k: vk::VIRTUAL_KEY) -> Option<char> {
    let v = k.0 as u8;
    if v.is_ascii_alphanumeric() || v == b' ' {
        Some(v as char)
    } else {
        None
    }
}

// =========================================================================
// Tier 1 (Wayland wlr-layer-shell) & Tier 3 (Wayland xdg-shell)
// =========================================================================

mod wl {
    use super::*;
    use wayland_client::globals::{registry_queue_init, GlobalListContents};
    use wayland_client::protocol::{wl_buffer, wl_compositor, wl_keyboard, wl_output, wl_pointer, wl_region, wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface};
    use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};
    use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};
    use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

    #[derive(Clone, Default)]
    pub struct OutInfo {
        pub global_name: u32,
        pub id: isize,
        pub name: String,
        pub x: i32,
        pub y: i32,
        pub w: i32,
        pub h: i32,
        pub scale: i32,
        pub wl_out: Option<wl_output::WlOutput>,
    }

    pub struct ShmBuf {
        pub wl_buf: wl_buffer::WlBuffer,
        pub ptr: *mut u8,
        pub len: usize,
        pub w: u32,
        pub h: u32,
        pub busy: bool,
    }

    impl Drop for ShmBuf {
        fn drop(&mut self) {
            self.wl_buf.destroy();
            if !self.ptr.is_null() && self.len > 0 {
                unsafe {
                    let _ = libc::munmap(self.ptr.cast(), self.len);
                }
            }
        }
    }

    pub struct WlWin {
        pub show_id: isize,
        pub input_id: isize,
        pub x: i32,
        pub y: i32,
        pub w: i32,
        pub h: i32,
        pub show_visible: bool,
        pub input_visible: bool,
        pub configured: bool,
        pub surf: wl_surface::WlSurface,
        pub layer: Option<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1>,
        pub xdg_surf: Option<xdg_surface::XdgSurface>,
        pub xdg_top: Option<xdg_toplevel::XdgToplevel>,
        pub pixmap: Option<Pixmap>,
        pub prev_rgba: Vec<u8>,
        pub bufs: Vec<ShmBuf>,
        pub bgra_scratch: Vec<u8>,
        pub pending_region: Option<PendingRegion>,
        pub pending_zone: Option<(Edge, i32)>,
        pub clear_sent: bool,
    }

    pub struct State {
        pub compositor: wl_compositor::WlCompositor,
        pub shm: wl_shm::WlShm,
        pub layer_shell: Option<zwlr_layer_shell_v1::ZwlrLayerShellV1>,
        pub xdg_base: Option<xdg_wm_base::XdgWmBase>,
        pub outputs: Vec<OutInfo>,
        pub windows: Vec<WlWin>,
        pub next_id: isize,
        pub pointer_win: isize,
        pub pointer_xy: (i32, i32),
        pub shift: bool,
        pub ctrl: bool,
        pub alt: bool,
    }

    impl State {
        fn win_by_surface(&self, s: &wl_surface::WlSurface) -> Option<isize> {
            self.windows.iter().find(|w| w.surf.id() == s.id()).map(|w| w.input_id)
        }
        fn win_mut_by_show_or_input(&mut self, id: isize) -> Option<&mut WlWin> {
            self.windows.iter_mut().find(|w| w.show_id == id || w.input_id == id)
        }
        fn sync_monitors(&self) {
            let mut mons: Vec<Monitor> = self
                .outputs
                .iter()
                .filter(|o| o.w > 0 && o.h > 0)
                .enumerate()
                .map(|(i, o)| Monitor {
                    id: o.id,
                    name: if o.name.is_empty() { format!("Display-{}", i + 1) } else { o.name.clone() },
                    x: o.x,
                    y: o.y,
                    w: o.w,
                    h: o.h,
                    scale: o.scale.max(1) as f32,
                    primary: i == 0,
                })
                .collect();
            if !mons.is_empty() {
                mons[0].primary = true;
                util::set_monitors(mons);
            }
        }
    }

    impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
        fn event(_s: &mut State, _p: &wl_registry::WlRegistry, _e: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<State>) {}
    }
    impl Dispatch<wl_compositor::WlCompositor, ()> for State {
        fn event(_: &mut State, _: &wl_compositor::WlCompositor, _: wl_compositor::Event, _: &(), _: &Connection, _: &QueueHandle<State>) {}
    }
    impl Dispatch<wl_shm::WlShm, ()> for State {
        fn event(_: &mut State, _: &wl_shm::WlShm, _: wl_shm::Event, _: &(), _: &Connection, _: &QueueHandle<State>) {}
    }
    impl Dispatch<wl_shm_pool::WlShmPool, ()> for State {
        fn event(_: &mut State, _: &wl_shm_pool::WlShmPool, _: wl_shm_pool::Event, _: &(), _: &Connection, _: &QueueHandle<State>) {}
    }
    impl Dispatch<wl_region::WlRegion, ()> for State {
        fn event(_: &mut State, _: &wl_region::WlRegion, _: wl_region::Event, _: &(), _: &Connection, _: &QueueHandle<State>) {}
    }
    impl Dispatch<wl_surface::WlSurface, ()> for State {
        fn event(_: &mut State, _: &wl_surface::WlSurface, _: wl_surface::Event, _: &(), _: &Connection, _: &QueueHandle<State>) {}
    }
    impl Dispatch<wl_buffer::WlBuffer, ()> for State {
        fn event(st: &mut State, buf: &wl_buffer::WlBuffer, e: wl_buffer::Event, _: &(), _: &Connection, _: &QueueHandle<State>) {
            if let wl_buffer::Event::Release = e {
                for w in &mut st.windows {
                    for b in &mut w.bufs {
                        if b.wl_buf.id() == buf.id() {
                            b.busy = false;
                        }
                    }
                }
            }
        }
    }
    impl Dispatch<wl_output::WlOutput, u32> for State {
        fn event(st: &mut State, out: &wl_output::WlOutput, e: wl_output::Event, &gname: &u32, _: &Connection, _: &QueueHandle<State>) {
            let idx = if let Some(i) = st.outputs.iter().position(|o| o.global_name == gname) {
                i
            } else {
                let id = (st.outputs.len() + 1) as isize;
                st.outputs.push(OutInfo { global_name: gname, id, scale: 1, wl_out: Some(out.clone()), ..Default::default() });
                st.outputs.len() - 1
            };
            let o = &mut st.outputs[idx];
            match e {
                wl_output::Event::Geometry { x, y, .. } => {
                    o.x = x;
                    o.y = y;
                }
                wl_output::Event::Mode { width, height, flags, .. } => {
                    if let WEnum::Value(f) = flags {
                        if f.contains(wl_output::Mode::Current) {
                            o.w = width;
                            o.h = height;
                        }
                    } else if o.w == 0 {
                        o.w = width;
                        o.h = height;
                    }
                }
                wl_output::Event::Scale { factor } => {
                    o.scale = factor.max(1);
                }
                wl_output::Event::Name { name } => {
                    o.name = name;
                }
                wl_output::Event::Done => st.sync_monitors(),
                _ => {}
            }
        }
    }
    impl Dispatch<wl_seat::WlSeat, ()> for State {
        fn event(_: &mut State, seat: &wl_seat::WlSeat, e: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<State>) {
            if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(caps) } = e {
                if caps.contains(wl_seat::Capability::Pointer) {
                    seat.get_pointer(qh, ());
                }
                if caps.contains(wl_seat::Capability::Keyboard) {
                    seat.get_keyboard(qh, ());
                }
            }
        }
    }
    impl Dispatch<wl_pointer::WlPointer, ()> for State {
        fn event(st: &mut State, _: &wl_pointer::WlPointer, e: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<State>) {
            match e {
                wl_pointer::Event::Enter { surface, surface_x, surface_y, .. } => {
                    if let Some(id) = st.win_by_surface(&surface) {
                        st.pointer_win = id;
                        if let Some(w) = st.windows.iter().find(|w| w.input_id == id) {
                            let (sx, sy) = (w.x + surface_x.round() as i32, w.y + surface_y.round() as i32);
                            st.pointer_xy = (sx, sy);
                            util::set_cursor(sx, sy);
                            push(Ev::Move(id, sx, sy));
                        }
                    }
                }
                wl_pointer::Event::Leave { .. } => {
                    let prev = st.pointer_win;
                    st.pointer_win = 0;
                    if prev != 0 {
                        push(Ev::Leave(prev));
                    }
                }
                wl_pointer::Event::Motion { surface_x, surface_y, .. } => {
                    let id = st.pointer_win;
                    if let Some(w) = st.windows.iter().find(|w| w.input_id == id) {
                        let (sx, sy) = (w.x + surface_x.round() as i32, w.y + surface_y.round() as i32);
                        st.pointer_xy = (sx, sy);
                        util::set_cursor(sx, sy);
                        push(Ev::Move(id, sx, sy));
                    }
                }
                wl_pointer::Event::Button { button, state: WEnum::Value(bstate), .. } => {
                    let btn = match button {
                        272 => Button::Left,
                        273 => Button::Right,
                        274 => Button::Middle,
                        _ => return,
                    };
                    let id = st.pointer_win;
                    let (sx, sy) = st.pointer_xy;
                    if id != 0 {
                        match bstate {
                            wl_pointer::ButtonState::Pressed => push(Ev::Press(id, btn, sx, sy)),
                            wl_pointer::ButtonState::Released => push(Ev::Release(id, btn, sx, sy)),
                            _ => {}
                        }
                    }
                }
                wl_pointer::Event::Axis { axis: WEnum::Value(wl_pointer::Axis::VerticalScroll), value, .. } => {
                    let id = st.pointer_win;
                    if id != 0 {
                        let delta = (-value * 12.0).round() as i32;
                        let (sx, sy) = st.pointer_xy;
                        if delta != 0 {
                            push(Ev::Wheel(id, Wheel { delta, fine: false }, sx, sy));
                        }
                    }
                }
                _ => {}
            }
        }
    }
    impl Dispatch<wl_keyboard::WlKeyboard, ()> for State {
        fn event(st: &mut State, _: &wl_keyboard::WlKeyboard, e: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<State>) {
            match e {
                wl_keyboard::Event::Enter { surface, .. } => {
                    if let Some(id) = st.win_by_surface(&surface) {
                        push(Ev::Active(id, true));
                    }
                }
                wl_keyboard::Event::Leave { surface, .. } => {
                    if let Some(id) = st.win_by_surface(&surface) {
                        push(Ev::Active(id, false));
                    }
                }
                wl_keyboard::Event::Modifiers { mods_depressed, .. } => {
                    st.shift = mods_depressed & 1 != 0;
                    st.ctrl = mods_depressed & 4 != 0;
                    st.alt = mods_depressed & 8 != 0;
                    util::set_key_state(vk::VK_SHIFT.0, st.shift);
                    util::set_key_state(vk::VK_CONTROL.0, st.ctrl);
                    util::set_key_state(vk::VK_MENU.0, st.alt);
                }
                wl_keyboard::Event::Key { key, state: WEnum::Value(kstate), .. } => {
                    let down = kstate == wl_keyboard::KeyState::Pressed;
                    if let Some(vk) = evdev_to_vk(key) {
                        util::set_key_state(vk.0, down);
                        if down {
                            push(Ev::Key(vk.0));
                        }
                    }
                    if down && !st.ctrl && !st.alt {
                        if let Some(ch) = evdev_to_char(key, st.shift) {
                            push(Ev::Char(ch));
                        }
                    }
                }
                _ => {}
            }
        }
    }
    impl Dispatch<zwlr_layer_shell_v1::ZwlrLayerShellV1, ()> for State {
        fn event(_: &mut State, _: &zwlr_layer_shell_v1::ZwlrLayerShellV1, _: zwlr_layer_shell_v1::Event, _: &(), _: &Connection, _: &QueueHandle<State>) {}
    }
    impl Dispatch<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, isize> for State {
        fn event(st: &mut State, ls: &zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, e: zwlr_layer_surface_v1::Event, &win_id: &isize, _: &Connection, _: &QueueHandle<State>) {
            if let zwlr_layer_surface_v1::Event::Configure { serial, width, height } = e {
                ls.ack_configure(serial);
                if let Some(w) = st.win_mut_by_show_or_input(win_id) {
                    if width > 0 {
                        w.w = width as i32;
                    }
                    if height > 0 {
                        w.h = height as i32;
                    }
                    w.configured = true;
                    w.surf.commit();
                }
            }
        }
    }
    impl Dispatch<xdg_wm_base::XdgWmBase, ()> for State {
        fn event(_: &mut State, wm: &xdg_wm_base::XdgWmBase, e: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<State>) {
            if let xdg_wm_base::Event::Ping { serial } = e {
                wm.pong(serial);
            }
        }
    }
    impl Dispatch<xdg_surface::XdgSurface, isize> for State {
        fn event(st: &mut State, xs: &xdg_surface::XdgSurface, e: xdg_surface::Event, &win_id: &isize, _: &Connection, _: &QueueHandle<State>) {
            if let xdg_surface::Event::Configure { serial } = e {
                xs.ack_configure(serial);
                if let Some(w) = st.win_mut_by_show_or_input(win_id) {
                    w.configured = true;
                    w.surf.commit();
                }
            }
        }
    }
    impl Dispatch<xdg_toplevel::XdgToplevel, isize> for State {
        fn event(_: &mut State, _: &xdg_toplevel::XdgToplevel, e: xdg_toplevel::Event, _: &isize, _: &Connection, _: &QueueHandle<State>) {
            if let xdg_toplevel::Event::Close = e {
                push(Ev::Ending);
            }
        }
    }

    pub struct Wayland {
        pub conn: Connection,
        pub eq: EventQueue<State>,
        pub qh: QueueHandle<State>,
        pub st: State,
        pub use_layer: bool,
    }

    impl Wayland {
        pub fn connect(allow_layer: bool, require_layer: bool) -> Option<Self> {
            let conn = Connection::connect_to_env().ok()?;
            let (globals, mut eq) = registry_queue_init::<State>(&conn).ok()?;
            let qh = eq.handle();

            let compositor: wl_compositor::WlCompositor = globals.bind(&qh, 4..=6, ()).ok()?;
            let shm: wl_shm::WlShm = globals.bind(&qh, 1..=2, ()).ok()?;
            let layer_shell: Option<zwlr_layer_shell_v1::ZwlrLayerShellV1> = if allow_layer { globals.bind(&qh, 1..=5, ()).ok() } else { None };
            if require_layer && layer_shell.is_none() {
                return None;
            }
            let xdg_base: Option<xdg_wm_base::XdgWmBase> = globals.bind(&qh, 1..=6, ()).ok();
            if layer_shell.is_none() && xdg_base.is_none() {
                return None;
            }
            let _ = globals.bind::<wl_seat::WlSeat, _, _>(&qh, 1..=9, ());
            let out_globals: Vec<u32> = globals.contents().with_list(|list| list.iter().filter(|g| g.interface == "wl_output").map(|g| g.name).collect());

            let use_layer = layer_shell.is_some();
            let mut st =
                State { compositor, shm, layer_shell, xdg_base, outputs: Vec::new(), windows: Vec::new(), next_id: 1, pointer_win: 0, pointer_xy: (0, 0), shift: false, ctrl: false, alt: false };
            for name in out_globals {
                let ver = globals.contents().with_list(|l| l.iter().find(|g| g.name == name).map_or(1, |g| g.version.min(4)));
                let _ = globals.registry().bind::<wl_output::WlOutput, _, _>(name, ver, &qh, name);
            }
            let _ = eq.roundtrip(&mut st);
            let _ = eq.roundtrip(&mut st);
            Some(Self { conn, eq, qh, st, use_layer })
        }

        pub fn pair(&mut self, x: i32, y: i32, w: i32, h: i32) -> (isize, isize) {
            let show_id = self.st.next_id;
            let input_id = self.st.next_id + 1;
            self.st.next_id += 2;

            let surf = self.st.compositor.create_surface(&self.qh, ());
            let wl_out = self.st.outputs.iter().find(|o| o.x == x && o.y == y).and_then(|o| o.wl_out.as_ref());

            let (layer, xdg_surf, xdg_top) = if let Some(ls) = &self.st.layer_shell {
                let l = ls.get_layer_surface(&surf, wl_out, zwlr_layer_shell_v1::Layer::Overlay, "smooth".into(), &self.qh, show_id);
                use zwlr_layer_surface_v1::Anchor;
                l.set_anchor(Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right);
                l.set_size(0, 0);
                l.set_exclusive_zone(-1);
                l.set_keyboard_interactivity(zwlr_layer_surface_v1::KeyboardInteractivity::None);
                (Some(l), None, None)
            } else if let Some(wm) = &self.st.xdg_base {
                let xs = wm.get_xdg_surface(&surf, &self.qh, show_id);
                let xt = xs.get_toplevel(&self.qh, show_id);
                xt.set_title("Smooth".into());
                xt.set_app_id("smooth".into());
                (None, Some(xs), Some(xt))
            } else {
                (None, None, None)
            };

            let empty = self.st.compositor.create_region(&self.qh, ());
            surf.set_input_region(Some(&empty));
            empty.destroy();
            surf.commit();
            let _ = self.conn.flush();

            self.st.windows.push(WlWin {
                show_id,
                input_id,
                x,
                y,
                w,
                h,
                show_visible: true,
                input_visible: true,
                configured: false,
                surf,
                layer,
                xdg_surf,
                xdg_top,
                pixmap: None,
                prev_rgba: Vec::new(),
                bufs: Vec::new(),
                bgra_scratch: Vec::new(),
                pending_region: None,
                pending_zone: None,
                clear_sent: false,
            });
            (show_id, input_id)
        }

        pub fn set_region(&mut self, input_id: isize, boxes: &[(i32, i32, i32, i32, i32)]) {
            let reg = self.st.compositor.create_region(&self.qh, ());
            for (x, y, rw, rh) in region_rects(boxes) {
                reg.add(x, y, rw, rh);
            }
            if let Some(w) = self.st.windows.iter_mut().find(|w| w.input_id == input_id || w.show_id == input_id) {
                if w.input_visible {
                    w.surf.set_input_region(Some(&reg));
                } else {
                    let empty = self.st.compositor.create_region(&self.qh, ());
                    w.surf.set_input_region(Some(&empty));
                    empty.destroy();
                }
                w.pending_region = Some(boxes.to_vec());
                w.surf.commit();
            }
            reg.destroy();
            let _ = self.conn.flush();
        }

        pub fn set_visible(&mut self, id: isize, on: bool) {
            let Some(w) = self.st.windows.iter_mut().find(|w| w.show_id == id || w.input_id == id) else {
                return;
            };
            if w.show_id == id {
                w.show_visible = on;
                if !on {
                    w.clear_sent = false;
                }
            } else {
                w.input_visible = on;
                if !on {
                    let empty = self.st.compositor.create_region(&self.qh, ());
                    w.surf.set_input_region(Some(&empty));
                    empty.destroy();
                    w.surf.commit();
                } else if let Some(boxes) = w.pending_region.clone() {
                    let _ = w;
                    self.set_region(id, &boxes);
                }
            }
            let _ = self.conn.flush();
        }

        pub fn set_focus(&mut self, id: isize, on: bool) {
            if let Some(w) = self.st.windows.iter().find(|w| w.input_id == id || w.show_id == id) {
                if let Some(l) = &w.layer {
                    use zwlr_layer_surface_v1::KeyboardInteractivity;
                    l.set_keyboard_interactivity(if on { KeyboardInteractivity::OnDemand } else { KeyboardInteractivity::None });
                    w.surf.commit();
                    let _ = self.conn.flush();
                }
            }
        }

        pub fn destroy(&mut self, id: isize) {
            let Some(pos) = self.st.windows.iter().position(|w| w.show_id == id || w.input_id == id) else {
                return;
            };
            let w = self.st.windows.remove(pos);
            if self.st.pointer_win == w.input_id {
                self.st.pointer_win = 0;
            }
            if let Some(l) = w.layer {
                l.destroy();
            }
            if let Some(t) = w.xdg_top {
                t.destroy();
            }
            if let Some(s) = w.xdg_surf {
                s.destroy();
            }
            w.surf.destroy();
            let _ = self.conn.flush();
        }

        pub fn set_zone(&mut self, id: isize, edge: Edge, height: i32) {
            if let Some(w) = self.st.windows.iter_mut().find(|w| w.show_id == id || w.input_id == id) {
                if let Some(l) = &w.layer {
                    use zwlr_layer_surface_v1::Anchor;
                    if height > 0 {
                        l.set_exclusive_zone(height);
                    } else {
                        l.set_exclusive_zone(-1);
                    }
                    let _ = Anchor::Top;
                    w.surf.commit();
                    let _ = self.conn.flush();
                }
                w.pending_zone = Some((edge, height));
            }
        }

        pub fn any_needs_render(&self, now: Instant, targets: &HashMap<isize, DesktopWindowTarget>) -> bool {
            self.st.windows.iter().any(|w| if !w.show_visible { !w.clear_sent } else { targets.get(&w.show_id).is_some_and(|t| t.needs_render(now)) })
        }

        pub fn present(&mut self, now: Instant, targets: &HashMap<isize, DesktopWindowTarget>) -> bool {
            let mut animating = false;
            let qh = &self.qh;
            let shm = &self.st.shm;
            let mut flushed = false;
            for w in &mut self.st.windows {
                let Some(t) = targets.get(&w.show_id) else { continue };
                if !w.show_visible {
                    if !w.clear_sent {
                        w.surf.attach(None, 0, 0);
                        w.surf.commit();
                        w.prev_rgba.clear();
                        w.clear_sent = true;
                        flushed = true;
                    }
                    continue;
                }
                if !t.needs_render(now) {
                    continue;
                }
                w.clear_sent = false;
                let (pw, ph) = (w.w.max(1) as u32, w.h.max(1) as u32);
                if w.pixmap.as_ref().is_none_or(|p| p.width() != pw || p.height() != ph) {
                    w.pixmap = Pixmap::new(pw, ph);
                    w.prev_rgba.clear();
                }
                let Some(pm) = w.pixmap.as_mut() else { continue };
                animating |= t.render(now, pm);
                let rects = dirty_rects(&w.prev_rgba, pm.data(), pw, ph);
                if rects.is_empty() {
                    continue;
                }

                // Pick or create a free wl_shm buffer
                if w.bufs.iter().all(|b| b.w != pw || b.h != ph) {
                    w.bufs.clear();
                }
                let free_idx = match w.bufs.iter().position(|b| !b.busy) {
                    Some(i) => i,
                    None if w.bufs.len() < 2 => {
                        let byte_len = (pw * ph * 4) as usize;
                        let name = CString::new("smooth-shm").unwrap();
                        let fd = unsafe { libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC) };
                        if fd < 0 {
                            continue;
                        }
                        if unsafe { libc::ftruncate(fd, byte_len as libc::off_t) } != 0 {
                            unsafe { libc::close(fd) };
                            continue;
                        }
                        let ptr = unsafe { libc::mmap(std::ptr::null_mut(), byte_len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd, 0) };
                        if ptr == libc::MAP_FAILED {
                            unsafe { libc::close(fd) };
                            continue;
                        }
                        let pool = unsafe { shm.create_pool(BorrowedFd::borrow_raw(fd), byte_len as i32, qh, ()) };
                        let wl_buf = pool.create_buffer(0, pw as i32, ph as i32, (pw * 4) as i32, wl_shm::Format::Argb8888, qh, ());
                        pool.destroy();
                        unsafe { libc::close(fd) };
                        w.bufs.push(ShmBuf { wl_buf, ptr: ptr.cast(), len: byte_len, w: pw, h: ph, busy: false });
                        w.bufs.len() - 1
                    }
                    None => continue,
                };
                w.prev_rgba.resize(pm.data().len(), 0);
                w.prev_rgba.copy_from_slice(pm.data());
                let b = &mut w.bufs[free_idx];
                let dst = unsafe { std::slice::from_raw_parts_mut(b.ptr, b.len) };
                rgba_to_bgra(pm.data(), dst);
                b.busy = true;
                w.surf.attach(Some(&b.wl_buf), 0, 0);
                for (rx, ry, rw, rh) in rects {
                    w.surf.damage_buffer(rx as i32, ry as i32, rw as i32, rh as i32);
                }
                w.surf.commit();
                flushed = true;
            }
            if flushed {
                let _ = self.conn.flush();
            }
            animating
        }

        pub fn pump(&mut self, timeout_ms: i32, extra_fds: &[i32]) {
            let _ = self.eq.dispatch_pending(&mut self.st);
            let _ = self.conn.flush();
            if let Some(guard) = self.eq.prepare_read() {
                let wl_fd = guard.connection_fd();
                use std::os::fd::AsRawFd;
                let mut pfds = vec![libc::pollfd { fd: wl_fd.as_raw_fd(), events: libc::POLLIN, revents: 0 }];
                for &efd in extra_fds {
                    if efd >= 0 {
                        pfds.push(libc::pollfd { fd: efd, events: libc::POLLIN, revents: 0 });
                    }
                }
                let rc = unsafe { libc::poll(pfds.as_mut_ptr(), pfds.len() as libc::nfds_t, timeout_ms) };
                if rc > 0 && pfds[0].revents & libc::POLLIN != 0 {
                    let _ = guard.read();
                } else {
                    drop(guard);
                }
                let _ = self.eq.dispatch_pending(&mut self.st);
            }
        }
    }
}

// =========================================================================
// Tier 2: Pure-Rust X11 / XWayland ARGB32 + XShape Backend (`x11rb`)
// =========================================================================

mod x11 {
    use super::Button;
    use super::*;
    use tiny_skia::Pixmap;
    use x11rb::connection::{Connection, RequestConnection};
    use x11rb::protocol::shape::{ConnectionExt as _, SK, SO};
    use x11rb::protocol::xproto::*;
    use x11rb::protocol::Event as XEvent;
    use x11rb::rust_connection::RustConnection;

    pub struct XWin {
        pub show_id: isize,
        pub input_id: isize,
        pub x: i32,
        pub y: i32,
        pub w: i32,
        pub h: i32,
        pub win: Window,
        pub gc: Gcontext,
        pub show_visible: bool,
        pub input_visible: bool,
        pub pixmap: Option<Pixmap>,
        pub prev_rgba: Vec<u8>,
        pub bgra: Vec<u8>,
        pub pending_region: Option<PendingRegion>,
    }

    pub struct X11 {
        pub conn: RustConnection,
        pub screen_num: usize,
        pub root: Window,
        pub visual: Visualid,
        pub colormap: Colormap,
        pub windows: Vec<XWin>,
        pub next_id: isize,
    }

    impl X11 {
        pub fn connect() -> Option<Self> {
            let (conn, screen_num) = RustConnection::connect(None).ok()?;
            let screen = &conn.setup().roots[screen_num];
            let root = screen.root;
            let visual = screen.allowed_depths.iter().filter(|d| d.depth == 32).flat_map(|d| d.visuals.iter()).find(|v| v.class == VisualClass::TRUE_COLOR).map(|v| v.visual_id)?;
            let colormap = conn.generate_id().ok()?;
            conn.create_colormap(ColormapAlloc::NONE, colormap, root, visual).ok()?;
            let _ = conn.flush();
            Some(Self { conn, screen_num, root, visual, colormap, windows: Vec::new(), next_id: 1 })
        }

        fn atom(&self, name: &[u8]) -> u32 {
            self.conn.intern_atom(false, name).ok().and_then(|c| c.reply().ok()).map(|r| r.atom).unwrap_or(0)
        }

        fn set_cardinals(&self, win: Window, prop: u32, vals: &[u32]) {
            let bytes: Vec<u8> = vals.iter().flat_map(|v| v.to_ne_bytes()).collect();
            let _ = self.conn.change_property(PropMode::REPLACE, win, prop, AtomEnum::CARDINAL, 32, vals.len() as u32, &bytes);
        }

        fn set_atoms(&self, win: Window, prop: u32, vals: &[u32]) {
            let bytes: Vec<u8> = vals.iter().flat_map(|v| v.to_ne_bytes()).collect();
            let _ = self.conn.change_property(PropMode::REPLACE, win, prop, AtomEnum::ATOM, 32, vals.len() as u32, &bytes);
        }

        pub fn pair(&mut self, x: i32, y: i32, w: i32, h: i32) -> Result<(isize, isize)> {
            let show_id = self.next_id;
            let input_id = self.next_id + 1;
            self.next_id += 2;

            let win = self.conn.generate_id().map_err(|e| Error::from(e.to_string()))?;
            let gc = self.conn.generate_id().map_err(|e| Error::from(e.to_string()))?;
            let events = EventMask::EXPOSURE
                | EventMask::POINTER_MOTION
                | EventMask::LEAVE_WINDOW
                | EventMask::BUTTON_PRESS
                | EventMask::BUTTON_RELEASE
                | EventMask::KEY_PRESS
                | EventMask::KEY_RELEASE
                | EventMask::FOCUS_CHANGE;
            let aux = CreateWindowAux::new().background_pixel(0).border_pixel(0).colormap(self.colormap).event_mask(events).override_redirect(0);
            self.conn
                .create_window(32, win, self.root, x as i16, y as i16, w.max(1) as u16, h.max(1) as u16, 0, WindowClass::INPUT_OUTPUT, self.visual, &aux)
                .map_err(|e| Error::from(e.to_string()))?;
            self.conn.create_gc(gc, win, &CreateGCAux::new()).map_err(|e| Error::from(e.to_string()))?;

            // Borderless dock overlay above windows, excluded from taskbar/pager
            let a_type = self.atom(b"_NET_WM_WINDOW_TYPE");
            let a_dock = self.atom(b"_NET_WM_WINDOW_TYPE_DOCK");
            self.set_atoms(win, a_type, &[a_dock]);
            let a_state = self.atom(b"_NET_WM_STATE");
            let states = [self.atom(b"_NET_WM_STATE_ABOVE"), self.atom(b"_NET_WM_STATE_SKIP_TASKBAR"), self.atom(b"_NET_WM_STATE_SKIP_PAGER"), self.atom(b"_NET_WM_STATE_STICKY")];
            self.set_atoms(win, a_state, &states);
            let a_motif = self.atom(b"_MOTIF_WM_HINTS");
            self.set_cardinals(win, a_motif, &[2, 0, 0, 0, 0]);

            // Start click-through
            let _ = self.conn.shape_rectangles(SO::SET, SK::INPUT, ClipOrdering::UNSORTED, win, 0, 0, &[]);
            let _ = self.conn.map_window(win);
            let _ = self.conn.configure_window(win, &ConfigureWindowAux::new().x(x).y(y).stack_mode(StackMode::ABOVE));
            let _ = self.conn.flush();

            self.windows.push(XWin { show_id, input_id, x, y, w, h, win, gc, show_visible: true, input_visible: true, pixmap: None, prev_rgba: Vec::new(), bgra: Vec::new(), pending_region: None });
            Ok((show_id, input_id))
        }

        pub fn set_region(&mut self, input_id: isize, boxes: &[(i32, i32, i32, i32, i32)]) {
            let Some(w) = self.windows.iter_mut().find(|w| w.input_id == input_id || w.show_id == input_id) else {
                return;
            };
            let rects: Vec<Rectangle> = if w.input_visible {
                region_rects(boxes)
                    .into_iter()
                    .map(|(x, y, rw, rh)| Rectangle {
                        x: x.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
                        y: y.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
                        width: rw.min(u16::MAX as i32) as u16,
                        height: rh.min(u16::MAX as i32) as u16,
                    })
                    .collect()
            } else {
                Vec::new()
            };
            w.pending_region = Some(boxes.to_vec());
            let _ = self.conn.shape_rectangles(SO::SET, SK::INPUT, ClipOrdering::UNSORTED, w.win, 0, 0, &rects);
            let _ = self.conn.flush();
        }

        pub fn set_visible(&mut self, id: isize, on: bool) {
            let Some(w) = self.windows.iter_mut().find(|w| w.show_id == id || w.input_id == id) else {
                return;
            };
            if w.show_id == id {
                w.show_visible = on;
                if !on {
                    let _ = self.conn.clear_area(false, w.win, 0, 0, w.w.max(1) as u16, w.h.max(1) as u16);
                    w.prev_rgba.fill(0);
                }
            } else {
                w.input_visible = on;
                if !on {
                    let _ = self.conn.shape_rectangles(SO::SET, SK::INPUT, ClipOrdering::UNSORTED, w.win, 0, 0, &[]);
                } else if let Some(b) = w.pending_region.clone() {
                    let _ = w;
                    self.set_region(id, &b);
                }
            }
            let _ = self.conn.flush();
        }

        pub fn set_focus(&mut self, id: isize) {
            if let Some(w) = self.windows.iter().find(|w| w.input_id == id || w.show_id == id) {
                let _ = self.conn.set_input_focus(InputFocus::PARENT, w.win, x11rb::CURRENT_TIME);
                let _ = self.conn.flush();
            }
        }

        pub fn raise(&mut self, id: isize) {
            if let Some(w) = self.windows.iter().find(|w| w.show_id == id || w.input_id == id) {
                let _ = self.conn.configure_window(w.win, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
                let _ = self.conn.flush();
            }
        }

        pub fn destroy(&mut self, id: isize) {
            let Some(pos) = self.windows.iter().position(|w| w.show_id == id || w.input_id == id) else {
                return;
            };
            let w = self.windows.remove(pos);
            let _ = self.conn.free_gc(w.gc);
            let _ = self.conn.destroy_window(w.win);
            let _ = self.conn.flush();
        }

        pub fn set_zone(&mut self, id: isize, edge: Edge, height: i32) {
            let Some(idx) = self.windows.iter().position(|w| w.show_id == id || w.input_id == id) else {
                return;
            };
            let w0 = &self.windows[idx];
            let (win, x, y, w, h) = (w0.win, w0.x, w0.y, w0.w, w0.h);
            let d = height.max(0) as u32;
            let a_strut = self.atom(b"_NET_WM_STRUT_PARTIAL");
            let vals = if d == 0 {
                [0u32; 12]
            } else {
                match edge {
                    Edge::Left => [d, 0, 0, 0, y.max(0) as u32, (y + h).max(0) as u32, 0, 0, 0, 0, 0, 0],
                    Edge::Right => [0, d, 0, 0, 0, 0, y.max(0) as u32, (y + h).max(0) as u32, 0, 0, 0, 0],
                    Edge::Top => [0, 0, d, 0, 0, 0, 0, 0, x.max(0) as u32, (x + w).max(0) as u32, 0, 0],
                    Edge::Bottom => [0, 0, 0, d, 0, 0, 0, 0, 0, 0, x.max(0) as u32, (x + w).max(0) as u32],
                }
            };
            self.set_cardinals(win, a_strut, &vals);
            let _ = self.conn.flush();
        }

        pub fn any_needs_render(&self, now: Instant, targets: &HashMap<isize, DesktopWindowTarget>) -> bool {
            self.windows.iter().any(|w| w.show_visible && targets.get(&w.show_id).is_some_and(|t| t.needs_render(now)))
        }

        #[allow(clippy::too_many_arguments)]
        fn upload_rect(conn: &RustConnection, win: Window, gc: Gcontext, max_bytes: usize, rgba: &[u8], bgra: &mut Vec<u8>, pw: u32, rx: u32, ry: u32, rw: u32, rh: u32) {
            if rw == 0 || rh == 0 {
                return;
            }
            let src_stride = (pw * 4) as usize;
            let dst_stride = (rw * 4) as usize;
            let x0 = rx as usize * 4;
            let x1 = x0 + dst_stride;
            let max_rows = (max_bytes / dst_stride.max(1)).max(1) as u32;
            let mut dy = 0u32;
            while dy < rh {
                let rows = (rh - dy).min(max_rows);
                bgra.resize(rows as usize * dst_stride, 0);
                for row in 0..rows as usize {
                    let s = (ry + dy + row as u32) as usize * src_stride;
                    let d = row * dst_stride;
                    rgba_to_bgra(&rgba[s + x0..s + x1], &mut bgra[d..d + dst_stride]);
                }
                let _ = conn.put_image(ImageFormat::Z_PIXMAP, win, gc, rw as u16, rows as u16, rx as i16, (ry + dy) as i16, 0, 32, bgra);
                dy += rows;
            }
        }

        pub fn present(&mut self, now: Instant, targets: &HashMap<isize, DesktopWindowTarget>) -> bool {
            let mut animating = false;
            let max_bytes = self.conn.maximum_request_bytes().saturating_sub(256).max(65536);
            let mut any_uploaded = false;
            for w in &mut self.windows {
                if !w.show_visible {
                    continue;
                }
                let Some(t) = targets.get(&w.show_id) else { continue };
                if !t.needs_render(now) {
                    continue;
                }
                let (pw, ph) = (w.w.max(1) as u32, w.h.max(1) as u32);
                if w.pixmap.as_ref().is_none_or(|p| p.width() != pw || p.height() != ph) {
                    if w.pixmap.is_some() {
                        let _ = self.conn.clear_area(false, w.win, 0, 0, pw as u16, ph as u16);
                    }
                    w.pixmap = Pixmap::new(pw, ph);
                    w.prev_rgba.resize((pw * ph * 4) as usize, 0);
                    w.prev_rgba.fill(0);
                }
                let Some(pm) = w.pixmap.as_mut() else { continue };
                animating |= t.render(now, pm);
                let src = pm.data();
                let rects = dirty_rects(&w.prev_rgba, src, pw, ph);
                if !rects.is_empty() {
                    let stride = pw as usize * 4;
                    for (rx, ry, rw, rh) in rects {
                        let x0 = rx as usize * 4;
                        let x1 = (rx + rw) as usize * 4;
                        for y in ry..ry + rh {
                            let s = y as usize * stride;
                            w.prev_rgba[s + x0..s + x1].copy_from_slice(&src[s + x0..s + x1]);
                        }
                        Self::upload_rect(&self.conn, w.win, w.gc, max_bytes, src, &mut w.bgra, pw, rx, ry, rw, rh);
                    }
                    any_uploaded = true;
                }
            }
            if any_uploaded {
                let _ = self.conn.flush();
            }
            animating
        }

        pub fn pump(&mut self, timeout_ms: i32, extra_fds: &[i32]) {
            use std::os::fd::AsRawFd;
            let mut processed = false;
            while let Ok(Some(ev)) = self.conn.poll_for_event() {
                processed = true;
                self.handle_event(ev);
            }
            if processed {
                return;
            }
            let mut pfds = vec![libc::pollfd { fd: self.conn.stream().as_raw_fd(), events: libc::POLLIN, revents: 0 }];
            for &fd in extra_fds {
                if fd >= 0 {
                    pfds.push(libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
                }
            }
            let rc = unsafe { libc::poll(pfds.as_mut_ptr(), pfds.len() as libc::nfds_t, timeout_ms) };
            if rc > 0 && pfds[0].revents & libc::POLLIN != 0 {
                while let Ok(Some(ev)) = self.conn.poll_for_event() {
                    self.handle_event(ev);
                }
            }
        }

        fn handle_event(&mut self, ev: XEvent) {
            let find_id = |wins: &[XWin], win: Window| wins.iter().find(|w| w.win == win).map(|w| (w.input_id, w.x, w.y));
            match ev {
                XEvent::Expose(e) if e.width > 0 && e.height > 0 => {
                    let max_bytes = self.conn.maximum_request_bytes().saturating_sub(256).max(65536);
                    if let Some(w) = self.windows.iter_mut().find(|w| w.win == e.window) {
                        if w.show_visible {
                            if let Some(pm) = w.pixmap.as_ref() {
                                let (pw, ph) = (pm.width(), pm.height());
                                let rx = (e.x as u32).min(pw);
                                let ry = (e.y as u32).min(ph);
                                let rw = (e.width as u32).min(pw - rx);
                                let rh = (e.height as u32).min(ph - ry);
                                Self::upload_rect(&self.conn, w.win, w.gc, max_bytes, pm.data(), &mut w.bgra, pw, rx, ry, rw, rh);
                                let _ = self.conn.flush();
                            }
                        }
                    }
                }
                XEvent::MotionNotify(e) => {
                    if let Some((id, wx, wy)) = find_id(&self.windows, e.event) {
                        let (sx, sy) = (wx + e.event_x as i32, wy + e.event_y as i32);
                        util::set_cursor(sx, sy);
                        push(Ev::Move(id, sx, sy));
                    }
                }
                XEvent::LeaveNotify(e) => {
                    if let Some((id, ..)) = find_id(&self.windows, e.event) {
                        push(Ev::Leave(id));
                    }
                }
                XEvent::ButtonPress(e) => {
                    if let Some((id, wx, wy)) = find_id(&self.windows, e.event) {
                        let (sx, sy) = (wx + e.event_x as i32, wy + e.event_y as i32);
                        util::set_cursor(sx, sy);
                        match e.detail {
                            1 => push(Ev::Press(id, Button::Left, sx, sy)),
                            2 => push(Ev::Press(id, Button::Middle, sx, sy)),
                            3 => push(Ev::Press(id, Button::Right, sx, sy)),
                            4 => push(Ev::Wheel(id, Wheel { delta: 120, fine: false }, sx, sy)),
                            5 => push(Ev::Wheel(id, Wheel { delta: -120, fine: false }, sx, sy)),
                            _ => {}
                        }
                    }
                }
                XEvent::ButtonRelease(e) => {
                    if let Some((id, wx, wy)) = find_id(&self.windows, e.event) {
                        let (sx, sy) = (wx + e.event_x as i32, wy + e.event_y as i32);
                        util::set_cursor(sx, sy);
                        let btn = match e.detail {
                            1 => Button::Left,
                            2 => Button::Middle,
                            3 => Button::Right,
                            _ => return,
                        };
                        push(Ev::Release(id, btn, sx, sy));
                    }
                }
                XEvent::KeyPress(e) => {
                    let evdev = (e.detail as u32).saturating_sub(8);
                    let shift = u16::from(e.state) & 1 != 0;
                    let ctrl = u16::from(e.state) & 4 != 0;
                    let alt = u16::from(e.state) & 8 != 0;
                    util::set_key_state(vk::VK_SHIFT.0, shift);
                    util::set_key_state(vk::VK_CONTROL.0, ctrl);
                    util::set_key_state(vk::VK_MENU.0, alt);
                    if let Some(vk) = evdev_to_vk(evdev) {
                        util::set_key_state(vk.0, true);
                        push(Ev::Key(vk.0));
                    }
                    if !ctrl && !alt {
                        if let Some(ch) = evdev_to_char(evdev, shift) {
                            push(Ev::Char(ch));
                        }
                    }
                }
                XEvent::KeyRelease(e) => {
                    let evdev = (e.detail as u32).saturating_sub(8);
                    if let Some(vk) = evdev_to_vk(evdev) {
                        util::set_key_state(vk.0, false);
                    }
                }
                XEvent::FocusIn(e) => {
                    if let Some((id, ..)) = find_id(&self.windows, e.event) {
                        push(Ev::Active(id, true));
                    }
                }
                XEvent::FocusOut(e) => {
                    if let Some((id, ..)) = find_id(&self.windows, e.event) {
                        push(Ev::Active(id, false));
                    }
                }
                _ => {}
            }
        }
    }
}

enum Backend {
    Wayland(Box<wl::Wayland>),
    X11(Box<x11::X11>),
    Headless(isize),
}

pub fn register() -> Result<()> {
    let pref = std::env::var("SMOOTH_BACKEND").unwrap_or_default().to_ascii_lowercase();
    let has_wl = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let has_x11 = std::env::var_os("DISPLAY").is_some();

    let wl_box = |a, b| wl::Wayland::connect(a, b).map(|w| Backend::Wayland(Box::new(w)));
    let x11_box = || x11::X11::connect().map(|x| Backend::X11(Box::new(x)));
    let backend = match pref.as_str() {
        "x11" => x11_box().unwrap_or(Backend::Headless(1)),
        "xdg" => wl_box(false, false).unwrap_or(Backend::Headless(1)),
        "wayland" => wl_box(true, false).or_else(x11_box).unwrap_or(Backend::Headless(1)),
        _ => {
            if has_wl {
                wl_box(true, true).or_else(|| if has_x11 { x11_box() } else { None }).or_else(|| wl_box(false, false)).unwrap_or(Backend::Headless(1))
            } else if has_x11 {
                x11_box().unwrap_or(Backend::Headless(1))
            } else {
                Backend::Headless(1)
            }
        }
    };

    smooth_platform::taskbar::register_zone_callback(Arc::new(|id, edge, h| {
        BACKEND.with_borrow_mut(|b| match b {
            Some(Backend::Wayland(w)) => w.set_zone(id, edge, h),
            Some(Backend::X11(x)) => x.set_zone(id, edge, h),
            _ => {}
        });
    }));

    BACKEND.with_borrow_mut(|b| *b = Some(backend));
    Ok(())
}

pub fn host() -> Result<isize> {
    let _ = wake_fds();
    let p = sock_path();
    let _ = std::fs::remove_file(&p);
    if let Ok(listener) = UnixListener::bind(&p) {
        let _ = listener.set_nonblocking(true);
        let cell = IPC_LISTENER.get_or_init(|| Mutex::new(None));
        if let Ok(mut g) = cell.lock() {
            *g = Some(listener);
            IPC_BOUND.store(true, Relaxed);
        }
    }
    Ok(1)
}

pub fn pair(x: i32, y: i32, w: i32, h: i32) -> Result<(isize, isize)> {
    BACKEND.with_borrow_mut(|b| match b.as_mut() {
        Some(Backend::Wayland(wl)) => Ok(wl.pair(x, y, w, h)),
        Some(Backend::X11(x11)) => x11.pair(x, y, w, h),
        Some(Backend::Headless(n)) => {
            let a = *n;
            *n += 2;
            Ok((a, a + 1))
        }
        None => Err(Error::from("display backend not initialized")),
    })
}

pub fn place(_h: isize, _x: i32, _y: i32, _w: i32, _h_px: i32) {}

pub fn region(input: isize, _origin: (i32, i32), boxes: &[(i32, i32, i32, i32, i32)]) {
    BACKEND.with_borrow_mut(|b| match b.as_mut() {
        Some(Backend::Wayland(wl)) => wl.set_region(input, boxes),
        Some(Backend::X11(x11)) => x11.set_region(input, boxes),
        _ => {}
    });
}

pub fn visible(h: isize, on: bool) {
    BACKEND.with_borrow_mut(|b| match b.as_mut() {
        Some(Backend::Wayland(wl)) => wl.set_visible(h, on),
        Some(Backend::X11(x11)) => x11.set_visible(h, on),
        _ => {}
    });
}

pub fn aim(_at: Vec<(isize, [i16; 4])>) {}

pub fn raise(h: isize) {
    BACKEND.with_borrow_mut(|b| {
        if let Some(Backend::X11(x11)) = b.as_mut() {
            x11.raise(h);
        }
    });
}

pub fn below(_h: isize, _other: isize) {}

pub fn destroy(h: isize) {
    if CAPTURE.get() == Some(h) {
        CAPTURE.set(None);
    }
    TARGETS.with_borrow_mut(|t| {
        t.remove(&h);
    });
    BACKEND.with_borrow_mut(|b| match b.as_mut() {
        Some(Backend::Wayland(wl)) => wl.destroy(h),
        Some(Backend::X11(x11)) => x11.destroy(h),
        _ => {}
    });
}

pub fn nudge(_h: isize) {
    wakeup();
}

pub fn captured() -> bool {
    CAPTURE.get().is_some()
}

pub fn capture(h: Option<isize>) {
    CAPTURE.set(h);
}

pub fn cursor_confined() -> bool {
    false
}
pub fn release_cursor() {}

pub fn focus(h: isize) {
    BACKEND.with_borrow_mut(|b| match b.as_mut() {
        Some(Backend::Wayland(wl)) => wl.set_focus(h, true),
        Some(Backend::X11(x11)) => x11.set_focus(h),
        _ => {}
    });
}

pub fn keyboard(_h: isize, _on: bool) -> Result<bool> {
    Ok(false)
}

pub fn held(k: vk::VIRTUAL_KEY) -> bool {
    util::pressed(k.0)
}

pub fn caret(_h: isize, _x: i32, _y: i32, _height: i32) {}
pub fn cancel_ime(_h: isize) {}

pub fn attach_target(show: isize, target: DesktopWindowTarget) {
    TARGETS.with_borrow_mut(|t| {
        t.insert(show, target);
    });
}

pub fn present_all(now: Instant) -> Option<u64> {
    TARGETS.with_borrow(|targets| {
        BACKEND.with_borrow_mut(|b| {
            let needs = match b.as_ref() {
                Some(Backend::Wayland(wl)) => wl.any_needs_render(now, targets),
                Some(Backend::X11(x11)) => x11.any_needs_render(now, targets),
                _ => false,
            };
            if !needs {
                return None;
            }
            if let Some(last) = LAST_PRESENT.get() {
                let elapsed = now.saturating_duration_since(last);
                if elapsed < FRAME_INTERVAL {
                    return Some((FRAME_INTERVAL - elapsed).as_millis().max(1) as u64);
                }
            }
            let animating = match b.as_mut() {
                Some(Backend::Wayland(wl)) => wl.present(now, targets),
                Some(Backend::X11(x11)) => x11.present(now, targets),
                _ => false,
            };
            LAST_PRESENT.set(Some(Instant::now()));
            animating.then_some(FRAME_INTERVAL.as_millis() as u64)
        })
    })
}

fn poll_ipc() {
    let Some(cell) = IPC_LISTENER.get() else { return };
    let Ok(guard) = cell.lock() else { return };
    let Some(listener) = guard.as_ref() else { return };
    while let Ok((mut stream, _)) = listener.accept() {
        let _ = stream.set_read_timeout(Some(Duration::from_millis(50)));
        let mut buf = String::new();
        let _ = stream.read_to_string(&mut buf);
        let cmd = buf.trim();
        if cmd == "QUIT" {
            let _ = writeln!(stream, "{}", std::process::id());
            push(Ev::Call(Call::Quit));
        } else if cmd == "SHOW" {
            let _ = writeln!(stream, "{}", std::process::id());
            push(Ev::Call(Call::Show));
        } else if let Some(action) = cmd.strip_prefix("KEY ") {
            let _ = writeln!(stream, "{}", std::process::id());
            smooth_platform::keys::dispatch_action(action);
        }
    }
}

pub fn pump(timeout_ms: u64) {
    use std::os::fd::AsRawFd;
    drain_wake_pipe();
    poll_ipc();
    let wake_r = wake_fds()[0];
    let ipc_fd = IPC_LISTENER.get().and_then(|c| c.lock().ok()).and_then(|g| g.as_ref().map(|l| l.as_raw_fd())).unwrap_or(-1);
    let extra = [wake_r, ipc_fd];
    let ms = timeout_ms.min(i32::MAX as u64) as i32;

    BACKEND.with_borrow_mut(|b| match b.as_mut() {
        Some(Backend::Wayland(wl)) => wl.pump(ms, &extra),
        Some(Backend::X11(x11)) => x11.pump(ms, &extra),
        _ => {
            let mut pfds = Vec::new();
            for &fd in &extra {
                if fd >= 0 {
                    pfds.push(libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
                }
            }
            if pfds.is_empty() {
                std::thread::sleep(Duration::from_millis(timeout_ms.min(50)));
            } else {
                unsafe {
                    let _ = libc::poll(pfds.as_mut_ptr(), pfds.len() as libc::nfds_t, ms);
                }
            }
        }
    });
    drain_wake_pipe();
    poll_ipc();
}

pub fn cleanup_ipc() {
    if IPC_BOUND.swap(false, Relaxed) {
        let _ = std::fs::remove_file(sock_path());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evdev_translates_keys_and_shifted_chars() {
        assert_eq!(evdev_to_vk(1), Some(vk::VK_ESCAPE));
        assert_eq!(evdev_to_vk(28), Some(vk::VK_RETURN));
        assert_eq!(evdev_to_vk(103), Some(vk::VK_UP));
        assert_eq!(evdev_to_char(30, false), Some('a'));
        assert_eq!(evdev_to_char(30, true), Some('A'));
        assert_eq!(evdev_to_char(2, true), Some('!'));
    }

    #[test]
    fn region_rects_keeps_monitor_local_coords_and_skips_empty() {
        assert_eq!(region_rects(&[(700, 340, 1220, 740, 16), (431, 1041, 565, 1092, 12), (10, 10, 5, 20, 0), (10, 20, 20, 19, 0)]), vec![(700, 340, 521, 401), (431, 1041, 135, 52)]);
    }

    #[test]
    fn dirty_rects_finds_tight_changed_bands_and_skips_identical() {
        let (pw, ph) = (40u32, 80u32);
        let prev = vec![0u8; (pw * ph * 4) as usize];
        assert!(dirty_rects(&prev, &prev, pw, ph).is_empty());

        let mut cur = prev.clone();
        // Band 1: rows 5..7, cols 10..15; Band 2: row 40, cols 2..4 (separated by >16 rows)
        for y in [5u32, 6] {
            for x in 10..15 {
                cur[(y * pw + x) as usize * 4 + 3] = 255;
            }
        }
        for x in 2..4 {
            cur[(40 * pw + x) as usize * 4] = 99;
        }
        assert_eq!(dirty_rects(&prev, &cur, pw, ph), vec![(10, 5, 5, 2), (2, 40, 2, 1)]);
    }
}
