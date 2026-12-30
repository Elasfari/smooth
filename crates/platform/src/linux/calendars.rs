//! Secondary calendars on Linux (Vietnamese lunar + Persian Jalali conversion).
use smooth_core::calendars::{vietnamese, Day};
use smooth_core::config::Calendar;
use smooth_core::date::Date;
use std::rc::Rc;

fn persian(day: Date) -> Day {
    const G_D_M: [i64; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    const MONTHS: [&str; 12] = ["Farvardin", "Ordibehesht", "Khordad", "Tir", "Mordad", "Shahrivar", "Mehr", "Aban", "Azar", "Dey", "Bahman", "Esfand"];
    let (gy, gm, gd) = (day.y as i64, day.m as i64, day.d as i64);
    let gy2 = if gm > 2 { gy + 1 } else { gy };
    let mut days = 355666 + (365 * gy) + ((gy2 + 3) / 4) - ((gy2 + 99) / 100) + ((gy2 + 399) / 400) + gd + G_D_M[(gm - 1) as usize];
    let mut jy = -1595 + (33 * (days / 12053));
    days %= 12053;
    jy += 4 * (days / 1461);
    days %= 1461;
    if days > 365 {
        jy += (days - 1) / 365;
        days = (days - 1) % 365;
    }
    let (jm, jd) = if days < 186 { (1 + days / 31, 1 + days % 31) } else { (7 + (days - 186) / 30, 1 + (days - 186) % 30) };
    let mname = MONTHS[(jm - 1) as usize];
    Day { number: jd.to_string(), month: mname.into(), title: mname.into(), year: jy.to_string(), full: format!("{jd} {mname}"), digits: format!("{jd}/{jm}/{jy}") }
}

pub fn day(of: Calendar, day: Date) -> Option<Rc<Day>> {
    match of {
        Calendar::Off => None,
        Calendar::Persian => Some(Rc::new(persian(day))),
        Calendar::Vietnamese => Some(Rc::new(vietnamese(day))),
        // shortcut: Islamic, Hebrew, Chinese, and Korean calendars rely on Windows ICU; add pure-Rust conversion if needed.
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persian_calendar_matches_known_dates() {
        let ord31 = day(Calendar::Persian, Date::new(2026, 5, 21)).unwrap();
        assert_eq!((ord31.number.as_str(), ord31.month.as_str(), ord31.year.as_str()), ("31", "Ordibehesht", "1405"));
        let ord1 = day(Calendar::Persian, Date::new(2026, 4, 21)).unwrap();
        assert_eq!((ord1.number.as_str(), ord1.first()), ("1", true));
    }
}
