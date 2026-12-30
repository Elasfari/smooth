//! Running a helper program line-by-line on Linux with bounded output and timeout cleanup.
use std::io::{BufRead, BufReader, Read, Result, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::{Duration, Instant};

const MOST: u64 = 8 << 20;

pub enum Next {
    Listen,
    Say(String),
    End,
}

pub fn talk(exe: &Path, args: &[&str], dir: &Path, time: Duration, first: Option<&str>, mut hear: impl FnMut(&str) -> Next) -> Result<bool> {
    let until = Instant::now() + time;
    let left = || until.saturating_duration_since(Instant::now());
    let mut c = Command::new(exe);
    c.args(args).current_dir(dir).stdin(if first.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut p = c.spawn()?;

    let (tx, rx) = channel::<Vec<u8>>();
    if let Some(out) = p.stdout.take() {
        crate::util::thread("answer", move || {
            let mut out = BufReader::new(out.take(MOST));
            let mut line = vec![];
            while matches!(out.read_until(b'\n', &mut line), Ok(1..)) && tx.send(std::mem::take(&mut line)).is_ok() {}
        });
    }

    let mut mouth = p.stdin.take();
    let mut say = |t: &str| mouth.as_mut().is_some_and(|m| m.write_all(format!("{t}\n").as_bytes()).is_ok());
    let mut fine = first.is_none_or(&mut say);
    while fine {
        match rx.recv_timeout(left()) {
            Ok(line) => match hear(String::from_utf8_lossy(&line).trim()) {
                Next::Listen => {}
                Next::Say(t) => fine = say(&t),
                Next::End => break,
            },
            Err(RecvTimeoutError::Disconnected) => {
                fine = p.wait().is_ok_and(|s| s.success());
                return Ok(fine);
            }
            Err(RecvTimeoutError::Timeout) => fine = false,
        }
    }
    let _ = p.kill();
    let _ = p.wait();
    Ok(fine)
}
