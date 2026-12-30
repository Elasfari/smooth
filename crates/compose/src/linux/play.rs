//! Dock entry/exit carriers, icon hop/dip, dragged stash items, screenshot flight, click bloom, and edge touch glow.
use super::gfx::Gfx;
use super::glass::{fade, fade_late, go, go_at, scale, zoom, Glass};
use super::painter::{Bitmap, Painter};
use super::visual::{Brush, ColorBrush, ContainerVisual, Easing, SpriteVisual, Vector2, Vector3, Visual};
use super::Result;
use smooth_motion::{Animated, Spring};
use smooth_shapes::color::Color;
use smooth_shapes::Rect;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Away {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
}

pub struct Carrier {
    pub visual: ContainerVisual,
    gone: Cell<Option<Instant>>,
}

impl Carrier {
    pub fn new(gfx: &Gfx, glass: &Glass) -> Result<Carrier> {
        let visual = gfx.compositor.CreateContainerVisual()?;
        visual.Children()?.InsertAtTop(&glass.root)?;
        glass.rest(&visual.cast()?)?;
        Ok(Carrier { visual, gone: Cell::new(None) })
    }

    pub fn stow(&self) -> Result<()> {
        self.gone.set(Some(Instant::now()));
        fade(&self.visual, None, 0.0, Duration::ZERO, Duration::ZERO)
    }

    pub fn enter(&self, from: Away, on: Option<Spring>, after: Duration, time: Duration) -> Result<()> {
        let hidden = self.gone.take().is_some_and(|t| Instant::now() >= t);
        let start = |v| hidden.then_some(v);
        let after = if hidden { after } else { Duration::ZERO };
        go(&self.visual, "Offset.X", start(from.x), 0.0, on, after)?;
        go(&self.visual, "Offset.Y", start(from.y), 0.0, on, after)?;
        scale(&self.visual, start(from.scale), 1.0, on, after)?;
        fade(&self.visual, start(0.0), 1.0, time, after)
    }

    pub fn leave(&self, to: Away, on: Option<Spring>, after: Duration, time: Duration, run_up: Option<f32>) -> Result<()> {
        self.gone.set(Some(Instant::now() + after + time));
        let back = |way: f32| run_up.map(|r| -way * r);
        go_at(&self.visual, "Offset.X", None, to.x, on, after, back(to.x))?;
        go_at(&self.visual, "Offset.Y", None, to.y, on, after, back(to.y))?;
        scale(&self.visual, None, to.scale, on, after)?;
        fade_late(&self.visual, 0.0, time, after)
    }
}

pub fn hop(v: &Visual, to: (f32, f32), time: Duration) -> Result<()> {
    if time.is_zero() {
        return Ok(());
    }
    let c = super::visual::Compositor;
    let rise = Easing::Cubic(0.2, 0.75, 0.45, 1.0);
    let fall = Easing::Cubic(0.55, 0.0, 0.8, 0.25);
    let move_through = |name: &str, keys: &[(f32, f32, Easing)]| -> Result<()> {
        let a = c.CreateScalarKeyFrameAnimation()?;
        for &(t, x, e) in keys {
            a.InsertKeyFrameWithEasing(t, x, e)?;
        }
        a.SetDuration(time)?;
        v.StartAnimation(name, &a)
    };
    let (way, dist, wide, high) = if to.0 != 0.0 { ("Offset.X", to.0, "Scale.Y", "Scale.X") } else { ("Offset.Y", to.1, "Scale.X", "Scale.Y") };
    move_through(way, &[(0.08, 0.0, fall), (0.36, dist, rise), (0.64, 0.0, fall), (0.80, dist * 0.16, rise), (1.0, 0.0, fall)])?;
    move_through(wide, &[(0.08, 1.08, fall), (0.24, 0.95, rise), (0.60, 0.98, fall), (0.70, 1.10, rise), (1.0, 1.0, rise)])?;
    move_through(high, &[(0.08, 0.88, fall), (0.24, 1.07, rise), (0.60, 1.02, fall), (0.70, 0.88, rise), (1.0, 1.0, rise)])
}

