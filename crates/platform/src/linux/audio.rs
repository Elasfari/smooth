//! PipeWire / PulseAudio control on Linux via `pactl`.
use crate::linux_parse::{parse_pactl_inputs, parse_pactl_sinks};
use crate::{Post, Result};
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::Duration;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub headphones: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    pub exe: String,
    pub volume: f32,
    pub muted: bool,
    pub playing: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sound {
    pub volume: f32,
    pub muted: bool,
    pub quiet: Option<bool>,
    pub device: String,
    pub devices: Vec<Device>,
    pub sessions: Vec<Session>,
    pub stepped: Option<(String, f32)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    Refresh,
    Volume(f32),
    Step(i32),
    Chime,
    ToggleMute,
    Device(String),
    Session(String, f32),
    SessionStep(String, i32),
    SessionMute(String, bool),
    Watch(bool),
    WatchMicrophones(bool),
    MuteMicrophones(bool),
}

pub struct Ears;

impl Ears {
    pub fn new(_changed: impl Fn() + 'static) -> Result<Ears> {
        Ok(Ears)
    }
    pub fn recording(&mut self) -> Vec<String> {
        let Ok(out) = Command::new("pactl").args(["list", "source-outputs"]).stdin(Stdio::null()).stderr(Stdio::null()).output() else {
            return Vec::new();
        };
        let text = String::from_utf8_lossy(&out.stdout);
        let mut apps = Vec::new();
        for line in text.lines() {
            let t = line.trim();
            if let Some((k, v)) = t.split_once('=') {
                if k.trim() == "application.process.binary" {
                    let app = v.trim().trim_matches('"').to_string();
                    if !app.is_empty() && !apps.contains(&app) {
                        apps.push(app);
                    }
                }
            }
        }
        apps
    }
}

fn pactl(args: &[&str]) -> Option<String> {
    let out = Command::new("pactl").args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn read_sound(include_sessions: bool) -> Sound {
    let default_sink = pactl(&["get-default-sink"]).map(|s| s.trim().to_string()).unwrap_or_default();
    let sinks = pactl(&["list", "sinks"]).map(|s| parse_pactl_sinks(&s)).unwrap_or_default();
    let cur = sinks.iter().find(|s| s.name == default_sink).or_else(|| sinks.first());
    let (volume, muted, device) = cur.map_or((0.5, false, String::new()), |s| (s.volume, s.muted, s.name.clone()));
    let devices = sinks.into_iter().map(|s| Device { id: s.name, name: if s.description.is_empty() { "Output".into() } else { s.description }, headphones: s.headphones }).collect();
    let sessions = if include_sessions {
        pactl(&["list", "sink-inputs"]).map(|s| parse_pactl_inputs(&s).into_iter().map(|i| Session { exe: i.exe, volume: i.volume, muted: i.muted, playing: i.playing }).collect()).unwrap_or_default()
    } else {
        Vec::new()
    };
    let quiet = pactl(&["get-source-mute", "@DEFAULT_SOURCE@"]).map(|s| s.contains("yes"));
    Sound { volume, muted, quiet, device, devices, sessions, stepped: None }
}

pub fn ring(_on: bool) {}

pub fn start(post: Post<Sound>) -> Sender<Cmd> {
    let (tx, rx) = channel::<Cmd>();
    let sub_tx = tx.clone();
    crate::util::thread("audio-sub", move || {
        if let Ok(mut child) = Command::new("pactl").args(["subscribe"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() {
            if let Some(stdout) = child.stdout.take() {
                for line in BufReader::new(stdout).lines().map_while(std::result::Result::ok) {
                    if line.contains("sink") {
                        let _ = sub_tx.send(Cmd::Refresh);
                    }
                }
            }
            let _ = child.wait();
        }
    });

    crate::util::thread("audio", move || {
        let mut watch = false;
        let mut last = read_sound(false);
        post(last.clone());
        loop {
            let msg = if watch {
                match rx.recv_timeout(Duration::from_millis(800)) {
                    Ok(c) => c,
                    Err(RecvTimeoutError::Timeout) => Cmd::Refresh,
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            } else {
                match rx.recv() {
                    Ok(c) => c,
                    Err(_) => break,
                }
            };
            match msg {
                Cmd::Refresh | Cmd::Chime | Cmd::WatchMicrophones(_) => {}
                Cmd::Watch(on) => watch = on,
                Cmd::MuteMicrophones(m) => {
                    let _ = pactl(&["set-source-mute", "@DEFAULT_SOURCE@", if m { "1" } else { "0" }]);
                }
                Cmd::Volume(v) => {
                    let pct = format!("{}%", (v.clamp(0.0, 1.0) * 100.0).round() as u32);
                    let _ = pactl(&["set-sink-volume", "@DEFAULT_SINK@", &pct]);
                }
                Cmd::Step(delta) => {
                    let sign = if delta >= 0 { "+" } else { "-" };
                    let pct = format!("{sign}{}%", delta.unsigned_abs());
                    let _ = pactl(&["set-sink-volume", "@DEFAULT_SINK@", &pct]);
                }
                Cmd::ToggleMute => {
                    let _ = pactl(&["set-sink-mute", "@DEFAULT_SINK@", "toggle"]);
                }
                Cmd::Device(id) => {
                    let _ = pactl(&["set-default-sink", &id]);
                }
                Cmd::Session(exe, v) => {
                    if let Some(text) = pactl(&["list", "sink-inputs"]) {
                        let pct = format!("{}%", (v.clamp(0.0, 1.0) * 100.0).round() as u32);
                        for inp in parse_pactl_inputs(&text) {
                            if inp.exe.eq_ignore_ascii_case(&exe) {
                                let idx = inp.index.to_string();
                                let _ = pactl(&["set-sink-input-volume", &idx, &pct]);
                            }
                        }
                    }
                }
                Cmd::SessionStep(exe, delta) => {
                    if let Some(text) = pactl(&["list", "sink-inputs"]) {
                        let sign = if delta >= 0 { "+" } else { "-" };
                        let pct = format!("{sign}{}%", delta.unsigned_abs());
                        for inp in parse_pactl_inputs(&text) {
                            if inp.exe.eq_ignore_ascii_case(&exe) {
                                let idx = inp.index.to_string();
                                let _ = pactl(&["set-sink-input-volume", &idx, &pct]);
                            }
                        }
                    }
                }
                Cmd::SessionMute(exe, muted) => {
                    if let Some(text) = pactl(&["list", "sink-inputs"]) {
                        let flag = if muted { "1" } else { "0" };
                        for inp in parse_pactl_inputs(&text) {
                            if inp.exe.eq_ignore_ascii_case(&exe) {
                                let idx = inp.index.to_string();
                                let _ = pactl(&["set-sink-input-mute", &idx, flag]);
                            }
                        }
                    }
                }
            }
            let cur = read_sound(watch);
            if cur != last {
                last = cur.clone();
                post(cur);
            }
        }
    });
    tx
}

pub const BANDS: usize = 5;

pub fn listen(_app: String, _post: Post<[f32; BANDS]>) {
    // shortcut: PipeWire per-stream FFT audio visualizer not implemented on Linux; waveform stays quiet.
}

pub fn stop_listening() {}
