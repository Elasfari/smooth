//! Pure-Rust 2D painter (`tiny-skia`) and text engine (`cosmic-text`).
use super::icons_vec;
use super::visual::{bgra_to_rgba, rounded_rect_path, skia_color};
use super::Gfx;
use cosmic_text::{Attrs, Buffer, Color as CosmicColor, Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent, Weight, Wrap};
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use tiny_skia::{FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Mask, Paint, PathBuilder, Pixmap, PixmapMut, PixmapPaint, Point, SpreadMode, Stroke, Transform};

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

type Widths = HashMap<(String, u32, u16), (f32, f32)>;

pub struct Shared {
    font_system: RefCell<FontSystem>,
    swash: RefCell<SwashCache>,
    family: RefCell<Option<String>>,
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
        Ok(Self { font_system: RefCell::new(fs), swash: RefCell::new(SwashCache::new()), family: RefCell::new(family), widths: RefCell::new(HashMap::new()), cut: RefCell::new(None) })
    }

    pub fn set_family(&self, name: &str) {
        let next = if name.is_empty() || !self.has_family(name) { Self::default_family(&self.font_system.borrow()) } else { Some(name.to_string()) };
        *self.family.borrow_mut() = next;
        self.widths.borrow_mut().clear();
    }

    pub fn cut(&self) -> Vec<String> {
        self.cut.replace(Some(BTreeSet::new())).into_iter().flatten().collect()
    }

    pub fn set_locale(&self, _tag: &str) {}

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
        let key = (text.to_string(), (size * 100.0) as u32, weight);
        if wrap.is_none() {
            if let Some(&m) = self.widths.borrow().get(&key) {
                return m;
            }
        }
        let line_h = (size * 1.28).max(1.0);
        let mut fs = self.font_system.borrow_mut();
        let fam = self.family.borrow();
        let mut buf = Buffer::new(&mut fs, Metrics::new(size.max(1.0), line_h));
        buf.set_wrap(&mut fs, if wrap.is_some() { Wrap::WordOrGlyph } else { Wrap::None });
        buf.set_size(&mut fs, wrap, None);
        buf.set_text(&mut fs, text, Self::attrs(&fam, weight), Shaping::Advanced);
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

    pub fn char_at(&self, text: &str, size: f32, weight: u16, x: f32) -> usize {
        if text.is_empty() || x <= 0.0 {
            return 0;
        }
        let line_h = (size * 1.28).max(1.0);
        let mut fs = self.font_system.borrow_mut();
        let fam = self.family.borrow();
        let mut buf = Buffer::new(&mut fs, Metrics::new(size.max(1.0), line_h));
        buf.set_wrap(&mut fs, Wrap::None);
        buf.set_text(&mut fs, text, Self::attrs(&fam, weight), Shaping::Advanced);
        buf.shape_until_scroll(&mut fs, false);
        if let Some(cur) = buf.hit(x, line_h * 0.5) {
            return text.get(..cur.index).map_or(0, |s| s.chars().count());
        }
        text.chars().count()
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

    fn pixmap(&self) -> Option<Pixmap> {
        if self.w == 0 || self.h == 0 {
            return None;
        }
        let mut slot = self.rgba.borrow_mut();
        if slot.is_none() {
            let mut pm = Pixmap::new(self.w, self.h)?;
            bgra_to_rgba(&self.bgra, pm.data_mut());
            *slot = Some(pm);
        }
        slot.clone()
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
}

impl<'a> Painter<'a> {
    pub(crate) fn new(pm: PixmapMut<'a>, gfx: &'a Gfx, base: Transform, scale: f32, size: (f32, f32)) -> Self {
        Self { pm: RefCell::new(pm), gfx, base, scale, size, seen: rect(0.0, 0.0, size.0, size.1), clips: Vec::new(), cur_mask: None }
    }

    pub fn shared(&self) -> &'a Shared {
        &self.gfx.shared
    }

    pub fn area(&self) -> Rect {
        rect(0.0, 0.0, self.size.0, self.size.1)
    }

    pub fn sees(&self, a: Rect) -> bool {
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
        if let Some(path) = rounded_rect_path(a.x, a.y, a.w, a.h, radius) {
            let p = self.paint_solid(col);
            self.pm.borrow_mut().fill_path(&path, &p, FillRule::Winding, self.base, self.cur_mask.as_ref());
        }
    }

    pub fn fill_gradient(&self, a: Rect, radius: f32, stops: &[(f32, Color)], horizontal: bool) {
        if a.w <= 0.0 || a.h <= 0.0 || stops.is_empty() || !self.sees(a) {
            return;
        }
        let Some(path) = rounded_rect_path(a.x, a.y, a.w, a.h, radius) else { return };
        let end = if horizontal { Point::from_xy(a.right(), a.y) } else { Point::from_xy(a.x, a.bottom()) };
        let gstops: Vec<_> = stops.iter().map(|&(pos, col)| GradientStop::new(pos, skia_color(col, 1.0))).collect();
        if let Some(sh) = LinearGradient::new(Point::from_xy(a.x, a.y), end, gstops, SpreadMode::Pad, Transform::identity()) {
            let p = Paint { anti_alias: true, shader: sh, ..Default::default() };
            self.pm.borrow_mut().fill_path(&path, &p, FillRule::Winding, self.base, self.cur_mask.as_ref());
        }
    }

    pub fn stroke(&self, a: Rect, radius: f32, width: f32, col: Color) {
        if col.a <= 0.0 || width <= 0.0 || !self.sees(a) {
            return;
        }
        let a = a.inset(width / 2.0, width / 2.0);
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
        if let Some(path) = PathBuilder::from_circle(x, y, radius) {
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
        let pt = |i: usize| (a.x + i as f32 * step, a.bottom() - values[i].clamp(0.0, 1.0) * a.h);
        let add_curves = |pb: &mut PathBuilder| {
            for i in 1..values.len() {
                let (p0, p1) = (pt(i - 1), pt(i));
                let mx = (p0.0 + p1.0) / 2.0;
                pb.cubic_to(mx, p0.1, mx, p1.1, p1.0, p1.1);
            }
        };
        if fill {
            let mut pb = PathBuilder::new();
            pb.move_to(a.x, a.bottom());
            pb.line_to(pt(0).0, pt(0).1);
            add_curves(&mut pb);
            pb.line_to(a.right(), a.bottom());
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
            let (w, h) = self.gfx.shared.measure(s, t.size, t.weight, t.wrap.then_some(a.w));
            if a.w > 0.0 && if t.wrap { h > a.h + 0.5 } else { w > a.w + 0.5 } {
                cut.insert(s.to_string());
            }
        }
        if s.is_empty() || a.w <= 0.0 || a.h <= 0.0 || !self.sees(a) || t.color.a <= 0.0 {
            return;
        }

        let mut text_to_draw = std::borrow::Cow::Borrowed(s);
        if !t.wrap && self.gfx.shared.measure(s, t.size, t.weight, None).0 > a.w + 0.5 {
            let mut chars: Vec<char> = s.chars().collect();
            while !chars.is_empty() {
                chars.pop();
                let cand: String = chars.iter().collect::<String>() + "…";
                if self.gfx.shared.measure(&cand, t.size, t.weight, None).0 <= a.w + 0.5 {
                    text_to_draw = std::borrow::Cow::Owned(cand);
                    break;
                }
            }
            if chars.is_empty() {
                text_to_draw = std::borrow::Cow::Borrowed("…");
            }
        }

        let k = self.base.sx.max(0.1);
        let phys_size = (t.size * k).max(1.0);
        let phys_lh = (phys_size * 1.28).max(1.0);

        let mut fs = self.gfx.shared.font_system.borrow_mut();
        let mut swash = self.gfx.shared.swash.borrow_mut();
        let fam = self.gfx.shared.family.borrow();

        let mut buf = Buffer::new(&mut fs, Metrics::new(phys_size, phys_lh));
        buf.set_wrap(&mut fs, if t.wrap { Wrap::WordOrGlyph } else { Wrap::None });
        buf.set_size(&mut fs, Some(a.w * k), Some(a.h * k));
        buf.set_text(&mut fs, &text_to_draw, Shared::attrs(&fam, t.weight), Shaping::Advanced);
        buf.shape_until_scroll(&mut fs, false);

        let mut box_pt = Point::from_xy(a.x, a.y);
        self.base.map_point(&mut box_pt);
        let mut end_pt = Point::from_xy(a.right(), a.bottom());
        self.base.map_point(&mut end_pt);

        let (min_x, max_x) = (box_pt.x.floor() as i32, end_pt.x.ceil() as i32);
        let (min_y, max_y) = (box_pt.y.floor() as i32, end_pt.y.ceil() as i32);

        let run_count = buf.layout_runs().count().max(1);
        let block_h = run_count as f32 * phys_lh;
        let y_origin = if t.wrap { box_pt.y } else { box_pt.y + ((a.h * k) - block_h) * 0.5 };

        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let col = CosmicColor::rgba(q(t.color.r), q(t.color.g), q(t.color.b), q(t.color.a));

        let mut pm = self.pm.borrow_mut();
        let pm_w = pm.width() as i32;
        let pm_h = pm.height() as i32;
        let pm_data = pm.data_mut();
        let mask_data = self.cur_mask.as_ref().map(|m| m.data());

        for run in buf.layout_runs() {
            let align_dx = match t.align {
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
        self.gfx.shared.measure(s, size, weight, None).0
    }

    pub fn height(&self, s: &str, size: f32, weight: u16, w: f32) -> f32 {
        self.gfx.shared.measure(s, size, weight, Some(w)).1
    }

    pub fn icon(&self, glyph: char, a: Rect, size: f32, col: Color) {
        if !self.sees(a) || col.a <= 0.0 {
            return;
        }
        let mut pm = self.pm.borrow_mut();
        icons_vec::draw_icon(&mut pm, self.base, self.cur_mask.as_ref(), glyph, a, size, col);
    }

    pub fn image(&self, b: &Bitmap, a: Rect, radius: f32, opacity: f32) {
        if !self.sees(a) || opacity <= 0.0 || a.w <= 0.0 || a.h <= 0.0 {
            return;
        }
        let Some(img) = b.pixmap() else { return };
        let k = (a.w / b.w as f32).max(a.h / b.h as f32);
        let (dw, dh) = (b.w as f32 * k, b.h as f32 * k);
        let ox = a.cx() - dw * 0.5;
        let oy = a.cy() - dh * 0.5;

        let mut pm = self.pm.borrow_mut();
        let mut tmp_mask = Mask::new(pm.width(), pm.height());
        if let (Some(ref mut m), Some(path)) = (&mut tmp_mask, rounded_rect_path(a.x, a.y, a.w, a.h, radius)) {
            m.fill_path(&path, FillRule::Winding, true, self.base);
            if let Some(outer) = &self.cur_mask {
                for (dst, &src) in m.data_mut().iter_mut().zip(outer.data()) {
                    *dst = ((*dst as u16 * src as u16 + 127) / 255) as u8;
                }
            }
        }
        let pp = PixmapPaint { opacity: opacity.clamp(0.0, 1.0), quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
        let xf = self.base.pre_translate(ox, oy).pre_scale(k, k);
        pm.draw_pixmap(0, 0, img.as_ref(), &pp, xf, tmp_mask.as_ref().or(self.cur_mask.as_ref()));
    }

    pub fn image_fit(&self, b: &Bitmap, a: Rect, opacity: f32) {
        if !self.sees(a) || opacity <= 0.0 || a.w <= 0.0 || a.h <= 0.0 {
            return;
        }
        let Some(img) = b.pixmap() else { return };
        let k = (a.w / b.w as f32).min(a.h / b.h as f32);
        let fitted = a.center(b.w as f32 * k, b.h as f32 * k);
        let pp = PixmapPaint { opacity: opacity.clamp(0.0, 1.0), quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
        let xf = self.base.pre_translate(fitted.x, fitted.y).pre_scale(k, k);
        self.pm.borrow_mut().draw_pixmap(0, 0, img.as_ref(), &pp, xf, self.cur_mask.as_ref());
    }

    pub fn inner(&mut self, r: Rect, draw: impl FnOnce(&mut Painter)) {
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
        };
        draw(&mut child);
    }

    pub fn clip(&mut self, a: Rect) {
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
            '\u{E74F}', '\u{E7E8}', '\u{E72E}', '\u{E708}', '\u{E777}', '\u{F3B1}', '\u{F5B0}', '\u{F8AE}', '\u{F8AD}', '\u{F8AC}', '\u{EA8F}', '\u{E787}', '\u{E710}', '\u{E896}', '\u{E74D}',
            '\u{E718}', '\u{E77A}', '\u{E711}', '\u{E73E}', '\u{E76C}', '\u{E76B}', '\u{E70D}', '\u{E70E}', '\u{E72B}', '\u{E8B7}', '\u{E8A5}', '\u{E774}', '\u{E8EF}', '\u{E8C8}', '\u{E77F}',
            '\u{E722}', '\u{E720}', '\u{E706}', '\u{F08C}', '\u{E916}', '\u{E823}', '\u{E950}', '\u{EEA0}', '\u{EDA2}', '\u{E968}', '\u{E7F6}', '\u{E7F5}', '\u{E765}', '\u{E77B}', '\u{E771}',
            '\u{E71D}', '\u{E946}', '\u{E71B}', '\u{EA18}', '\u{E8B9}', '\u{E8D2}', '\u{E712}', '\u{EC0A}', '\u{EC4A}', '\u{E943}', '\u{E80F}', '\u{ED1A}', '\u{E8A7}', '\u{F272}', '\u{E9D5}',
            '\u{F0E3}', '\u{E945}', '\u{E7F4}', '\u{E707}', '\u{EC15}', '\u{EF3C}', '\u{E776}', '\u{E70F}', '\u{E8D7}', '\u{E71A}', '\u{E850}', '\u{E83F}', '\u{E85A}', '\u{EA93}',
        ];
        let gfx = Gfx::new().unwrap();
        for g in glyphs {
            let bgra = gfx.offscreen(48, 48, 1.0, |p| p.icon(g, rect(0.0, 0.0, 48.0, 48.0), 24.0, Color::WHITE)).unwrap();
            let lit = bgra.as_chunks::<4>().0.iter().filter(|px| px[3] > 20).count();
            assert!(lit > 10, "glyph U+{:04X} rendered too few pixels: {lit}", g as u32);
        }
    }

    #[test]
    fn spring_glass_animation_and_preview_png() {
        let gfx = Gfx::new().unwrap();
        let target = DesktopWindowTarget::new();
        let root = gfx.compositor.CreateContainerVisual().unwrap();
        target.SetRoot(&root).unwrap();

        let pal = Palette::new(true, rgb(0x60A5FA), 1.0);
        let style = GlassStyle::new(&gfx, Backdrop::Solid, 1.0, 1.0).unwrap();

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
}
