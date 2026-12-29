//! Network, Wi-Fi (`nmcli`) and Bluetooth (`bluetoothctl`) control on Linux.
use crate::Post;
use std::fs;
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wifi {
    pub ssid: String,
    pub signal: u32,
    pub secure: bool,
    pub known: bool,
    pub connected: bool,
    pub profile: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bluetooth {
    pub name: String,
    pub connected: bool,
    pub battery: Option<u8>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Net {
    pub online: bool,
    pub name: String,
    pub wireless: bool,
    pub bars: u8,
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
    pub networks: Vec<Wifi>,
    pub scanning: bool,
    pub blocked: bool,
    pub failed: Option<String>,
    pub devices: Vec<Bluetooth>,
}

#[derive(Clone, Debug)]
pub enum Cmd {
    Refresh,
    Scan,
    Scanned(Instant),
    Devices,
    WifiPower(bool),
    BluetoothPower(bool),
    Connect(String, Option<String>),
    Check(String, u8, bool),
    Disconnect,
}

fn cmd_out(bin: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(bin).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn sysfs_online() -> (bool, bool, String) {
    let mut online = false;
    let mut wireless = false;
    let mut name = String::new();
    let Ok(rd) = fs::read_dir("/sys/class/net") else { return (false, false, String::new()) };
    for e in rd.flatten() {
        let iface = e.file_name().to_string_lossy().into_owned();
        if iface == "lo" {
            continue;
        }
        let state = fs::read_to_string(e.path().join("operstate")).unwrap_or_default();
        if state.trim() == "up" {
            online = true;
            if e.path().join("wireless").exists() {
                wireless = true;
            }
            if name.is_empty() {
                name = iface;
            }
        }
    }
    (online, wireless, name)
}

fn read_net(scan: bool, read_bt: bool) -> Net {
    let (mut online, mut wireless, mut name) = sysfs_online();
    let wifi = cmd_out("nmcli", &["radio", "wifi"]).map(|s| s.trim() == "enabled");
    let mut bars = if online { 4 } else { 0 };
    let mut networks = Vec::new();

    if wifi == Some(true) {
        let args = if scan {
            &["-t", "-f", "IN-USE,SSID,SIGNAL,SECURITY", "dev", "wifi", "list", "--rescan", "yes"][..]
        } else {
            &["-t", "-f", "IN-USE,SSID,SIGNAL,SECURITY", "dev", "wifi", "list", "--rescan", "no"][..]
        };
        if let Some(out) = cmd_out("nmcli", args) {
            let known_ssids: Vec<String> = cmd_out("nmcli", &["-t", "-f", "NAME,TYPE", "con", "show"])
                .unwrap_or_default()
                .lines()
                .filter_map(|l| {
                    let (n, t) = l.split_once(':')?;
                    t.contains("wireless").then(|| n.to_string())
                })
                .collect();
            for line in out.lines() {
                let parts: Vec<&str> = line.split(':').collect();
                if parts.len() < 4 {
                    continue;
                }
                let connected = parts[0].trim() == "*";
                let ssid = parts[1].trim().to_string();
                if ssid.is_empty() {
                    continue;
                }
                let signal: u32 = parts[2].trim().parse().unwrap_or(0);
                let secure = !parts[3].trim().is_empty() && parts[3].trim() != "--";
                if connected {
                    online = true;
                    wireless = true;
                    name = ssid.clone();
                    bars = match signal {
                        0..=20 => 1,
                        21..=45 => 2,
                        46..=75 => 3,
                        _ => 4,
                    };
                }
                if !networks.iter().any(|w: &Wifi| w.ssid == ssid) {
                    let known = known_ssids.iter().any(|k| k == &ssid);
                    networks.push(Wifi { ssid: ssid.clone(), signal, secure, known, connected, profile: ssid });
                }
            }
        }
    }

    let bluetooth = cmd_out("bluetoothctl", &["show"]).map(|s| s.contains("Powered: yes"));
    let mut devices = Vec::new();
    if read_bt && bluetooth == Some(true) {
        if let Some(paired) = cmd_out("bluetoothctl", &["devices", "Paired"]) {
            let conn_macs = cmd_out("bluetoothctl", &["devices", "Connected"]).unwrap_or_default();
            for line in paired.lines() {
                let mut split = line.splitn(3, ' ');
                if split.next() == Some("Device") {
                    if let (Some(mac), Some(dname)) = (split.next(), split.next()) {
                        devices.push(Bluetooth { name: dname.to_string(), connected: conn_macs.contains(mac), battery: None });
                    }
                }
            }
        }
    }

    Net { online, name, wireless, bars, wifi, bluetooth, networks, scanning: false, blocked: false, failed: None, devices }
}

pub fn start(post: Post<Net>) -> Sender<Cmd> {
    let (tx, rx) = channel::<Cmd>();
    crate::util::thread("net", move || {
        let mut cur = read_net(false, false);
        post(cur.clone());
        loop {
            match rx.recv_timeout(Duration::from_secs(10)) {
                Ok(cmd) => match cmd {
                    Cmd::Refresh | Cmd::Scanned(_) | Cmd::Check(_, _, _) => {
                        cur = read_net(false, false);
                        post(cur.clone());
                    }
                    Cmd::Scan => {
                        cur.scanning = true;
                        post(cur.clone());
                        cur = read_net(true, false);
                        post(cur.clone());
                    }
                    Cmd::Devices => {
                        cur = read_net(false, true);
                        post(cur.clone());
                    }
                    Cmd::WifiPower(on) => {
                        let _ = cmd_out("nmcli", &["radio", "wifi", if on { "on" } else { "off" }]);
                        cur = read_net(false, false);
                        post(cur.clone());
                    }
                    Cmd::BluetoothPower(on) => {
                        let _ = cmd_out("bluetoothctl", &["power", if on { "on" } else { "off" }]);
                        cur = read_net(false, true);
                        post(cur.clone());
                    }
                    Cmd::Connect(ssid, pass) => {
                        let ok = match pass.as_deref() {
                            Some(p) if !p.is_empty() => cmd_out("nmcli", &["dev", "wifi", "connect", &ssid, "password", p]).is_some(),
                            _ => cmd_out("nmcli", &["dev", "wifi", "connect", &ssid]).is_some(),
                        };
                        cur = read_net(false, false);
                        if !ok {
                            cur.failed = Some(ssid);
                        }
                        post(cur.clone());
                    }
                    Cmd::Disconnect => {
                        let _ = cmd_out("nmcli", &["con", "down", &cur.name]);
                        cur = read_net(false, false);
                        post(cur.clone());
                    }
                },
                Err(RecvTimeoutError::Timeout) => {
                    let next = read_net(false, false);
                    if next != cur {
                        cur = next;
                        post(cur.clone());
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    });
    tx
}
