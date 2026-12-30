//! Moving parts above painted surfaces: glide, push, Frame, Wave, Marquee, Verse, Caret, Lens, soft_edges.
use super::gfx::{Gfx, Layer};
use super::glass::{fade, go};
use super::painter::TextStyle;
use super::visual::{AsVisualNode, Brush, ColorBrush, ContainerVisual, Easing, FrameShape, LensState, ShapeVisual, SpriteVisual, Track, Vector2, Vector3, Visual, WaveState};
use super::Result;
use smooth_motion::{Animated, Spring};
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

pub fn glide(v: &impl AsVisualNode, x: f32, y: f32, on: Option<Spring>) -> Result<()> {
    let vis = Visual(v.visual_node());
    vis.start_spring("Offset.X", None, x, on, Duration::ZERO)?;
    vis.start_spring("Offset.Y", None, y, on, Duration::ZERO)
}

pub fn push(v: &impl AsVisualNode, y: f32, _speed: f32, s: Spring) -> Result<()> {
    Visual(v.visual_node()).start_spring("Offset.Y", None, y, Some(s), Duration::ZERO)
}

pub struct Frame {
    pub visual: ShapeVisual,
    line: f32,
    at: Cell<Option<(Rect, Option<Instant>)>>,
}

impl Frame {
    pub fn new(gfx: &Gfx, area: (f32, f32), line: f32, col: Color) -> Result<Frame> {
        let visual = gfx.compositor.CreateShapeVisual()?;
        visual.SetSize(Vector2 { X: area.0, Y: area.1 })?;
        visual.SetOpacity(0.0)?;
        visual.0.borrow_mut().frame = Some(FrameShape { x: Track::Const(0.0), y: Track::Const(0.0), w: Track::Const(0.0), h: Track::Const(0.0), radius: 0.0, line, col });
        Ok(Frame { visual, line, at: Cell::new(None) })
    }

    pub fn color(&self, _gfx: &Gfx, col: Color) -> Result<()> {
        let mut n = self.visual.0.borrow_mut();
        if let Some(ref mut f) = n.frame {
            f.col = col;
            n.dirty = true;
        }
        Ok(())
    }

    pub fn at(&self) -> Option<Rect> {
        self.at.get().filter(|a| a.1.is_none()).map(|a| a.0)
    }

    pub fn seen(&self) -> Option<Rect> {
        self.at.get().filter(|a| a.1.is_none_or(|end| Instant::now() < end)).map(|a| a.0)
    }

    pub fn go(&self, r: Rect, radius: f32, on: Option<Spring>, time: Duration) -> Result<()> {
        let (was, shown) = (self.seen(), self.at().is_some());
        self.at.set(Some((r, None)));
        if !shown {
            fade(&self.visual, None, 1.0, time, Duration::ZERO)?;
        }
        if was == Some(r) {
            return Ok(());
        }
        let i = self.line / 2.0;
        let a = r.inset(i, i);
        let q = (radius - i).max(0.0).min(a.w / 2.0).min(a.h / 2.0);
        let now = Instant::now();
        {
            let mut n = self.visual.0.borrow_mut();
            if let Some(ref mut f) = n.frame {
                f.radius = q;
                let spring = on.filter(|_| was.is_some());
                let upd = |tr: &mut Track, target: f32| {
                    let cur = tr.value(now);
                    *tr = match spring {
                        Some(s) if (cur - target).abs() > 0.01 => {
                            let mut anim = Animated::new(cur);
                            anim.go(now, target, Some(s));
                            Track::Spring { anim, delay: Duration::ZERO, start: now, initial: cur }
                        }
                        _ => Track::Const(target),
                    };
                };
                upd(&mut f.x, a.x);
                upd(&mut f.y, a.y);
                upd(&mut f.w, a.w);
                upd(&mut f.h, a.h);
                n.dirty = true;
            }
        }
        Ok(())
    }

    pub fn squeeze(&self, by: f32, on: Option<Spring>) -> Result<()> {
        let i = self.line / 2.0 + by;
        if let (Some(r), Some(s)) = (self.at(), on) {
            let a = r.inset(i, i);
            let now = Instant::now();
            let mut n = self.visual.0.borrow_mut();
            if let Some(ref mut f) = n.frame {
                for (tr, target) in [(&mut f.x, a.x), (&mut f.y, a.y), (&mut f.w, a.w), (&mut f.h, a.h)] {
                    let cur = tr.value(now);
                    let mut anim = Animated::new(cur);
                    anim.go(now, target, Some(s));
                    *tr = Track::Spring { anim, delay: Duration::ZERO, start: now, initial: cur };
                }
                n.dirty = true;
            }
        }
        Ok(())
    }

