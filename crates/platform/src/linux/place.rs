//! Location lookup on Linux (weather city search handles manual locations).
use crate::{Error, Result};

pub fn here() -> Result<(f64, f64)> {
    Err(Error::from("automatic location is unavailable on Linux"))
}
