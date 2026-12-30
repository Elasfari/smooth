//! Linux user installation (`~/.local/bin/smooth`, desktop entry, autostart) and Claude Code statusline hook.
use crate::win::{call, Call};
use smooth_core::i18n::tr;
use smooth_core::store::write_atomic;
use smooth_core::APP;
use smooth_platform::{util, Error, Result};
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

fn home_dir() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"))
}

fn exe() -> PathBuf {
    std::env::current_exe().unwrap_or_default()
}

fn bin_path() -> PathBuf {
    home_dir().join(".local/bin/smooth")
}

fn desktop_path() -> PathBuf {
    home_dir().join(".local/share/applications/smooth.desktop")
}

fn autostart_path() -> PathBuf {
    home_dir().join(".config/autostart/smooth.desktop")
}

pub fn autostart() -> bool {
    autostart_path().is_file()
}

pub fn mend_autostart() {}

pub fn set_autostart(on: bool) -> Result<()> {
    let p = autostart_path();
    if on {
        let target = if bin_path().is_file() { bin_path() } else { exe() };
        let body = format!("[Desktop Entry]\nType=Application\nName=Smooth\nComment={}\nExec=\"{}\"\nTerminal=false\nX-GNOME-Autostart-enabled=true\n", tr("A shell for Windows 11"), target.display());
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(p, body)?;
    } else if p.exists() {
        std::fs::remove_file(p)?;
    }
    Ok(())
}

pub fn installed() -> bool {
    exe() == bin_path()
}

pub fn begin() -> Result<()> {
    Command::new(exe()).arg("--install").spawn().map(drop).map_err(|e| Error::from(e.to_string()))
}

pub fn install() -> Result<()> {
    let (from, to) = (exe(), bin_path());
    if from != to {
        let _ = call(Call::Quit);
        std::thread::sleep(Duration::from_millis(300));
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(&from, &to)?;
        let mut perms = std::fs::metadata(&to)?.permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&to, perms)?;
    }
    let dp = desktop_path();
    if let Some(parent) = dp.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let body = format!("[Desktop Entry]\nType=Application\nName=Smooth\nComment=Floating bar and launcher for Linux\nExec=\"{}\"\nTerminal=false\nCategories=System;Utility;\n", to.display());
    std::fs::write(dp, body)?;
    println!("Installed Smooth to {}", to.display());
    Ok(())
}

pub fn refresh() {}

pub fn uninstall() -> Result<()> {
    let _ = call(Call::Quit);
    std::thread::sleep(Duration::from_millis(300));
    let _ = set_autostart(false);
    for p in [desktop_path(), bin_path()] {
        if p.exists() {
            let _ = std::fs::remove_file(p);
        }
    }
    println!("Removed Smooth from ~/.local/bin and ~/.local/share/applications.");
    Ok(())
}

pub fn failed(e: &Error) {
    if std::env::var_os("SMOOTH_TEST").is_some() {
        eprintln!("{e}");
    } else {
        eprintln!("{APP}: {}", e.message());
    }
}

const FLAG: &str = "--claude-statusline";

fn claude_settings() -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).unwrap_or_else(|| home_dir().join(".claude")).join("settings.json")
}

fn claude_account() -> String {
    let usual = home_dir().join(".claude");
    let dir = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).filter(|d| *d != usual);
    dir.map_or(String::new(), |d| smooth_core::usage::claude_account(&d.to_string_lossy()))
}

fn before_us(settings: &Path) -> PathBuf {
    settings.with_extension("json.before-smooth")
}

fn earlier_line() -> PathBuf {
    util::data_dir().join("claude-line.txt")
}

