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
        4 => Slot::Note,
        n => Slot::Bar(*Island::ALL.get(n.checked_sub(5)?)?),
    };
    let n = id & 0x3ffff;
    let place = match id >> 18 & 3 {
        3 => Place::Day(n),
        2 => Place::Body(n),
        _ => Place::Chrome(n),
    };
    Some((slot, place))
}

pub fn publish(_a: &App) {}
pub fn announce(_a: &App, _text: &str) {}
pub fn listening() -> bool {
    false
}
pub fn focused(_a: &App) {}
pub fn forget(_win: isize) {}
