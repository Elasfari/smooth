//! Battery, power profiles, and display brightness on Linux (`/sys/class/*`).
use crate::Post;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Sender};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
    pub plugged: bool,
    pub saver: bool,
    pub minutes: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Efficiency,
    Balanced,
    Performance,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub id: u128,
    pub name: String,
    pub active: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum Pick {
    Refresh,
    Mode(Mode),
    Plan(u128),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub monitor: isize,
    pub level: f32,
}

#[derive(Clone, Copy, Debug)]
pub enum Cmd {
    Refresh,
    Set(isize, f32),
}

pub fn battery() -> Option<Battery> {
    let rd = fs::read_dir("/sys/class/power_supply").ok()?;
    let mut bat_dir: Option<PathBuf> = None;
    let mut ac_online = false;
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with("BAT") && bat_dir.is_none() {
            bat_dir = Some(e.path());
        } else if (name.starts_with("AC") || name.starts_with("ADP")) && fs::read_to_string(e.path().join("online")).unwrap_or_default().trim() == "1" {
            ac_online = true;
        }
    }
    let dir = bat_dir?;
    let cap: u8 = fs::read_to_string(dir.join("capacity")).ok()?.trim().parse().ok()?;
    let status = fs::read_to_string(dir.join("status")).unwrap_or_default();
    let charging = status.trim().eq_ignore_ascii_case("Charging");
    let plugged = ac_online || charging || status.trim().eq_ignore_ascii_case("Full");
    let saver = mode() == Some(Mode::Efficiency);
    Some(Battery { percent: cap.min(100), charging, plugged, saver, minutes: None })
}

pub fn mode() -> Option<Mode> {
    let out = Command::new("powerprofilesctl").arg("get").stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    if !out.status.success() {
        return None;
    }
    match String::from_utf8_lossy(&out.stdout).trim() {
        "power-saver" => Some(Mode::Efficiency),
        "balanced" => Some(Mode::Balanced),
        "performance" => Some(Mode::Performance),
        _ => None,
    }
}

pub fn plans() -> Vec<Plan> {
    Vec::new()
}

pub fn duplicated() -> bool {
    false
}

pub fn schemes(post: Post<(Option<Mode>, Vec<Plan>)>) -> Sender<Pick> {
    let (tx, rx) = channel::<Pick>();
    crate::util::thread("power", move || {
        post((mode(), plans()));
        for p in rx {
            match p {
                Pick::Refresh => {}
                Pick::Mode(m) => {
                    let arg = match m {
                        Mode::Efficiency => "power-saver",
                        Mode::Balanced => "balanced",
                        Mode::Performance => "performance",
                    };
                    let _ = Command::new("powerprofilesctl").args(["set", arg]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
                }
                Pick::Plan(_) => {}
            }
            post((mode(), plans()));
        }
    });
    tx
}

fn read_backlights() -> Vec<(PathBuf, f32)> {
    let Ok(rd) = fs::read_dir("/sys/class/backlight") else { return Vec::new() };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        let cur: f32 = fs::read_to_string(p.join("brightness")).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0.0);
        let max: f32 = fs::read_to_string(p.join("max_brightness")).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0.0);
        if max > 0.0 {
            out.push((p, (cur / max).clamp(0.0, 1.0)));
        }
    }
    out
}

pub fn brightness(post: Post<Vec<Screen>>) -> Sender<Cmd> {
    let (tx, rx) = channel::<Cmd>();
    crate::util::thread("brightness", move || {
        let primary_id = || crate::util::monitors().first().map_or(1, |m| m.id);
        let report = || {
            let bl = read_backlights();
            if let Some((_, lvl)) = bl.first() {
                vec![Screen { monitor: primary_id(), level: *lvl }]
            } else {
                Vec::new()
            }
        };
        post(report());
        for cmd in rx {
            match cmd {
                Cmd::Refresh => post(report()),
                Cmd::Set(_mon, level) => {
                    let lvl = level.clamp(0.01, 1.0);
                    let pct = format!("{}%", (lvl * 100.0).round() as u32);
                    let ok = Command::new("brightnessctl").args(["set", &pct]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
                    if !ok {
                        for (p, _) in read_backlights() {
                            if let Ok(max) = fs::read_to_string(p.join("max_brightness")).map(|s| s.trim().parse::<f32>().unwrap_or(0.0)) {
                                let val = (max * lvl).round().max(1.0) as u32;
                                let _ = fs::write(p.join("brightness"), val.to_string());
                            }
                        }
                    }
                    post(report());
                }
            }
        }
    });
    tx
}
