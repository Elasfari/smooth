//! System load and disk usage on Linux from `/proc` and `statvfs`.
use crate::linux_parse::{parse_proc_meminfo, parse_proc_net_dev, parse_proc_stat};
use std::collections::HashMap;
use std::ffi::CString;
use std::fs;
use std::time::Instant;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Disk {
    pub letter: char,
    pub label: String,
    pub free: u64,
    pub total: u64,
    pub busy: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    pub cpu: f32,
    pub mem_used: u64,
    pub mem_total: u64,
    pub disks: Vec<Disk>,
    pub down: f64,
    pub up: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Process {
    pub exe: String,
    pub cpu: f32,
    pub memory: u64,
}

#[derive(Default)]
pub struct Sampler {
    cpu: (u64, u64),
    net: Option<(u64, u64, Instant)>,
    drives: HashMap<String, (u64, Instant)>,
    per_process: HashMap<u32, u64>,
    total_cpu_top: u64,
    top_at: Option<Instant>,
}

fn read_proc_stat() -> Option<(u64, u64)> {
    let s = fs::read_to_string("/proc/stat").ok()?;
    parse_proc_stat(&s)
}

fn disk_activity_map() -> HashMap<String, u64> {
    let mut map = HashMap::new();
    let Ok(s) = fs::read_to_string("/proc/diskstats") else { return map };
    for line in s.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() >= 13 {
            if let Ok(io_ms) = cols[12].parse::<u64>() {
                map.insert(cols[2].to_string(), io_ms);
            }
        }
    }
    map
}

pub fn disks() -> Vec<Disk> {
    let Ok(mounts) = fs::read_to_string("/proc/mounts") else { return Vec::new() };
    let mut out = Vec::new();
    let mut seen = HashMap::<String, usize>::new();
    for line in mounts.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 3 {
            continue;
        }
        let (dev, mp, fstype) = (cols[0], cols[1], cols[2]);
        if !dev.starts_with('/') && fstype != "zfs" && fstype != "btrfs" {
            continue;
        }
        if matches!(fstype, "squashfs" | "tmpfs" | "devtmpfs" | "overlay" | "proc" | "sysfs") {
            continue;
        }
        if mp.starts_with("/snap") || mp.starts_with("/boot") {
            continue;
        }
        let Ok(c_mp) = CString::new(mp) else { continue };
        let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(c_mp.as_ptr(), &mut st) } != 0 {
            continue;
        }
        let total = (st.f_blocks as u64).saturating_mul(st.f_frsize as u64);
        let free = (st.f_bavail as u64).saturating_mul(st.f_frsize as u64);
        if total == 0 {
            continue;
        }
        if seen.contains_key(dev) {
            continue;
        }
        seen.insert(dev.to_string(), out.len());
        let letter = if mp == "/" { '/' } else { mp.rsplit('/').next().and_then(|s| s.chars().next()).unwrap_or('/').to_ascii_uppercase() };
        out.push(Disk { letter, label: mp.to_string(), free, total, busy: 0.0 });
    }
    out.sort_by(|a, b| a.label.cmp(&b.label));
    out
}

