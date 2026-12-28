//! Accessibility bridge on Linux.
//! shortcut: AT-SPI tree publishing (via AccessKit) is deferred on Linux; keyboard focus navigation still works.
#![allow(dead_code)]
use crate::app::App;
use crate::overlay::Slot;
use crate::surface::Place;
use smooth_core::config::Island;

#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Press,
    Focus,
    Value(f32),
    Text(String),
}

pub fn decode(id: usize) -> Option<(Slot, Place)> {
    let slot = match id >> 20 {
        1 => Slot::Menu,
        2 => Slot::Sheet,
        3 => Slot::Pop,
        n => Slot::Bar(*Island::ALL.get(n.checked_sub(4)?)?),
    };
    let n = id & 0x3ffff;
    Some((slot, if id >> 19 & 1 == 1 { Place::Body(n) } else { Place::Chrome(n) }))
}

pub fn publish(_a: &App) {}
pub fn announce(_a: &App, _text: &str) {}
pub fn focused(_a: &App) {}
pub fn forget(_win: isize) {}
