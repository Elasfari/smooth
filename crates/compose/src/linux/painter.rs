//! Pure-Rust 2D painter (`tiny-skia`) and text engine (`cosmic-text`).
use super::icons_vec;
use super::visual::{bgra_to_rgba, rounded_rect_path, skia_color};
use super::Gfx;
use crate::reading::{reads_rtl, shown};
use cosmic_text::{Attrs, Buffer, Color as CosmicColor, Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent, Weight, Wrap};
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use tiny_skia::{FillRule, FilterQuality, GradientStop, LineCap, LineJoin, LinearGradient, Mask, Paint, PathBuilder, Pattern, Pixmap, PixmapMut, PixmapPaint, Point, SpreadMode, Stroke, Transform};

fn turned(glyph: char) -> char {
    match glyph {
        '\u{e76b}' => '\u{e76c}',
        '\u{e76c}' => '\u{e76b}',
        '\u{e72b}' => '\u{e72a}',
        g => g,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub weight: u16,
    pub align: Align,
    pub color: Color,
    pub wrap: bool,
}

type Widths = HashMap<(String, u32, u16, char), (f32, f32)>;

pub struct Shared {
    font_system: RefCell<FontSystem>,
    swash: RefCell<SwashCache>,
    family: RefCell<Option<String>>,
    locale: RefCell<String>,
    zero: Cell<char>,
    widths: RefCell<Widths>,
    cut: RefCell<Option<BTreeSet<String>>>,
}

impl Shared {
    fn default_family(fs: &FontSystem) -> Option<String> {
        const PREFERRED: &[&str] = &["Ubuntu", "Inter", "Cantarell", "Adwaita Sans", "Liberation Sans", "Noto Sans", "Roboto"];
        PREFERRED.iter().find(|&&name| fs.db().faces().any(|f| f.families.iter().any(|(fam, _)| fam.eq_ignore_ascii_case(name)))).map(|&name| name.to_string())
    }

    pub fn new() -> super::Result<Self> {
        let fs = FontSystem::new();
        let family = Self::default_family(&fs);
        Ok(Self {
            font_system: RefCell::new(fs),
            swash: RefCell::new(SwashCache::new()),
            family: RefCell::new(family),
            locale: RefCell::new(String::new()),
            zero: Cell::new('0'),
            widths: RefCell::new(HashMap::new()),
            cut: RefCell::new(None),
        })
    }

    pub fn set_family(&self, name: &str) {
        let next = if name.is_empty() || !self.has_family(name) { Self::default_family(&self.font_system.borrow()) } else { Some(name.to_string()) };
        *self.family.borrow_mut() = next;
        self.widths.borrow_mut().clear();
    }

    pub fn cut(&self) -> Vec<String> {
        self.cut.replace(Some(BTreeSet::new())).into_iter().flatten().collect()
    }

    pub fn set_locale(&self, tag: &str, zero: char) -> bool {
        let news = self.zero.replace(zero) != zero || *self.locale.borrow() != tag;
        if news {
            *self.locale.borrow_mut() = tag.into();
            self.widths.borrow_mut().clear();
        }
        news
    }

    pub fn families(&self) -> Vec<String> {
        let fs = self.font_system.borrow();
        let mut all: Vec<String> = fs.db().faces().flat_map(|f| f.families.iter().map(|(n, _)| n.clone())).collect();
        all.sort_by_cached_key(|n| n.to_lowercase());
        all.dedup();
        all
    }

    pub fn has_family(&self, name: &str) -> bool {
        self.font_system.borrow().db().faces().any(|f| f.families.iter().any(|(fam, _)| fam.eq_ignore_ascii_case(name)))
    }

    fn attrs<'a>(fam: &'a Option<String>, weight: u16) -> Attrs<'a> {
        let family = match fam.as_deref() {
            Some(name) => Family::Name(name),
            None => Family::SansSerif,
        };
        Attrs::new().family(family).weight(Weight(weight))
    }

    pub fn measure(&self, text: &str, size: f32, weight: u16, wrap: Option<f32>) -> (f32, f32) {
        self.measured(text, size, weight, wrap, self.zero.get())
    }

    fn measured(&self, text: &str, size: f32, weight: u16, wrap: Option<f32>, zero: char) -> (f32, f32) {
        let key = (text.to_string(), (size * 100.0) as u32, weight, zero);
        if wrap.is_none() {
            if let Some(&m) = self.widths.borrow().get(&key) {
                return m;
            }
        }
        let shown = shown(text, zero, false);
        let line_h = (size * 1.28).max(1.0);
        let mut fs = self.font_system.borrow_mut();
        let fam = self.family.borrow();
        let mut buf = Buffer::new(&mut fs, Metrics::new(size.max(1.0), line_h));
        buf.set_wrap(&mut fs, if wrap.is_some() { Wrap::WordOrGlyph } else { Wrap::None });
        buf.set_size(&mut fs, wrap, None);
        buf.set_text(&mut fs, &shown, Self::attrs(&fam, weight), Shaping::Advanced);
        buf.shape_until_scroll(&mut fs, false);

        let mut max_w = 0.0f32;
        let mut runs = 0usize;
        for run in buf.layout_runs() {
            max_w = max_w.max(run.line_w);
            runs += 1;
        }
        let out = (max_w, (runs.max(1) as f32) * line_h);
        if wrap.is_none() {
            let mut w = self.widths.borrow_mut();
            if w.len() > 2000 {
                w.clear();
            }
            w.insert(key, out);
        }
        out
    }

    pub fn baseline(&self, text: &str, size: f32, weight: u16) -> f32 {
        let line_h = (size * 1.28).max(1.0);
        let mut fs = self.font_system.borrow_mut();
        let fam = self.family.borrow();
        let mut buf = Buffer::new(&mut fs, Metrics::new(size.max(1.0), line_h));
        buf.set_wrap(&mut fs, Wrap::None);
        buf.set_text(&mut fs, text, Self::attrs(&fam, weight), Shaping::Advanced);
        buf.shape_until_scroll(&mut fs, false);
        buf.layout_runs().next().map_or(0.0, |r| r.line_y - line_h * 0.5)
    }

    fn line_runs(&self, text: &str, size: f32, weight: u16, rtl: bool) -> (Buffer, f32) {
        let line_h = (size * 1.28).max(1.0);
        let mut fs = self.font_system.borrow_mut();
        let fam = self.family.borrow();
        let mut buf = Buffer::new(&mut fs, Metrics::new(size.max(1.0), line_h));
        buf.set_wrap(&mut fs, Wrap::None);
        let _ = rtl;
        buf.set_text(&mut fs, text, Self::attrs(&fam, weight), Shaping::Advanced);
        buf.shape_until_scroll(&mut fs, false);
        let w = buf.layout_runs().map(|r| r.line_w).fold(0.0f32, f32::max);
        (buf, w)
    }

    pub fn typed(&self, text: &str, size: f32, weight: u16, rtl: bool) -> f32 {
        self.line_runs(text, size, weight, rtl).1
    }

    pub fn caret_at(&self, text: &str, size: f32, weight: u16, at: usize, rtl: bool) -> f32 {
        let chars = text.chars().count();
        let (buf, w) = self.line_runs(text, size, weight, rtl);
        if at == 0 || at >= chars {
            return if (at == 0) == rtl { w } else { 0.0 };
        }
        let byte_prev = text.char_indices().nth(at - 1).map_or(0, |(i, _)| i);
        let byte_at = text.char_indices().nth(at).map_or(text.len(), |(i, _)| i);
        for run in buf.layout_runs() {
            for g in run.glyphs {
                if g.start <= byte_prev && byte_prev < g.end {
                    let k = text.get(g.start..g.end).map_or(1, |s| s.chars().count().max(1));
                    let idx = text.get(g.start..byte_prev).map_or(0, |s| s.chars().count());
                    let frac = (idx + 1) as f32 / k as f32;
                    return if g.level.is_rtl() { g.x + g.w * (1.0 - frac) } else { g.x + g.w * frac };
                }
                if g.start < byte_at && byte_at <= g.end {
                    let k = text.get(g.start..g.end).map_or(1, |s| s.chars().count().max(1));
                    let idx = text.get(g.start..byte_at).map_or(0, |s| s.chars().count());
                    let frac = idx as f32 / k as f32;
                    return if g.level.is_rtl() { g.x + g.w * (1.0 - frac) } else { g.x + g.w * frac };
                }
            }
        }
        w
    }

    pub fn pieces(&self, text: &str, size: f32, weight: u16, (from, to): (usize, usize), rtl: bool) -> Vec<(f32, f32)> {
        let byte_of = |n: usize| text.char_indices().nth(n).map_or(text.len(), |(i, _)| i);
        let (at, end) = (byte_of(from), byte_of(to));
        if at >= end {
            return vec![];
        }
        let (buf, _) = self.line_runs(text, size, weight, rtl);
        let mut all: Vec<(f32, f32)> = vec![];
        for run in buf.layout_runs() {
            for g in run.glyphs {
                if g.end <= at || g.start >= end {
                    continue;
                }
                let (mut left, mut right) = (g.x, g.x + g.w);
                all.retain(|p| {
                    let touch = p.0 <= right + 0.5 && left <= p.1 + 0.5;
                    if touch {
                        (left, right) = (left.min(p.0), right.max(p.1));
                    }
                    !touch
                });
                all.push((left, right));
            }
        }
        all
    }

    pub fn char_at(&self, text: &str, size: f32, weight: u16, x: f32, rtl: bool) -> usize {
        if text.is_empty() {
            return 0;
        }
        let chars = text.chars().count();
        let (buf, w) = self.line_runs(text, size, weight, rtl);
        if rtl && (x <= 0.0 || x >= w) {
            return if x <= 0.0 { chars } else { 0 };
        }
        if !rtl && (x <= 0.0 || x >= w) {
            return if x <= 0.0 { 0 } else { chars };
        }
        let mut best: Option<(f32, usize)> = None;
        for run in buf.layout_runs() {
            for g in run.glyphs {
                let left = g.x;
                let right = g.x + g.w;
                let dist = if x < left {
                    left - x
                } else if x > right {
                    x - right
                } else {
                    0.0
                };
                let base = text.get(..g.start).map_or(0, |s| s.chars().count());
                let k = text.get(g.start..g.end).map_or(1, |s| s.chars().count().max(1));
                let t = if g.w > 0.0 {
                    if g.level.is_rtl() {
                        (right - x) / g.w
                    } else {
                        (x - left) / g.w
                    }
                } else {
                    0.0
                }
                .clamp(0.0, 1.0);
                let pos = (base + (t * k as f32).round() as usize).min(chars);
                if best.is_none_or(|(bd, _)| dist < bd) {
                    best = Some((dist, pos));
                }
            }
        }
        best.map_or(0, |(_, pos)| pos)
    }
}