    pub fn hide(&self, time: Duration) -> Result<()> {
        self.hide_after(time, Duration::ZERO)
    }

    pub fn hide_after(&self, time: Duration, wait: Duration) -> Result<()> {
        let Some((r, end)) = self.at.get() else { return Ok(()) };
        let gone = Instant::now() + wait + time;
        if end.is_some_and(|t| t <= gone) {
            return Ok(());
        }
        self.at.set(Some((r, Some(gone))));
        fade(&self.visual, None, 0.0, time, wait)
    }
}

pub struct Wave {
    pub visual: ShapeVisual,
    state: Rc<RefCell<WaveState>>,
}

impl Wave {
    pub fn new(gfx: &Gfx, r: Rect, col: Color) -> Result<Wave> {
        let visual = gfx.compositor.CreateShapeVisual()?;
        visual.SetSize(Vector2 { X: r.w, Y: r.h })?;
        visual.SetOffset(Vector3 { X: r.x, Y: r.y, Z: 0.0 })?;
        let state = Rc::new(RefCell::new(WaveState { bars: std::array::from_fn(|_| Track::Const(0.0)), col, size: (r.w, r.h) }));
        visual.0.borrow_mut().wave = Some(state.clone());
        Ok(Wave { visual, state })
    }

    pub fn color(&self, _gfx: &Gfx, col: Color) -> Result<()> {
        self.state.borrow_mut().col = col;
        self.visual.0.borrow_mut().dirty = true;
        Ok(())
    }

    pub fn set(&self, levels: &[f32; 5], time: Duration) -> Result<()> {
        let now = Instant::now();
        let mut st = self.state.borrow_mut();
        for (bar, &lvl) in st.bars.iter_mut().zip(levels) {
            let cur = bar.value(now);
            let target = lvl.clamp(0.0, 1.0);
            *bar = if time.is_zero() {
                Track::Const(target)
            } else {
                Track::Keys { keys: vec![(0.0, cur, Easing::Linear), (1.0, target, Easing::Linear)], start: now, duration: time, delay: Duration::ZERO, forever: false, use_initial: true }
            };
        }
        self.visual.0.borrow_mut().dirty = true;
        Ok(())
    }
}

pub struct Marquee {
    pub visual: SpriteVisual,
    _text: Layer,
}

impl Marquee {
    pub fn new(gfx: &Rc<Gfx>, r: Rect, scale: f32, text: &str, style: TextStyle, rtl: bool) -> Result<Marquee> {
        const SOFT: f32 = 8.0;
        let r = rect(if rtl { r.x } else { r.x - SOFT * scale }, r.y, r.w + SOFT * scale, r.h);
        let one = gfx.shared.measure(text, style.size, style.weight, None).0.ceil() + 36.0;
        let (w, h) = (r.w / scale, r.h / scale);
        let line = gfx.layer()?;
        line.paint(one + w, h, scale, |p| {
            p.mirror(rtl);
            p.text(text, rect(SOFT, 0.0, one, h), style);
            p.text(text, rect(SOFT + one, 0.0, one, h), style);
        })?;
        let visual = gfx.compositor.CreateSpriteVisual()?;
        visual.SetSize(Vector2 { X: r.w, Y: r.h })?;
        visual.SetOffset(Vector3 { X: r.x, Y: r.y, Z: 0.0 })?;
        visual.SetClip(&gfx.compositor.CreateInsetClip()?)?;
        let now = Instant::now();
        let (rest, go_dur) = (3.0, (one / 32.0).max(0.5));
        let total = rest + go_dur;
        let away = -(one * scale).round();
        let (from, to) = if rtl { (away, 0.0) } else { (0.0, away) };
        if let Brush::Surface(_, _, ref mut offset_x) = *line.brush().0.borrow_mut() {
            *offset_x = Track::Keys {
                keys: vec![(0.0, from, Easing::Linear), (rest / total, from, Easing::Linear), (1.0, to, Easing::Linear)],
                start: now,
                duration: Duration::from_secs_f32(total),
                delay: Duration::ZERO,
                forever: true,
                use_initial: false,
            };
        }
        visual.SetBrush(line.brush())?;
        Ok(Marquee { visual, _text: line })
    }
}

pub struct Verse {
    pub visual: ContainerVisual,
    size: (f32, f32),
    line: Option<Layer>,
    gone: Option<Layer>,
}

