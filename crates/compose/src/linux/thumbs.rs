//! Window thumbnails on Linux.
//! shortcut: live window previews require compositor-specific PipeWire / ext-image-copy-capture streams; placeholder keeps Switcher functional.
use smooth_shapes::Rect;

pub struct Thumbs;

impl Thumbs {
    pub fn new(_win: isize) -> Thumbs {
        Thumbs
    }
    pub fn healthy(&self) -> bool {
        true
    }
    pub fn shows(&self, _list: &[(isize, Rect)]) -> bool {
        true
    }
    pub fn recover(&mut self) {}
    pub fn show(&mut self, _list: &[(isize, Rect)], _radius: f32) {}
    pub fn any(&self, _list: &[(isize, Rect)]) -> bool {
        false
    }
    pub fn clear(&mut self) {}
}