fn read_settings() -> std::result::Result<serde_json::Map<String, serde_json::Value>, String> {
    let p = claude_settings();
    match std::fs::read_to_string(&p) {
        Ok(t) if t.trim().is_empty() => Ok(Default::default()),
        Ok(t) => match serde_json::from_str(t.trim_start_matches('\u{feff}')) {
            Ok(serde_json::Value::Object(m)) => Ok(m),
            _ => Err(format!("{}: {}", tr("This file cannot be read"), p.display())),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
        Err(e) => Err(e.to_string()),
    }
}

fn write_settings(m: serde_json::Map<String, serde_json::Value>) -> std::result::Result<(), String> {
    let text = serde_json::to_string_pretty(&serde_json::Value::Object(m)).map_err(|e| e.to_string())?;
    write_atomic(&claude_settings(), (text + "\n").as_bytes()).map_err(|e| e.to_string())
}

fn line_of(m: &serde_json::Map<String, serde_json::Value>) -> Option<&str> {
    m.get("statusLine")?.get("command")?.as_str()
}

fn copy(line: &str) -> Option<&Path> {
    let before = line.split_once(FLAG)?.0.trim();
    let p = before.strip_prefix('"').and_then(|p| p.strip_suffix('"')).unwrap_or(before);
    (Path::new(p).is_absolute() && !p.contains('"')).then_some(Path::new(p))
}

pub fn claude_ready() -> bool {
    read_settings().is_ok_and(|m| line_of(&m).is_some_and(|l| l.contains(FLAG) && copy(l).is_none_or(|p| p.is_file())))
}

pub fn claude_setup() -> std::result::Result<(), String> {
    let mut m = read_settings()?;
    let p = claude_settings();
    if !p.parent().is_some_and(|d| d.is_dir()) {
        return Err(tr("Claude Code was not found on this computer").into());
    }
    match line_of(&m) {
        Some(c) if c.contains(FLAG) => {}
        Some(c) => write_atomic(&earlier_line(), c.as_bytes()).map_err(|e| e.to_string())?,
        None => {
            let _ = std::fs::remove_file(earlier_line());
        }
    }
    let backup = before_us(&p);
    if p.exists() && !backup.exists() {
        std::fs::copy(&p, &backup).map_err(|e| e.to_string())?;
    }
    let path = exe().to_string_lossy().into_owned();
    let path = if path.contains(' ') { format!("\"{path}\"") } else { path };
    let mut line = m.get("statusLine").and_then(|l| l.as_object()).cloned().unwrap_or_default();
    line.insert("type".into(), "command".into());
    line.insert("command".into(), format!("{path} {FLAG}").into());
    m.insert("statusLine".into(), line.into());
    write_settings(m)
}

pub fn claude_undo() -> std::result::Result<(), String> {
    for (_, f) in smooth_core::store::claude_files(&util::data_dir()) {
        let _ = std::fs::remove_file(f);
    }
    let mut m = read_settings()?;
    if !line_of(&m).is_some_and(|c| c.contains(FLAG)) {
        return Ok(());
    }
    match std::fs::read_to_string(earlier_line()) {
        Ok(c) => m["statusLine"]["command"] = c.into(),
        Err(_) => {
            m.shift_remove("statusLine");
        }
    }
    write_settings(m)
}

pub fn claude_line() {
    let mut json = String::new();
    let _ = std::io::stdin().read_to_string(&mut json);
    let plan = smooth_core::usage::claude(&json, util::now());
    let file = crate::jobs::claude_file(&claude_account());
    if let Some(note) = smooth_core::usage::claude_note(&std::fs::read_to_string(&file).unwrap_or_default(), &json) {
        let _ = write_atomic(&file, note.as_bytes());
    }
    if let Ok(line) = std::fs::read_to_string(earlier_line()) {
        if let Ok(mut p) = Command::new("sh").args(["-c", &line]).stdin(Stdio::piped()).spawn() {
            if let Some(mut i) = p.stdin.take() {
                let _ = i.write_all(json.as_bytes());
            }
            let _ = p.wait();
            return;
        }
    }
    let v: serde_json::Value = serde_json::from_str(&json).unwrap_or_default();
    let ai = smooth_core::config::Config::load(&crate::app::file("config.toml")).ai;
    let left = if ai.count == smooth_core::config::Count::Left { " left" } else { "" };
    let mut out = v.pointer("/model/display_name").and_then(|m| m.as_str()).unwrap_or("Claude").to_string();
    for w in plan.iter().flat_map(|p| &p.windows) {
        out += &format!(" · {} {:.0}%{left}", if w.length < 86400 { "5h" } else { "7d" }, ai.shown(w.used / 100.0) * 100.0);
    }
    println!("{out}");
}