impl Verse {
    pub fn new(gfx: &Gfx, r: Rect) -> Result<Verse> {
        let c = &gfx.compositor;
        let visual = c.CreateContainerVisual()?;
        visual.SetSize(Vector2 { X: r.w, Y: r.h })?;
        visual.SetOffset(Vector3 { X: r.x, Y: r.y, Z: 0.0 })?;
        visual.SetClip(&c.CreateInsetClip()?)?;
        Ok(Verse { visual, size: (r.w, r.h), line: None, gone: None })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn show(&mut self, gfx: &Rc<Gfx>, scale: f32, text: &str, style: TextStyle, rtl: bool, on: Option<Spring>, time: Duration) -> Result<()> {
        let kids = self.visual.Children()?;
        let new = gfx.layer()?;
        new.paint(self.size.0 / scale, self.size.1 / scale, scale, |p| {
            p.mirror(rtl);
            p.text(text, p.area(), style);
        })?;
        if let Some(old) = self.gone.take() {
            kids.Remove(&old.visual)?;
        }
        let far = (self.size.1 * 0.7).round();
        let moves = on.filter(|_| self.line.is_some());
        if let Some(old) = self.line.take() {
            if moves.is_some() {
                go(&old.visual, "Offset.Y", None, -far, moves, Duration::ZERO)?;
                fade(&old.visual, None, 0.0, time, Duration::ZERO)?;
                self.gone = Some(old);
            } else {
                kids.Remove(&old.visual)?;
            }
        }
        kids.InsertAtTop(&new.visual)?;
        if moves.is_some() {
            go(&new.visual, "Offset.Y", Some(far), 0.0, moves, Duration::ZERO)?;
            fade(&new.visual, Some(0.0), 1.0, time, Duration::ZERO)?;
        }
        self.line = Some(new);
        Ok(())
    }
}

pub fn soft_edges(_gfx: &Gfx, _strip: &Layer, _scroller: &Visual, _y: f32, _view: f32, _total: f32, _soft: f32) -> Result<()> {
    // Scroller parent uses InsetClip; soft fade mask can be added cleanly later.
    Ok(())
}

pub struct Caret {
    pub visual: SpriteVisual,
}

impl Caret {
    pub fn new(gfx: &Gfx, col: Color) -> Result<Caret> {
        let visual = gfx.compositor.CreateSpriteVisual()?;
        let brush = ColorBrush(Rc::new(RefCell::new(Brush::Solid(col))));
        visual.SetBrush(&brush)?;
        Ok(Caret { visual })
    }

    pub fn place(&self, r: Rect) -> Result<()> {
        self.visual.SetOffset(Vector3 { X: r.x.round(), Y: r.y.round(), Z: 0.0 })?;
        self.visual.SetSize(Vector2 { X: r.w.max(1.0).round(), Y: r.h.round() })?;
        let a = compositor_anim();
        a.InsertKeyFrame(0.0, 1.0)?;
        a.InsertKeyFrameWithEasing(0.5, 0.0, Easing::Step)?;
        a.InsertKeyFrameWithEasing(1.0, 1.0, Easing::Step)?;
        a.SetDuration(Duration::from_millis(1060))?;
        a.SetForever(true)?;
        self.visual.StartAnimation("Opacity", &a)
    }
}

fn compositor_anim() -> super::visual::ScalarKeyFrameAnimation {
    super::visual::Compositor.CreateScalarKeyFrameAnimation().unwrap()
}

pub struct Lens {
    state: Rc<RefCell<LensState>>,
}

impl Lens {
    pub fn new(_gfx: &Gfx) -> Result<Lens> {
        Ok(Lens { state: Rc::new(RefCell::new(LensState::default())) })
    }

    pub fn attach(&self, v: &Visual, reach: f32, max: f32, down: bool) -> Result<()> {
        v.0.borrow_mut().lens = Some((self.state.clone(), reach, max, down));
        v.0.borrow_mut().dirty = true;
        Ok(())
    }

    pub fn follow(&self, x: f32) -> Result<()> {
        self.state.borrow_mut().x = x;
        Ok(())
    }

    pub fn strength(&self, k: f32, time: Duration) -> Result<()> {
        let now = Instant::now();
        let mut st = self.state.borrow_mut();
        let cur = st.k.value(now);
        st.k = if time.is_zero() {
            Track::Const(k)
        } else {
            Track::Keys { keys: vec![(0.0, cur, Easing::Linear), (1.0, k, Easing::Cubic(0.16, 1.0, 0.3, 1.0))], start: now, duration: time, delay: Duration::ZERO, forever: false, use_initial: true }
        };
        Ok(())
    }
}
