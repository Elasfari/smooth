//! The drawing side of the shell. On Windows, Direct2D + Windows.UI.Composition; on Linux, pure-Rust `tiny-skia` + `cosmic-text` + `smooth-motion`.
#[cfg(any(not(windows), feature = "portable-test"))]
pub mod linux;

#[cfg(windows)]
pub mod effect;
#[cfg(windows)]
pub mod gfx;
#[cfg(windows)]
pub mod glass;
#[cfg(windows)]
pub mod painter;
#[cfg(windows)]
pub mod parts;
#[cfg(windows)]
pub mod play;
pub mod reading;
#[cfg(windows)]
pub mod thumbs;

#[cfg(windows)]
pub use gfx::{Gfx, Layer};
#[cfg(windows)]
pub use glass::{Backdrop, Glass, GlassStyle, Shape};
#[cfg(windows)]
pub use painter::{Align, Bitmap, Painter, TextStyle};
#[cfg(windows)]
pub use thumbs::Thumbs;

#[cfg(not(windows))]
pub use linux::{gfx, glass, icons_vec, painter, parts, play, thumbs, visual};
#[cfg(not(windows))]
pub use linux::{Align, Backdrop, Bitmap, Error, Gfx, Glass, GlassStyle, Layer, Painter, Result, Shape, TextStyle, Thumbs};