impl Sampler {
    pub fn sample(&mut self, want_disks: bool, disk_activity: bool) -> Stats {
        let cpu = match read_proc_stat() {
            Some((total, idle)) => {
                let dt = total.saturating_sub(self.cpu.0);
                let di = idle.saturating_sub(self.cpu.1);
                let prev_zero = self.cpu == (0, 0);
                self.cpu = (total, idle);
                if prev_zero || dt == 0 {
                    0.0
                } else {
                    (dt.saturating_sub(di) as f32 / dt as f32).clamp(0.0, 1.0)
                }
            }
            None => 0.0,
        };

        let (mem_used, mem_total) = fs::read_to_string("/proc/meminfo").ok().and_then(|s| parse_proc_meminfo(&s)).unwrap_or((0, 0));

        let (down, up) = match fs::read_to_string("/proc/net/dev") {
            Ok(s) => {
                let (rx, tx) = parse_proc_net_dev(&s);
                let now = Instant::now();
                let rate = match self.net {
                    Some((prx, ptx, prev)) => {
                        let dt = now.duration_since(prev).as_secs_f64();
                        if dt > 0.05 {
                            (rx.saturating_sub(prx) as f64 / dt, tx.saturating_sub(ptx) as f64 / dt)
                        } else {
                            (0.0, 0.0)
                        }
                    }
                    None => (0.0, 0.0),
                };
                self.net = Some((rx, tx, now));
                rate
            }
            Err(_) => (0.0, 0.0),
        };

        let mut disk_list = if want_disks { disks() } else { Vec::new() };
        if want_disks && disk_activity {
            let act = disk_activity_map();
            let now = Instant::now();
            if let Some(d) = disk_list.first_mut() {
                if let Some((dev, &ms)) = act.iter().find(|(k, _)| k.starts_with("nvme") || k.starts_with("sd") || k.starts_with("vd")) {
                    if let Some((prev_ms, prev_t)) = self.drives.get(dev).copied() {
                        let dt_ms = now.duration_since(prev_t).as_secs_f32() * 1000.0;
                        if dt_ms > 50.0 {
                            d.busy = (ms.saturating_sub(prev_ms) as f32 / dt_ms).clamp(0.0, 1.0);
                        }
                    }
                    self.drives.insert(dev.clone(), (ms, now));
                }
            }
        }

        Stats { cpu, mem_used, mem_total, disks: disk_list, down, up }
    }

    pub fn clear_top(&mut self) {
        self.per_process.clear();
        self.total_cpu_top = 0;
        self.top_at = None;
    }

    pub fn top(&mut self, n: usize, by_memory: bool) -> Vec<Process> {
        let total_now = read_proc_stat().map_or(0, |x| x.0);
        let dt_total = total_now.saturating_sub(self.total_cpu_top);
        let had_prev = self.top_at.is_some();
        self.total_cpu_top = total_now;
        self.top_at = Some(Instant::now());

        let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) as u64;
        let mut next_map = HashMap::new();
        let mut out = Vec::new();

        let Ok(rd) = fs::read_dir("/proc") else { return out };
        for entry in rd.flatten() {
            let fname = entry.file_name();
            let Ok(pid) = fname.to_string_lossy().parse::<u32>() else { continue };
            let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else { continue };
            let Some(rparen) = stat.rfind(')') else { continue };
            let rest: Vec<&str> = stat[rparen + 2..].split_whitespace().collect();
            if rest.len() <= 12 {
                continue;
            }
            let utime: u64 = rest[11].parse().unwrap_or(0);
            let stime: u64 = rest[12].parse().unwrap_or(0);
            let jiffies = utime.saturating_add(stime);
            next_map.insert(pid, jiffies);

            let cpu = if had_prev && dt_total > 0 {
                let prev = self.per_process.get(&pid).copied().unwrap_or(jiffies);
                (jiffies.saturating_sub(prev) as f32 / dt_total as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };

            let memory = fs::read_to_string(format!("/proc/{pid}/statm")).ok().and_then(|s| s.split_whitespace().nth(1)?.parse::<u64>().ok()).unwrap_or(0).saturating_mul(page_size);

            let exe = fs::read_link(format!("/proc/{pid}/exe"))
                .ok()
                .map(|p| p.to_string_lossy().into_owned())
                .or_else(|| fs::read_to_string(format!("/proc/{pid}/comm")).ok().map(|s| s.trim().to_string()))
                .unwrap_or_default();

            if !exe.is_empty() {
                out.push(Process { exe, cpu, memory });
            }
        }
        self.per_process = next_map;

        if by_memory {
            out.sort_by_key(|a| std::cmp::Reverse(a.memory));
        } else {
            out.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
        }
        out.truncate(n);
        out
    }
}
