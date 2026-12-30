//! Retained visual scene graph and software compositor backed by `tiny-skia` and `smooth-motion`.
#![allow(non_snake_case)]
use super::Result;
use smooth_motion::{Animated, Spring};
use smooth_shapes::color::Color;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};
use tiny_skia::{
    Color as SkiaColor, FillRule, FilterQuality, GradientStop, IntSize, LinearGradient, Mask, Paint, Path, PathBuilder, Pattern, Pixmap, PixmapPaint, Point, RadialGradient, SpreadMode, Stroke,
    Transform,
};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vector2 {
    pub X: f32,
    pub Y: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vector3 {
    pub X: f32,
    pub Y: f32,
    pub Z: f32,
}

/// Convert premultiplied RGBA bytes to premultiplied BGRA bytes (or vice versa, since R<->B swap is symmetric).
pub fn swap_rb(src: &[u8], dst: &mut [u8]) {
    debug_assert_eq!(src.len(), dst.len());
    for (s, d) in src.as_chunks::<4>().0.iter().zip(dst.as_chunks_mut::<4>().0.iter_mut()) {
        d[0] = s[2];
        d[1] = s[1];
        d[2] = s[0];
        d[3] = s[3];
    }
}

pub fn rgba_to_bgra(src: &[u8], dst: &mut [u8]) {
    swap_rb(src, dst);
}

pub fn bgra_to_rgba(src: &[u8], dst: &mut [u8]) {
    swap_rb(src, dst);
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Easing {
    Linear,
    Cubic(f32, f32, f32, f32),
    Step,
}

fn eval_cubic_y(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    // Solve B_x(u) = t via 6 Newton/bisection steps.
    let mut lo = 0.0f32;
    let mut hi = 1.0f32;
    let mut u = t;
    for _ in 0..8 {
        let inv = 1.0 - u;
        let bx = 3.0 * inv * inv * u * x1 + 3.0 * inv * u * u * x2 + u * u * u;
        if (bx - t).abs() < 1e-4 {
            break;
        }
        if bx < t {
            lo = u;
        } else {
            hi = u;
        }
        u = 0.5 * (lo + hi);
    }
    let inv = 1.0 - u;
    3.0 * inv * inv * u * y1 + 3.0 * inv * u * u * y2 + u * u * u
}

#[derive(Clone, Debug)]
pub enum Track {
    Const(f32),
    Spring { anim: Animated, delay: Duration, start: Instant, initial: f32 },
    Keys { keys: Vec<(f32, f32, Easing)>, start: Instant, duration: Duration, delay: Duration, forever: bool, use_initial: bool },
}

impl Default for Track {
    fn default() -> Self {
        Self::Const(0.0)
    }
}

impl Track {
    pub fn value(&self, now: Instant) -> f32 {
        match self {
            Self::Const(v) => *v,
            Self::Spring { anim, delay, start, initial } => {
                if now < *start + *delay {
                    *initial
                } else {
                    anim.value(now)
                }
            }
            Self::Keys { keys, start, duration, delay, forever, .. } => {
                if keys.is_empty() {
                    return 0.0;
                }
                if now < *start + *delay {
                    return keys[0].1;
                }
                let elapsed = now.saturating_duration_since(*start + *delay).as_secs_f32();
                let dur = duration.as_secs_f32().max(1e-4);
                let mut u = elapsed / dur;
                if *forever {
                    u = u.fract();
                } else if u >= 1.0 {
                    return keys.last().unwrap().1;
                }
                let idx = keys.partition_point(|k| k.0 <= u);
                if idx == 0 {
                    return keys[0].1;
                }
                if idx >= keys.len() {
                    return keys.last().unwrap().1;
                }
                let (t0, v0, _) = keys[idx - 1];
                let (t1, v1, ease) = keys[idx];
                let span = (t1 - t0).max(1e-6);
                let local = ((u - t0) / span).clamp(0.0, 1.0);
                let w = match ease {
                    Easing::Linear => local,
                    Easing::Step => {
                        if local >= 1.0 {
                            1.0
                        } else {
                            0.0
                        }
                    }
                    Easing::Cubic(x1, y1, x2, y2) => eval_cubic_y(x1, y1, x2, y2, local),
                };
                v0 + (v1 - v0) * w
            }
        }
    }

    pub fn running(&self, now: Instant) -> bool {
        match self {
            Self::Const(_) => false,
            Self::Spring { anim, delay, start, .. } => now < *start + *delay || !anim.settled(now),
            Self::Keys { keys, start, duration, delay, forever, .. } => {
                if keys.is_empty() {
                    return false;
                }
                *forever || now < *start + *delay + *duration
            }
        }
    }
}

#[derive(Clone, Default)]
pub struct ScalarKeyFrameInner {
    pub keys: Vec<(f32, f32, Easing)>,
    pub duration: Duration,
    pub delay: Duration,
    pub forever: bool,
    pub has_zero: bool,
}

#[derive(Clone, Default)]
pub struct ScalarKeyFrameAnimation(pub Rc<RefCell<ScalarKeyFrameInner>>);

impl ScalarKeyFrameAnimation {
    pub fn InsertKeyFrame(&self, t: f32, v: f32) -> Result<()> {
        let mut s = self.0.borrow_mut();
        if t == 0.0 {
            s.has_zero = true;
        }
        s.keys.push((t.clamp(0.0, 1.0), v, Easing::Linear));
        s.keys.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok(())
    }

    pub fn InsertKeyFrameWithEasing(&self, t: f32, v: f32, e: Easing) -> Result<()> {
        let mut s = self.0.borrow_mut();
        if t == 0.0 {
            s.has_zero = true;
        }
        s.keys.push((t.clamp(0.0, 1.0), v, e));
        s.keys.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok(())
    }

    pub fn SetDuration(&self, d: Duration) -> Result<()> {
        self.0.borrow_mut().duration = d;
        Ok(())
    }

    pub fn SetDelay(&self, d: Duration) -> Result<()> {
        self.0.borrow_mut().delay = d;
        Ok(())
    }

    pub fn SetForever(&self, on: bool) -> Result<()> {
        self.0.borrow_mut().forever = on;
        Ok(())
    }
}

#[derive(Clone)]
pub enum Brush {
    Solid(Color),
    Gradient { stops: Vec<(f32, Color)>, horizontal: bool },
    Radial { stops: Vec<(f32, Color)> },
    Surface(Rc<RefCell<Option<Pixmap>>>, bool /* stretch */, Track /* offset_x */),
}

#[derive(Clone)]
pub struct SurfaceBrush(pub Rc<RefCell<Brush>>);

#[derive(Clone)]
pub struct ColorBrush(pub Rc<RefCell<Brush>>);

#[derive(Clone, Default)]
pub struct InsetClip;

#[derive(Clone, Debug)]
pub struct GlassState {
    pub px: Track,
    pub py: Track,
    pub w: Track,
    pub h: Track,
    pub r: Track,
    pub ax: f32,
    pub ay: f32,
    pub dirty: bool,
}

impl Default for GlassState {
    fn default() -> Self {
        Self { px: Track::Const(0.0), py: Track::Const(0.0), w: Track::Const(0.0), h: Track::Const(0.0), r: Track::Const(0.0), ax: 0.0, ay: 0.0, dirty: true }
    }
}

impl GlassState {
    pub fn rect(&self, now: Instant) -> (f32, f32, f32, f32, f32) {
        let w = self.w.value(now).max(0.0);
        let h = self.h.value(now).max(0.0);
        let x = self.px.value(now) - w * self.ax;
        let y = self.py.value(now) - h * self.ay;
        let r = self.r.value(now).min(w / 2.0).min(h / 2.0).max(0.0);
        (x, y, w, h, r)
    }

    pub fn running(&self, now: Instant) -> bool {
        self.dirty || self.px.running(now) || self.py.running(now) || self.w.running(now) || self.h.running(now) || self.r.running(now)
    }
}

#[derive(Clone)]
pub enum GlassRole {
    Body(Rc<RefCell<GlassState>>),
    Pinned(Rc<RefCell<GlassState>>, f32, f32),
    Backdrop {
        state: Rc<RefCell<GlassState>>,
        wallpaper: Option<Rc<RefCell<Brush>>>,
        solid: Color,
        tint: (Color, Color),
        rim: (Color, Color),
        edge: Option<Color>,
        shadow_reach: f32,
        shadow_strength: f32,
        shadow_drop: (f32, f32),
    },
}

#[derive(Clone, Default)]
pub struct LensState {
    pub x: f32,
    pub k: Track,
}

#[derive(Clone)]
pub struct WaveState {
    pub bars: [Track; 5],
    pub col: Color,
    pub size: (f32, f32),
}

impl Default for WaveState {
    fn default() -> Self {
        Self { bars: Default::default(), col: Color::WHITE, size: (0.0, 0.0) }
    }
}

#[derive(Clone)]
pub struct FrameShape {
    pub x: Track,
    pub y: Track,
    pub w: Track,
    pub h: Track,
    pub radius: f32,
    pub line: f32,
    pub col: Color,
}

#[derive(Clone, Default)]
pub struct Node {
    pub offset_x: Track,
    pub offset_y: Track,
    pub size_x: Track,
    pub size_y: Track,
    pub scale_x: Track,
    pub scale_y: Track,
    pub opacity: Track,
    pub rot_deg: Track,
    pub center: (f32, f32),
    pub center_glass: Option<Rc<RefCell<GlassState>>>,
    pub visible: bool,
    pub clip_inset: bool,
    pub clip_rounded: Option<(f32, f32, f32)>,
    pub children: Vec<Visual>,
    pub brush: Option<Rc<RefCell<Brush>>>,
    pub glass: Option<GlassRole>,
    pub lens: Option<(Rc<RefCell<LensState>>, f32, f32, bool)>,
    pub frame: Option<FrameShape>,
    pub wave: Option<Rc<RefCell<WaveState>>>,
    pub dirty: bool,
}

impl Node {
    fn new() -> Self {
        Self { scale_x: Track::Const(1.0), scale_y: Track::Const(1.0), opacity: Track::Const(1.0), visible: true, dirty: true, ..Default::default() }
    }

    fn running(&self, now: Instant) -> bool {
        if self.dirty {
            return true;
        }
        if !self.visible {
            return false;
        }
        if self.opacity.running(now) {
            return true;
        }
        // A settled zero-opacity node is invisible and skips rendering itself and its subtree.
        if self.opacity.value(now) <= 0.001 {
            return false;
        }
        if self.offset_x.running(now)
            || self.offset_y.running(now)
            || self.size_x.running(now)
            || self.size_y.running(now)
            || self.scale_x.running(now)
            || self.scale_y.running(now)
            || self.rot_deg.running(now)
        {
            return true;
        }
        if let Some(g) = &self.glass {
            let gs = match g {
                GlassRole::Body(s) | GlassRole::Pinned(s, _, _) | GlassRole::Backdrop { state: s, .. } => s.borrow(),
            };
            if gs.running(now) {
                return true;
            }
            if matches!(g, GlassRole::Body(_)) {
                let (_, _, gw, gh, _) = gs.rect(now);
                if gw <= 0.5 || gh <= 0.5 {
                    return false;
                }
            }
        }
        if let Some(b) = &self.brush {
            if let Brush::Surface(_, _, ox) = &*b.borrow() {
                if ox.running(now) {
                    return true;
                }
            }
        }
        if let Some((l, _, _, _)) = &self.lens {
            if l.borrow().k.running(now) {
                return true;
            }
        }
        if let Some(f) = &self.frame {
            if f.x.running(now) || f.y.running(now) || f.w.running(now) || f.h.running(now) {
                return true;
            }
        }
        if let Some(w) = &self.wave {
            if w.borrow().bars.iter().any(|b| b.running(now)) {
                return true;
            }
        }
        self.children.iter().any(|c| c.0.borrow().running(now))
    }
}

#[derive(Clone)]
pub struct Visual(pub Rc<RefCell<Node>>);
#[derive(Clone)]
pub struct ContainerVisual(pub Rc<RefCell<Node>>);
#[derive(Clone)]
pub struct SpriteVisual(pub Rc<RefCell<Node>>);
#[derive(Clone)]
pub struct ShapeVisual(pub Rc<RefCell<Node>>);

#[derive(Clone)]
pub struct Children(pub Rc<RefCell<Node>>);

macro_rules! impl_visual_common {
    ($ty:ident) => {
        impl PartialEq for $ty {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.0, &other.0)
            }
        }
        impl $ty {
            pub fn cast<T: From<Visual>>(&self) -> Result<T> {
                Ok(T::from(Visual(self.0.clone())))
            }
            pub fn Children(&self) -> Result<Children> {
                Ok(Children(self.0.clone()))
            }
            pub fn SetOffset(&self, v: Vector3) -> Result<()> {
                let mut n = self.0.borrow_mut();
                n.offset_x = Track::Const(v.X);
                n.offset_y = Track::Const(v.Y);
                n.dirty = true;
                Ok(())
            }
            pub fn SetSize(&self, v: Vector2) -> Result<()> {
                let mut n = self.0.borrow_mut();
                n.size_x = Track::Const(v.X);
                n.size_y = Track::Const(v.Y);
                n.dirty = true;
                Ok(())
            }
            pub fn SetCenterPoint(&self, v: Vector3) -> Result<()> {
                let mut n = self.0.borrow_mut();
                n.center = (v.X, v.Y);
                n.center_glass = None;
                n.dirty = true;
                Ok(())
            }
            pub fn SetOpacity(&self, v: f32) -> Result<()> {
                let mut n = self.0.borrow_mut();
                n.opacity = Track::Const(v);
                n.dirty = true;
                Ok(())
            }
            pub fn SetIsVisible(&self, v: bool) -> Result<()> {
                let mut n = self.0.borrow_mut();
                n.visible = v;
                n.dirty = true;
                Ok(())
            }
            pub fn SetClip(&self, _clip: &InsetClip) -> Result<()> {
                let mut n = self.0.borrow_mut();
                n.clip_inset = true;
                n.dirty = true;
                Ok(())
            }
            pub fn StartAnimation(&self, name: &str, a: &ScalarKeyFrameAnimation) -> Result<()> {
                let now = Instant::now();
                let mut n = self.0.borrow_mut();
                let cur = match name {
                    "Offset.X" => n.offset_x.value(now),
                    "Offset.Y" => n.offset_y.value(now),
                    "Size.X" => n.size_x.value(now),
                    "Size.Y" => n.size_y.value(now),
                    "Scale.X" => n.scale_x.value(now),
                    "Scale.Y" => n.scale_y.value(now),
                    "Opacity" => n.opacity.value(now),
                    "RotationAngleInDegrees" => n.rot_deg.value(now),
                    _ => 0.0,
                };
                let anim = a.0.borrow();
                let mut keys = anim.keys.clone();
                if !anim.has_zero {
                    keys.insert(0, (0.0, cur, Easing::Linear));
                }
                let tr = Track::Keys { keys, start: now, duration: anim.duration, delay: anim.delay, forever: anim.forever, use_initial: !anim.has_zero };
                match name {
                    "Offset.X" => n.offset_x = tr,
                    "Offset.Y" => n.offset_y = tr,
                    "Size.X" => n.size_x = tr,
                    "Size.Y" => n.size_y = tr,
                    "Scale.X" => n.scale_x = tr,
                    "Scale.Y" => n.scale_y = tr,
                    "Opacity" => n.opacity = tr,
                    "RotationAngleInDegrees" => n.rot_deg = tr,
                    _ => {}
                }
                n.dirty = true;
                Ok(())
            }
            pub fn start_spring(&self, name: &str, from: Option<f32>, to: f32, spring: Option<Spring>, after: Duration) -> Result<()> {
                let now = Instant::now();
                let mut n = self.0.borrow_mut();
                let slot = match name {
                    "Offset.X" => &mut n.offset_x,
                    "Offset.Y" => &mut n.offset_y,
                    "Scale.X" => &mut n.scale_x,
                    "Scale.Y" => &mut n.scale_y,
                    "Opacity" => &mut n.opacity,
                    "RotationAngleInDegrees" => &mut n.rot_deg,
                    _ => return Ok(()),
                };
                let cur = from.unwrap_or_else(|| slot.value(now));
                match spring {
                    Some(s) if from != Some(to) => {
                        let mut anim = Animated::new(cur);
                        anim.go(now + after, to, Some(s));
                        *slot = Track::Spring { anim, delay: after, start: now, initial: cur };
                    }
                    _ => *slot = Track::Const(to),
                }
                n.dirty = true;
                Ok(())
            }
        }
    };
}

