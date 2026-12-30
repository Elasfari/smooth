//! Finished browser download watcher on Linux (`~/Downloads` / `XDG_DOWNLOAD_DIR`).
use crate::Post;
use smooth_core::downloads::complete;
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub struct Download {
    pub path: String,
    pub bytes: u64,
}

static WATCH: AtomicU32 = AtomicU32::new(0);

pub fn stop() {
    WATCH.fetch_add(1, Relaxed);
}

fn downloads_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("XDG_DOWNLOAD_DIR").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(d));
    }
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Downloads"))
}

fn partial(name: &str) -> bool {
    name.ends_with(".part") || name.ends_with(".crdownload") || name.ends_with(".tmp") || name.starts_with('.')
}

pub fn watch(post: Post<Download>) {
    let me = WATCH.fetch_add(1, Relaxed) + 1;
    crate::util::thread("downloads", move || {
        let Some(dir) = downloads_dir().filter(|p| p.is_dir()) else { return };
        let snap = || -> HashSet<String> { fs::read_dir(&dir).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).collect() };
        let mut prev = snap();
        while WATCH.load(Relaxed) == me {
            std::thread::sleep(Duration::from_secs(2));
            if WATCH.load(Relaxed) != me {
                break;
            }
            let cur = snap();
            for name in cur.difference(&prev) {
                if !partial(name) && complete("", name) {
                    let path = dir.join(name);
                    if let Ok(m) = path.metadata() {
                        if m.is_file() {
                            post(Download { path: path.to_string_lossy().into_owned(), bytes: m.len() });
                        }
                    }
                }
            }
            prev = cur;
        }
    });
}
