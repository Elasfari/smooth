//! Linux utilities: XDG data dir, UTC/local time, GNOME/KDE look, monitor geometry,
//! pointer/key state mirrors updated by the display backend, and session actions.
use crate::Result;
use sha2::{Digest, Sha256};
use smooth_core::color::Contrast;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static MONITORS: OnceLock<Mutex<Vec<Monitor>>> = OnceLock::new();
static CURSOR: OnceLock<Mutex<(i32, i32)>> = OnceLock::new();
static PRESSED: OnceLock<Mutex<HashSet<u16>>> = OnceLock::new();

pub fn hwnd(h: isize) -> isize {
    h
}
pub fn id(h: isize) -> isize {
    h
}

pub fn read(path: impl AsRef<Path>) -> Option<String> {
    let m = fs::metadata(&path).ok()?;
    (m.len() <= 16 << 20).then(|| fs::read_to_string(path).ok()).flatten()
}

pub fn utf16(b: &[u8]) -> String {
    let u: Vec<u16> = b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    String::from_utf16_lossy(&u)
}

pub fn data_dir() -> PathBuf {
    if let Some(h) = std::env::var_os("SMOOTH_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(h);
    }
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(xdg).join("smooth");
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
    home.join(".local/share/smooth")
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

#[allow(deprecated)]
pub fn to_local(utc: i64) -> i64 {
    let t = utc as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe {
        if libc::localtime_r(&t, &mut tm).is_null() {
            return utc;
        }
        utc + tm.tm_gmtoff as i64
    }
}

pub fn local_now() -> i64 {
    to_local(now())
}

pub fn win11() -> bool {
    true
}

pub fn build() -> u32 {
    0
}

pub fn live_glass() -> bool {
    false
}

pub fn see_behind(_h: isize) -> bool {
    false
}

pub fn short_path(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

pub fn decimal_comma() -> bool {
    let lang = std::env::var("LC_NUMERIC").or_else(|_| std::env::var("LANG")).unwrap_or_default();
    let code = lang.split('.').next().unwrap_or("").split('_').next().unwrap_or("");
    matches!(code, "cs" | "de" | "es" | "fr" | "hu" | "it" | "pl" | "pt" | "ru" | "tr" | "vi")
}

pub fn thousand_points() -> bool {
    decimal_comma()
}

pub fn zero_digit(_language: &str) -> Option<char> {
    None
}

pub fn first_day() -> usize {
    0
}

pub fn short_date(d: smooth_core::date::Date) -> String {
    format!("{:04}-{:02}-{:02}", d.y, d.m, d.d)
}

pub fn all_dark() -> bool {
    cmd_out("gsettings", &["get", "org.gnome.desktop.interface", "color-scheme"]).is_none_or(|s| !s.contains("prefer-light"))
}

pub fn set_all_dark(dark: bool) {
    let scheme = if dark { "prefer-dark" } else { "prefer-light" };
    let _ = Command::new("gsettings").args(["set", "org.gnome.desktop.interface", "color-scheme", scheme]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

pub fn contrast() -> Option<Contrast> {
    None
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SystemLook {
    pub dark: bool,
    pub transparency: bool,
    pub animations: bool,
    pub h24: bool,
    pub language: &'static str,
    pub accent: Option<u32>,
}

pub fn typed_languages() -> Vec<String> {
    let lang = std::env::var("LC_ALL").or_else(|_| std::env::var("LANG")).unwrap_or_else(|_| "en_US.UTF-8".into());
    let base = lang.split('.').next().unwrap_or("en_US").replace('_', "-");
    vec![base]
}

fn cmd_out(bin: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(bin).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

pub fn system_look() -> SystemLook {
    let mut dark = true;
    let mut animations = true;
    let mut h24 = true;

    if let Some(scheme) = cmd_out("gsettings", &["get", "org.gnome.desktop.interface", "color-scheme"]) {
        if scheme.contains("prefer-light") || scheme.contains("'default'") {
            dark = scheme.contains("prefer-dark");
        }
    }
    if let Some(anim) = cmd_out("gsettings", &["get", "org.gnome.desktop.interface", "enable-animations"]) {
        animations = !anim.contains("false");
    }
    if let Some(fmt) = cmd_out("gsettings", &["get", "org.gnome.desktop.interface", "clock-format"]) {
        h24 = !fmt.contains("12h");
    }

    let raw_lang = std::env::var("LC_ALL").or_else(|_| std::env::var("LC_MESSAGES")).or_else(|_| std::env::var("LANG")).unwrap_or_else(|_| "en".into());
    let tag = raw_lang.split('.').next().unwrap_or("en").replace('_', "-");
    let language = smooth_core::i18n::find(&tag).or_else(|| tag.split('-').next().and_then(smooth_core::i18n::find)).map(|l| l.code).unwrap_or("en");

    SystemLook { dark, transparency: true, animations, h24, language, accent: None }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Monitor {
    pub id: isize,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub scale: f32,
    pub primary: bool,
}

/// Called by the Linux display backend whenever outputs change.
pub fn set_monitors(list: Vec<Monitor>) {
    let cell = MONITORS.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(mut g) = cell.lock() {
        *g = list;
    }
}

pub fn set_cursor(x: i32, y: i32) {
    let cell = CURSOR.get_or_init(|| Mutex::new((0, 0)));
    if let Ok(mut g) = cell.lock() {
        *g = (x, y);
    }
}

pub fn set_key_state(vk: u16, down: bool) {
    let cell = PRESSED.get_or_init(|| Mutex::new(HashSet::new()));
    if let Ok(mut g) = cell.lock() {
        if down {
            g.insert(vk);
        } else {
            g.remove(&vk);
        }
    }
}

fn x11_monitors() -> Vec<Monitor> {
    use x11rb::connection::Connection;
    use x11rb::protocol::randr::{ConnectionExt as _, Output};
    let Ok((conn, screen_num)) = x11rb::connect(None) else { return Vec::new() };
    let root = conn.setup().roots[screen_num].root;
    let Ok(res) = conn.randr_get_screen_resources_current(root).ok().and_then(|c| c.reply().ok()).ok_or(()) else {
        return Vec::new();
    };
    let primary_out = conn.randr_get_output_primary(root).ok().and_then(|c| c.reply().ok()).map(|r| r.output).unwrap_or(0);
    let mut out = Vec::new();
    for (idx, &o) in res.outputs.iter().enumerate() {
        let Some(info) = conn.randr_get_output_info(o, res.config_timestamp).ok().and_then(|c| c.reply().ok()) else { continue };
        if info.crtc == 0 || info.connection != x11rb::protocol::randr::Connection::CONNECTED {
            continue;
        }
        let Some(crtc) = conn.randr_get_crtc_info(info.crtc, res.config_timestamp).ok().and_then(|c| c.reply().ok()) else { continue };
        if crtc.width == 0 || crtc.height == 0 {
            continue;
        }
        let name = String::from_utf8_lossy(&info.name).into_owned();
        out.push(Monitor { id: (idx + 1) as isize, name, x: crtc.x as i32, y: crtc.y as i32, w: crtc.width as i32, h: crtc.height as i32, scale: 1.0, primary: o == primary_out });
    }
    let _ = Output::from(0u32);
    if !out.is_empty() && !out.iter().any(|m| m.primary) {
        out[0].primary = true;
    }
    out
}

pub fn monitors() -> Vec<Monitor> {
    if let Some(cell) = MONITORS.get() {
        if let Ok(g) = cell.lock() {
            if !g.is_empty() {
                return g.clone();
            }
        }
    }
    let x11 = x11_monitors();
    if !x11.is_empty() {
        return x11;
    }
    vec![Monitor { id: 1, name: "Default".into(), x: 0, y: 0, w: 1920, h: 1080, scale: 1.0, primary: true }]
}

#[derive(Clone, Debug, PartialEq)]
pub struct MonitorName {
    pub path: String,
    pub label: String,
}

pub fn monitor_names() -> HashMap<String, MonitorName> {
    monitors().into_iter().map(|m| (m.name.clone(), MonitorName { path: m.name.clone(), label: m.name })).collect()
}

pub fn cursor() -> (i32, i32) {
    if let Some(cell) = CURSOR.get() {
        if let Ok(g) = cell.lock() {
            return *g;
        }
    }
    (0, 0)
}

pub fn pressed(k: u16) -> bool {
    PRESSED.get().and_then(|c| c.lock().ok()).is_some_and(|g| g.contains(&k))
}

pub fn monitor_at(x: i32, y: i32) -> isize {
    let all = monitors();
    all.iter().find(|m| x >= m.x && x < m.x + m.w && y >= m.y && y < m.y + m.h).or_else(|| all.iter().find(|m| m.primary)).or_else(|| all.first()).map_or(1, |m| m.id)
}

pub fn open(target: &str) -> bool {
    Command::new("xdg-open").arg(target).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok()
}

pub fn run(target: &str, args: &str, admin: bool) -> bool {
    let mut parts: Vec<String> = args.split_whitespace().map(str::to_string).collect();
    if admin {
        let mut c = Command::new("pkexec");
        c.arg(target).args(&parts);
        return c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok();
    }
    let mut c = Command::new("setsid");
    c.arg("-f").arg(target).args(parts.drain(..));
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok() || Command::new(target).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok()
}

pub fn edit(path: &str) -> bool {
    open(path)
}

pub fn system(name: &str) -> String {
    name.to_string()
}

pub fn explorer() -> String {
    "xdg-open".to_string()
}

pub fn files() -> String {
    "xdg-open".to_string()
}

pub fn reveal(path: &str) {
    let target = Path::new(path).parent().filter(|p| p.exists()).unwrap_or_else(|| Path::new(path));
    let _ = open(&target.to_string_lossy());
}

pub fn empty_recycle_bin() {}

pub fn recycle(files: &[String]) -> bool {
    !files.is_empty() && files.iter().all(|f| Command::new("gio").args(["trash", f]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success()))
}

pub fn foreground(_w: isize) {}

pub fn thread(name: &str, f: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().name(name.into()).spawn(f);
}

pub fn end_thread() -> ! {
    unsafe { libc::pthread_exit(std::ptr::null_mut()) }
}

pub fn end_process(code: u32) -> ! {
    std::process::exit(code as i32)
}

pub fn process_path(pid: u32) -> Option<String> {
    std::fs::read_link(format!("/proc/{pid}/exe")).ok().map(|p| p.to_string_lossy().into_owned())
}

fn proc_parent_and_start(pid: u32) -> Option<(u32, u64)> {
    let s = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rparen = s.rfind(')')?;
    let rest: Vec<&str> = s.get(rparen + 2..)?.split_whitespace().collect();
    let ppid = rest.get(1)?.parse().ok()?;
    let start = rest.get(19)?.parse().ok()?;
    Some((ppid, start))
}

pub fn started(pid: u32) -> Option<SystemTime> {
    let (_, ticks) = proc_parent_and_start(pid)?;
    let stat = fs::read_to_string("/proc/stat").ok()?;
    let btime: u64 = stat.lines().find_map(|l| l.strip_prefix("btime ")?.trim().parse().ok())?;
    let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as f64;
    Some(UNIX_EPOCH + Duration::from_secs(btime) + Duration::from_secs_f64(ticks as f64 / hz))
}

pub fn ancestry(mut pid: u32) -> Vec<u32> {
    let mut out = Vec::new();
    for _ in 0..32 {
        if pid <= 1 || out.contains(&pid) {
            break;
        }
        out.push(pid);
        let Some((ppid, _)) = proc_parent_and_start(pid) else { break };
        pid = ppid;
    }
    out
}

pub fn sha256(b: &[u8]) -> String {
    let sum = Sha256::digest(b);
    sum.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn file_stem(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    Path::new(name).file_stem().and_then(|s| s.to_str()).unwrap_or(name).to_string()
}

pub fn idle_seconds() -> u32 {
    0
}

pub fn user_name() -> String {
    std::env::var("USER").or_else(|_| std::env::var("LOGNAME")).unwrap_or_else(|_| "user".into())
}

pub fn account_picture() -> Option<String> {
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        let face = home.join(".face");
        if face.is_file() {
            return Some(face.to_string_lossy().into_owned());
        }
    }
    let user = user_name();
    let acct = PathBuf::from(format!("/var/lib/AccountsService/icons/{user}"));
    acct.is_file().then(|| acct.to_string_lossy().into_owned())
}

pub mod session {
    use std::process::{Command, Stdio};

    fn spawn(bin: &str, args: &[&str]) {
        let _ = Command::new(bin).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    }

    pub fn lock() {
        spawn("loginctl", &["lock-session"]);
    }
    pub fn sign_out() {
        let user = std::env::var("USER").unwrap_or_default();
        if !user.is_empty() {
            spawn("loginctl", &["terminate-user", &user]);
        }
    }
    pub fn sleep() {
        spawn("systemctl", &["suspend"]);
    }
    pub fn hibernate() {
        spawn("systemctl", &["hibernate"]);
    }
    pub fn can_hibernate() -> bool {
        std::fs::read_to_string("/sys/power/state").is_ok_and(|s| s.split_whitespace().any(|w| w == "disk"))
    }
    pub fn restart(_recovery: bool) {
        spawn("systemctl", &["reboot"]);
    }
    pub fn shut_down() {
        spawn("systemctl", &["poweroff"]);
    }
}

pub fn give_back() {}

pub fn _unused_result_check() -> Result<()> {
    Ok(())
}
