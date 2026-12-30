//! Pure-Rust Glass surface: backdrop, tint, rim, shadow and content driven by `smooth-motion` springs.
use super::gfx::Gfx;
use super::visual::{Brush, Compositor, ContainerVisual, Easing, GlassRole, GlassState, ScalarKeyFrameAnimation, SurfaceBrush, Track, Vector3, Visual};
use super::Result;
use smooth_motion::{Animated, Spring};
use smooth_shapes::color::{Color, Palette};
use smooth_shapes::{rect, Rect};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

pub fn ui_color(c: Color) -> Color {
    c
}

pub fn span(d: Duration) -> Duration {
    d
}

#[derive(Clone)]
pub enum Backdrop {
    Live,
    Wallpaper(SurfaceBrush),
    Solid,
}

pub struct GlassStyle {
    pub backdrop: Backdrop,
    pub shadow_reach: f32,
    pub shadow_strength: f32,
    pub shadow_drop: (f32, f32),
}

impl GlassStyle {
    pub fn new(_gfx: &Rc<Gfx>, backdrop: Backdrop, scale: f32, (strength, _round): (f32, f32), way: (f32, f32)) -> Result<GlassStyle> {
        let reach = (34.0 * scale).round();
        let drop = (reach * 0.18).round();
        Ok(GlassStyle { backdrop, shadow_reach: reach, shadow_strength: strength, shadow_drop: (way.0 * drop, way.1 * drop) })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub rect: Rect,
    pub radius: f32,
}

pub struct Glass {
    _gfx: Rc<Gfx>,
    pub root: ContainerVisual,
    state: Rc<RefCell<GlassState>>,
    backdrop_node: ContainerVisual,
    pub content: ContainerVisual,
    pub above: ContainerVisual,
    anchor: Cell<(f32, f32)>,
    values: RefCell<[Animated; 5]>,
    visible: Cell<bool>,
    pressed: Cell<bool>,
    bare: Cell<bool>,
    lifted: Cell<(f32, f32)>,
    fade_until: Cell<Option<Instant>>,
    over_other: Cell<bool>,
}

impl Glass {
    pub fn new(gfx: &Rc<Gfx>, _overlay: (f32, f32)) -> Result<Glass> {
        let c = &gfx.compositor;
        let root = c.CreateContainerVisual()?;
        let state = Rc::new(RefCell::new(GlassState::default()));

        let backdrop_node = c.CreateContainerVisual()?;
        backdrop_node.0.borrow_mut().glass = Some(GlassRole::Backdrop {
            state: state.clone(),
            wallpaper: None,
            solid: Color::BLACK,
            tint: (Color::BLACK, Color::BLACK),
            rim: (Color::WHITE.alpha(0.16), Color::WHITE.alpha(0.048)),
            edge: None,
            shadow_reach: 34.0,
            shadow_strength: 1.0,
            shadow_drop: (0.0, 6.0),
        });

        let body = c.CreateContainerVisual()?;
        body.0.borrow_mut().glass = Some(GlassRole::Body(state.clone()));

        let content = c.CreateContainerVisual()?;
        body.Children()?.InsertAtTop(&content)?;
        let above = c.CreateContainerVisual()?;

        let kids = root.Children()?;
        kids.InsertAtTop(&backdrop_node)?;
        kids.InsertAtTop(&body)?;
        kids.InsertAtTop(&above)?;
        root.SetIsVisible(false)?;

        Ok(Glass {
            _gfx: gfx.clone(),
            root,
            state,
            backdrop_node,
            content,
            above,
            anchor: Cell::new((0.0, 0.0)),
            values: RefCell::new([Animated::new(0.0); 5]),
            visible: Cell::new(false),
            pressed: Cell::new(false),
            bare: Cell::new(false),
            lifted: Cell::new((0.0, 0.0)),
            fade_until: Cell::new(None),
            over_other: Cell::new(false),
        })
    }

