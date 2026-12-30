//! VPN connections on Linux via NetworkManager (`nmcli`).
use std::process::{Command, Stdio};

pub const PAGE: &str = "ms-settings:network-vpn";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Vpn {
    pub name: String,
    pub connected: bool,
}

pub fn list() -> Vec<Vpn> {
    let Ok(out) = Command::new("nmcli").args(["-t", "-f", "NAME,TYPE,STATE", "con", "show"]).stdin(Stdio::null()).stderr(Stdio::null()).output() else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let mut parts = l.rsplitn(3, ':');
            let state = parts.next()?;
            let kind = parts.next()?;
            let name = parts.next()?;
            (kind == "vpn" || kind == "wireguard").then(|| Vpn { name: name.to_string(), connected: state == "activated" })
        })
        .collect()
}

pub fn switch(name: &str, on: bool) -> bool {
    let action = if on { "up" } else { "down" };
    Command::new("nmcli").args(["con", action, name]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}
