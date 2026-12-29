//! Devices shared by the whole process and software Pixmap layers on Linux.
use super::painter::{Painter, Shared};
use super::visual::{bgra_to_rgba, rgba_to_bgra, Brush, Compositor, SpriteVisual, SurfaceBrush};
use super::Result;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use tiny_skia::{Pixmap, Transform};

pub struct Gfx {
    pub compositor: Compositor,
    pub shared: Rc<Shared>,
    generation: Cell<u64>,
}

impl Gfx {
    pub fn new() -> Result<Rc<Gfx>> {
        Ok(Rc::new(Gfx { compositor: Compositor, shared: Rc::new(Shared::new()?), generation: Cell::new(1) }))
    }

    pub fn fonts() -> Result<Shared> {
        Shared::new()
    }

    pub fn generation(&self) -> u64 {
        self.generation.get()
    }

    pub fn recover(&self) -> bool {
        false
    }

    pub fn trim(&self) {}

    pub fn layer(self: &Rc<Self>) -> Result<Layer> {
        let visual = self.compositor.CreateSpriteVisual()?;
        let surf = Rc::new(RefCell::new(None));
        let brush = SurfaceBrush(Rc::new(RefCell::new(Brush::Surface(surf.clone(), false, super::visual::Track::Const(0.0)))));
        visual.SetBrush(&brush)?;
        Ok(Layer { visual, brush, gfx: self.clone(), surface: surf, size: Cell::new((0, 0)), painted: Cell::new(0) })
    }

    /// Paint into memory instead of on screen. Returns premultiplied BGRA bytes.
    pub fn offscreen(&self, w: u32, h: u32, scale: f32, draw: impl FnOnce(&mut Painter)) -> Result<Vec<u8>> {
        let mut pm = Pixmap::new(w.max(1), h.max(1)).ok_or_else(|| "failed to allocate offscreen pixmap".to_string())?;
        let base = Transform::from_scale(scale, scale);
        {
            let mut p = Painter::new(pm.as_mut(), self, base, scale, (w as f32 / scale, h as f32 / scale));
            draw(&mut p);
        }
        let mut out = vec![0u8; pm.data().len()];
        rgba_to_bgra(pm.data(), &mut out);
        Ok(out)
    }
}

/// A piece of painted content: one visual, one software Pixmap surface.
pub struct Layer {
    pub visual: SpriteVisual,
    brush: SurfaceBrush,
    gfx: Rc<Gfx>,
    surface: Rc<RefCell<Option<Pixmap>>>,
    size: Cell<(i32, i32)>,
    painted: Cell<u64>,
}

impl Layer {
    pub fn paint(&self, w: f32, h: f32, scale: f32, draw: impl FnOnce(&mut Painter)) -> Result<()> {
        let px = ((w * scale).ceil().max(1.0) as i32, (h * scale).ceil().max(1.0) as i32);
        let mut pm = Pixmap::new(px.0 as u32, px.1 as u32).ok_or_else(|| "failed to allocate layer pixmap".to_string())?;
        let base = Transform::from_scale(scale, scale);
        {
            let mut p = Painter::new(pm.as_mut(), &self.gfx, base, scale, (w, h));
            draw(&mut p);
        }
        *self.surface.borrow_mut() = Some(pm);
        self.size.set(px);
        self.visual.SetSize(super::visual::Vector2 { X: px.0 as f32, Y: px.1 as f32 })?;
        self.visual.0.borrow_mut().dirty = true;
        self.painted.set(self.gfx.generation());
        Ok(())
    }

    pub fn stretch(&self) -> Result<()> {
        if let Brush::Surface(_, ref mut stretch, _) = *self.brush.0.borrow_mut() {
            *stretch = true;
        }
        self.visual.0.borrow_mut().dirty = true;
        Ok(())
    }

    pub fn stale(&self) -> bool {
        self.painted.get() != self.gfx.generation()
    }

    pub fn brush(&self) -> &SurfaceBrush {
        &self.brush
    }
}

pub fn pixmap_from_bgra(w: u32, h: u32, bgra: &[u8]) -> Option<Pixmap> {
    let mut pm = Pixmap::new(w.max(1), h.max(1))?;
    bgra_to_rgba(bgra, pm.data_mut());
    Some(pm)
}
