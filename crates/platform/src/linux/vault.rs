//! Clipboard stash file storage helpers on Linux.
//! shortcut: Linux clipboard vault stores unencrypted bytes until Secret Service / keyring integration is added.
use crate::util::data_dir;
use std::io::Result;
use std::path::Path;

pub fn seal(plain: Vec<u8>) -> Vec<u8> {
    plain
}

pub fn unseal(b: Vec<u8>) -> Result<Vec<u8>> {
    Ok(b)
}

pub fn read(path: impl AsRef<Path>) -> Result<Vec<u8>> {
    std::fs::read(path)
}

pub fn ours(path: &str) -> bool {
    Path::new(path).starts_with(data_dir().join("stash"))
}

pub fn lend(_path: &str) {}