impl_visual_common!(Visual);
impl_visual_common!(ContainerVisual);
impl_visual_common!(SpriteVisual);
impl_visual_common!(ShapeVisual);

impl From<Visual> for ContainerVisual {
    fn from(v: Visual) -> Self {
        Self(v.0)
    }
}
impl From<Visual> for SpriteVisual {
    fn from(v: Visual) -> Self {
        Self(v.0)
    }
}
impl From<Visual> for ShapeVisual {
    fn from(v: Visual) -> Self {
        Self(v.0)
    }
}
impl From<ContainerVisual> for Visual {
    fn from(v: ContainerVisual) -> Self {
        Self(v.0)
    }
}
impl From<SpriteVisual> for Visual {
    fn from(v: SpriteVisual) -> Self {
        Self(v.0)
    }
}
impl From<ShapeVisual> for Visual {
    fn from(v: ShapeVisual) -> Self {
        Self(v.0)
    }
}

pub trait IntoBrush {
    fn as_brush(&self) -> Rc<RefCell<Brush>>;
}

impl IntoBrush for ColorBrush {
    fn as_brush(&self) -> Rc<RefCell<Brush>> {
        self.0.clone()
    }
}
impl IntoBrush for SurfaceBrush {
    fn as_brush(&self) -> Rc<RefCell<Brush>> {
        self.0.clone()
    }
}
impl IntoBrush for Rc<RefCell<Brush>> {
    fn as_brush(&self) -> Rc<RefCell<Brush>> {
        self.clone()
    }
}

