//! Removable storage listing and ejection on Linux.
use crate::stats::Disk;
use std::collections::hash_map::DefaultHasher;
use std::ffi::CString;
use std::fs;
use std::hash::{Hash, Hasher};
use std::process::{Command, Stdio};

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Drive {
    pub number: u32,
    pub disks: Vec<Disk>,
}

impl Drive {
    pub fn name(&self) -> String {
        self.disks.iter().map(Disk::name).collect::<Vec<_>>().join(", ")
    }

    pub fn free(&self) -> Option<u64> {
        self.disks.iter().any(|d| d.total > 0).then(|| self.disks.iter().map(|d| d.free).sum())
    }
}

pub fn list() -> Vec<Drive> {
    let user = std::env::var("USER").unwrap_or_default();
    let mut prefixes = Vec::new();
    if !user.is_empty() {
        prefixes.push(format!("/run/media/{user}/"));
        prefixes.push(format!("/media/{user}/"));
    }
    prefixes.push("/media/".into());

    let Ok(mounts) = fs::read_to_string("/proc/mounts") else { return Vec::new() };
    let mut out = Vec::new();
    for line in mounts.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 2 {
            continue;
        }
        let (dev, mp) = (cols[0], cols[1]);
        if !dev.starts_with('/') || !prefixes.iter().any(|p| mp.starts_with(p)) {
            continue;
        }
        let Ok(c_mp) = CString::new(mp) else { continue };
        let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(c_mp.as_ptr(), &mut st) } != 0 {
            continue;
        }
        let total = (st.f_blocks as u64).saturating_mul(st.f_frsize as u64);
        let free = (st.f_bavail as u64).saturating_mul(st.f_frsize as u64);
        let mut h = DefaultHasher::new();
        dev.hash(&mut h);
        let letter = mp.rsplit('/').next().and_then(|s| s.chars().next()).unwrap_or('U').to_ascii_uppercase();
        out.push(Drive { number: h.finish() as u32, disks: vec![Disk { letter, label: mp.to_string(), free, total, busy: 0.0 }] });
    }
    out
}

pub fn eject(d: &Drive) -> bool {
    let Some(first) = d.disks.first() else { return false };
    let mp = &first.label;
    if let Ok(mounts) = fs::read_to_string("/proc/mounts") {
        for line in mounts.lines() {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.get(1).copied() == Some(mp.as_str()) {
                let dev = cols[0];
                if Command::new("udisksctl").args(["unmount", "-b", dev]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success()) {
                    return true;
                }
            }
        }
    }
    Command::new("gio").args(["mount", "-e", mp]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}
