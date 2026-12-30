//! Wi-Fi hotspot state & toggle on Linux via NetworkManager (`nmcli`).
use std::process::{Command, Stdio};

pub const PAGE: &str = "ms-settings:network-mobilehotspot";

pub fn get() -> Option<bool> {
    let out = Command::new("nmcli").args(["-t", "-f", "NAME,TYPE,STATE", "con", "show", "--active"]).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Some(text.lines().any(|l| l.contains("Hotspot") || l.contains("ap")))
}

pub fn switch(on: bool) -> bool {
    if on {
        let out = Command::new("nmcli").args(["-t", "-f", "DEVICE,TYPE", "dev", "status"]).stdin(Stdio::null()).stderr(Stdio::null()).output();
        let Ok(out) = out else { return false };
        let dev = String::from_utf8_lossy(&out.stdout).lines().find_map(|l| l.split_once(':').filter(|(_, t)| t.starts_with("wifi")).map(|(d, _)| d.to_string()));
        let Some(dev) = dev else { return false };
        Command::new("nmcli").args(["dev", "wifi", "hotspot", "ifname", &dev]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
    } else {
        Command::new("nmcli").args(["con", "down", "Hotspot"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
    }
}
