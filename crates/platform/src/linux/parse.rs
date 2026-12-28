//! Pure-Rust parsers for Linux desktop entries, /proc stats, and pactl output.
//! Free of Linux-only syscalls so unit tests run on any host OS.
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopEntry {
    pub id: String,
    pub name: String,
    pub exec: String,
    pub icon: String,
    pub categories: String,
    pub terminal: bool,
    pub no_display: bool,
}

/// Strip freedesktop field codes (%u, %U, %f, %F, %i, %c, %k, etc.) and outer quotes.
pub fn clean_exec(exec: &str) -> (String, Vec<String>) {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut esc = false;
    for ch in exec.chars() {
        if esc {
            cur.push(ch);
            esc = false;
            continue;
        }
        if ch == '\\' && quote != Some('\'') {
            esc = true;
            continue;
        }
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => cur.push(ch),
            None if ch == '"' || ch == '\'' => quote = Some(ch),
            None if ch.is_whitespace() => {
                if !cur.is_empty() {
                    parts.push(std::mem::take(&mut cur));
                }
            }
            None => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        parts.push(cur);
    }
    let filtered: Vec<String> = parts.into_iter().filter(|p| !(p.starts_with('%') && p.len() == 2 && p.chars().nth(1).is_some_and(|c| "fFuUdDnNickvm".contains(c)))).collect();
    let mut cmd = filtered.into_iter();
    let bin = cmd.next().unwrap_or_default();
    (bin, cmd.collect())
}

/// Parse an XDG `.desktop` file's `[Desktop Entry]` section.
pub fn parse_desktop(id: &str, content: &str) -> Option<DesktopEntry> {
    let mut in_entry = false;
    let mut entry_type = String::new();
    let mut name = String::new();
    let mut exec = String::new();
    let mut icon = String::new();
    let mut categories = String::new();
    let mut terminal = false;
    let mut no_display = false;
    let mut hidden = false;

    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let k = k.trim();
        let v = v.trim();
        match k {
            "Type" => entry_type = v.to_string(),
            "Name" if name.is_empty() => name = v.to_string(),
            "Exec" if exec.is_empty() => exec = v.to_string(),
            "Icon" if icon.is_empty() => icon = v.to_string(),
            "Categories" if categories.is_empty() => categories = v.to_string(),
            "Terminal" => terminal = v.eq_ignore_ascii_case("true"),
            "NoDisplay" => no_display = v.eq_ignore_ascii_case("true"),
            "Hidden" => hidden = v.eq_ignore_ascii_case("true"),
            _ => {}
        }
    }

    if entry_type != "Application" || hidden || no_display || name.is_empty() || exec.is_empty() {
        return None;
    }
    Some(DesktopEntry { id: id.to_string(), name, exec, icon, categories, terminal, no_display })
}

/// Parse total and idle CPU jiffies from `/proc/stat`.
pub fn parse_proc_stat(content: &str) -> Option<(u64, u64)> {
    let line = content.lines().find(|l| l.starts_with("cpu "))?;
    let nums: Vec<u64> = line.split_whitespace().skip(1).filter_map(|s| s.parse().ok()).collect();
    if nums.len() < 4 {
        return None;
    }
    let total: u64 = nums.iter().sum();
    let idle = nums[3].saturating_add(*nums.get(4).unwrap_or(&0));
    Some((total, idle))
}

/// Parse `(used_bytes, total_bytes)` from `/proc/meminfo`.
pub fn parse_proc_meminfo(content: &str) -> Option<(u64, u64)> {
    let mut total_kb = None;
    let mut avail_kb = None;
    let mut free_kb = None;
    let mut buffers_kb = 0u64;
    let mut cached_kb = 0u64;
    for line in content.lines() {
        let Some((k, rest)) = line.split_once(':') else { continue };
        let val = rest.split_whitespace().next().and_then(|s| s.parse::<u64>().ok())?;
        match k.trim() {
            "MemTotal" => total_kb = Some(val),
            "MemAvailable" => avail_kb = Some(val),
            "MemFree" => free_kb = Some(val),
            "Buffers" => buffers_kb = val,
            "Cached" => cached_kb = val,
            _ => {}
        }
    }
    let total = total_kb? * 1024;
    let avail = avail_kb.unwrap_or_else(|| free_kb.unwrap_or(0) + buffers_kb + cached_kb) * 1024;
    Some((total.saturating_sub(avail), total))
}

/// Parse `(rx_bytes, tx_bytes)` summed across non-loopback interfaces from `/proc/net/dev`.
pub fn parse_proc_net_dev(content: &str) -> (u64, u64) {
    let (mut rx, mut tx) = (0u64, 0u64);
    for line in content.lines().skip(2) {
        let Some((iface, rest)) = line.split_once(':') else { continue };
        if iface.trim() == "lo" {
            continue;
        }
        let cols: Vec<u64> = rest.split_whitespace().filter_map(|s| s.parse().ok()).collect();
        if cols.len() >= 9 {
            rx = rx.saturating_add(cols[0]);
            tx = tx.saturating_add(cols[8]);
        }
    }
    (rx, tx)
}