    pub fn over(&self) -> Result<()> {
        self.over_other.set(true);
        Ok(())
    }

    pub fn style(&self, s: &GlassStyle, p: &Palette) -> Result<()> {
        let wallpaper = match &s.backdrop {
            Backdrop::Wallpaper(b) => Some(b.0.clone()),
            Backdrop::Live | Backdrop::Solid => None,
        };
        let solid = if self.over_other.get() {
            p.solid.alpha(p.solid.a.max(0.92))
        } else if matches!(s.backdrop, Backdrop::Live) {
            p.solid.alpha(p.solid.a.min(0.84))
        } else {
            p.solid
        };
        let mut bn = self.backdrop_node.0.borrow_mut();
        bn.glass = Some(GlassRole::Backdrop {
            state: self.state.clone(),
            wallpaper,
            solid,
            tint: p.tint,
            rim: p.rim,
            edge: p.edge,
            shadow_reach: s.shadow_reach,
            shadow_strength: s.shadow_strength,
            shadow_drop: s.shadow_drop,
        });
        bn.dirty = true;
        Ok(())
    }

    pub fn resize_overlay(&self, _w: f32, _h: f32) -> Result<()> {
        Ok(())
    }

    pub fn pin(&self, v: &ContainerVisual, w: f32, h: f32) -> Result<()> {
        v.SetSize(super::visual::Vector2 { X: w, Y: h })?;
        v.0.borrow_mut().glass = Some(GlassRole::Pinned(self.state.clone(), w, h));
        v.0.borrow_mut().dirty = true;
        Ok(())
    }

    fn numbers(&self, s: Shape) -> [f32; 5] {
        let (ax, ay) = self.anchor.get();
        [s.rect.x + s.rect.w * ax, s.rect.y + s.rect.h * ay, s.rect.w, s.rect.h, s.radius]
    }

    pub fn set_anchor(&self, ax: f32, ay: f32) -> Result<()> {
        if self.anchor.get() == (ax, ay) {
            return Ok(());
        }
        let now = Instant::now();
        let shape = self.shape(now);
        self.anchor.set((ax, ay));
        {
            let mut st = self.state.borrow_mut();
            st.ax = ax;
            st.ay = ay;
            st.dirty = true;
        }
        self.move_to(shape, None)
    }

    pub fn move_to(&self, s: Shape, spring: Option<Spring>) -> Result<()> {
        let now = Instant::now();
        let target = self.numbers(s);
        let mut vals = self.values.borrow_mut();
        let mut gs = self.state.borrow_mut();
        for (i, a) in vals.iter_mut().enumerate() {
            if a.target() == target[i] && (spring.is_some() || a.settled(now)) {
                continue;
            }
            let from = a.value(now);
            a.go(now, target[i], spring);
            let tr = match spring {
                Some(_) if !a.settled(now) => Track::Spring { anim: *a, delay: Duration::ZERO, start: now, initial: from },
                _ => Track::Const(target[i]),
            };
            match i {
                0 => gs.px = tr,
                1 => gs.py = tr,
                2 => gs.w = tr,
                3 => gs.h = tr,
                _ => gs.r = tr,
            }
            gs.dirty = true;
        }
        Ok(())
    }

    pub fn settle(&self) -> Result<()> {
        let now = Instant::now();
        let vals = self.values.borrow();
        let mut gs = self.state.borrow_mut();
        for (i, a) in vals.iter().enumerate() {
            if a.settled(now) {
                let tr = Track::Const(a.target());
                match i {
                    0 => gs.px = tr,
                    1 => gs.py = tr,
                    2 => gs.w = tr,
                    3 => gs.h = tr,
                    _ => gs.r = tr,
                }
                gs.dirty = true;
            }
        }
        Ok(())
    }

