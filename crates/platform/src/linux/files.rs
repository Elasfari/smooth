//! Bounded home-directory file search on Linux.
use crate::Result;
use std::path::{Path, PathBuf};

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
