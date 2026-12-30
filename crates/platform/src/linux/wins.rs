//! Linux window management across Hyprland, Sway, Niri, and X11/XWayland EWMH.
use crate::image::Pixels;
use crate::util;
use crate::Post;
use serde_json::Value;
use smooth_core::config::Profile;
use smooth_core::layout::Sides;
use smooth_core::tasks::Aside;
use smooth_core::{rect, Rect};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Win {
    pub hwnd: isize,
    pub title: String,
    pub aumid: String,
    pub exe: String,
    pub pid: u32,
    pub minimized: bool,
    pub monitor: isize,
}

#[derive(Clone, Debug, PartialEq)]
struct Extra {
    rect: Option<(i32, i32, i32, i32)>,
    fullscreen: bool,
    raw_id: String,
}

type WinState = (Vec<Win>, HashMap<isize, Extra>, isize);

static STATE: OnceLock<Mutex<WinState>> = OnceLock::new();

pub static FOLLOW: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    List,
    Foreground,
    Moved,
    Taskbar,
    Banner,
    Bubble(isize),
}

pub static NO_BANNERS: AtomicBool = AtomicBool::new(false);

pub fn let_banner() -> bool {
    false
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Backend {
    Hyprland,
    Sway,
    Niri,
    X11,
    None,
}

fn backend() -> Backend {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        Backend::Hyprland
    } else if std::env::var_os("SWAYSOCK").is_some() {
        Backend::Sway
    } else if std::env::var_os("NIRI_SOCKET").is_some() {
        Backend::Niri
    } else if std::env::var_os("DISPLAY").is_some() {
        Backend::X11
    } else {
        Backend::None
    }
}

fn hash_id(s: &str) -> isize {
    let h = s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |acc, b| (acc ^ b as u64).wrapping_mul(0x100_0000_01b3));
    ((h & 0x7fff_ffff_ffff_ffff) as isize).max(1)
}

fn cmd_json(bin: &str, args: &[&str]) -> Option<Value> {
    let out = Command::new(bin).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| serde_json::from_slice(&out.stdout).ok()).flatten()
}

fn hypr_list() -> (Vec<Win>, HashMap<isize, Extra>, isize) {
    let mut wins = Vec::new();
    let mut extras = HashMap::new();
    let active_addr = cmd_json("hyprctl", &["-j", "activewindow"]).and_then(|v| v.get("address").and_then(|a| a.as_str()).map(str::to_string)).unwrap_or_default();
    let fg = if active_addr.is_empty() { 0 } else { hash_id(&active_addr) };

    if let Some(Value::Array(arr)) = cmd_json("hyprctl", &["-j", "clients"]) {
        for c in arr {
            let addr = c.get("address").and_then(|v| v.as_str()).unwrap_or("");
            if addr.is_empty() {
                continue;
            }
            let hwnd = hash_id(addr);
            let title = c.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let class = c.get("class").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let pid = c.get("pid").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let exe = if pid > 0 { util::process_path(pid).unwrap_or_default() } else { String::new() };
            let at = c.get("at").and_then(|v| v.as_array());
            let sz = c.get("size").and_then(|v| v.as_array());
            let rect = match (at, sz) {
                (Some(a), Some(s)) if a.len() >= 2 && s.len() >= 2 => {
                    let x = a[0].as_i64().unwrap_or(0) as i32;
                    let y = a[1].as_i64().unwrap_or(0) as i32;
                    let w = s[0].as_i64().unwrap_or(0) as i32;
                    let h = s[1].as_i64().unwrap_or(0) as i32;
                    Some((x, y, x + w, y + h))
                }
                _ => None,
            };
            let monitor = rect.map_or(1, |(l, t, _, _)| util::monitor_at(l + 4, t + 4));
            let fullscreen = c.get("fullscreen").and_then(|v| v.as_u64()).unwrap_or(0) > 0;
            let hidden = c.get("hidden").and_then(|v| v.as_bool()).unwrap_or(false);
            wins.push(Win { hwnd, title, aumid: class, exe, pid, minimized: hidden, monitor });
            extras.insert(hwnd, Extra { rect, fullscreen, raw_id: addr.to_string() });
        }
    }
    (wins, extras, fg)
}