impl SurfaceBrush {
    pub fn cast<T: From<SurfaceBrush>>(&self) -> Result<T> {
        Ok(T::from(self.clone()))
    }
}

impl SpriteVisual {
    pub fn SetBrush(&self, b: &impl IntoBrush) -> Result<()> {
        let mut n = self.0.borrow_mut();
        n.brush = Some(b.as_brush());
        n.dirty = true;
        Ok(())
    }
}

pub trait AsVisualNode {
    fn visual_node(&self) -> Rc<RefCell<Node>>;
}

impl AsVisualNode for Visual {
    fn visual_node(&self) -> Rc<RefCell<Node>> {
        self.0.clone()
    }
}
impl AsVisualNode for ContainerVisual {
    fn visual_node(&self) -> Rc<RefCell<Node>> {
        self.0.clone()
    }
}
impl AsVisualNode for SpriteVisual {
    fn visual_node(&self) -> Rc<RefCell<Node>> {
        self.0.clone()
    }
}
impl AsVisualNode for ShapeVisual {
    fn visual_node(&self) -> Rc<RefCell<Node>> {
        self.0.clone()
    }
}

impl Children {
    pub fn InsertAtTop(&self, child: &impl AsVisualNode) -> Result<()> {
        let c = Visual(child.visual_node());
        let mut p = self.0.borrow_mut();
        p.children.retain(|x| !Rc::ptr_eq(&x.0, &c.0));
        p.children.push(c);
        p.dirty = true;
        Ok(())
    }

