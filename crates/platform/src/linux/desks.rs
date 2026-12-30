//! Virtual desktops / workspaces on Linux (Hyprland, Sway, Niri, X11 EWMH).
use crate::{util, Post};
use serde_json::Value;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Desk {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Desks {
    pub all: Vec<Desk>,
    pub shown: usize,
}

impl Default for Desks {
    fn default() -> Self {
        Self { all: vec![Desk::default()], shown: 0 }
    }
}

pub struct Watch(Arc<AtomicBool>);

impl Drop for Watch {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}

fn cmd_json(bin: &str, args: &[&str]) -> Option<Value> {
    let out = Command::new(bin).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| serde_json::from_slice(&out.stdout).ok()).flatten()
}

fn read() -> Desks {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        let cur = cmd_json("hyprctl", &["-j", "activeworkspace"]).and_then(|v| v.get("id").and_then(|x| x.as_i64()));
        if let Some(Value::Array(mut arr)) = cmd_json("hyprctl", &["-j", "workspaces"]) {
            arr.sort_by_key(|v| v.get("id").and_then(|x| x.as_i64()).unwrap_or(0));
            let mut all = Vec::new();
            let mut shown = 0;
            for (idx, w) in arr.iter().enumerate() {
                let id = w.get("id").and_then(|x| x.as_i64()).unwrap_or(0);
                if id <= 0 {
                    continue;
                }
                if Some(id) == cur {
                    shown = all.len();
                } else {
                    let _ = idx;
                }
                let name = w.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string();
                all.push(Desk { id: id.to_string(), name });
            }
            if !all.is_empty() {
                return Desks { all, shown };
            }
        }
    }
    if std::env::var_os("SWAYSOCK").is_some() {
        if let Some(Value::Array(arr)) = cmd_json("swaymsg", &["-t", "get_workspaces"]) {
            let mut all = Vec::new();
            let mut shown = 0;
            for w in arr {
                let num = w.get("num").and_then(|x| x.as_i64()).unwrap_or(0);
                let name = w.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string();
                if w.get("focused").and_then(|x| x.as_bool()).unwrap_or(false) {
                    shown = all.len();
                }
                all.push(Desk { id: num.to_string(), name });
            }
            if !all.is_empty() {
                return Desks { all, shown };
            }
        }
    }
    if std::env::var_os("DISPLAY").is_some() {
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _};
        if let Ok((conn, scr)) = x11rb::connect(None) {
            let root = conn.setup().roots[scr].root;
            let atom = |n: &[u8]| conn.intern_atom(false, n).ok().and_then(|c| c.reply().ok()).map(|r| r.atom).unwrap_or(0);
            let card = |a: u32| conn.get_property(false, root, a, AtomEnum::CARDINAL, 0, 1).ok().and_then(|c| c.reply().ok()).and_then(|r| r.value32()?.next());
            let count = card(atom(b"_NET_NUMBER_OF_DESKTOPS")).unwrap_or(1).clamp(1, 32) as usize;
            let cur = card(atom(b"_NET_CURRENT_DESKTOP")).unwrap_or(0) as usize;
            let all = (0..count).map(|i| Desk { id: i.to_string(), name: String::new() }).collect();
            return Desks { all, shown: cur.min(count - 1) };
        }
    }
    Desks::default()
}

pub fn watch(post: Post<Desks>) -> Option<Watch> {
    let stop = Arc::new(AtomicBool::new(false));
    let watch = Watch(stop.clone());
    util::thread("desks", move || {
        let mut last = None;
        while !stop.load(Relaxed) {
            let now = read();
            if last.as_ref() != Some(&now) {
                last = Some(now.clone());
                post(now);
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    });
    Some(watch)
}

pub fn go(by: isize) -> bool {
    if by == 0 {
        return true;
    }
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        let arg = if by > 0 { format!("+{by}") } else { format!("{by}") };
        return Command::new("hyprctl").args(["dispatch", "workspace", &arg]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
    }
    if std::env::var_os("SWAYSOCK").is_some() {
        let dir = if by > 0 { "next" } else { "prev" };
        return Command::new("swaymsg").args(["workspace", dir]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
    }
    if std::env::var_os("DISPLAY").is_some() {
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::{ClientMessageEvent, ConnectionExt as _, EventMask, CLIENT_MESSAGE_EVENT};
        let d = read();
        let target = (d.shown as isize + by).clamp(0, d.all.len().saturating_sub(1) as isize) as u32;
        if let Ok((conn, scr)) = x11rb::connect(None) {
            let root = conn.setup().roots[scr].root;
            if let Ok(a) = conn.intern_atom(false, b"_NET_CURRENT_DESKTOP").ok().and_then(|c| c.reply().ok()).ok_or(()) {
                let ev = ClientMessageEvent { response_type: CLIENT_MESSAGE_EVENT, format: 32, sequence: 0, window: root, type_: a.atom, data: [target, 0, 0, 0, 0].into() };
                let _ = conn.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, ev);
                let _ = conn.flush();
                return true;
            }
        }
    }
    false
}

pub fn add() -> bool {
    false
}

pub fn close() -> bool {
    false
}

pub fn task_view() -> bool {
    false
}