pub fn dip(v: &Visual, to: (f32, f32), on: Option<Spring>) -> Result<()> {
    let Some(s) = on else { return Ok(()) };
    let now = Instant::now();
    let (is_x, down) = if to.0 != 0.0 { (true, to.0) } else { (false, to.1) };
    let mut n = v.0.borrow_mut();
    let slot = if is_x { &mut n.offset_x } else { &mut n.offset_y };
    let cur = slot.value(now);
    *slot = super::visual::Track::Keys {
        keys: vec![(0.0, cur, Easing::Linear), (0.35, down, Easing::Cubic(0.2, 0.75, 0.45, 1.0)), (1.0, 0.0, Easing::Cubic(0.55, 0.0, 0.8, 0.25))],
        start: now,
        duration: Duration::from_secs_f32(s.settle(0.01).min(0.45)),
        delay: Duration::ZERO,
        forever: false,
        use_initial: true,
    };
    let _ = Animated::new(0.0);
    drop(n);
    scale(v, None, 1.0, on, Duration::ZERO)
}

fn light_brush(col: Color) -> ColorBrush {
    let stops = [(0.0, 1.0), (0.35, 0.62), (0.7, 0.18), (1.0, 0.0)].into_iter().map(|(at, k)| (at, col.alpha(col.a * k))).collect();
    ColorBrush(Rc::new(RefCell::new(Brush::Radial { stops })))
}

fn afloat(gfx: &Rc<Gfx>, w: f32, h: f32, k: f32, draw: impl Fn(&mut Painter)) -> Result<ContainerVisual> {
    let l = gfx.layer()?;
    l.paint(w / k, h / k, k, draw)?;
    let v = gfx.compositor.CreateContainerVisual()?;
    v.Children()?.InsertAtTop(&l.visual)?;
    Ok(v)
}

pub struct Held {
    pub root: ContainerVisual,
    body: ContainerVisual,
}

impl Held {
    pub fn new(gfx: &Rc<Gfx>, b: &Bitmap, (w, h): (f32, f32), grip: (f32, f32), k: f32, spring: Option<Spring>) -> Result<Held> {
        let body = afloat(gfx, w, h, k, |p| p.image(b, p.area(), 0.0, 1.0))?;
        body.SetCenterPoint(Vector3 { X: grip.0, Y: grip.1, Z: 0.0 })?;
        body.SetOffset(Vector3 { X: -grip.0, Y: -grip.1, Z: 0.0 })?;
        body.SetOpacity(0.92)?;
        if spring.is_some() {
            scale(&body, Some(1.18), 1.0, spring, Duration::ZERO)?;
        }
        let root = gfx.compositor.CreateContainerVisual()?;
        root.Children()?.InsertAtTop(&body)?;
        Ok(Held { root, body })
    }

    pub fn at(&self, x: f32, y: f32) -> Result<()> {
        self.root.SetOffset(Vector3 { X: x, Y: y, Z: 0.0 })
    }

    pub fn lean(&self, degrees: f32, spring: Option<Spring>) -> Result<()> {
        go(&self.body, "RotationAngleInDegrees", None, degrees, spring, Duration::ZERO)
    }

    pub fn leave(&self, spring: Option<Spring>, time: Duration) -> Result<()> {
        scale(&self.body, None, 0.35, spring, Duration::ZERO)?;
        fade(&self.body, None, 0.0, time, Duration::ZERO)
    }
}

