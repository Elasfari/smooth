//! Linux has no Explorer brightness overlay to suppress.
use crate::Post;

pub fn restore() {}
pub fn wake() {}
pub fn replace(_on: bool, _post: impl FnOnce() -> Post<u8>) {}
pub fn stop() {}
pub fn told(_level: u8, _changed: bool) {}
pub fn volume_ends(_yes: bool) {}
