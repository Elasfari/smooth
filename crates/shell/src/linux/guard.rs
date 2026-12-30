//! Single-instance lock (`flock`) and process-exit waiting on Linux.
use smooth_platform::util;
use std::fs::OpenOptions;
use std::os::fd::AsRawFd;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const PANIC: u32 = 101;

static LOCK_FD: OnceLock<Mutex<Option<std::fs::File>>> = OnceLock::new();

pub fn start() {}
pub fn detach(_pid: u32) {}
pub fn give_back() {}
pub fn watch(_pid: u32) {}

pub fn alone() -> bool {
    let dir = util::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("smooth.lock");
    let Ok(file) = OpenOptions::new().create(true).truncate(false).read(true).write(true).open(path) else {
        return true;
    };
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc == 0 {
        let cell = LOCK_FD.get_or_init(|| Mutex::new(None));
        if let Ok(mut g) = cell.lock() {
            *g = Some(file);
        }
        true
    } else {
        false
    }
}

pub fn ended(pid: u32, time: Duration) -> bool {
    if pid == 0 {
        return true;
    }
    let since = Instant::now();
    loop {
        let alive = unsafe { libc::kill(pid as libc::pid_t, 0) == 0 || *libc::__errno_location() == libc::EPERM };
        if !alive {
            return true;
        }
        if since.elapsed() >= time {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