#[allow(clippy::too_many_arguments)]
pub fn fly(gfx: &Rc<Gfx>, b: &Bitmap, k: f32, from: Rect, to: Rect, radius: f32, fresh: bool, time: Duration) -> Result<ContainerVisual> {
    let c = &gfx.compositor;
    let q = radius * from.w / to.w.max(1.0);
    let v = afloat(gfx, from.w, from.h, k, |p| {
        let a = p.area();
        p.image(b, a, q / k, 1.0);
        p.stroke(a, q / k, 1.0, Color::WHITE.alpha(0.28));
    })?;
    let (pop, side, down) = (Easing::Cubic(0.2, 0.9, 0.3, 1.0), Easing::Cubic(0.5, 0.0, 0.3, 1.0), Easing::Cubic(0.6, -0.12, 0.45, 1.0));
    let small = to.w / from.w.max(1.0);
    let keys = |name: &str, start: f32, there: f32, end: f32, on: Easing| -> Result<()> {
        let a = c.CreateScalarKeyFrameAnimation()?;
        if fresh {
            a.InsertKeyFrame(0.0, start)?;
            a.InsertKeyFrameWithEasing(0.24, there, pop)?;
        } else {
            a.InsertKeyFrame(0.0, there)?;
        }
        a.InsertKeyFrameWithEasing(1.0, end, on)?;
        a.SetDuration(time)?;
        v.StartAnimation(name, &a)
    };
    let (x, y) = (from.cx() - from.w * 0.35, from.cy() - from.h * 0.35);
    keys("Offset.X", x, from.x, to.x, side)?;
    keys("Offset.Y", y, from.y, to.y, down)?;
    keys("Scale.X", 0.7, 1.0, small, side)?;
    keys("Scale.Y", 0.7, 1.0, small, side)?;
    if fresh {
        let a = c.CreateScalarKeyFrameAnimation()?;
        [(0.0, 0.0), (0.12, 1.0), (1.0, 1.0)].iter().try_for_each(|(t, o)| a.InsertKeyFrame(*t, *o))?;
        a.SetDuration(time)?;
        v.StartAnimation("Opacity", &a)?;
    }
    Ok(v)
}

pub fn bloom(gfx: &Gfx, r: Rect, radius: f32, at: (f32, f32), col: Color, time: Duration) -> Result<ContainerVisual> {
    let c = &gfx.compositor;
    let spot = c.CreateContainerVisual()?;
    spot.SetOffset(Vector3 { X: r.x, Y: r.y, Z: 0.0 })?;
    spot.SetSize(Vector2 { X: r.w, Y: r.h })?;
    let q = radius.min(r.w / 2.0).min(r.h / 2.0);
    spot.0.borrow_mut().clip_rounded = Some((r.w, r.h, q));
    let (x, y) = (at.0 - r.x, at.1 - r.y);
    let reach = x.max(r.w - x).hypot(y.max(r.h - y)) * 1.35;
    let v = c.CreateSpriteVisual()?;
    v.SetSize(Vector2 { X: reach * 2.0, Y: reach * 2.0 })?;
    v.SetOffset(Vector3 { X: x - reach, Y: y - reach, Z: 0.0 })?;
    v.SetCenterPoint(Vector3 { X: reach, Y: reach, Z: 0.0 })?;
    v.SetBrush(&light_brush(col))?;
    spot.Children()?.InsertAtTop(&v)?;
    zoom(&v, Some(0.12), 1.0, time)?;
    shine(&v, &[(0.0, 0.7), (0.15, 1.0), (0.4, 0.75), (1.0, 0.0)], time)?;
    Ok(spot)
}

fn shine(v: &SpriteVisual, keys: &[(f32, f32)], time: Duration) -> Result<()> {
    let a = super::visual::Compositor.CreateScalarKeyFrameAnimation()?;
    keys.iter().try_for_each(|(t, k)| a.InsertKeyFrame(*t, *k))?;
    a.SetDuration(time.max(Duration::from_millis(1)))?;
    v.StartAnimation("Opacity", &a)
}

pub struct Touch {
    pub visual: SpriteVisual,
    size: (f32, f32),
}

impl Touch {
    pub fn new(gfx: &Gfx, size: (f32, f32), col: Color) -> Result<Touch> {
        let visual = gfx.compositor.CreateSpriteVisual()?;
        visual.SetSize(Vector2 { X: size.0, Y: size.1 })?;
        visual.SetCenterPoint(Vector3 { X: size.0 / 2.0, Y: size.1 / 2.0, Z: 0.0 })?;
        visual.SetBrush(&light_brush(col))?;
        visual.SetOpacity(0.0)?;
        Ok(Touch { visual, size })
    }

    pub fn tint(&self, col: Color) -> Result<()> {
        self.visual.SetBrush(&light_brush(col))
    }

    pub fn at(&self, x: f32, y: f32, time: Duration) -> Result<()> {
        if time.is_zero() {
            return Ok(());
        }
        self.visual.SetOffset(Vector3 { X: x - self.size.0 / 2.0, Y: y - self.size.1 / 2.0, Z: 0.0 })?;
        shine(&self.visual, &[(0.0, 0.0), (0.16, 1.0), (1.0, 0.0)], time)?;
        zoom(&self.visual, Some(0.35), 1.0, time)
    }
}