    pub fn shape(&self, now: Instant) -> Shape {
        let v = self.values.borrow();
        let [px, py, w, h, r] = [0, 1, 2, 3, 4].map(|i| v[i].value(now));
        let (ax, ay) = self.anchor.get();
        Shape { rect: rect(px - w * ax, py - h * ay, w, h), radius: r }
    }

    pub fn target(&self) -> Shape {
        let v = self.values.borrow();
        let [px, py, w, h, r] = [0, 1, 2, 3, 4].map(|i| v[i].target());
        let (ax, ay) = self.anchor.get();
        Shape { rect: rect(px - w * ax, py - h * ay, w, h), radius: r }
    }

    pub fn left(&self, now: Instant) -> Duration {
        self.values.borrow().iter().map(|v| v.left(now, 1.0)).max().unwrap_or_default()
    }

    pub fn settled(&self, now: Instant) -> bool {
        self.values.borrow().iter().all(|v| v.settled(now))
    }

    pub fn visible(&self) -> bool {
        self.visible.get()
    }

    pub fn show(&self) -> Result<()> {
        self.visible.set(true);
        self.fade_until.set(None);
        self.root.SetIsVisible(true)?;
        fade(&self.root, None, 1.0, Duration::ZERO, Duration::ZERO)?;
        scale(&self.root, None, 1.0, None, Duration::ZERO)
    }

    pub fn hide(&self) -> Result<()> {
        self.visible.set(false);
        self.fade_until.set(None);
        self.root.SetIsVisible(false)
    }

    pub fn freshen(&self) -> Result<()> {
        Ok(())
    }

    pub fn bare(&self, on: bool, time: Duration) -> Result<()> {
        if self.bare.replace(on) == on {
            return Ok(());
        }
        fade(&self.backdrop_node, None, if on { 0.0 } else { 1.0 }, time, Duration::ZERO)
    }

    pub fn flat(&self) -> Result<()> {
        let mut bn = self.backdrop_node.0.borrow_mut();
        if let Some(GlassRole::Backdrop { ref mut shadow_strength, .. }) = bn.glass {
            *shadow_strength = 0.0;
        }
        bn.dirty = true;
        Ok(())
    }

    pub fn press(&self, down: bool, on: Option<Spring>) -> Result<()> {
        if self.pressed.replace(down) == down {
            return Ok(());
        }
        let r = self.target().rect;
        self.root.SetCenterPoint(Vector3 { X: r.cx(), Y: r.cy(), Z: 0.0 })?;
        scale(&self.root, None, if down { 0.955 } else { 1.0 }, on, Duration::ZERO)
    }

    pub fn lift(&self, by: (f32, f32), on: Option<Spring>) -> Result<()> {
        let was = self.lifted.replace(by);
        if was.0 != by.0 {
            go(&self.root, "Offset.X", None, by.0, on, Duration::ZERO)?;
        }
        if was.1 != by.1 {
            go(&self.root, "Offset.Y", None, by.1, on, Duration::ZERO)?;
        }
        Ok(())
    }

    pub(crate) fn rest(&self, v: &Visual) -> Result<()> {
        v.0.borrow_mut().center_glass = Some(self.state.clone());
        Ok(())
    }

    pub fn anchor(&self) -> (f32, f32) {
        self.anchor.get()
    }

    pub fn pop_in(&self, from: (f32, f32), time: Duration) -> Result<()> {
        self.show()?;
        if time.is_zero() {
            return Ok(());
        }
        self.root.SetCenterPoint(Vector3 { X: from.0, Y: from.1, Z: 0.0 })?;
        fade(&self.root, Some(0.0), 1.0, time, Duration::ZERO)?;
        zoom(&self.root, Some(0.93), 1.0, time)
    }

    pub fn pop_out(&self, time: Duration) -> Result<()> {
        if time.is_zero() || !self.visible() {
            return self.hide();
        }
        self.fade_out(time)?;
        zoom(&self.root, None, 0.96, time)
    }

