//! Night light toggle on Linux (GNOME color settings).
use std::process::{Command, Stdio};

pub fn get() -> Option<bool> {
    let out = Command::new("gsettings").args(["get", "org.gnome.settings-daemon.plugins.color", "night-light-enabled"]).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim() == "true")
}

pub fn switch(on: bool) {
    let val = if on { "true" } else { "false" };
    let _ = Command::new("gsettings").args(["set", "org.gnome.settings-daemon.plugins.color", "night-light-enabled", val]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
}