fn sway_walk(node: &Value, wins: &mut Vec<Win>, extras: &mut HashMap<isize, Extra>, fg: &mut isize) {
    let is_win = node.get("type").and_then(|v| v.as_str()).is_some_and(|t| t == "con" || t == "floating_con") && node.get("pid").and_then(|v| v.as_u64()).is_some();
    if is_win {
        let id = node.get("id").and_then(|v| v.as_i64()).unwrap_or(0) as isize;
        if id != 0 {
            let title = node.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let aumid = node.get("app_id").and_then(|v| v.as_str()).or_else(|| node.pointer("/window_properties/class").and_then(|v| v.as_str())).unwrap_or("").to_string();
            let pid = node.get("pid").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let exe = if pid > 0 { util::process_path(pid).unwrap_or_default() } else { String::new() };
            let focused = node.get("focused").and_then(|v| v.as_bool()).unwrap_or(false);
            if focused {
                *fg = id;
            }
            let fullscreen = node.get("fullscreen_mode").and_then(|v| v.as_u64()).unwrap_or(0) > 0;
            let rect = node.get("rect").and_then(|r| {
                let x = r.get("x")?.as_i64()? as i32;
                let y = r.get("y")?.as_i64()? as i32;
                let w = r.get("width")?.as_i64()? as i32;
                let h = r.get("height")?.as_i64()? as i32;
                Some((x, y, x + w, y + h))
            });
            let monitor = rect.map_or(1, |(l, t, _, _)| util::monitor_at(l + 4, t + 4));
            let visible = node.get("visible").and_then(|v| v.as_bool()).unwrap_or(true);
            wins.push(Win { hwnd: id, title, aumid, exe, pid, minimized: !visible, monitor });
            extras.insert(id, Extra { rect, fullscreen, raw_id: id.to_string() });
        }
    }
    for key in ["nodes", "floating_nodes"] {
        if let Some(Value::Array(arr)) = node.get(key) {
            for child in arr {
                sway_walk(child, wins, extras, fg);
            }
        }
    }
}

fn sway_list() -> (Vec<Win>, HashMap<isize, Extra>, isize) {
    let mut wins = Vec::new();
    let mut extras = HashMap::new();
    let mut fg = 0;
    if let Some(tree) = cmd_json("swaymsg", &["-t", "get_tree"]) {
        sway_walk(&tree, &mut wins, &mut extras, &mut fg);
    }
    (wins, extras, fg)
}

