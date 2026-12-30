//! System load, GPU, network adapters, and disk usage on Linux from `/proc` and `/sys`.
use crate::linux_parse::{parse_proc_meminfo, parse_proc_net_dev, parse_proc_stat};
pub use smooth_core::stats::{By, Instance, Process};
use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::fs;
use std::time::Instant;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Gpu {
    pub id: u64,
    pub name: String,
    pub load: f32,
    pub used: u64,
    pub total: u64,
    pub celsius: Option<f32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Disk {
    pub letter: char,
    pub label: String,
    pub free: u64,
    pub total: u64,
    pub busy: f32,
}

impl Disk {
    pub fn name(&self) -> String {
        if self.label.is_empty() {
            smooth_core::i18n::tr("Disk").to_string()
        } else {
            self.label.clone()
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    pub cpu: f32,
    pub uptime: i64,
    pub mem_used: u64,
    pub mem_total: u64,
    pub disks: Vec<Disk>,
    pub down: f64,
    pub up: f64,
    pub adapter: String,
    pub gpus: Vec<Gpu>,
}

#[derive(Clone, Debug, Default)]
pub struct Ask {
    pub disks: bool,
    pub disk_activity: bool,
    pub adapter: String,
    pub gpu: bool,
    pub card: String,
    pub celsius: bool,
    pub top: Option<(By, HashSet<u32>)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Adapter {
    pub id: String,
    pub name: String,
}

pub fn adapters() -> Vec<Adapter> {
    let Ok(rd) = fs::read_dir("/sys/class/net") else { return Vec::new() };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name != "lo" {
            out.push(Adapter { id: name.clone(), name });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

pub fn may_end(p: &Process) -> bool {
    !p.all.is_empty()
}

pub fn end(p: &Process) -> bool {
    let mut ok = false;
    for i in &p.all {
        if i.pid > 1 && unsafe { libc::kill(i.pid as libc::pid_t, libc::SIGTERM) == 0 } {
            ok = true;
        }
    }
    ok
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

impl Sampler {
    pub fn rest(&mut self) {
        self.per_process.clear();
        self.top_at = None;
    }
}

fn read_proc_stat() -> Option<(u64, u64)> {
    let s = fs::read_to_string("/proc/stat").ok()?;
    parse_proc_stat(&s)
}

fn read_uptime() -> i64 {
    fs::read_to_string("/proc/uptime").ok().and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok()).map_or(0, |secs| secs as i64)
}

fn read_gpus(celsius: bool) -> Vec<Gpu> {
    let Ok(rd) = fs::read_dir("/sys/class/drm") else { return Vec::new() };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.starts_with("card") || name.contains('-') {
            continue;
        }
        let dev = e.path().join("device");
        let load = fs::read_to_string(dev.join("gpu_busy_percent")).ok().and_then(|s| s.trim().parse::<f32>().ok()).map(|p| (p / 100.0).clamp(0.0, 1.0));
        let used = fs::read_to_string(dev.join("mem_info_vram_used")).ok().and_then(|s| s.trim().parse::<u64>().ok()).unwrap_or(0);
        let total = fs::read_to_string(dev.join("mem_info_vram_total")).ok().and_then(|s| s.trim().parse::<u64>().ok()).unwrap_or(0);
        if load.is_none() && total == 0 {
            continue;
        }
        let temp = if celsius {
            fs::read_dir(dev.join("hwmon")).ok().and_then(|r| {
                r.flatten().find_map(|h| {
                    let mc = fs::read_to_string(h.path().join("temp1_input")).ok()?.trim().parse::<f32>().ok()?;
                    Some(mc / 1000.0)
                })
            })
        } else {
            None
        };
        let id = name.trim_start_matches("card").parse::<u64>().unwrap_or(0) + 1;
        out.push(Gpu { id, name, load: load.unwrap_or(0.0), used, total, celsius: temp });
    }
    out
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
    pub fn sample(&mut self, ask: &Ask) -> Stats {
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

        let mut disk_list = if ask.disks { disks() } else { Vec::new() };
        if ask.disks && ask.disk_activity {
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

        let gpus = if ask.gpu { read_gpus(ask.celsius) } else { Vec::new() };
        let adapter = if ask.adapter.is_empty() { adapters().into_iter().next().map(|a| a.name).unwrap_or_default() } else { ask.adapter.clone() };

        Stats { cpu, uptime: read_uptime(), mem_used, mem_total, disks: disk_list, down, up, adapter, gpus }
    }

    pub fn clear_top(&mut self) {
        self.per_process.clear();
        self.total_cpu_top = 0;
        self.top_at = None;
    }

    pub fn top(&mut self, n: usize, by: By, windows: &HashSet<u32>) -> Vec<Process> {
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
            if rest.len() <= 19 {
                continue;
            }
            let utime: u64 = rest[11].parse().unwrap_or(0);
            let stime: u64 = rest[12].parse().unwrap_or(0);
            let starttime: u64 = rest[19].parse().unwrap_or(0);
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
                out.push(Process { exe, cpu, memory, gpu: 0.0, all: vec![Instance { pid, started: starttime }], window: windows.contains(&pid) });
            }
        }
        self.per_process = next_map;

        match by {
            By::Memory => out.sort_by_key(|a| std::cmp::Reverse(a.memory)),
            By::Cpu | By::Gpu => out.sort_by(|a, b| b.cpu.total_cmp(&a.cpu)),
        }
        out.truncate(n);
        out
    }
}