    pub fn InsertAtBottom(&self, child: &impl AsVisualNode) -> Result<()> {
        let c = Visual(child.visual_node());
        let mut p = self.0.borrow_mut();
        p.children.retain(|x| !Rc::ptr_eq(&x.0, &c.0));
        p.children.insert(0, c);
        p.dirty = true;
        Ok(())
    }

    pub fn InsertAbove(&self, child: &impl AsVisualNode, sibling: &impl AsVisualNode) -> Result<()> {
        let c = Visual(child.visual_node());
        let sib = sibling.visual_node();
        let mut p = self.0.borrow_mut();
        p.children.retain(|x| !Rc::ptr_eq(&x.0, &c.0));
        let idx = p.children.iter().position(|x| Rc::ptr_eq(&x.0, &sib)).map_or(p.children.len(), |i| i + 1);
        p.children.insert(idx, c);
        p.dirty = true;
        Ok(())
    }

    pub fn Remove(&self, child: &impl AsVisualNode) -> Result<()> {
        let c = child.visual_node();
        let mut p = self.0.borrow_mut();
        p.children.retain(|x| !Rc::ptr_eq(&x.0, &c));
        p.dirty = true;
        Ok(())
    }

    pub fn RemoveAll(&self) -> Result<()> {
        let mut p = self.0.borrow_mut();
        p.children.clear();
        p.dirty = true;
        Ok(())
    }
}

#[derive(Clone, Default)]
pub struct Compositor;

impl Compositor {
    pub fn CreateContainerVisual(&self) -> Result<ContainerVisual> {
        Ok(ContainerVisual(Rc::new(RefCell::new(Node::new()))))
    }
    pub fn CreateSpriteVisual(&self) -> Result<SpriteVisual> {
        Ok(SpriteVisual(Rc::new(RefCell::new(Node::new()))))
    }
    pub fn CreateShapeVisual(&self) -> Result<ShapeVisual> {
        Ok(ShapeVisual(Rc::new(RefCell::new(Node::new()))))
    }
    pub fn CreateInsetClip(&self) -> Result<InsetClip> {
        Ok(InsetClip)
    }
    pub fn CreateColorBrushWithColor(&self, col: Color) -> Result<ColorBrush> {
        Ok(ColorBrush(Rc::new(RefCell::new(Brush::Solid(col)))))
    }
    pub fn CreateScalarKeyFrameAnimation(&self) -> Result<ScalarKeyFrameAnimation> {
        Ok(ScalarKeyFrameAnimation::default())
    }
}

#[derive(Default)]
struct MaskPool {
    size: (u32, u32),
    free: Vec<Mask>,
}

impl MaskPool {
    fn acquire(&mut self, size: IntSize, path: &Path, transform: Transform) -> Option<(Mask, (u32, u32, u32, u32))> {
        let (w, h) = (size.width(), size.height());
        if self.size != (w, h) {
            self.free.clear();
            self.size = (w, h);
        }
        let mut mask = match self.free.pop() {
            Some(m) => m,
            None => Mask::new(w, h)?,
        };
        let clear_rect = transformed_bounds(path.bounds(), transform, w, h);
        mask.fill_path(path, FillRule::Winding, true, transform);
        Some((mask, clear_rect))
    }

