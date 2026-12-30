//! File picker via `zenity`/`kdialog` on Linux; colour picker stub.
use crate::jobs::{Link, Msg};
use std::process::{Command, Stdio};

fn ask(zenity_args: &[&str], kdialog_args: &[&str]) -> Option<String> {
    let run = |bin: &str, args: &[&str]| -> Option<String> {
        let out = Command::new(bin).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (out.status.success() && !s.is_empty()).then_some(s)
    };
    run("zenity", zenity_args).or_else(|| run("kdialog", kdialog_args))
}

pub fn picture() -> Option<String> {
    ask(&["--file-selection", "--file-filter=Images | *.png *.jpg *.jpeg *.webp *.bmp *.ico"], &["--getopenfilename", ".", "*.png *.jpg *.jpeg *.webp *.bmp *.ico"])
}

pub fn program() -> Option<String> {
    ask(&["--file-selection"], &["--getopenfilename", ".", "*"])
}

pub fn settings(save: bool) -> Option<String> {
    if save {
        ask(&["--file-selection", "--save", "--filename=Smooth.toml", "--file-filter=TOML | *.toml"], &["--getsavefilename", "Smooth.toml", "*.toml"])
    } else {
        ask(&["--file-selection", "--file-filter=TOML | *.toml"], &["--getopenfilename", ".", "*.toml"])
    }
}

pub fn colour(link: &Link) {
    // shortcut: Wayland/X11 eyedropper requires xdg-desktop-portal Screenshot/PickColor D-Bus integration.
    link.send(Msg::Picked(None));
}
