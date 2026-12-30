//! Desktop wallpaper discovery and setting on Linux (GNOME, KDE, swww, feh).
use crate::image::{self, Pixels};
use crate::Post;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub enum Picture {
    File(String),
    Colour(u8, u8, u8),
}

fn cmd_out(bin: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(bin).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn clean_uri(s: &str) -> Option<String> {
    let u = s.trim().trim_matches('\'').trim_matches('"');
    let path = u.strip_prefix("file://").unwrap_or(u);
    (!path.is_empty() && Path::new(path).is_file()).then(|| path.to_string())
}

pub fn current(_x: i32, _y: i32) -> Picture {
    for key in ["picture-uri-dark", "picture-uri"] {
        if let Some(uri) = cmd_out("gsettings", &["get", "org.gnome.desktop.background", key]) {
            if let Some(p) = clean_uri(&uri) {
                return Picture::File(p);
            }
        }
    }
    if let Some(swww) = cmd_out("swww", &["query"]) {
        if let Some(idx) = swww.find("currently displaying: image: ") {
            let p = swww[idx + 29..].lines().next().unwrap_or("").trim();
            if Path::new(p).is_file() {
                return Picture::File(p.to_string());
            }
        }
    }
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        let kde = home.join(".config/plasma-org.kde.plasma.desktop-appletsrc");
        if let Ok(text) = std::fs::read_to_string(kde) {
            for line in text.lines() {
                if let Some(v) = line.strip_prefix("Image=") {
                    if let Some(p) = clean_uri(v) {
                        return Picture::File(p);
                    }
                }
            }
        }
    }
    Picture::Colour(24, 28, 38)
}

pub fn pixels(p: &Picture, w: u32, h: u32) -> Pixels {
    let plain = |r: u8, g: u8, b: u8| Pixels { w, h, bgra: [b, g, r, 255].repeat((w * h) as usize) };
    match p {
        Picture::Colour(r, g, b) => plain(*r, *g, *b),
        Picture::File(f) => match image::load(f, w.max(h) * 2) {
            Ok(i) => crop(&i, w, h),
            Err(_) => plain(24, 28, 38),
        },
    }
}

fn crop(i: &Pixels, w: u32, h: u32) -> Pixels {
    let k = (w as f32 / i.w as f32).max(h as f32 / i.h as f32);
    let (sw, sh) = ((w as f32 / k) as u32, (h as f32 / k) as u32);
    let (x, y) = ((i.w - sw.min(i.w)) / 2, (i.h - sh.min(i.h)) / 2);
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for r in 0..h {
        let sy = (y + (r as f32 / k) as u32).min(i.h - 1);
        for c in 0..w {
            let sx = (x + (c as f32 / k) as u32).min(i.w - 1);
            let at = ((sy * i.w + sx) * 4) as usize;
            out.extend_from_slice(&i.bgra[at..at + 4]);
        }
    }
    Pixels { w, h, bgra: out }
}

pub fn watch(_post: Post<()>) {}

pub fn set(path: &str, _x: i32, _y: i32) -> bool {
    let uri = format!("file://{path}");
    let g_ok = Command::new("gsettings").args(["set", "org.gnome.desktop.background", "picture-uri", &uri]).status().is_ok_and(|s| s.success())
        && Command::new("gsettings").args(["set", "org.gnome.desktop.background", "picture-uri-dark", &uri]).status().is_ok_and(|s| s.success());
    if g_ok {
        return true;
    }
    if Command::new("swww").args(["img", path]).status().is_ok_and(|s| s.success()) {
        return true;
    }
    if Command::new("plasma-apply-wallpaperimage").arg(path).status().is_ok_and(|s| s.success()) {
        return true;
    }
    Command::new("feh").args(["--bg-fill", path]).status().is_ok_and(|s| s.success())
}

pub fn choices(max: usize) -> Vec<String> {
    let mut dirs = Vec::new();
    if let Picture::File(f) = current(0, 0) {
        if let Some(p) = Path::new(&f).parent() {
            dirs.push(p.to_path_buf());
        }
    }
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        dirs.push(home.join("Pictures/Wallpapers"));
        dirs.push(home.join("Pictures"));
    }
    dirs.push(PathBuf::from("/usr/share/backgrounds"));
    dirs.push(PathBuf::from("/usr/share/wallpapers"));

    let mut out = Vec::new();
    for d in dirs {
        let Ok(rd) = std::fs::read_dir(d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_file() && p.extension().and_then(|s| s.to_str()).is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png" | "webp")) {
                let s = p.to_string_lossy().into_owned();
                if !out.contains(&s) {
                    out.push(s);
                    if out.len() >= max {
                        return out;
                    }
                }
            }
        }
    }
    out
}