    fn release(&mut self, mut mask: Mask, (x0, y0, x1, y1): (u32, u32, u32, u32)) {
        let w = mask.width() as usize;
        if x1 > x0 && y1 > y0 {
            let data = mask.data_mut();
            let (sx, ex) = (x0 as usize, x1 as usize);
            for y in y0 as usize..y1 as usize {
                let row = y * w;
                data[row + sx..row + ex].fill(0);
            }
        }
        self.free.push(mask);
    }
}

#[derive(Clone, Default)]
pub struct DesktopWindowTarget {
    root: Rc<RefCell<Option<ContainerVisual>>>,
    needs_clear: Cell<bool>,
    masks: Rc<RefCell<MaskPool>>,
}

impl DesktopWindowTarget {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn SetRoot(&self, root: &ContainerVisual) -> Result<()> {
        *self.root.borrow_mut() = Some(root.clone());
        self.needs_clear.set(true);
        Ok(())
    }

    pub fn needs_render(&self, now: Instant) -> bool {
        self.needs_clear.get() || self.root.borrow().as_ref().is_some_and(|r| r.0.borrow().running(now))
    }

    /// Composite the visual tree into premultiplied RGBA `dst`. Returns `true` if animations remain active.
    pub fn render(&self, now: Instant, dst: &mut Pixmap) -> bool {
        dst.data_mut().fill(0);
        self.needs_clear.set(false);
        let root_opt = self.root.borrow().clone();
        if let Some(root) = root_opt {
            let mut pool = self.masks.borrow_mut();
            render_node(&root.0, now, dst, &mut pool, Transform::identity(), 1.0, None);
            drop(pool);
            root.0.borrow().running(now)
        } else {
            false
        }
    }
}

pub fn skia_color(c: Color, alpha_mul: f32) -> SkiaColor {
    SkiaColor::from_rgba(c.r.clamp(0.0, 1.0), c.g.clamp(0.0, 1.0), c.b.clamp(0.0, 1.0), (c.a * alpha_mul).clamp(0.0, 1.0)).unwrap_or(SkiaColor::TRANSPARENT)
}

