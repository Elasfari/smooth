//! Installed Linux applications from XDG `.desktop` files, Steam manifests, icons, and recent files.
use crate::image::{self, Pixels};
use crate::linux_parse::{clean_exec, parse_desktop, DesktopEntry};
use crate::{Post, Result};
use smooth_core::removal::{Entry, Remove};
use smooth_core::tasks::Shortcut;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct App {
    pub id: String,
    pub name: String,
    pub target: String,
    pub shared: bool,
    pub place: String,
    pub folder: String,
    pub remove: Remove,
}

pub fn sort_into_folders(_apps: &mut [App]) {}

#[derive(Clone, Debug)]
struct CachedApp {
    app: App,
    exec: String,
    icon: String,
}

static CATALOG: OnceLock<Mutex<HashMap<String, CachedApp>>> = OnceLock::new();

fn app_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        dirs.push(home.join(".local/share/applications"));
        dirs.push(home.join(".local/share/flatpak/exports/share/applications"));
    }
    if let Some(xdg) = std::env::var_os("XDG_DATA_DIRS") {
        for part in std::env::split_paths(&xdg) {
            dirs.push(part.join("applications"));
        }
    }
    for sys in ["/usr/local/share/applications", "/usr/share/applications", "/var/lib/flatpak/exports/share/applications", "/var/lib/snapd/desktop/applications"] {
        let p = PathBuf::from(sys);
        if !dirs.contains(&p) {
            dirs.push(p);
        }
    }
    dirs
}

fn resolve_bin(bin: &str) -> String {
    if bin.is_empty() {
        return String::new();
    }
    let p = Path::new(bin);
    if p.is_absolute() {
        return bin.to_string();
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(bin);
            if candidate.is_file() {
                return candidate.to_string_lossy().into_owned();
            }
        }
    }
    bin.to_string()
}

fn scan_desktop_files() -> Vec<CachedApp> {
    let mut seen_ids = HashMap::<String, CachedApp>::new();
    for dir in app_dirs() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { continue };
            let id = stem.to_string();
            if seen_ids.contains_key(&id) {
                continue;
            }
            let Ok(text) = fs::read_to_string(&path) else { continue };
            let Some(DesktopEntry { name, exec, icon, .. }) = parse_desktop(&id, &text) else { continue };
            let (bin, _) = clean_exec(&exec);
            let target = resolve_bin(&bin);
            let place = Path::new(&target).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
            let app = App { id: id.clone(), name, target, shared: false, place, folder: String::new(), remove: Remove::No };
            seen_ids.insert(id, CachedApp { app, exec, icon });
        }
    }
    let mut list: Vec<_> = seen_ids.into_values().collect();
    list.sort_by_key(|a| a.app.name.to_lowercase());
    list
}

fn ensure_catalog() -> Vec<App> {
    let items = scan_desktop_files();
    let map: HashMap<String, CachedApp> = items.iter().map(|c| (c.app.id.clone(), c.clone())).collect();
    let cell = CATALOG.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut g) = cell.lock() {
        *g = map;
    }
    items.into_iter().map(|c| c.app).collect()
}

pub fn installed() -> Vec<App> {
    ensure_catalog()
}

pub fn listed(_e: &Entry) -> bool {
    false
}

pub fn uninstall(_r: &Remove) -> std::result::Result<bool, String> {
    Ok(false)
}

pub fn steam() -> Vec<App> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else { return Vec::new() };
    let vdf = home.join(".local/share/Steam/steamapps/libraryfolders.vdf");
    let libs: Vec<String> = fs::read_to_string(&vdf).ok().map(|t| smooth_core::feeds::vdf(&t, "path")).unwrap_or_default();
    let mut out = Vec::new();
    for lib in libs {
        let dir = Path::new(&lib).join("steamapps");
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            let p = entry.path();
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if !name.starts_with("appmanifest_") || !name.ends_with(".acf") {
                continue;
            }
            let Ok(text) = fs::read_to_string(&p) else { continue };
            let mut appid = String::new();
            let mut game = String::new();
            let mut installdir = String::new();
            for line in text.lines() {
                let parts: Vec<&str> = line.split('"').collect();
                if parts.len() >= 4 {
                    match parts[1] {
                        "appid" => appid = parts[3].to_string(),
                        "name" => game = parts[3].to_string(),
                        "installdir" => installdir = parts[3].to_string(),
                        _ => {}
                    }
                }
            }
            if !appid.is_empty() && !game.is_empty() {
                let id = format!("steam://rungameid/{appid}");
                let place = dir.join("common").join(installdir).to_string_lossy().into_owned();
                out.push(App { id, name: game, target: String::new(), shared: false, place, folder: String::new(), remove: Remove::Steam(appid) });
            }
        }
    }
    out
}