pub struct Bitmap {
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
    rgba: RefCell<Option<Pixmap>>,
}

impl Bitmap {
    pub fn new(w: u32, h: u32, bgra: Vec<u8>) -> Rc<Bitmap> {
        assert_eq!(bgra.len(), (w * h * 4) as usize);
        Rc::new(Bitmap { w, h, bgra, rgba: RefCell::new(None) })
    }

    fn ensure_pixmap(&self) -> bool {
        if self.w == 0 || self.h == 0 {
            return false;
        }
        let mut slot = self.rgba.borrow_mut();
        if slot.is_none() {
            let Some(mut pm) = Pixmap::new(self.w, self.h) else { return false };
            bgra_to_rgba(&self.bgra, pm.data_mut());
            *slot = Some(pm);
        }
        slot.is_some()
    }
}

pub struct Painter<'a> {
    pm: RefCell<PixmapMut<'a>>,
    gfx: &'a Gfx,
    base: Transform,
    pub scale: f32,
    pub size: (f32, f32),
    seen: Rect,
    clips: Vec<(Rect, Option<Mask>)>,
    cur_mask: Option<Mask>,
    mirrored: bool,
    verbatim: Cell<bool>,
}

impl<'a> Painter<'a> {
    pub(crate) fn new(pm: PixmapMut<'a>, gfx: &'a Gfx, base: Transform, scale: f32, size: (f32, f32)) -> Self {
        Self { pm: RefCell::new(pm), gfx, base, scale, size, seen: rect(0.0, 0.0, size.0, size.1), clips: Vec::new(), cur_mask: None, mirrored: false, verbatim: Cell::new(false) }
    }

