//! Windows Jump Lists have no direct cross-desktop equivalent on Linux.
use smooth_core::jumps::Group;

pub fn read(_id: &str) -> Vec<Group> {
    Vec::new()
}

pub fn recent(_id: &str) -> Vec<String> {
    Vec::new()
}
