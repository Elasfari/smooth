//! File picker via `zenity`/`kdialog` on Linux; colour picker stub.
use crate::jobs::{Link, Msg};
use std::process::{Command, Stdio};

pub fn file() -> Option<String> {
    let pick = |bin: &str, args: &[&str]| -> Option<String> {
        let out = Command::new(bin).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (out.status.success() && !s.is_empty()).then_some(s)
    };
    pick("zenity", &["--file-selection", "--file-filter=Images | *.png *.jpg *.jpeg *.webp *.bmp *.ico"])
        .or_else(|| pick("kdialog", &["--getopenfilename", ".", "*.png *.jpg *.jpeg *.webp *.bmp *.ico"]))
}

pub fn colour(link: &Link) {
    // shortcut: Wayland/X11 eyedropper requires xdg-desktop-portal Screenshot/PickColor D-Bus integration.
    link.send(Msg::Picked(None));
}
