//! Microphone & camera usage indicators on Linux via PipeWire/PulseAudio and `/dev/video*` open fds.
use crate::audio::Ears;
use crate::Post;
use std::fs;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct InUse {
    pub microphone: Vec<String>,
    pub camera: Vec<String>,
}

pub fn boot() -> u64 {
    let Ok(s) = fs::read_to_string("/proc/stat") else { return 0 };
    s.lines().find_map(|l| l.strip_prefix("btime ")?.trim().parse().ok()).unwrap_or(0)
}

pub fn shared() -> bool {
    false
}

fn camera_users() -> Vec<String> {
    let mut apps = Vec::new();
    let Ok(rd) = fs::read_dir("/proc") else { return apps };
    for entry in rd.flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else { continue };
        let Ok(fds) = fs::read_dir(format!("/proc/{pid}/fd")) else { continue };
        let uses_cam = fds.flatten().any(|fd| fs::read_link(fd.path()).ok().is_some_and(|t| t.to_string_lossy().starts_with("/dev/video")));
        if uses_cam {
            if let Some(exe) = crate::util::process_path(pid) {
                if !apps.contains(&exe) {
                    apps.push(exe);
                }
            }
        }
    }
    apps
}

pub fn watch(post: Post<InUse>) {
    crate::util::thread("privacy", move || {
        let mut ears = Ears::new(|| {}).ok();
        let mut last = InUse::default();
        loop {
            let cur = InUse { microphone: ears.as_mut().map(|e| e.recording()).unwrap_or_default(), camera: camera_users() };
            if cur != last {
                last = cur.clone();
                post(cur);
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
}