#[derive(Clone, Debug, PartialEq)]
pub struct PactlSink {
    pub name: String,
    pub description: String,
    pub volume: f32,
    pub muted: bool,
    pub headphones: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PactlInput {
    pub index: u32,
    pub exe: String,
    pub volume: f32,
    pub muted: bool,
    pub playing: bool,
}

fn parse_pct_volume(line: &str) -> Option<f32> {
    let pct_pos = line.find('%')?;
    let before = &line[..pct_pos];
    let num_str: String = before.chars().rev().take_while(|c| c.is_ascii_digit()).collect::<String>().chars().rev().collect();
    let pct: f32 = num_str.parse().ok()?;
    Some((pct / 100.0).clamp(0.0, 1.5))
}

/// Parse `pactl list sinks`.
pub fn parse_pactl_sinks(content: &str) -> Vec<PactlSink> {
    let mut out = Vec::new();
    let mut cur: Option<PactlSink> = None;
    for raw in content.lines() {
        let line = raw.trim();
        if line.starts_with("Sink #") {
            if let Some(s) = cur.take() {
                out.push(s);
            }
            cur = Some(PactlSink { name: String::new(), description: String::new(), volume: 1.0, muted: false, headphones: false });
            continue;
        }
        let Some(s) = cur.as_mut() else { continue };
        if let Some(v) = line.strip_prefix("Name:") {
            s.name = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("Description:") {
            s.description = v.trim().to_string();
        } else if line.starts_with("Mute:") {
            s.muted = line.contains("yes");
        } else if line.starts_with("Volume:") {
            if let Some(v) = parse_pct_volume(line) {
                s.volume = v.min(1.0);
            }
        } else if (line.starts_with("Active Port:") || line.contains("headphones") || line.contains("headset"))
            && (line.to_lowercase().contains("headphone") || line.to_lowercase().contains("headset"))
        {
            s.headphones = true;
        }
    }
    if let Some(s) = cur {
        out.push(s);
    }
    out
}

/// Parse `pactl list sink-inputs`.
pub fn parse_pactl_inputs(content: &str) -> Vec<PactlInput> {
    let mut out = Vec::new();
    let mut cur: Option<PactlInput> = None;
    let mut props: HashMap<String, String> = HashMap::new();
    let finish = |mut inp: PactlInput, p: &mut HashMap<String, String>| {
        inp.exe = p.get("application.process.binary").or_else(|| p.get("application.name")).cloned().unwrap_or_default();
        p.clear();
        inp
    };
    for raw in content.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix("Sink Input #") {
            if let Some(prev) = cur.take() {
                out.push(finish(prev, &mut props));
            }
            let index = rest.trim().parse().unwrap_or(0);
            cur = Some(PactlInput { index, exe: String::new(), volume: 1.0, muted: false, playing: true });
            continue;
        }
        let Some(inp) = cur.as_mut() else { continue };
        if line.starts_with("Mute:") {
            inp.muted = line.contains("yes");
        } else if line.starts_with("Corked:") {
            inp.playing = !line.contains("yes");
        } else if line.starts_with("Volume:") {
            if let Some(v) = parse_pct_volume(line) {
                inp.volume = v.min(1.0);
            }
        } else if let Some((k, v)) = line.split_once('=') {
            let key = k.trim().to_string();
            let val = v.trim().trim_matches('"').to_string();
            props.insert(key, val);
        }
    }
    if let Some(prev) = cur {
        out.push(finish(prev, &mut props));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_desktop_entries_and_strips_field_codes() {
        let src = r#"
[Desktop Entry]
Type=Application
Name=Firefox Web Browser
Exec=/usr/lib/firefox/firefox %u
Icon=firefox
Categories=Network;WebBrowser;
Terminal=false

[Desktop Action new-window]
Name=Open a New Window
Exec=firefox -new-window
"#;
        let d = parse_desktop("firefox.desktop", src).unwrap();
        assert_eq!(d.name, "Firefox Web Browser");
        assert_eq!(d.icon, "firefox");
        let (bin, args) = clean_exec(&d.exec);
        assert_eq!(bin, "/usr/lib/firefox/firefox");
        assert!(args.is_empty());

        let hidden = "[Desktop Entry]\nType=Application\nName=Hidden\nExec=foo\nNoDisplay=true\n";
        assert!(parse_desktop("h.desktop", hidden).is_none());
    }

    #[test]
    fn parses_proc_stat_and_meminfo_and_net() {
        let stat = "cpu  100 10 40 800 50 0 0 0 0 0\ncpu0 50 5 20 400 25 0 0 0 0 0\n";
        assert_eq!(parse_proc_stat(stat), Some((1000, 850)));

        let mem = "MemTotal:       16000000 kB\nMemFree:         2000000 kB\nMemAvailable:   10000000 kB\n";
        assert_eq!(parse_proc_meminfo(mem), Some((6000000 * 1024, 16000000 * 1024)));

        let net = "Inter-|   Receive\n face |bytes\n    lo: 1000 0 0 0 0 0 0 0 1000\n  eth0: 4096 1 0 0 0 0 0 0 2048\n";
        assert_eq!(parse_proc_net_dev(net), (4096, 2048));
    }

    #[test]
    fn parses_pactl_sinks_and_inputs() {
        let sinks = r#"
Sink #42
	State: RUNNING
	Name: alsa_output.pci-0000_00_1f.3.analog-stereo
	Description: Built-in Audio Analog Stereo
	Mute: no
	Volume: front-left: 49152 /  75% / -7.50 dB,   front-right: 49152 /  75% / -7.50 dB
	Active Port: analog-output-headphones
"#;
        let parsed = parse_pactl_sinks(sinks);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].description, "Built-in Audio Analog Stereo");
        assert!((parsed[0].volume - 0.75).abs() < 0.01);
        assert!(!parsed[0].muted);
        assert!(parsed[0].headphones);

        let inputs = r#"
Sink Input #99
	Corked: no
	Mute: no
	Volume: front-left: 32768 /  50% / -18.06 dB
	Properties:
		application.name = "Spotify"
		application.process.binary = "spotify"
"#;
        let pin = parse_pactl_inputs(inputs);
        assert_eq!(pin.len(), 1);
        assert_eq!(pin[0].index, 99);
        assert_eq!(pin[0].exe, "spotify");
        assert!((pin[0].volume - 0.50).abs() < 0.01);
        assert!(pin[0].playing);
    }
}
