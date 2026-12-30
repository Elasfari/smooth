//! Drag-and-drop into the bar on Linux.
//! shortcut: Wayland/X11 external drag-drop onto the bar is stubbed cleanly for the initial port.
#![allow(dead_code)]

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Load {
    Files,
    Programs,
    Pictures,
    Text,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Does {
    Copy,
    Link,
    Move,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hint {
    pub does: Does,
    pub text: String,
}

pub fn hint(_h: Option<Hint>) {}
pub fn accept(_win: isize) {}
pub fn refuse(_win: isize) {}