pub fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let r = r.max(0.0).min(w / 2.0).min(h / 2.0);
    if r <= 0.25 {
        return Some(PathBuilder::from_rect(tiny_skia::Rect::from_xywh(x, y, w, h)?));
    }
    // Cubic Bezier circle approximation k = 0.55228475
    let k = r * 0.552_284_8;
    let (x2, y2) = (x + w, y + h);
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x2 - r, y);
    pb.cubic_to(x2 - r + k, y, x2, y + r - k, x2, y + r);
    pb.line_to(x2, y2 - r);
    pb.cubic_to(x2, y2 - r + k, x2 - r + k, y2, x2 - r, y2);
    pb.line_to(x + r, y2);
    pb.cubic_to(x + r - k, y2, x, y2 - r + k, x, y2 - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

fn transformed_bounds(r: tiny_skia::Rect, xf: Transform, w: u32, h: u32) -> (u32, u32, u32, u32) {
    let mut pts = [Point::from_xy(r.left(), r.top()), Point::from_xy(r.right(), r.top()), Point::from_xy(r.left(), r.bottom()), Point::from_xy(r.right(), r.bottom())];
    xf.map_points(&mut pts);
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for p in pts {
        if !p.x.is_finite() || !p.y.is_finite() {
            return (0, 0, w, h);
        }
        min_x = min_x.min(p.x);
        min_y = min_y.min(p.y);
        max_x = max_x.max(p.x);
        max_y = max_y.max(p.y);
    }
    let x0 = (min_x.floor() as i32 - 2).clamp(0, w as i32) as u32;
    let y0 = (min_y.floor() as i32 - 2).clamp(0, h as i32) as u32;
    let x1 = (max_x.ceil() as i32 + 2).clamp(0, w as i32) as u32;
    let y1 = (max_y.ceil() as i32 + 2).clamp(0, h as i32) as u32;
    (x0, y0, x1, y1)
}

fn clear_dirty(node_rc: &Rc<RefCell<Node>>) {
    let children = {
        let mut n = node_rc.borrow_mut();
        n.dirty = false;
        if let Some(g) = &n.glass {
            match g {
                GlassRole::Body(s) | GlassRole::Pinned(s, _, _) | GlassRole::Backdrop { state: s, .. } => s.borrow_mut().dirty = false,
            }
        }
        n.children.clone()
    };
    for child in &children {
        clear_dirty(&child.0);
    }
}

fn render_node(node_rc: &Rc<RefCell<Node>>, now: Instant, dst: &mut Pixmap, pool: &mut MaskPool, parent_xf: Transform, parent_alpha: f32, clip_mask: Option<&Mask>) {
    let (visible, opacity, ox, oy, sx, sy, rot, center, center_glass, size_w, size_h, clip_inset, clip_rounded, brush, glass, lens, frame, wave, children) = {
        let mut n = node_rc.borrow_mut();
        n.dirty = false;
        if let Some(g) = &n.glass {
            match g {
                GlassRole::Body(s) | GlassRole::Pinned(s, _, _) | GlassRole::Backdrop { state: s, .. } => s.borrow_mut().dirty = false,
            }
        }
        (
            n.visible,
            n.opacity.value(now).clamp(0.0, 1.0),
            n.offset_x.value(now),
            n.offset_y.value(now),
            n.scale_x.value(now),
            n.scale_y.value(now),
            n.rot_deg.value(now),
            n.center,
            n.center_glass.clone(),
            n.size_x.value(now),
            n.size_y.value(now),
            n.clip_inset,
            n.clip_rounded,
            n.brush.clone(),
            n.glass.clone(),
            n.lens.clone(),
            n.frame.clone(),
            n.wave.clone(),
            n.children.clone(),
        )
    };

    if !visible || opacity <= 0.001 {
        clear_dirty(node_rc);
        return;
    }
    let alpha = parent_alpha * opacity;

    // Apply glass pinned offset or regular offset
    let (tx, ty) = if let Some(GlassRole::Pinned(s, pw, ph)) = &glass {
        let st = s.borrow();
        (st.px.value(now) - pw * st.ax, st.py.value(now) - ph * st.ay)
    } else {
        (ox, oy)
    };

    // Resolve center point and optional Lens magnification
    let (mut cx, mut cy) = if let Some(cg) = &center_glass {
        let st = cg.borrow();
        (st.px.value(now), st.py.value(now))
    } else {
        center
    };
    let (mut lsx, mut lsy) = (sx, sy);
    if let Some((ls, reach, max_scale, down)) = &lens {
        let l = ls.borrow();
        let k = l.k.value(now);
        if k > 0.001 && *reach > 0.0 {
            let icon_c = if *down { ty + size_h * 0.5 } else { tx + size_w * 0.5 };
            let near = (1.0 - (icon_c - l.x).abs() / reach).max(0.0);
            let smooth = near * near * (3.0 - 2.0 * near);
            let factor = 1.0 + k * (max_scale - 1.0) * smooth;
            lsx *= factor;
            lsy *= factor;
            if center == (0.0, 0.0) {
                cx = size_w * 0.5;
                cy = if *down { size_h * 0.5 } else { size_h };
            }
        }
    }

    let mut xf = parent_xf.pre_translate(tx, ty);
    if (lsx - 1.0).abs() > 1e-4 || (lsy - 1.0).abs() > 1e-4 || rot.abs() > 1e-3 {
        xf = xf.pre_translate(cx, cy);
        if rot.abs() > 1e-3 {
            xf = xf.pre_rotate(rot);
        }
        xf = xf.pre_scale(lsx, lsy).pre_translate(-cx, -cy);
    }

    // Build optional local clip mask
    let mut owned_mask: Option<(Mask, (u32, u32, u32, u32))> = None;
    let dst_size = IntSize::from_wh(dst.width(), dst.height()).unwrap();
    if let Some(GlassRole::Body(gs)) = &glass {
        let (gx, gy, gw, gh, gr) = gs.borrow().rect(now);
        if gw <= 0.5 || gh <= 0.5 {
            clear_dirty(node_rc);
            return;
        }
        if let Some(path) = rounded_rect_path(gx, gy, gw, gh, gr) {
            owned_mask = pool.acquire(dst_size, &path, xf);
        }
    } else if clip_inset && size_w > 0.0 && size_h > 0.0 {
        if let Some(r) = tiny_skia::Rect::from_xywh(0.0, 0.0, size_w, size_h) {
            let path = PathBuilder::from_rect(r);
            owned_mask = pool.acquire(dst_size, &path, xf);
        }
    } else if let Some((rw, rh, rr)) = clip_rounded {
        if let Some(path) = rounded_rect_path(0.0, 0.0, rw, rh, rr) {
            owned_mask = pool.acquire(dst_size, &path, xf);
        }
    }
    let active_mask = owned_mask.as_ref().map(|(m, _)| m).or(clip_mask);

    // 1. Render Glass Backdrop (shadow + backdrop + tint + rim)
    if let Some(GlassRole::Backdrop { state, wallpaper, solid, tint, rim, edge, shadow_reach, shadow_strength, shadow_drop }) = &glass {
        let (gx, gy, gw, gh, gr) = state.borrow().rect(now);
        if gw > 0.5 && gh > 0.5 {
            // Soft multi-pass shadow
            let reach = *shadow_reach;
            if reach > 1.0 && *shadow_strength > 0.01 {
                let steps = 5;
                let (dx, dy) = *shadow_drop;
                for i in 0..steps {
                    let frac = (i as f32 + 0.5) / steps as f32;
                    let pad = reach * frac;
                    let a = ((1.0 - frac).powi(2) * 0.14 * shadow_strength * alpha).clamp(0.0, 1.0);
                    if let Some(sp) = rounded_rect_path(gx - pad + dx, gy - pad + dy, gw + pad * 2.0, gh + pad * 2.0, gr + pad) {
                        let mut p = Paint { anti_alias: true, ..Default::default() };
                        p.set_color(SkiaColor::from_rgba(0.0, 0.0, 0.0, a).unwrap());
                        dst.fill_path(&sp, &p, FillRule::Winding, xf, clip_mask);
                    }
                }
            }

            if let Some(path) = rounded_rect_path(gx, gy, gw, gh, gr) {
                // Backdrop fill (either cropped wallpaper pixmap or solid color)
                let mut painted_wall = false;
                if let Some(wb_rc) = wallpaper {
                    if let Brush::Surface(pm_rc, _, _) = &*wb_rc.borrow() {
                        if let Some(pm) = pm_rc.borrow().as_ref() {
                            let sx = dst.width() as f32 / pm.width().max(1) as f32;
                            let sy = dst.height() as f32 / pm.height().max(1) as f32;
                            let k = sx.max(sy);
                            let wall_paint =
                                Paint { anti_alias: true, shader: Pattern::new(pm.as_ref(), SpreadMode::Pad, FilterQuality::Bilinear, alpha, Transform::from_scale(k, k)), ..Default::default() };
                            dst.fill_path(&path, &wall_paint, FillRule::Winding, xf, clip_mask);
                            painted_wall = true;
                        }
                    }
                }
                if !painted_wall {
                    let mut p = Paint { anti_alias: true, ..Default::default() };
                    p.set_color(skia_color(*solid, alpha));
                    dst.fill_path(&path, &p, FillRule::Winding, xf, clip_mask);
                }

                // Vertical gradient tint
                let tp = Paint {
                    anti_alias: true,
                    shader: LinearGradient::new(
                        Point::from_xy(gx, gy),
                        Point::from_xy(gx, gy + gh),
                        vec![GradientStop::new(0.0, skia_color(tint.0, alpha)), GradientStop::new(1.0, skia_color(tint.1, alpha))],
                        SpreadMode::Pad,
                        Transform::identity(),
                    )
                    .unwrap(),
                    ..Default::default()
                };
                dst.fill_path(&path, &tp, FillRule::Winding, xf, clip_mask);

                // Vertical gradient rim (1px normal, 2px for contrast edge)
                if let Some(rp) = rounded_rect_path(gx + 0.5, gy + 0.5, (gw - 1.0).max(0.0), (gh - 1.0).max(0.0), (gr - 0.5).max(0.0)) {
                    let rim_p = Paint {
                        anti_alias: true,
                        shader: LinearGradient::new(
                            Point::from_xy(gx, gy),
                            Point::from_xy(gx, gy + gh),
                            vec![GradientStop::new(0.0, skia_color(rim.0, alpha)), GradientStop::new(1.0, skia_color(rim.1, alpha))],
                            SpreadMode::Pad,
                            Transform::identity(),
                        )
                        .unwrap(),
                        ..Default::default()
                    };
                    let stroke = Stroke { width: if edge.is_some() { 2.0 } else { 1.0 }, ..Default::default() };
                    dst.stroke_path(&rp, &rim_p, &stroke, xf, clip_mask);
                }
            }
        }
    }

    // 2. Render SpriteVisual Brush (Solid, Radial light, Painted Surface)
    if let Some(brush_rc) = &brush {
        match &*brush_rc.borrow() {
            Brush::Solid(col) => {
                if size_w > 0.0 && size_h > 0.0 {
                    if let Some(r) = tiny_skia::Rect::from_xywh(0.0, 0.0, size_w, size_h) {
                        let path = PathBuilder::from_rect(r);
                        let mut p = Paint { anti_alias: true, ..Default::default() };
                        p.set_color(skia_color(*col, alpha));
                        dst.fill_path(&path, &p, FillRule::Winding, xf, active_mask);
                    }
                }
            }
            Brush::Radial { stops } => {
                if size_w > 0.0 && size_h > 0.0 {
                    let cx = size_w * 0.5;
                    let cy = size_h * 0.5;
                    let rad = cx.max(cy).max(1.0);
                    if let Some(r) = tiny_skia::Rect::from_xywh(0.0, 0.0, size_w, size_h) {
                        let path = PathBuilder::from_rect(r);
                        let gstops: Vec<_> = stops.iter().map(|(at, c)| GradientStop::new(*at, skia_color(*c, alpha))).collect();
                        if let Some(sh) = RadialGradient::new(Point::from_xy(cx, cy), Point::from_xy(cx, cy), rad, gstops, SpreadMode::Pad, Transform::identity()) {
                            let p = Paint { anti_alias: true, shader: sh, ..Default::default() };
                            dst.fill_path(&path, &p, FillRule::Winding, xf, active_mask);
                        }
                    }
                }
            }
            Brush::Surface(pm_rc, stretch, bx_track) => {
                if let Some(pm) = pm_rc.borrow().as_ref() {
                    let bx = bx_track.value(now);
                    let mut pxf = xf.pre_translate(bx, 0.0);
                    if *stretch && size_w > 0.0 && size_h > 0.0 {
                        pxf = pxf.pre_scale(size_w / pm.width().max(1) as f32, size_h / pm.height().max(1) as f32);
                    }
                    let pp = PixmapPaint { opacity: alpha, quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
                    dst.draw_pixmap(0, 0, pm.as_ref(), &pp, pxf, active_mask);
                }
            }
            Brush::Gradient { stops, horizontal } => {
                if size_w > 0.0 && size_h > 0.0 {
                    if let Some(r) = tiny_skia::Rect::from_xywh(0.0, 0.0, size_w, size_h) {
                        let path = PathBuilder::from_rect(r);
                        let end = if *horizontal { Point::from_xy(size_w, 0.0) } else { Point::from_xy(0.0, size_h) };
                        let gstops: Vec<_> = stops.iter().map(|(at, c)| GradientStop::new(*at, skia_color(*c, alpha))).collect();
                        if let Some(sh) = LinearGradient::new(Point::from_xy(0.0, 0.0), end, gstops, SpreadMode::Pad, Transform::identity()) {
                            let p = Paint { anti_alias: true, shader: sh, ..Default::default() };
                            dst.fill_path(&path, &p, FillRule::Winding, xf, active_mask);
                        }
                    }
                }
            }
        }
    }

    // 3. Render Frame (rounded highlight or outline)
    if let Some(f) = &frame {
        let fx = f.x.value(now);
        let fy = f.y.value(now);
        let fw = f.w.value(now);
        let fh = f.h.value(now);
        if fw > 0.5 && fh > 0.5 {
            if let Some(path) = rounded_rect_path(fx, fy, fw, fh, f.radius) {
                let mut p = Paint { anti_alias: true, ..Default::default() };
                p.set_color(skia_color(f.col, alpha));
                if f.line > 0.0 {
                    let stroke = Stroke { width: f.line, ..Default::default() };
                    dst.stroke_path(&path, &p, &stroke, xf, active_mask);
                } else {
                    dst.fill_path(&path, &p, FillRule::Winding, xf, active_mask);
                }
            }
        }
    }

    // 4. Render Wave bars
    if let Some(w_rc) = &wave {
        let w = w_rc.borrow();
        let step = w.size.0 / 5.0;
        let bw = (step * 0.62).round().max(2.0);
        let mut p = Paint { anti_alias: true, ..Default::default() };
        p.set_color(skia_color(w.col, alpha));
        for (i, bar) in w.bars.iter().enumerate() {
            let v = bar.value(now).clamp(0.0, 1.0);
            let bh = bw + (w.size.1 - bw) * v;
            let bx = (i as f32 * step + (step - bw) / 2.0).round();
            let by = (w.size.1 - bh) * 0.5;
            if let Some(path) = rounded_rect_path(bx, by, bw, bh, bw * 0.5) {
                dst.fill_path(&path, &p, FillRule::Winding, xf, active_mask);
            }
        }
    }

    // 5. Render Children
    for child in &children {
        render_node(&child.0, now, dst, pool, xf, alpha, active_mask);
    }
    if let Some((mask, bounds)) = owned_mask {
        pool.release(mask, bounds);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skipped_zero_opacity_subtree_clears_child_dirty_and_stops_animating() {
        let comp = Compositor;
        let target = DesktopWindowTarget::new();
        let root = comp.CreateContainerVisual().unwrap();
        let hidden = comp.CreateContainerVisual().unwrap();
        hidden.SetOpacity(0.0).unwrap();
        let child = comp.CreateSpriteVisual().unwrap();
        child.SetSize(Vector2 { X: 20.0, Y: 20.0 }).unwrap();
        child.SetBrush(&comp.CreateColorBrushWithColor(Color::WHITE).unwrap()).unwrap();
        hidden.Children().unwrap().InsertAtTop(&child).unwrap();
        root.Children().unwrap().InsertAtTop(&hidden).unwrap();
        target.SetRoot(&root).unwrap();

        let mut pm = Pixmap::new(64, 64).unwrap();
        let now = Instant::now();
        assert!(!target.render(now, &mut pm));
        assert!(!target.needs_render(now));
        assert!(!child.0.borrow().dirty);
    }

    #[test]
    fn pooled_masks_reuse_without_leaking_pixels_between_rects() {
        let comp = Compositor;
        let target = DesktopWindowTarget::new();
        let root = comp.CreateContainerVisual().unwrap();
        let box_node = comp.CreateSpriteVisual().unwrap();
        box_node.SetOffset(Vector3 { X: 10.0, Y: 10.0, Z: 0.0 }).unwrap();
        box_node.SetSize(Vector2 { X: 20.0, Y: 20.0 }).unwrap();
        box_node.SetClip(&comp.CreateInsetClip().unwrap()).unwrap();
        box_node.SetBrush(&comp.CreateColorBrushWithColor(Color::WHITE).unwrap()).unwrap();
        root.Children().unwrap().InsertAtTop(&box_node).unwrap();
        target.SetRoot(&root).unwrap();

        let mut pm = Pixmap::new(100, 100).unwrap();
        let now = Instant::now();
        assert!(!target.render(now, &mut pm));
        assert_eq!(pm.pixel(15, 15).unwrap().alpha(), 255);
        assert_eq!(target.masks.borrow().free.len(), 1);

        box_node.SetOffset(Vector3 { X: 50.0, Y: 50.0, Z: 0.0 }).unwrap();
        assert!(!target.render(now, &mut pm));
        assert_eq!(pm.pixel(15, 15).unwrap().alpha(), 0);
        assert_eq!(pm.pixel(60, 60).unwrap().alpha(), 255);
        assert_eq!(target.masks.borrow().free.len(), 1);
    }

    #[test]
    fn wallpaper_backdrop_clips_to_island_rect_without_leaking_outside() {
        use super::super::gfx::Gfx;
        use super::super::glass::{Backdrop, Glass, GlassStyle, Shape};
        use smooth_shapes::color::{rgb, Palette};
        use smooth_shapes::rect;

        let gfx = Gfx::new().unwrap();
        let mut wall_pm = Pixmap::new(8, 8).unwrap();
        wall_pm.fill(SkiaColor::from_rgba8(255, 0, 0, 255));
        let brush = SurfaceBrush(Rc::new(RefCell::new(Brush::Surface(Rc::new(RefCell::new(Some(wall_pm))), false, Track::Const(0.0)))));

        let mut pal = Palette::new(true, rgb(0x60A5FA), 1.0);
        let clear = Color::BLACK.alpha(0.0);
        pal.solid = clear;
        pal.tint = (clear, clear);
        pal.rim = (clear, clear);

        let glass = Glass::new(&gfx, (100.0, 100.0)).unwrap();
        let style = GlassStyle::new(&gfx, Backdrop::Wallpaper(brush), 1.0, (0.0, 1.0), (0.0, 1.0)).unwrap();
        glass.style(&style, &pal).unwrap();
        glass.move_to(Shape { rect: rect(20.0, 20.0, 30.0, 20.0), radius: 6.0 }, None).unwrap();
        glass.show().unwrap();

        let target = DesktopWindowTarget::new();
        let root = gfx.compositor.CreateContainerVisual().unwrap();
        root.Children().unwrap().InsertAtTop(&glass.root).unwrap();
        target.SetRoot(&root).unwrap();

        let mut pm = Pixmap::new(100, 100).unwrap();
        target.render(Instant::now(), &mut pm);

        let inside = pm.pixel(35, 30).unwrap();
        assert!(inside.red() > 200 && inside.alpha() == 255, "expected opaque red inside island, got {inside:?}");
        let outside = pm.pixel(5, 5).unwrap();
        assert_eq!((outside.red(), outside.green(), outside.blue(), outside.alpha()), (0, 0, 0, 0));
        let corner = pm.pixel(20, 20).unwrap();
        assert!(corner.alpha() < 255, "expected rounded corner clip at (20, 20), got {corner:?}");
    }
}
