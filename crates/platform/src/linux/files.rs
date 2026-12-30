//! Bounded home-directory file search and directory watcher on Linux.
use crate::Result;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

pub struct Watch(Arc<AtomicBool>);

impl Drop for Watch {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}

pub fn watch(dir: &Path, mut post: impl FnMut() + Send + 'static) -> Option<Watch> {
    if !dir.is_dir() {
        return None;
    }
    let dir = dir.to_path_buf();
    let stop = Arc::new(AtomicBool::new(false));
    let w = Watch(stop.clone());
    let stamp = |d: &Path| -> Option<SystemTime> { std::fs::metadata(d).ok()?.modified().ok() };
    crate::util::thread("files-watch", move || {
        let mut last = stamp(&dir);
        while !stop.load(Relaxed) {
            std::thread::sleep(Duration::from_secs(1));
            if stop.load(Relaxed) {
                break;
            }
            let now = stamp(&dir);
            if now != last {
                last = now;
                post();
            }
        }
    });
    Some(w)
}

pub fn everything(_query: &str, _max: usize) -> Option<Vec<Hit>> {
    None
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub name: String,
    pub path: String,
    pub folder: bool,
}

fn roots() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else { return Vec::new() };
    ["Desktop", "Documents", "Downloads", "Pictures", "Videos", "Music"].into_iter().map(|d| home.join(d)).filter(|p| p.is_dir()).collect()
}

fn walk(dir: &Path, needle: &str, depth: usize, max: usize, out: &mut Vec<Hit>) {
    if out.len() >= max || depth == 0 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        if out.len() >= max {
            break;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
        if name.to_lowercase().contains(needle) {
            out.push(Hit { name, path: path.to_string_lossy().into_owned(), folder: is_dir });
        }
        if is_dir {
            walk(&path, needle, depth - 1, max, out);
        }
    }
}

pub fn search(query: &str, max: usize) -> Result<Vec<Hit>> {
    Ok(elsewhere(query, max))
}

pub fn elsewhere(query: &str, max: usize) -> Vec<Hit> {
    let q = query.trim().to_lowercase();
    if q.is_empty() || max == 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for root in roots() {
        walk(&root, &q, 4, max, &mut out);
        if out.len() >= max {
            break;
        }
    }
    out
}