    pub fn mirror(&mut self, on: bool) {
        self.mirrored = on;
    }

    pub fn mirrored(&self) -> bool {
        self.mirrored
    }

    pub fn verbatim(&self, draw: impl FnOnce()) {
        let before = self.verbatim.replace(true);
        draw();
        self.verbatim.set(before);
    }

    fn zero(&self) -> char {
        if self.verbatim.get() {
            '0'
        } else {
            self.gfx.shared.zero.get()
        }
    }

    fn at(&self, a: Rect) -> Rect {
        if self.mirrored {
            a.mirror(self.size.0)
        } else {
            a
        }
    }

    fn at_x(&self, x: f32) -> f32 {
        if self.mirrored {
            self.size.0 - x
        } else {
            x
        }
    }

    pub fn shared(&self) -> &'a Shared {
        &self.gfx.shared
    }

    pub fn area(&self) -> Rect {
        rect(0.0, 0.0, self.size.0, self.size.1)
    }

    pub fn sees(&self, a: Rect) -> bool {
        let a = self.at(a);
        a.x < self.seen.right() && a.right() > self.seen.x && a.y < self.seen.bottom() && a.bottom() > self.seen.y
    }

    fn paint_solid(&self, col: Color) -> Paint<'static> {
        let mut p = Paint { anti_alias: true, ..Default::default() };
        p.set_color(skia_color(col, 1.0));
        p
    }

    pub fn fill(&self, a: Rect, radius: f32, col: Color) {
        if col.a <= 0.0 || a.w <= 0.0 || a.h <= 0.0 || !self.sees(a) {
            return;
        }
        let a = self.at(a);
        if let Some(path) = rounded_rect_path(a.x, a.y, a.w, a.h, radius) {
            let p = self.paint_solid(col);
            self.pm.borrow_mut().fill_path(&path, &p, FillRule::Winding, self.base, self.cur_mask.as_ref());
        }
    }

    pub fn fill_gradient(&self, a: Rect, radius: f32, stops: &[(f32, Color)], horizontal: bool) {
        if a.w <= 0.0 || a.h <= 0.0 || stops.is_empty() || !self.sees(a) {
            return;
        }
        let start = Point::from_xy(self.at_x(a.x), a.y);
        let end = if horizontal { Point::from_xy(self.at_x(a.right()), a.y) } else { Point::from_xy(start.x, a.bottom()) };
        let a = self.at(a);
        let Some(path) = rounded_rect_path(a.x, a.y, a.w, a.h, radius) else { return };
        let gstops: Vec<_> = stops.iter().map(|&(pos, col)| GradientStop::new(pos, skia_color(col, 1.0))).collect();
        if let Some(sh) = LinearGradient::new(start, end, gstops, SpreadMode::Pad, Transform::identity()) {
            let p = Paint { anti_alias: true, shader: sh, ..Default::default() };
            self.pm.borrow_mut().fill_path(&path, &p, FillRule::Winding, self.base, self.cur_mask.as_ref());
        }
    }

    pub fn stroke(&self, a: Rect, radius: f32, width: f32, col: Color) {
        if col.a <= 0.0 || width <= 0.0 || !self.sees(a) {
            return;
        }
        let a = self.at(a).inset(width / 2.0, width / 2.0);
        let q = (radius - width / 2.0).max(0.0);
        if let Some(path) = rounded_rect_path(a.x, a.y, a.w, a.h, q) {
            let p = self.paint_solid(col);
            let s = Stroke { width, ..Default::default() };
            self.pm.borrow_mut().stroke_path(&path, &p, &s, self.base, self.cur_mask.as_ref());
        }
    }

    pub fn circle(&self, x: f32, y: f32, radius: f32, col: Color) {
        if col.a <= 0.0 || radius <= 0.0 {
            return;
        }
        if let Some(path) = PathBuilder::from_circle(self.at_x(x), y, radius) {
            let p = self.paint_solid(col);
            self.pm.borrow_mut().fill_path(&path, &p, FillRule::Winding, self.base, self.cur_mask.as_ref());
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn arc(&self, x: f32, y: f32, radius: f32, width: f32, from: f32, to: f32, col: Color) {
        let len = (to - from).clamp(0.0, 1.0);
        if len <= 0.002 || col.a <= 0.0 || radius <= 0.0 {
            return;
        }
        let x = self.at_x(x);
        let stroke = Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
        let p = self.paint_solid(col);
        if len >= 0.999 {
            if let Some(path) = PathBuilder::from_circle(x, y, radius) {
                self.pm.borrow_mut().stroke_path(&path, &p, &stroke, self.base, self.cur_mask.as_ref());
            }
            return;
        }
        let steps = ((len * 48.0).ceil() as usize).max(8);
        let mut pb = PathBuilder::new();
        for i in 0..=steps {
            let t = from + len * (i as f32 / steps as f32);
            let (s, c) = (t * std::f32::consts::TAU).sin_cos();
            let (px, py) = (x + radius * s, y - radius * c);
            if i == 0 {
                pb.move_to(px, py);
            } else {
                pb.line_to(px, py);
            }
        }
        if let Some(path) = pb.finish() {
            self.pm.borrow_mut().stroke_path(&path, &p, &stroke, self.base, self.cur_mask.as_ref());
        }
    }

    pub fn contours(&self, all: &[Vec<(f32, f32)>], a: Rect, col: Color) {
        if col.a <= 0.0 {
            return;
        }
        let a = self.at(a);
        let mut pb = PathBuilder::new();
        for o in all {
            let Some((&first, rest)) = o.split_first() else { continue };
            pb.move_to(a.x + first.0, a.y + first.1);
            for &pt in rest {
                pb.line_to(a.x + pt.0, a.y + pt.1);
            }
            pb.close();
        }
        if let Some(path) = pb.finish() {
            let p = self.paint_solid(col);
            self.pm.borrow_mut().fill_path(&path, &p, FillRule::EvenOdd, self.base, self.cur_mask.as_ref());
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn ring(&self, x: f32, y: f32, radius: f32, width: f32, value: f32, col: Color, track: Color) {
        self.arc(x, y, radius, width, 0.0, 1.0, track);
        self.arc(x, y, radius, width, 0.0, value.clamp(0.0, 1.0), col);
    }

    pub fn chart(&self, a: Rect, values: &[f32], width: f32, col: Color, fill: bool) {
        if values.len() < 2 || a.w <= 0.0 || a.h <= 0.0 {
            return;
        }
        let step = a.w / (values.len() - 1) as f32;
        let pt = |i: usize| (self.at_x(a.x + i as f32 * step), a.bottom() - values[i].clamp(0.0, 1.0) * a.h);
        let add_curves = |pb: &mut PathBuilder| {
            for i in 1..values.len() {
                let (p0, p1) = (pt(i - 1), pt(i));
                let mx = (p0.0 + p1.0) / 2.0;
                pb.cubic_to(mx, p0.1, mx, p1.1, p1.0, p1.1);
            }
        };
        if fill {
            let mut pb = PathBuilder::new();
            pb.move_to(pt(0).0, a.bottom());
            pb.line_to(pt(0).0, pt(0).1);
            add_curves(&mut pb);
            pb.line_to(pt(values.len() - 1).0, a.bottom());
            pb.close();
            if let Some(path) = pb.finish() {
                let gstops = vec![GradientStop::new(0.0, skia_color(col.alpha(col.a * 0.35), 1.0)), GradientStop::new(1.0, skia_color(col.alpha(0.0), 1.0))];
                if let Some(sh) = LinearGradient::new(Point::from_xy(a.x, a.y), Point::from_xy(a.x, a.bottom()), gstops, SpreadMode::Pad, Transform::identity()) {
                    let p = Paint { anti_alias: true, shader: sh, ..Default::default() };
                    self.pm.borrow_mut().fill_path(&path, &p, FillRule::Winding, self.base, self.cur_mask.as_ref());
                }
            }
        }
        let mut pb = PathBuilder::new();
        pb.move_to(pt(0).0, pt(0).1);
        add_curves(&mut pb);
        if let Some(path) = pb.finish() {
            let p = self.paint_solid(col);
            let s = Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
            self.pm.borrow_mut().stroke_path(&path, &p, &s, self.base, self.cur_mask.as_ref());
        }
    }

    pub fn text(&self, s: &str, a: Rect, t: TextStyle) {
        if let Some(cut) = self.gfx.shared.cut.borrow_mut().as_mut() {
            let (w, h) = self.gfx.shared.measured(s, t.size, t.weight, t.wrap.then_some(a.w), self.zero());
            if a.w > 0.0 && if t.wrap { h > a.h + 0.5 } else { w > a.w + 0.05 } {
                cut.insert(s.to_string());
            }
        }
        if s.is_empty() || a.w <= 0.0 || a.h <= 0.0 || !self.sees(a) || t.color.a <= 0.0 {
            return;
        }

        let rtl = self.mirrored && reads_rtl(s);
        let align = match t.align {
            Align::Left if self.mirrored => Align::Right,
            Align::Right if self.mirrored => Align::Left,
            other => other,
        };
        let shown_text = shown(s, self.zero(), rtl);
        let mut text_to_draw: Cow<'_, str> = shown_text;
        if !t.wrap && self.gfx.shared.measure(&text_to_draw, t.size, t.weight, None).0 > a.w + 0.5 {
            let mut chars: Vec<char> = text_to_draw.chars().collect();
            while !chars.is_empty() {
                chars.pop();
                let cand: String = chars.iter().collect::<String>() + "…";
                if self.gfx.shared.measure(&cand, t.size, t.weight, None).0 <= a.w + 0.5 {
                    text_to_draw = Cow::Owned(cand);
                    break;
                }
            }
            if chars.is_empty() {
                text_to_draw = Cow::Borrowed("…");
            }
        }
        let a = self.at(a);
        self.draw_text(&text_to_draw, a, t.size, t.weight, align, t.color, t.wrap);
    }

    pub fn typed(&self, s: &str, a: Rect, size: f32, weight: u16, col: Color, rtl: bool) {
        if s.is_empty() || a.w <= 0.0 || a.h <= 0.0 || col.a <= 0.0 {
            return;
        }
        let w = self.gfx.shared.typed(s, size, weight, rtl).max(a.w);
        let at = self.at(rect(a.x, a.y, w, a.h));
        let align = if rtl { Align::Right } else { Align::Left };
        self.draw_text(s, at, size, weight, align, col, false);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text(&self, text_to_draw: &str, a: Rect, size: f32, weight: u16, align: Align, color: Color, wrap: bool) {
        let k = self.base.sx.max(0.1);
        let phys_size = (size * k).max(1.0);
        let phys_lh = (phys_size * 1.28).max(1.0);

        let mut fs = self.gfx.shared.font_system.borrow_mut();
        let mut swash = self.gfx.shared.swash.borrow_mut();
        let fam = self.gfx.shared.family.borrow();

        let mut buf = Buffer::new(&mut fs, Metrics::new(phys_size, phys_lh));
        buf.set_wrap(&mut fs, if wrap { Wrap::WordOrGlyph } else { Wrap::None });
        buf.set_size(&mut fs, if wrap { Some(a.w * k) } else { None }, if wrap { Some(a.h * k) } else { None });
        buf.set_text(&mut fs, text_to_draw, Shared::attrs(&fam, weight), Shaping::Advanced);
        for line in buf.lines.iter_mut() {
            line.set_align(Some(cosmic_text::Align::Left));
        }
        buf.shape_until_scroll(&mut fs, false);

        let mut box_pt = Point::from_xy(a.x, a.y);
        self.base.map_point(&mut box_pt);
        let mut end_pt = Point::from_xy(a.right(), a.bottom());
        self.base.map_point(&mut end_pt);

        let (min_x, max_x) = (box_pt.x.floor() as i32, end_pt.x.ceil() as i32);
        let (min_y, max_y) = (box_pt.y.floor() as i32, end_pt.y.ceil() as i32);

        let run_count = buf.layout_runs().count().max(1);
        let block_h = run_count as f32 * phys_lh;
        let y_origin = if wrap { box_pt.y } else { box_pt.y + ((a.h * k) - block_h) * 0.5 };

        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let col = CosmicColor::rgba(q(color.r), q(color.g), q(color.b), q(color.a));

        let mut pm = self.pm.borrow_mut();
        let pm_w = pm.width() as i32;
        let pm_h = pm.height() as i32;
        let pm_data = pm.data_mut();
        let mask_data = self.cur_mask.as_ref().map(|m| m.data());

        for run in buf.layout_runs() {
            let align_dx = match align {
                Align::Left => 0.0,
                Align::Center => ((a.w * k) - run.line_w) * 0.5,
                Align::Right => (a.w * k) - run.line_w,
            };
            let run_x = box_pt.x + align_dx;
            let run_y = y_origin + run.line_y;

            for glyph in run.glyphs.iter() {
                let phys = glyph.physical((run_x, run_y), 1.0);
                let Some(img) = swash.get_image(&mut fs, phys.cache_key) else { continue };
                let gw = img.placement.width as i32;
                let gh = img.placement.height as i32;
                if gw <= 0 || gh <= 0 {
                    continue;
                }
                let gx0 = phys.x + img.placement.left;
                let gy0 = phys.y - img.placement.top;

                for yy in 0..gh {
                    let dy = gy0 + yy;
                    if dy < 0 || dy >= pm_h || dy < min_y || dy >= max_y {
                        continue;
                    }
                    for xx in 0..gw {
                        let dx = gx0 + xx;
                        if dx < 0 || dx >= pm_w || dx < min_x || dx >= max_x {
                            continue;
                        }
                        let clip_a = mask_data.map_or(255u16, |m| m[(dy as usize) * (pm_w as usize) + (dx as usize)] as u16);
                        if clip_a == 0 {
                            continue;
                        }
                        let idx_src = (yy as usize) * (gw as usize) + (xx as usize);
                        let (sr, sg, sb, sa) = match img.content {
                            SwashContent::Mask => {
                                let ga = img.data[idx_src] as u16;
                                let eff = (col.a() as u16 * ga + 127) / 255;
                                let eff = (eff * clip_a + 127) / 255;
                                if eff == 0 {
                                    continue;
                                }
                                let pmc = |c: u8| ((c as u16 * eff + 127) / 255) as u8;
                                (pmc(col.r()), pmc(col.g()), pmc(col.b()), eff as u8)
                            }
                            SwashContent::Color => {
                                let p = idx_src * 4;
                                let eff = (img.data[p + 3] as u16 * clip_a + 127) / 255;
                                if eff == 0 {
                                    continue;
                                }
                                let pmc = |c: u8| ((c as u16 * eff + 127) / 255) as u8;
                                (pmc(img.data[p]), pmc(img.data[p + 1]), pmc(img.data[p + 2]), eff as u8)
                            }
                            SwashContent::SubpixelMask => {
                                let p = idx_src * 3;
                                let ga = ((img.data[p] as u16 + img.data[p + 1] as u16 + img.data[p + 2] as u16) / 3).min(255);
                                let eff = ((col.a() as u16 * ga + 127) / 255 * clip_a + 127) / 255;
                                if eff == 0 {
                                    continue;
                                }
                                let pmc = |c: u8| ((c as u16 * eff + 127) / 255) as u8;
                                (pmc(col.r()), pmc(col.g()), pmc(col.b()), eff as u8)
                            }
                        };
                        let dst_i = ((dy as usize) * (pm_w as usize) + (dx as usize)) * 4;
                        let inv_a = 255u16 - sa as u16;
                        pm_data[dst_i] = sr.saturating_add(((pm_data[dst_i] as u16 * inv_a + 127) / 255) as u8);
                        pm_data[dst_i + 1] = sg.saturating_add(((pm_data[dst_i + 1] as u16 * inv_a + 127) / 255) as u8);
                        pm_data[dst_i + 2] = sb.saturating_add(((pm_data[dst_i + 2] as u16 * inv_a + 127) / 255) as u8);
                        pm_data[dst_i + 3] = sa.saturating_add(((pm_data[dst_i + 3] as u16 * inv_a + 127) / 255) as u8);
                    }
                }
            }
        }
    }

    pub fn measure(&self, s: &str, size: f32, weight: u16) -> f32 {
        self.gfx.shared.measured(s, size, weight, None, self.zero()).0
    }

    pub fn height(&self, s: &str, size: f32, weight: u16, w: f32) -> f32 {
        self.gfx.shared.measured(s, size, weight, Some(w), self.zero()).1
    }

    pub fn icon(&self, glyph: char, a: Rect, size: f32, col: Color) {
        if !self.sees(a) || col.a <= 0.0 {
            return;
        }
        let a = self.at(a);
        let glyph = if self.mirrored { turned(glyph) } else { glyph };
        let mut pm = self.pm.borrow_mut();
        icons_vec::draw_icon(&mut pm, self.base, self.cur_mask.as_ref(), glyph, a, size, col);
    }

    pub fn image(&self, b: &Bitmap, a: Rect, radius: f32, opacity: f32) {
        if !self.sees(a) || opacity <= 0.0 || a.w <= 0.0 || a.h <= 0.0 || !b.ensure_pixmap() {
            return;
        }
        let slot = b.rgba.borrow();
        let Some(img) = slot.as_ref() else { return };
        let a = self.at(a);
        let Some(path) = rounded_rect_path(a.x, a.y, a.w, a.h, radius) else { return };
        let k = (a.w / b.w as f32).max(a.h / b.h as f32);
        let (dw, dh) = (b.w as f32 * k, b.h as f32 * k);
        let ox = a.cx() - dw * 0.5;
        let oy = a.cy() - dh * 0.5;
        let pat_xf = Transform::from_translate(ox, oy).pre_scale(k, k);
        let paint = Paint { anti_alias: true, shader: Pattern::new(img.as_ref(), SpreadMode::Pad, FilterQuality::Bilinear, opacity.clamp(0.0, 1.0), pat_xf), ..Default::default() };
        self.pm.borrow_mut().fill_path(&path, &paint, FillRule::Winding, self.base, self.cur_mask.as_ref());
    }

    pub fn image_fit(&self, b: &Bitmap, a: Rect, opacity: f32) {
        if !self.sees(a) || opacity <= 0.0 || a.w <= 0.0 || a.h <= 0.0 || !b.ensure_pixmap() {
            return;
        }
        let slot = b.rgba.borrow();
        let Some(img) = slot.as_ref() else { return };
        let a = self.at(a);
        let k = (a.w / b.w as f32).min(a.h / b.h as f32);
        let fitted = a.center(b.w as f32 * k, b.h as f32 * k);
        let pp = PixmapPaint { opacity: opacity.clamp(0.0, 1.0), quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
        let xf = self.base.pre_translate(fitted.x, fitted.y).pre_scale(k, k);
        self.pm.borrow_mut().draw_pixmap(0, 0, img.as_ref(), &pp, xf, self.cur_mask.as_ref());
    }

    pub fn inner(&mut self, r: Rect, draw: impl FnOnce(&mut Painter)) {
        let r = self.at(r);
        let next_base = self.base.pre_translate(r.x, r.y);
        let mut parent_pm = self.pm.borrow_mut();
        let (pw, ph) = (parent_pm.width(), parent_pm.height());
        let pm = PixmapMut::from_bytes(parent_pm.data_mut(), pw, ph).unwrap();
        let mut child = Painter {
            pm: RefCell::new(pm),
            gfx: self.gfx,
            base: next_base,
            scale: self.scale,
            size: (r.w, r.h),
            seen: self.seen.offset(-r.x, -r.y),
            clips: Vec::new(),
            cur_mask: self.cur_mask.clone(),
            mirrored: self.mirrored,
            verbatim: Cell::new(self.verbatim.get()),
        };
        draw(&mut child);
    }

    pub fn clip(&mut self, a: Rect) {
        let a = self.at(a);
        let prev_seen = self.seen;
        let prev_mask = self.cur_mask.clone();
        self.clips.push((prev_seen, prev_mask.clone()));

        let (x, y) = (prev_seen.x.max(a.x), prev_seen.y.max(a.y));
        self.seen = rect(x, y, (prev_seen.right().min(a.right()) - x).max(0.0), (prev_seen.bottom().min(a.bottom()) - y).max(0.0));

        let (pw, ph) = {
            let pm = self.pm.borrow();
            (pm.width(), pm.height())
        };
        if let (Some(mut m), Some(r)) = (Mask::new(pw, ph), tiny_skia::Rect::from_xywh(a.x, a.y, a.w.max(0.0), a.h.max(0.0))) {
            let p = PathBuilder::from_rect(r);
            m.fill_path(&p, FillRule::Winding, true, self.base);
            if let Some(outer) = prev_mask {
                for (dst, &src) in m.data_mut().iter_mut().zip(outer.data()) {
                    *dst = ((*dst as u16 * src as u16 + 127) / 255) as u8;
                }
            }
            self.cur_mask = Some(m);
        }
    }

    pub fn unclip(&mut self) {
        if let Some((seen, mask)) = self.clips.pop() {
            self.seen = seen;
            self.cur_mask = mask;
        }
    }
}

impl Drop for Painter<'_> {
    fn drop(&mut self) {
        self.clips.clear();
        self.cur_mask = None;
    }
}

#[cfg(test)]
mod tests {
    use super::super::glass::{Backdrop, Glass, GlassStyle, Shape};
    use super::super::visual::{rgba_to_bgra, DesktopWindowTarget};
    use super::*;
    use smooth_motion::{Motion, Speed, Style};
    use smooth_shapes::color::{rgb, Palette};
    use std::time::{Duration, Instant};

    #[test]
    fn channel_swizzle_round_trips() {
        let rgba = [10u8, 20, 30, 255, 255, 0, 128, 200];
        let mut bgra = [0u8; 8];
        let mut back = [0u8; 8];
        rgba_to_bgra(&rgba, &mut bgra);
        assert_eq!(bgra, [30, 20, 10, 255, 128, 0, 255, 200]);
        bgra_to_rgba(&bgra, &mut back);
        assert_eq!(back, rgba);
    }

    #[test]
    fn every_vector_icon_renders_pixels() {
        let glyphs = [
            '\u{E713}', '\u{E721}', '\u{E72C}', '\u{EB5E}', '\u{E872}', '\u{E873}', '\u{E874}', '\u{E701}', '\u{E839}', '\u{F384}', '\u{E702}', '\u{E992}', '\u{E993}', '\u{E994}', '\u{E995}',
            '\u{E74F}', '\u{E7E8}', '\u{E72E}', '\u{E708}', '\u{E917}', '\u{E777}', '\u{F3B1}', '\u{F5B0}', '\u{F8AE}', '\u{F8AD}', '\u{F8AC}', '\u{EA8F}', '\u{E787}', '\u{E710}', '\u{E896}',
            '\u{E74D}', '\u{E718}', '\u{E77A}', '\u{E711}', '\u{E73E}', '\u{E76C}', '\u{E76B}', '\u{E70D}', '\u{E70E}', '\u{E72B}', '\u{E72A}', '\u{E8B7}', '\u{E8A5}', '\u{E774}', '\u{E8EF}',
            '\u{E8C8}', '\u{E77F}', '\u{E722}', '\u{E720}', '\u{EC54}', '\u{E706}', '\u{F08C}', '\u{E916}', '\u{E823}', '\u{E950}', '\u{EEA0}', '\u{EDA2}', '\u{E88E}', '\u{E968}', '\u{E88A}',
            '\u{E705}', '\u{E709}', '\u{E793}', '\u{E9E9}', '\u{E7F6}', '\u{E7F5}', '\u{E765}', '\u{E962}', '\u{E7FC}', '\u{E8EA}', '\u{E77B}', '\u{E771}', '\u{E71D}', '\u{E7C4}', '\u{E90E}',
            '\u{F246}', '\u{E946}', '\u{E71B}', '\u{EA18}', '\u{E8B9}', '\u{E8D2}', '\u{E712}', '\u{EC0A}', '\u{EC4A}', '\u{E943}', '\u{E80F}', '\u{E7B3}', '\u{ED1A}', '\u{E8A7}', '\u{F272}',
            '\u{E9D5}', '\u{F0E3}', '\u{E945}', '\u{E7F4}', '\u{E707}', '\u{EC15}', '\u{EF3C}', '\u{E776}', '\u{E70F}', '\u{ED14}', '\u{E8D7}', '\u{E71A}', '\u{E850}', '\u{E863}', '\u{E83F}',
            '\u{E85A}', '\u{EA93}',
        ];
        let gfx = Gfx::new().unwrap();
        for g in glyphs {
            let bgra = gfx.offscreen(48, 48, 1.0, |p| p.icon(g, rect(0.0, 0.0, 48.0, 48.0), 24.0, Color::WHITE)).unwrap();
            let lit = bgra.as_chunks::<4>().0.iter().filter(|px| px[3] > 20).count();
            assert!(lit > 10, "glyph U+{:04X} rendered too few pixels: {lit}", g as u32);
        }
    }

    #[test]
    fn centered_rtl_text_stays_centered_inside_box() {
        let gfx = Gfx::new().unwrap();
        let pm = gfx
            .offscreen(240, 60, 1.0, |p| {
                p.mirror(true);
                p.text("المحفوظات", rect(20.0, 10.0, 200.0, 40.0), TextStyle { size: 13.0, weight: 600, align: Align::Center, color: Color::WHITE, wrap: false });
            })
            .unwrap();
        let mut min_x = u32::MAX;
        let mut max_x = 0u32;
        for y in 0..60u32 {
            for x in 0..240u32 {
                let idx = ((y * 240 + x) * 4) as usize;
                if pm[idx + 3] > 0 {
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                }
            }
        }
        assert!(min_x >= 20 && max_x <= 220, "glyphs leaked outside box: {min_x}..{max_x}");
        let left_margin = min_x - 20;
        let right_margin = 220 - max_x;
        assert!(left_margin.abs_diff(right_margin) <= 20, "expected centered RTL text, got margins {left_margin} vs {right_margin} ({min_x}..{max_x})");
    }

    #[test]
    fn spring_glass_animation_and_preview_png() {
        let gfx = Gfx::new().unwrap();
        let target = DesktopWindowTarget::new();
        let root = gfx.compositor.CreateContainerVisual().unwrap();
        target.SetRoot(&root).unwrap();

        let pal = Palette::new(true, rgb(0x60A5FA), 1.0);
        let style = GlassStyle::new(&gfx, Backdrop::Solid, 1.0, (1.0, 1.0), (0.0, 1.0)).unwrap();

        let glass = Glass::new(&gfx, (520.0, 200.0)).unwrap();
        glass.style(&style, &pal).unwrap();
        glass.show().unwrap();
        glass.move_to(Shape { rect: rect(30.0, 30.0, 460.0, 140.0), radius: 22.0 }, None).unwrap();

        let layer = gfx.layer().unwrap();
        layer
            .paint(460.0, 140.0, 1.0, |p| {
                p.fill(rect(16.0, 16.0, 428.0, 40.0), 12.0, pal.card);
                p.icon('\u{E721}', rect(24.0, 22.0, 28.0, 28.0), 18.0, pal.accent);
                p.text("Smooth for Linux", rect(60.0, 18.0, 260.0, 36.0), TextStyle { size: 17.0, weight: 600, align: Align::Left, color: pal.text, wrap: false });
                p.ring(416.0, 36.0, 12.0, 3.0, 0.72, pal.accent, pal.track);
                p.chart(rect(20.0, 74.0, 220.0, 46.0), &[0.2, 0.5, 0.35, 0.8, 0.65, 0.9], 2.5, pal.accent, true);
                p.fill_gradient(rect(260.0, 80.0, 176.0, 36.0), 10.0, &[(0.0, pal.accent), (1.0, rgb(0xA855F7))], true);
                p.text("Wayland + X11", rect(260.0, 80.0, 176.0, 36.0), TextStyle { size: 13.0, weight: 600, align: Align::Center, color: Color::WHITE, wrap: false });
            })
            .unwrap();
        layer.visual.SetOffset(super::super::visual::Vector3 { X: 30.0, Y: 30.0, Z: 0.0 }).unwrap();
        glass.content.Children().unwrap().InsertAtTop(&layer.visual).unwrap();
        root.Children().unwrap().InsertAtTop(&glass.root).unwrap();

        let motion = Motion { style: Style::Springy, speed: Speed::Normal, reduced: false };
        glass.move_to(Shape { rect: rect(30.0, 24.0, 460.0, 152.0), radius: 24.0 }, motion.panel()).unwrap();

        let mut pm = Pixmap::new(520, 200).unwrap();
        let active = target.render(Instant::now() + Duration::from_millis(20), &mut pm);
        assert!(active, "spring should still be running at 20ms");
        let done = target.render(Instant::now() + Duration::from_secs(3), &mut pm);
        assert!(!done, "spring should be settled after 3s");

        // Write a real RGBA PNG file for visual inspection in Step 7 (and verify valid PNG header).
        let out_dir = std::env::var_os("SMOOTH_PREVIEW_DIR").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"));
        let _ = std::fs::create_dir_all(&out_dir);
        let png_path = out_dir.join("linux_render_preview.png");
        pm.save_png(&png_path).unwrap();
        let bytes = std::fs::read(&png_path).unwrap();
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    }

    #[test]
    fn painter_image_clips_to_rounded_rect_and_outer_clip() {
        let gfx = Gfx::new().unwrap();
        let bmp = Bitmap::new(8, 8, [0u8, 0, 255, 255].repeat(64));
        let bgra = gfx
            .offscreen(64, 64, 1.0, |p| {
                p.clip(rect(0.0, 0.0, 25.0, 64.0));
                p.image(&bmp, rect(10.0, 10.0, 30.0, 30.0), 8.0, 1.0);
                p.unclip();
            })
            .unwrap();
        let px = |x: usize, y: usize| -> [u8; 4] {
            let i = (y * 64 + x) * 4;
            [bgra[i], bgra[i + 1], bgra[i + 2], bgra[i + 3]]
        };
        assert_eq!(px(20, 25), [0, 0, 255, 255]);
        assert_eq!(px(30, 25)[3], 0);
        assert_eq!(px(10, 10)[3], 0);
    }
}
