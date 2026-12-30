//! Pure-Rust compositor and 2D renderer for Linux (`tiny-skia` + `cosmic-text` + `smooth-motion`).
pub mod gfx;
pub mod glass;
pub mod icons_vec;
pub mod painter;
pub mod parts;
pub mod play;
pub mod thumbs;
pub mod visual;

pub use gfx::{Gfx, Layer};
pub use glass::{Backdrop, Glass, GlassStyle, Shape};
pub use painter::{Align, Bitmap, Painter, TextStyle};
pub use thumbs::Thumbs;

pub type Error = String;
pub type Result<T> = std::result::Result<T, Error>;
