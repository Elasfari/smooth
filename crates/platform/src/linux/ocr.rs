//! Local image OCR on Linux via `tesseract` if installed.
use crate::{Error, Result};
use std::process::{Command, Stdio};

pub fn ready() -> bool {
    Command::new("tesseract").arg("--version").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

pub fn read(path: &str) -> Result<Vec<String>> {
    let out = Command::new("tesseract").args([path, "stdout"]).stdin(Stdio::null()).stderr(Stdio::piped()).output()?;
    if !out.status.success() {
        return Err(Error::from(String::from_utf8_lossy(&out.stderr).trim().to_string()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect())
}