fn niri_list() -> (Vec<Win>, HashMap<isize, Extra>, isize) {
    let mut wins = Vec::new();
    let mut extras = HashMap::new();
    let mut fg = 0;
    if let Some(Value::Array(arr)) = cmd_json("niri", &["msg", "-j", "windows"]) {
        for w in arr {
            let id = w.get("id").and_then(|v| v.as_i64()).unwrap_or(0) as isize;
            if id == 0 {
                continue;
            }
            let title = w.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let aumid = w.get("app_id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let pid = w.get("pid").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let exe = if pid > 0 { util::process_path(pid).unwrap_or_default() } else { String::new() };
            let focused = w.get("is_focused").and_then(|v| v.as_bool()).unwrap_or(false);
            if focused {
                fg = id;
            }
            wins.push(Win { hwnd: id, title, aumid, exe, pid, minimized: false, monitor: 1 });
            extras.insert(id, Extra { rect: None, fullscreen: false, raw_id: id.to_string() });
        }
    }
    (wins, extras, fg)
}

fn x11_list() -> (Vec<Win>, HashMap<isize, Extra>, isize) {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, Window};
    let Ok((conn, scr_idx)) = x11rb::connect(None) else {
        return (Vec::new(), HashMap::new(), 0);
    };
    let root = conn.setup().roots[scr_idx].root;
    let atom = |name: &[u8]| conn.intern_atom(false, name).ok().and_then(|c| c.reply().ok()).map(|r| r.atom).unwrap_or(0);
    let a_list = atom(b"_NET_CLIENT_LIST");
    let a_active = atom(b"_NET_ACTIVE_WINDOW");
    let a_name = atom(b"_NET_WM_NAME");
    let a_utf8 = atom(b"UTF8_STRING");
    let a_pid = atom(b"_NET_WM_PID");
    let a_state = atom(b"_NET_WM_STATE");
    let a_hidden = atom(b"_NET_WM_STATE_HIDDEN");
    let a_full = atom(b"_NET_WM_STATE_FULLSCREEN");

    let fg = conn.get_property(false, root, a_active, AtomEnum::WINDOW, 0, 1).ok().and_then(|c| c.reply().ok()).and_then(|r| r.value32()?.next()).unwrap_or(0) as isize;

    let ids: Vec<Window> = conn.get_property(false, root, a_list, AtomEnum::WINDOW, 0, 4096).ok().and_then(|c| c.reply().ok()).and_then(|r| r.value32().map(|v| v.collect())).unwrap_or_default();

    let mut wins = Vec::new();
    let mut extras = HashMap::new();
    let self_pid = std::process::id();
    for w in ids {
        let pid = conn.get_property(false, w, a_pid, AtomEnum::CARDINAL, 0, 1).ok().and_then(|c| c.reply().ok()).and_then(|r| r.value32()?.next()).unwrap_or(0);
        if pid == self_pid {
            continue;
        }
        let title = conn
            .get_property(false, w, a_name, a_utf8, 0, 512)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| String::from_utf8_lossy(&r.value).into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                conn.get_property(false, w, AtomEnum::WM_NAME, AtomEnum::STRING, 0, 512).ok().and_then(|c| c.reply().ok()).map(|r| String::from_utf8_lossy(&r.value).into_owned()).unwrap_or_default()
            });
        let aumid = conn
            .get_property(false, w, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 256)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.value.split(|&b| b == 0).rfind(|s| !s.is_empty()).map(|s| String::from_utf8_lossy(s).into_owned()).unwrap_or_default())
            .unwrap_or_default();
        let states: Vec<u32> = conn.get_property(false, w, a_state, AtomEnum::ATOM, 0, 32).ok().and_then(|c| c.reply().ok()).and_then(|r| r.value32().map(|v| v.collect())).unwrap_or_default();
        let minimized = states.contains(&a_hidden);
        let fullscreen = states.contains(&a_full);
        let geom = conn.get_geometry(w).ok().and_then(|c| c.reply().ok());
        let rect = geom.and_then(|g| {
            let tr = conn.translate_coordinates(w, root, 0, 0).ok()?.reply().ok()?;
            Some((tr.dst_x as i32, tr.dst_y as i32, tr.dst_x as i32 + g.width as i32, tr.dst_y as i32 + g.height as i32))
        });
        let monitor = rect.map_or(1, |(l, t, _, _)| util::monitor_at(l + 4, t + 4));
        let exe = if pid > 0 { util::process_path(pid).unwrap_or_default() } else { String::new() };
        wins.push(Win { hwnd: w as isize, title, aumid, exe, pid, minimized, monitor });
        extras.insert(w as isize, Extra { rect, fullscreen, raw_id: w.to_string() });
    }
    (wins, extras, fg)
}

fn fetch_all() -> (Vec<Win>, HashMap<isize, Extra>, isize) {
    let data = match backend() {
        Backend::Hyprland => hypr_list(),
        Backend::Sway => sway_list(),
        Backend::Niri => niri_list(),
        Backend::X11 => x11_list(),
        Backend::None => (Vec::new(), HashMap::new(), 0),
    };
    let cell = STATE.get_or_init(|| Mutex::new((Vec::new(), HashMap::new(), 0)));
    if let Ok(mut g) = cell.lock() {
        *g = data.clone();
    }
    data
}

