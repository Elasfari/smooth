//! Clipboard read/write on Linux via `wl-paste`/`wl-copy` (Wayland) or `xclip` (X11).
use crate::image::Pixels;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io::Write;
use std::process::{Command, Stdio};

#[derive(Clone, Debug, PartialEq)]
pub enum Clip {
    Text(String),
    Files(Vec<String>),
    Image(Pixels),
    Png(Vec<u8>),
}

pub fn owner() -> isize {
    0
}
pub fn owner_program() -> Option<String> {
    None
}
pub fn watch(_h: isize) {}

fn wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
}

fn read_cmd(bin: &str, args: &[&str]) -> Option<Vec<u8>> {
    let out = Command::new(bin).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    (out.status.success() && !out.stdout.is_empty()).then_some(out.stdout)
}

fn list_types() -> Vec<String> {
    let out = if wayland() { read_cmd("wl-paste", &["--list-types"]) } else { read_cmd("xclip", &["-selection", "clipboard", "-t", "TARGETS", "-o"]) };
    out.map(|b| String::from_utf8_lossy(&b).lines().map(|s| s.trim().to_string()).collect()).unwrap_or_default()
}

fn read(_owner: isize) -> Option<Clip> {
    let types = list_types();
    if types.iter().any(|t| t == "text/uri-list") {
        let data = if wayland() { read_cmd("wl-paste", &["-t", "text/uri-list"]) } else { read_cmd("xclip", &["-selection", "clipboard", "-t", "text/uri-list", "-o"]) };
        if let Some(b) = data {
            let files: Vec<String> = String::from_utf8_lossy(&b).lines().filter_map(|l| l.trim().strip_prefix("file://").map(str::to_string)).collect();
            if !files.is_empty() {
                return Some(Clip::Files(files));
            }
        }
    }
    if types.iter().any(|t| t == "image/png") {
        let data = if wayland() { read_cmd("wl-paste", &["-t", "image/png"]) } else { read_cmd("xclip", &["-selection", "clipboard", "-t", "image/png", "-o"]) };
        if let Some(b) = data {
            return Some(Clip::Png(b));
        }
    }
    let text = if wayland() { read_cmd("wl-paste", &["--no-newline"]).or_else(|| read_cmd("wl-paste", &[])) } else { read_cmd("xclip", &["-selection", "clipboard", "-o"]) };
    text.map(|b| Clip::Text(String::from_utf8_lossy(&b).into_owned())).filter(|c| !matches!(c, Clip::Text(s) if s.is_empty()))
}

pub fn read_text(_owner: isize) -> Option<String> {
    let text = if wayland() { read_cmd("wl-paste", &["--no-newline"]).or_else(|| read_cmd("wl-paste", &[])) } else { read_cmd("xclip", &["-selection", "clipboard", "-o"]) }?;
    let s = String::from_utf8_lossy(&text).into_owned();
    (!s.is_empty()).then_some(s)
}

pub fn reader() -> isize {
    0
}

pub fn read_changed(owner: isize, last: &mut u32) -> Option<Clip> {
    let clip = read(owner)?;
    let mut h = DefaultHasher::new();
    match &clip {
        Clip::Text(t) => (1u8, t).hash(&mut h),
        Clip::Files(f) => (2u8, f).hash(&mut h),
        Clip::Png(b) => (3u8, b).hash(&mut h),
        Clip::Image(p) => (4u8, p.w, p.h, &p.bgra).hash(&mut h),
    }
    let seq = (h.finish() as u32).max(1);
    if seq == *last {
        return None;
    }
    *last = seq;
    Some(clip)
}

fn pipe_write(bin: &str, args: &[&str], bytes: &[u8]) -> bool {
    let Ok(mut child) = Command::new(bin).args(args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(bytes);
    }
    child.wait().is_ok_and(|s| s.success())
}

pub fn write(_owner: isize, c: &Clip) -> bool {
    let (mime, bytes): (&str, Vec<u8>) = match c {
        Clip::Text(t) => ("text/plain;charset=utf-8", t.as_bytes().to_vec()),
        Clip::Files(f) => {
            let uris = f.iter().map(|p| format!("file://{p}")).collect::<Vec<_>>().join("\r\n");
            ("text/uri-list", uris.into_bytes())
        }
        Clip::Png(b) => ("image/png", b.clone()),
        Clip::Image(p) => {
            let Ok(b) = crate::image::png(p) else { return false };
            ("image/png", b)
        }
    };
    if wayland() {
        pipe_write("wl-copy", &["--type", mime], &bytes)
    } else {
        pipe_write("xclip", &["-selection", "clipboard", "-t", mime, "-i"], &bytes)
    }
}

pub fn write_secret(owner: isize, t: &str) -> bool {
    write(owner, &Clip::Text(t.to_string()))
}