fn find_icon_file(name: &str, px: i32) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    let p = Path::new(name);
    if p.is_absolute() && p.is_file() {
        return Some(p.to_path_buf());
    }
    let mut roots = Vec::new();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        roots.push(home.join(".local/share/icons"));
        roots.push(home.join(".local/share/flatpak/exports/share/icons"));
        roots.push(home.join(".icons"));
    }
    roots.push(PathBuf::from("/usr/share/icons"));
    roots.push(PathBuf::from("/usr/local/share/icons"));
    roots.push(PathBuf::from("/var/lib/flatpak/exports/share/icons"));

    let size_dirs = if px >= 96 {
        ["256x256@2x", "128x128@2x", "128x128", "256x256", "96x96", "64x64@2x", "64x64", "48x48@2x", "48x48", "32x32"]
    } else {
        ["64x64@2x", "48x48@2x", "64x64", "48x48", "96x96", "128x128", "256x256", "32x32", "256x256@2x", "128x128@2x"]
    };
    let pref_themes = ["Yaru", "Adwaita", "hicolor", "breeze", "Papirus", "elementary"];
    let categories = ["apps", "devices", "places", "mimetypes", "status"];

    let mut themes: Vec<String> = pref_themes.iter().map(|s| (*s).to_string()).collect();
    for root in &roots {
        if let Ok(rd) = fs::read_dir(root) {
            for e in rd.flatten() {
                if e.file_type().is_ok_and(|t| t.is_dir()) {
                    let t = e.file_name().to_string_lossy().into_owned();
                    if !themes.contains(&t) {
                        themes.push(t);
                    }
                }
            }
        }
    }

    for root in &roots {
        for theme in &themes {
            let base = root.join(theme);
            if !base.is_dir() {
                continue;
            }
            for sz in size_dirs {
                for cat in categories {
                    for ext in ["png", "webp", "ico"] {
                        let cand = base.join(sz).join(cat).join(format!("{name}.{ext}"));
                        if cand.is_file() {
                            return Some(cand);
                        }
                    }
                }
            }
        }
    }
    for pix in ["/usr/share/pixmaps", "/usr/local/share/pixmaps"] {
        for ext in ["png", "jpg", "webp", "ico", ""] {
            let file = if ext.is_empty() { name.to_string() } else { format!("{name}.{ext}") };
            let cand = Path::new(pix).join(file);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    for root in &roots {
        for theme in &themes {
            let base = root.join(theme);
            if !base.is_dir() {
                continue;
            }
            for cat in categories {
                let cand = base.join("scalable").join(cat).join(format!("{name}.svg"));
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
    }
    for pix in ["/usr/share/pixmaps", "/usr/local/share/pixmaps"] {
        let cand = Path::new(pix).join(format!("{name}.svg"));
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

pub fn icon(id: &str, px: i32, _light: bool) -> Option<Pixels> {
    if CATALOG.get().is_none() {
        let _ = ensure_catalog();
    }
    let key = id.strip_suffix(".desktop").unwrap_or(id);
    let icon_name = CATALOG.get().and_then(|c| c.lock().ok()).and_then(|g| g.get(key).or_else(|| g.get(id)).map(|c| c.icon.clone())).unwrap_or_else(|| key.to_string());

    let path = find_icon_file(&icon_name, px).or_else(|| find_icon_file(key, px)).or_else(|| find_icon_file(&key.to_lowercase(), px))?;
    if path.extension().and_then(|s| s.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("svg")) {
        let sz = px.max(16).to_string();
        let out = Command::new("rsvg-convert").args(["-w", &sz, "-h", &sz]).arg(&path).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
        if !out.status.success() {
            return None;
        }
        return image::decode(&out.stdout, px.max(16) as u32).ok();
    }
    image::load(&path.to_string_lossy(), px.max(16) as u32).ok()
}

pub fn has_icon(path: &str) -> bool {
    !path.is_empty() && Path::new(path).exists() && draw_on(path)
}

pub fn preview(path: &str, px: i32) -> Option<Pixels> {
    image::load(path, px.max(16) as u32).ok()
}

pub fn draw_on(path: &str) -> bool {
    Path::new(path).extension().and_then(|e| e.to_str()).is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp"))
}

pub fn sender_name(id: &str) -> String {
    if let Some(g) = CATALOG.get().and_then(|c| c.lock().ok()) {
        let key = id.strip_suffix(".desktop").unwrap_or(id);
        if let Some(c) = g.get(key).or_else(|| g.get(id)) {
            return c.app.name.clone();
        }
    }
    crate::util::file_stem(id)
}

pub fn sender_icon(id: &str) -> Option<Pixels> {
    icon(id, 64, false)
}

pub fn opens_files(id: &str) -> bool {
    !id.starts_with("steam:")
}

pub fn open_files(id: &str, exe: &str, files: &[String]) -> bool {
    if files.is_empty() {
        return launch(id, false);
    }
    if CATALOG.get().is_none() {
        let _ = ensure_catalog();
    }
    let key = id.strip_suffix(".desktop").unwrap_or(id);
    let bin = CATALOG
        .get()
        .and_then(|c| c.lock().ok())
        .and_then(|g| g.get(key).or_else(|| g.get(id)).map(|c| clean_exec(&c.exec).0))
        .filter(|b| !b.is_empty())
        .or_else(|| (!exe.is_empty()).then(|| exe.to_string()));
    if let Some(bin) = bin {
        return Command::new(bin).args(files).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok();
    }
    files.iter().all(|f| crate::util::open(f))
}

pub fn starts_something(file: &str) -> bool {
    Path::new(file).extension().is_some_and(|e| e.eq_ignore_ascii_case("desktop"))
}

pub fn shortcut(file: &str) -> Shortcut {
    let p = Path::new(file);
    let id = p.file_stem().and_then(|s| s.to_str()).unwrap_or(file).to_string();
    let program = fs::read_to_string(p).ok().and_then(|t| parse_desktop(&id, &t)).map(|d| resolve_bin(&clean_exec(&d.exec).0)).unwrap_or_default();
    Shortcut { id, program, file: file.into() }
}

pub fn start_pins() -> Option<Vec<Shortcut>> {
    None
}

pub fn forget_recent(_path: &str) {}

pub fn launch(id: &str, admin: bool) -> bool {
    if id.starts_with("steam://") {
        return crate::util::open(id);
    }
    if CATALOG.get().is_none() {
        let _ = ensure_catalog();
    }
    let key = id.strip_suffix(".desktop").unwrap_or(id);
    let cached = CATALOG.get().and_then(|c| c.lock().ok()).and_then(|g| g.get(key).or_else(|| g.get(id)).cloned());

    if let Some(item) = cached {
        let (bin, args) = clean_exec(&item.exec);
        if !bin.is_empty() {
            if admin {
                return Command::new("pkexec").arg(&bin).args(&args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok();
            }
            return Command::new("setsid").arg("-f").arg(&bin).args(&args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok()
                || Command::new(&bin).args(&args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok();
        }
    }
    if Path::new(id).exists() {
        return crate::util::run(id, "", admin);
    }
    Command::new("gtk-launch").arg(id).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok()
}

pub fn taskbar_pins() -> Vec<Shortcut> {
    let out = Command::new("gsettings").args(["get", "org.gnome.shell", "favorite-apps"]).stdin(Stdio::null()).stderr(Stdio::null()).output();
    let Ok(out) = out else { return Vec::new() };
    if !out.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut pins = Vec::new();
    for part in text.split('\'') {
        let trimmed = part.trim();
        if trimmed.ends_with(".desktop") {
            let id = trimmed.strip_suffix(".desktop").unwrap_or(trimmed).to_string();
            pins.push(Shortcut { id, program: String::new(), file: trimmed.to_string() });
        }
    }
    pins
}

pub fn recent(max: usize) -> Vec<(String, String)> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else { return Vec::new() };
    let xbel = home.join(".local/share/recently-used.xbel");
    let Ok(text) = fs::read_to_string(xbel) else { return Vec::new() };
    let mut out = Vec::new();
    for line in text.lines() {
        if let Some(pos) = line.find("href=\"file://") {
            let rest = &line[pos + 13..];
            if let Some(end) = rest.find('"') {
                let path = &rest[..end];
                let name = Path::new(path).file_name().and_then(|s| s.to_str()).unwrap_or(path).to_string();
                out.push((name, path.to_string()));
                if out.len() >= max {
                    break;
                }
            }
        }
    }
    out
}

pub fn write_link(at: &Path, exe: &str, args: &str, about: &str) -> Result<()> {
    if let Some(parent) = at.parent() {
        fs::create_dir_all(parent)?;
    }
    let exec_line = if args.is_empty() { exe.to_string() } else { format!("{exe} {args}") };
    let body = format!("[Desktop Entry]\nType=Application\nName=Smooth\nComment={about}\nExec={exec_line}\nTerminal=false\nCategories=System;\n");
    fs::write(at, body)?;
    Ok(())
}

pub fn watch(post: Post<()>) {
    crate::util::thread("apps-watch", move || {
        let snap = || -> Vec<Option<SystemTime>> { app_dirs().into_iter().map(|d| fs::metadata(d).and_then(|m| m.modified()).ok()).collect() };
        let mut prev = snap();
        loop {
            std::thread::sleep(Duration::from_secs(5));
            let cur = snap();
            if cur != prev {
                prev = cur;
                post(());
            }
        }
    });
}