#[derive(Default)]
pub struct Lister {
    _private: (),
}

impl Lister {
    pub fn list(&self, _all_desktops: bool) -> Vec<(Win, Option<Aside>)> {
        fetch_all().0.into_iter().map(|w| (w, None)).collect()
    }
}

pub fn elsewhere(h: isize) -> bool {
    exists(h)
}

pub fn all_desktops() -> (bool, bool) {
    (false, false)
}

pub fn title(h: isize) -> String {
    STATE.get().and_then(|c| c.lock().ok()).and_then(|g| g.0.iter().find(|w| w.hwnd == h).map(|w| w.title.clone())).unwrap_or_default()
}

pub fn front_is_locked() -> bool {
    false
}

pub fn stays(_h: isize) -> bool {
    false
}

pub fn profile(_h: isize, _app: &str) -> Option<Profile> {
    None
}

pub fn icon(h: isize) -> Option<Pixels> {
    let aumid = STATE.get().and_then(|c| c.lock().ok()).and_then(|g| g.0.iter().find(|w| w.hwnd == h).map(|w| w.aumid.clone()))?;
    crate::apps::icon(&aumid, 64, false)
}

pub fn monitor_of(h: isize) -> isize {
    STATE.get().and_then(|c| c.lock().ok()).and_then(|g| g.0.iter().find(|w| w.hwnd == h).map(|w| w.monitor)).unwrap_or(1)
}

pub fn foreground() -> isize {
    STATE.get().and_then(|c| c.lock().ok()).map_or(0, |g| g.2)
}

pub fn menu_of(_process: u32, _known: impl Fn(isize) -> bool) -> bool {
    false
}

pub fn root_owner(h: isize) -> isize {
    h
}

pub fn pid(h: isize) -> u32 {
    STATE.get().and_then(|c| c.lock().ok()).and_then(|g| g.0.iter().find(|w| w.hwnd == h).map(|w| w.pid)).unwrap_or(0)
}

pub fn exists(h: isize) -> bool {
    h != 0 && STATE.get().and_then(|c| c.lock().ok()).is_some_and(|g| g.0.iter().any(|w| w.hwnd == h))
}

pub fn minimized(h: isize) -> bool {
    STATE.get().and_then(|c| c.lock().ok()).and_then(|g| g.0.iter().find(|w| w.hwnd == h).map(|w| w.minimized)).unwrap_or(false)
}

pub fn is_consent(_h: isize) -> bool {
    false
}

fn raw_id(h: isize) -> Option<String> {
    STATE.get().and_then(|c| c.lock().ok()).and_then(|g| g.1.get(&h).map(|e| e.raw_id.clone()))
}