    pub fn fade_in(&self, time: Duration) -> Result<()> {
        let from = (!self.leaving()).then_some(0.0);
        self.visible.set(true);
        self.fade_until.set(None);
        self.root.SetIsVisible(true)?;
        fade(&self.root, from, 1.0, time, Duration::ZERO)
    }

    pub fn fade_out(&self, time: Duration) -> Result<()> {
        self.visible.set(false);
        self.fade_until.set(Some(Instant::now() + time));
        fade(&self.root, None, 0.0, time, Duration::ZERO)
    }

    pub fn leaving(&self) -> bool {
        self.fade_until.get().is_some()
    }

    pub fn tick(&self, now: Instant) -> Result<Option<Instant>> {
        match self.fade_until.get() {
            Some(t) if now >= t => self.hide().map(|_| None),
            other => Ok(other),
        }
    }
}

pub fn fade(v: &impl super::visual::AsVisualNode, from: Option<f32>, to: f32, time: Duration, delay: Duration) -> Result<()> {
    fade_by(ease_token(), v, from, to, time, delay)
}

pub fn fade_late(v: &impl super::visual::AsVisualNode, to: f32, time: Duration, delay: Duration) -> Result<()> {
    fade_by(Easing::Cubic(0.4, 0.0, 0.85, 1.0), v, None, to, time, delay)
}

fn fade_by(ease: Easing, v: &impl super::visual::AsVisualNode, from: Option<f32>, to: f32, time: Duration, delay: Duration) -> Result<()> {
    let vis = Visual(v.visual_node());
    if time.is_zero() && delay.is_zero() {
        return vis.SetOpacity(to);
    }
    let a = Compositor.CreateScalarKeyFrameAnimation()?;
    if let Some(f) = from {
        a.InsertKeyFrame(0.0, f)?;
    }
    a.InsertKeyFrameWithEasing(1.0, to, ease)?;
    a.SetDuration(time.max(Duration::from_millis(1)))?;
    a.SetDelay(delay)?;
    vis.StartAnimation("Opacity", &a)
}

pub fn zoom(v: &impl super::visual::AsVisualNode, from: Option<f32>, to: f32, time: Duration) -> Result<()> {
    let vis = Visual(v.visual_node());
    let a = Compositor.CreateScalarKeyFrameAnimation()?;
    if let Some(f) = from {
        a.InsertKeyFrame(0.0, f)?;
    }
    a.InsertKeyFrameWithEasing(1.0, to, ease_token())?;
    a.SetDuration(time.max(Duration::from_millis(1)))?;
    vis.StartAnimation("Scale.X", &a)?;
    vis.StartAnimation("Scale.Y", &a)
}

pub fn put(o: &impl super::visual::AsVisualNode, name: &str, v: f32) -> Result<()> {
    Visual(o.visual_node()).start_spring(name, Some(v), v, None, Duration::ZERO)
}

pub fn go(o: &impl super::visual::AsVisualNode, name: &str, from: Option<f32>, to: f32, on: Option<Spring>, after: Duration) -> Result<()> {
    Visual(o.visual_node()).start_spring(name, from, to, on, after)
}

pub fn go_at(o: &impl super::visual::AsVisualNode, name: &str, from: Option<f32>, to: f32, on: Option<Spring>, after: Duration, _speed: Option<f32>) -> Result<()> {
    go(o, name, from, to, on, after)
}

pub fn scale(v: &impl super::visual::AsVisualNode, from: Option<f32>, to: f32, on: Option<Spring>, after: Duration) -> Result<()> {
    let vis = Visual(v.visual_node());
    vis.start_spring("Scale.X", from, to, on, after)?;
    vis.start_spring("Scale.Y", from, to, on, after)
}

pub fn ease_token() -> Easing {
    Easing::Cubic(0.16, 1.0, 0.3, 1.0)
}

#[allow(dead_code)]
fn _keep_types(_: Brush, _: ScalarKeyFrameAnimation) {}
