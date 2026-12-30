//! HTTPS document fetching on Linux using curl.
use crate::{Error, Result};
use std::io::Read;
use std::process::{Command, Stdio};

const LIMIT: usize = 8 << 20;

pub fn get(url: &str) -> Result<String> {
    get_up_to(url, LIMIT)
}

pub fn get_up_to(url: &str, limit: usize) -> Result<String> {
    fetch(url, limit, |_| {}).map(|b| String::from_utf8_lossy(&b).into_owned())
}

pub fn missing(e: &Error) -> bool {
    e.code == 404
}

pub fn fetch(url: &str, limit: usize, mut so_far: impl FnMut(usize)) -> Result<Vec<u8>> {
    if !url.starts_with("https://") {
        return Err(Error::new(400, "only https URLs are allowed"));
    }
    let agent = concat!("Smooth/", env!("CARGO_PKG_VERSION"));
    let mut child =
        Command::new("curl").args(["-sS", "-L", "--max-time", "15", "-A", agent, "-w", "\n%{http_code}", url]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;

    let mut buf = Vec::new();
    if let Some(mut stdout) = child.stdout.take() {
        let mut chunk = [0u8; 16384];
        loop {
            let n = stdout.read(&mut chunk)?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            so_far(buf.len());
            if buf.len() > limit + 16 {
                let _ = child.kill();
                break;
            }
        }
    }
    let out = child.wait_with_output()?;
    if !out.status.success() && buf.is_empty() {
        return Err(Error::from(String::from_utf8_lossy(&out.stderr).trim().to_string()));
    }
    let split_at = buf.iter().rposition(|&b| b == b'\n').unwrap_or(0);
    let code_str = String::from_utf8_lossy(&buf[split_at..]).trim().to_string();
    let code: u32 = code_str.parse().unwrap_or(0);
    if code != 200 {
        return Err(Error::new(code, format!("HTTP {code}")));
    }
    buf.truncate(split_at);
    if buf.len() > limit {
        buf.truncate(limit);
    }
    Ok(buf)
}