pub fn activate(h: isize) {
    match backend() {
        Backend::Hyprland => {
            if let Some(addr) = raw_id(h) {
                let _ = Command::new("hyprctl").args(["dispatch", "focuswindow", &format!("address:{addr}")]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
            }
        }
        Backend::Sway => {
            let _ = Command::new("swaymsg").args([&format!("[con_id={h}]"), "focus"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        }
        Backend::Niri => {
            let _ = Command::new("niri").args(["msg", "action", "focus-window", "--id", &h.to_string()]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        }
        Backend::X11 => {
            use x11rb::connection::Connection;
            use x11rb::protocol::xproto::{ClientMessageEvent, ConnectionExt as _, EventMask, CLIENT_MESSAGE_EVENT};
            if let Ok((conn, scr)) = x11rb::connect(None) {
                let root = conn.setup().roots[scr].root;
                if let Ok(a) = conn.intern_atom(false, b"_NET_ACTIVE_WINDOW").ok().and_then(|c| c.reply().ok()).ok_or(()) {
                    let ev = ClientMessageEvent { response_type: CLIENT_MESSAGE_EVENT, format: 32, sequence: 0, window: h as u32, type_: a.atom, data: [2, 0, 0, 0, 0].into() };
                    let _ = conn.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, ev);
                    let _ = conn.flush();
                }
            }
        }
        Backend::None => {}
    }
}

pub fn front(h: isize) {
    activate(h);
}

pub fn follow(_rooms: &[(isize, Sides, Sides)]) {}

pub fn let_forward() {}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Landing {
    pub monitor: isize,
    pub seen: Rect,
}

pub fn landing(h: isize, x: i32, y: i32) -> Option<Landing> {
    let mon_id = util::monitor_at(x, y);
    let m = util::monitors().into_iter().find(|m| m.id == mon_id)?;
    if !exists(h) {
        return None;
    }
    Some(Landing { monitor: mon_id, seen: rect(m.x as f32 + 40.0, m.y as f32 + 40.0, (m.w - 80).max(200) as f32, (m.h - 120).max(200) as f32) })
}

pub fn move_to(h: isize, l: &Landing) -> bool {
    let Some(m) = util::monitors().into_iter().find(|m| m.id == l.monitor) else { return false };
    match backend() {
        Backend::Hyprland => {
            if let Some(addr) = raw_id(h) {
                let _ = Command::new("hyprctl").args(["dispatch", "focuswindow", &format!("address:{addr}")]).status();
                return Command::new("hyprctl").args(["dispatch", "movewindow", &format!("mon:{}", m.name)]).status().is_ok();
            }
            false
        }
        Backend::Sway => Command::new("swaymsg").args([&format!("[con_id={h}]"), "move", "container", "to", "output", &m.name]).status().is_ok(),
        _ => false,
    }
}

pub fn peek(_target: Option<(isize, isize)>) -> bool {
    false
}

pub fn minimize(h: isize) {
    if backend() == Backend::X11 {
        let _ = Command::new("xdotool").args(["windowminimize", &h.to_string()]).spawn();
    }
}

pub fn resize(_h: isize, _up: bool) {}
pub fn halve(_h: isize, _right: bool) {}
pub fn next_screen(_h: isize, _right: bool) {}

pub fn close(h: isize) {
    match backend() {
        Backend::Hyprland => {
            if let Some(addr) = raw_id(h) {
                let _ = Command::new("hyprctl").args(["dispatch", "closewindow", &format!("address:{addr}")]).spawn();
            }
        }
        Backend::Sway => {
            let _ = Command::new("swaymsg").args([&format!("[con_id={h}]"), "kill"]).spawn();
        }
        Backend::Niri => {
            let _ = Command::new("niri").args(["msg", "action", "close-window", "--id", &h.to_string()]).spawn();
        }
        Backend::X11 => {
            use x11rb::connection::Connection;
            use x11rb::protocol::xproto::{ClientMessageEvent, ConnectionExt as _, EventMask, CLIENT_MESSAGE_EVENT};
            if let Ok((conn, scr)) = x11rb::connect(None) {
                let root = conn.setup().roots[scr].root;
                if let Ok(a) = conn.intern_atom(false, b"_NET_CLOSE_WINDOW").ok().and_then(|c| c.reply().ok()).ok_or(()) {
                    let ev = ClientMessageEvent { response_type: CLIENT_MESSAGE_EVENT, format: 32, sequence: 0, window: h as u32, type_: a.atom, data: [0, 2, 0, 0, 0].into() };
                    let _ = conn.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, ev);
                    let _ = conn.flush();
                }
            }
        }
        Backend::None => {}
    }
}

pub fn hung(_h: isize) -> bool {
    false
}

pub fn is_shell(_pid: u32) -> bool {
    false
}

pub fn end_task(pid: u32) -> bool {
    pid > 1 && unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) == 0 }
}

pub fn end(pid: u32) -> bool {
    pid > 1 && unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) == 0 }
}

