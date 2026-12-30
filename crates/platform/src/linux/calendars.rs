//! Secondary calendars on Linux.
use smooth_core::calendars::{vietnamese, Day};
use smooth_core::config::Calendar;
use smooth_core::date::Date;
use std::rc::Rc;

pub fn day(of: Calendar, day: Date) -> Option<Rc<Day>> {
    match of {
        Calendar::Off => None,
        Calendar::Vietnamese => Some(Rc::new(vietnamese(day))),
        // shortcut: non-Vietnamese secondary calendars rely on Windows ICU; add pure-Rust calendar math when needed.
        _ => None,
    }
}