pub fn elevated(pid: u32) -> bool {
    let Ok(status) = std::fs::read_to_string(format!("/proc/{pid}/status")) else { return false };
    status.lines().find(|l| l.starts_with("Uid:")).is_some_and(|l| l.split_whitespace().nth(1) == Some("0"))
}

pub fn behind_desktop() -> Vec<isize> {
    Vec::new()
}

pub fn fullscreen(h: isize) -> Option<isize> {
    let g = STATE.get()?.lock().ok()?;
    let w = g.0.iter().find(|w| w.hwnd == h)?;
    let ex = g.1.get(&h)?;
    ex.fullscreen.then_some(w.monitor)
}

pub fn lies_over(_h: isize, _ours: isize) -> bool {
    false
}

pub fn scaled() -> Vec<isize> {
    Vec::new()
}

pub fn reaches(h: isize, monitor: isize, (l, t, r, b): (i32, i32, i32, i32)) -> bool {
    let Some(g) = STATE.get().and_then(|c| c.lock().ok()) else { return false };
    let Some(w) = g.0.iter().find(|w| w.hwnd == h) else { return false };
    if w.minimized || w.monitor != monitor {
        return false;
    }
    let Some(Some((wl, wt, wr, wb))) = g.1.get(&h).map(|e| e.rect) else { return false };
    wl < r && wr > l && wt < b && wb > t
}

pub fn fills(_h: isize, _monitor: isize) -> bool {
    false
}

pub fn start_host(_h: isize) -> bool {
    false
}

pub fn start_open() -> bool {
    false
}

pub fn shell_overlay(_h: isize) -> bool {
    false
}

pub fn game_running() -> bool {
    false
}

pub fn presenting() -> bool {
    false
}

pub fn watch_xbox(_post: Post<bool>) {}

pub fn listed_game(exe: &str) -> bool {
    exe.contains("steamapps/common")
}

pub fn hide_bubble(_h: isize) {}

fn hypr_socket_watch(post: &Post<Change>) -> bool {
    let Some(his) = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE") else { return false };
    let xdg = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
    let sock_path = format!("{xdg}/hypr/{}/.socket2.sock", his.to_string_lossy());
    let Ok(mut stream) = UnixStream::connect(&sock_path) else { return false };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut buf = [0u8; 4096];
    let mut pending = String::new();
    loop {
        match stream.read(&mut buf) {
            Ok(0) => return true,
            Ok(n) => {
                pending.push_str(&String::from_utf8_lossy(&buf[..n]));
                while let Some(pos) = pending.find('\n') {
                    let line = pending[..pos].to_string();
                    pending.drain(..=pos);
                    if line.starts_with("activewindow") {
                        post(Change::Foreground);
                    } else if line.starts_with("openwindow") || line.starts_with("closewindow") || line.starts_with("movewindow") {
                        post(Change::List);
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => {}
            Err(_) => return true,
        }
    }
}

pub fn watch(post: Post<Change>) {
    util::thread("wins-watch", move || {
        if backend() == Backend::Hyprland {
            let _ = hypr_socket_watch(&post);
        }
        let mut prev_ids: HashSet<isize> = HashSet::new();
        let mut prev_fg = 0isize;
        loop {
            let (wins, _, fg) = fetch_all();
            let ids: HashSet<isize> = wins.iter().map(|w| w.hwnd).collect();
            if ids != prev_ids {
                prev_ids = ids;
                post(Change::List);
            }
            if fg != prev_fg {
                prev_fg = fg;
                post(Change::Foreground);
            }
            std::thread::sleep(Duration::from_millis(600));
        }
    });
}

pub fn describe(exe: &str) -> String {
    util::file_stem(exe)
}

pub fn says(_exe: &str, _what: &str) -> Option<String> {
    None
}

#[allow(dead_code)]
fn _unused_write_ref(s: &mut UnixStream) {
    let _ = s.flush();
}
