//! Pure-Rust geometric vector icons for all `ui::g::*` Unicode codepoints on Linux.
use super::visual::skia_color;
use smooth_shapes::color::Color;
use smooth_shapes::Rect;
use tiny_skia::{FillRule, LineCap, LineJoin, Mask, Paint, Path, PathBuilder, PixmapMut, Rect as SkiaRect, Stroke, Transform};

struct DrawCtx<'b, 'a> {
    pm: &'b mut PixmapMut<'a>,
    xf: Transform,
    clip: Option<&'b Mask>,
    col: Color,
    stroke_w: f32,
}

impl<'b, 'a> DrawCtx<'b, 'a> {
    fn stroke(&mut self, path: &Path) {
        let mut p = Paint { anti_alias: true, ..Default::default() };
        p.set_color(skia_color(self.col, 1.0));
        let s = Stroke { width: self.stroke_w, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
        self.pm.stroke_path(path, &p, &s, self.xf, self.clip);
    }

    fn fill(&mut self, path: &Path) {
        let mut p = Paint { anti_alias: true, ..Default::default() };
        p.set_color(skia_color(self.col, 1.0));
        self.pm.fill_path(path, &p, FillRule::Winding, self.xf, self.clip);
    }

    fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32) {
        let mut pb = PathBuilder::new();
        pb.move_to(x1, y1);
        pb.line_to(x2, y2);
        if let Some(p) = pb.finish() {
            self.stroke(&p);
        }
    }

    fn poly(&mut self, pts: &[(f32, f32)], closed: bool, filled: bool) {
        let Some((&first, rest)) = pts.split_first() else { return };
        let mut pb = PathBuilder::new();
        pb.move_to(first.0, first.1);
        for &(x, y) in rest {
            pb.line_to(x, y);
        }
        if closed {
            pb.close();
        }
        if let Some(p) = pb.finish() {
            if filled {
                self.fill(&p);
            } else {
                self.stroke(&p);
            }
        }
    }

    fn circle(&mut self, cx: f32, cy: f32, r: f32, filled: bool) {
        if let Some(p) = PathBuilder::from_circle(cx, cy, r) {
            if filled {
                self.fill(&p);
            } else {
                self.stroke(&p);
            }
        }
    }

    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, filled: bool) {
        if let Some(r) = SkiaRect::from_xywh(x, y, w, h) {
            let p = PathBuilder::from_rect(r);
            if filled {
                self.fill(&p);
            } else {
                self.stroke(&p);
            }
        }
    }

    fn round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, filled: bool) {
        if let Some(p) = super::visual::rounded_rect_path(x, y, w, h, r) {
            if filled {
                self.fill(&p);
            } else {
                self.stroke(&p);
            }
        }
    }

    fn arc(&mut self, cx: f32, cy: f32, r: f32, start_deg: f32, end_deg: f32) {
        let steps = 20;
        let mut pb = PathBuilder::new();
        for i in 0..=steps {
            let a = (start_deg + (end_deg - start_deg) * (i as f32 / steps as f32)).to_radians();
            let (px, py) = (cx + r * a.cos(), cy + r * a.sin());
            if i == 0 {
                pb.move_to(px, py);
            } else {
                pb.line_to(px, py);
            }
        }
        if let Some(p) = pb.finish() {
            self.stroke(&p);
        }
    }
}

/// Draw a vector icon centered in `a` at logical `size`, scaled by `base` transform.
pub fn draw_icon(pm: &mut PixmapMut, base: Transform, clip: Option<&Mask>, glyph: char, a: Rect, size: f32, col: Color) {
    let s = (size / 24.0).max(0.1);
    let ox = a.cx() - size * 0.5;
    let oy = a.cy() - size * 0.5;
    let xf = base.pre_translate(ox, oy).pre_scale(s, s);
    let mut ctx = DrawCtx { pm, xf, clip, col, stroke_w: 1.85 };

    match glyph {
        // SETTINGS
        '\u{E713}' => {
            ctx.circle(12.0, 12.0, 3.3, false);
            ctx.circle(12.0, 12.0, 7.2, false);
            for i in 0..8 {
                let ang = (i as f32 * 45.0).to_radians();
                ctx.line(12.0 + 7.2 * ang.cos(), 12.0 + 7.2 * ang.sin(), 12.0 + 9.8 * ang.cos(), 12.0 + 9.8 * ang.sin());
            }
        }
        // SEARCH
        '\u{E721}' => {
            ctx.circle(10.5, 10.5, 6.0, false);
            ctx.line(15.0, 15.0, 20.0, 20.0);
        }
        // REFRESH / RESTART
        '\u{E72C}' | '\u{E777}' => {
            ctx.arc(12.0, 12.0, 7.5, -60.0, 250.0);
            ctx.poly(&[(14.5, 4.0), (17.5, 6.0), (14.5, 8.2)], false, false);
        }
        // WIFI[0..=4]
        '\u{EB5E}' | '\u{E872}' | '\u{E873}' | '\u{E874}' | '\u{E701}' => {
            let level = match glyph {
                '\u{EB5E}' => 0,
                '\u{E872}' => 1,
                '\u{E873}' => 2,
                '\u{E874}' => 3,
                _ => 4,
            };
            ctx.circle(12.0, 18.5, 1.5, true);
            if level >= 2 {
                ctx.arc(12.0, 18.5, 5.0, -135.0, -45.0);
            }
            if level >= 3 {
                ctx.arc(12.0, 18.5, 9.0, -135.0, -45.0);
            }
            if level >= 4 {
                ctx.arc(12.0, 18.5, 13.0, -135.0, -45.0);
            }
            if level == 0 {
                ctx.line(5.0, 5.0, 19.0, 19.0);
            }
        }
        // ETHERNET / NETWORK
        '\u{E839}' | '\u{E968}' => {
            ctx.rect(4.0, 5.0, 16.0, 11.0, false);
            ctx.line(12.0, 16.0, 12.0, 19.5);
            ctx.line(7.0, 19.5, 17.0, 19.5);
            ctx.line(8.0, 8.5, 8.0, 11.5);
            ctx.line(12.0, 8.5, 12.0, 11.5);
            ctx.line(16.0, 8.5, 16.0, 11.5);
        }
        // OFFLINE
        '\u{F384}' => {
            ctx.circle(12.0, 12.0, 7.5, false);
            ctx.line(6.8, 6.8, 17.2, 17.2);
        }
        // BLUETOOTH
        '\u{E702}' => {
            ctx.poly(&[(8.0, 7.0), (16.5, 15.5), (12.0, 20.0), (12.0, 4.0), (16.5, 8.5), (8.0, 17.0)], false, false);
        }
        // VOLUME[0..=3] & MUTE
        '\u{E992}' | '\u{E993}' | '\u{E994}' | '\u{E995}' | '\u{E74F}' => {
            ctx.poly(&[(3.5, 9.5), (7.5, 9.5), (12.5, 5.5), (12.5, 18.5), (7.5, 14.5), (3.5, 14.5)], true, true);
            if glyph == '\u{E74F}' {
                ctx.line(15.5, 9.0, 20.5, 15.0);
                ctx.line(20.5, 9.0, 15.5, 15.0);
            } else {
                if matches!(glyph, '\u{E993}' | '\u{E994}' | '\u{E995}') {
                    ctx.arc(13.5, 12.0, 3.8, -45.0, 45.0);
                }
                if matches!(glyph, '\u{E994}' | '\u{E995}') {
                    ctx.arc(13.5, 12.0, 6.8, -50.0, 50.0);
                }
                if glyph == '\u{E995}' {
                    ctx.arc(13.5, 12.0, 9.5, -55.0, 55.0);
                }
            }
        }
        // POWER
        '\u{E7E8}' => {
            ctx.arc(12.0, 12.5, 7.2, -55.0, 235.0);
            ctx.line(12.0, 3.5, 12.0, 11.5);
        }
        // LOCK
        '\u{E72E}' => {
            ctx.round_rect(5.5, 10.5, 13.0, 9.5, 2.2, false);
            ctx.arc(12.0, 10.5, 3.8, 180.0, 360.0);
            ctx.circle(12.0, 15.0, 1.1, true);
        }
        // MOON / NIGHT
        '\u{E708}' | '\u{F08C}' => {
            let mut pb = PathBuilder::new();
            pb.move_to(13.2, 4.4);
            pb.cubic_to(7.8, 5.2, 4.4, 9.6, 5.2, 14.4);
            pb.cubic_to(6.0, 18.8, 11.0, 20.8, 16.2, 18.6);
            pb.cubic_to(17.5, 18.0, 18.6, 17.0, 19.2, 15.8);
            pb.cubic_to(14.8, 16.8, 11.0, 14.2, 10.4, 10.2);
            pb.cubic_to(10.0, 7.8, 11.1, 5.6, 13.2, 4.4);
            pb.close();
            if let Some(p) = pb.finish() {
                ctx.stroke(&p);
            }
        }
        // SIGN_OUT
        '\u{F3B1}' => {
            ctx.poly(&[(10.0, 4.5), (5.0, 4.5), (5.0, 19.5), (10.0, 19.5)], false, false);
            ctx.line(9.0, 12.0, 19.0, 12.0);
            ctx.poly(&[(15.5, 8.5), (19.5, 12.0), (15.5, 15.5)], false, false);
        }
        // PLAY
        '\u{F5B0}' => {
            ctx.poly(&[(7.0, 5.0), (19.0, 12.0), (7.0, 19.0)], true, true);
        }
        // PAUSE
        '\u{F8AE}' => {
            ctx.rect(6.5, 5.5, 3.8, 13.0, true);
            ctx.rect(13.7, 5.5, 3.8, 13.0, true);
        }
        // NEXT
        '\u{F8AD}' => {
            ctx.poly(&[(5.5, 6.0), (14.5, 12.0), (5.5, 18.0)], true, true);
            ctx.rect(16.0, 6.0, 2.5, 12.0, true);
        }
        // PREV
        '\u{F8AC}' => {
            ctx.rect(5.5, 6.0, 2.5, 12.0, true);
            ctx.poly(&[(18.5, 6.0), (9.5, 12.0), (18.5, 18.0)], true, true);
        }
        // BELL
        '\u{EA8F}' => {
            let mut pb = PathBuilder::new();
            pb.move_to(5.0, 16.8);
            pb.cubic_to(6.6, 15.2, 6.8, 12.6, 7.0, 10.2);
            pb.cubic_to(7.3, 7.1, 9.3, 5.4, 12.0, 5.4);
            pb.cubic_to(14.7, 5.4, 16.7, 7.1, 17.0, 10.2);
            pb.cubic_to(17.2, 12.6, 17.4, 15.2, 19.0, 16.8);
            pb.close();
            if let Some(p) = pb.finish() {
                ctx.stroke(&p);
            }
            ctx.line(12.0, 3.6, 12.0, 5.4);
            ctx.arc(12.0, 17.2, 2.3, 15.0, 165.0);
        }
        // CALENDAR
        '\u{E787}' => {
            ctx.rect(4.5, 6.0, 15.0, 13.5, false);
            ctx.line(4.5, 10.5, 19.5, 10.5);
            ctx.line(8.5, 4.0, 8.5, 7.5);
            ctx.line(15.5, 4.0, 15.5, 7.5);
        }
        // ADD
        '\u{E710}' => {
            ctx.line(12.0, 5.0, 12.0, 19.0);
            ctx.line(5.0, 12.0, 19.0, 12.0);
        }
        // DOWNLOAD
        '\u{E896}' => {
            ctx.line(12.0, 4.5, 12.0, 15.5);
            ctx.poly(&[(7.5, 11.5), (12.0, 16.0), (16.5, 11.5)], false, false);
            ctx.line(5.0, 19.0, 19.0, 19.0);
        }
        // DELETE
        '\u{E74D}' => {
            ctx.line(5.0, 7.0, 19.0, 7.0);
            ctx.line(9.5, 4.5, 14.5, 4.5);
            ctx.rect(7.0, 7.0, 10.0, 12.5, false);
        }
        // PIN / UNPIN
        '\u{E718}' | '\u{E77A}' => {
            ctx.line(8.0, 5.0, 16.0, 5.0);
            ctx.line(9.5, 5.0, 8.5, 13.0);
            ctx.line(14.5, 5.0, 15.5, 13.0);
            ctx.line(6.5, 13.0, 17.5, 13.0);
            ctx.line(12.0, 13.0, 12.0, 20.0);
            if glyph == '\u{E77A}' {
                ctx.line(5.0, 5.0, 19.0, 19.0);
            }
        }
        // CLOSE
        '\u{E711}' => {
            ctx.line(6.0, 6.0, 18.0, 18.0);
            ctx.line(18.0, 6.0, 6.0, 18.0);
        }
        // CHECK
        '\u{E73E}' => {
            ctx.poly(&[(5.0, 12.5), (10.0, 17.5), (19.0, 7.0)], false, false);
        }
        // ARROWS (RIGHT, LEFT, DOWN, UP, BACK, FORWARD)
        '\u{E76C}' => ctx.poly(&[(9.0, 5.5), (15.5, 12.0), (9.0, 18.5)], false, false),
        '\u{E76B}' => ctx.poly(&[(15.0, 5.5), (8.5, 12.0), (15.0, 18.5)], false, false),
        '\u{E70D}' => ctx.poly(&[(5.5, 9.0), (12.0, 15.5), (18.5, 9.0)], false, false),
        '\u{E70E}' => ctx.poly(&[(5.5, 15.0), (12.0, 8.5), (18.5, 15.0)], false, false),
        '\u{E72B}' => {
            ctx.line(5.5, 12.0, 19.0, 12.0);
            ctx.poly(&[(11.0, 6.5), (5.5, 12.0), (11.0, 17.5)], false, false);
        }
        '\u{E72A}' => {
            ctx.line(5.0, 12.0, 18.5, 12.0);
            ctx.poly(&[(13.0, 6.5), (18.5, 12.0), (13.0, 17.5)], false, false);
        }
        // HIBERNATE (moon + z/pause feel)
        '\u{E917}' => {
            ctx.circle(12.0, 12.0, 7.8, false);
            ctx.line(10.0, 8.8, 10.0, 15.2);
            ctx.line(14.0, 8.8, 14.0, 15.2);
        }
        // FOLDER
        '\u{E8B7}' => {
            ctx.poly(&[(4.0, 6.0), (10.0, 6.0), (12.0, 8.5), (20.0, 8.5), (20.0, 18.5), (4.0, 18.5)], true, false);
        }
        // FILE / TEXT
        '\u{E8A5}' | '\u{E8D2}' => {
            ctx.poly(&[(6.0, 4.0), (14.5, 4.0), (18.0, 7.5), (18.0, 20.0), (6.0, 20.0)], true, false);
            ctx.line(9.0, 12.0, 15.0, 12.0);
            ctx.line(9.0, 15.5, 15.0, 15.5);
        }
        // GLOBE
        '\u{E774}' => {
            ctx.circle(12.0, 12.0, 8.0, false);
            ctx.line(4.0, 12.0, 20.0, 12.0);
            ctx.line(12.0, 4.0, 12.0, 20.0);
        }
        // CALC
        '\u{E8EF}' => {
            ctx.rect(5.5, 4.0, 13.0, 16.0, false);
            ctx.line(8.5, 8.0, 15.5, 8.0);
            ctx.circle(9.0, 13.0, 1.0, true);
            ctx.circle(15.0, 13.0, 1.0, true);
            ctx.circle(9.0, 16.5, 1.0, true);
            ctx.circle(15.0, 16.5, 1.0, true);
        }
        // COPY / PASTE / STASH
        '\u{E8C8}' | '\u{E77F}' | '\u{F0E3}' => {
            ctx.rect(8.5, 7.5, 10.5, 12.5, false);
            ctx.poly(&[(5.5, 15.5), (5.5, 4.5), (15.5, 4.5)], false, false);
        }
        // CAMERA
        '\u{E722}' => {
            ctx.rect(4.0, 7.5, 16.0, 11.5, false);
            ctx.circle(12.0, 13.2, 3.2, false);
            ctx.line(9.0, 5.5, 15.0, 5.5);
        }
        // MIC & MIC_OFF
        '\u{E720}' => {
            ctx.rect(9.5, 4.5, 5.0, 9.5, false);
            ctx.arc(12.0, 12.0, 5.5, 0.0, 180.0);
            ctx.line(12.0, 17.5, 12.0, 20.5);
            ctx.line(8.5, 20.5, 15.5, 20.5);
        }
        '\u{EC54}' => {
            ctx.rect(9.5, 4.5, 5.0, 9.5, false);
            ctx.arc(12.0, 12.0, 5.5, 0.0, 180.0);
            ctx.line(12.0, 17.5, 12.0, 20.5);
            ctx.line(4.5, 4.5, 19.5, 19.5);
        }
        // SUN
        '\u{E706}' => {
            ctx.circle(12.0, 12.0, 4.2, false);
            for i in 0..8 {
                let a = (i as f32 * 45.0).to_radians();
                ctx.line(12.0 + 6.5 * a.cos(), 12.0 + 6.5 * a.sin(), 12.0 + 9.2 * a.cos(), 12.0 + 9.2 * a.sin());
            }
        }
        // TIMER / CLOCK
        '\u{E916}' | '\u{E823}' => {
            ctx.circle(12.0, 12.5, 7.5, false);
            ctx.line(12.0, 12.5, 12.0, 8.0);
            ctx.line(12.0, 12.5, 15.5, 14.0);
        }
        // CPU
        '\u{E950}' => {
            ctx.rect(7.0, 7.0, 10.0, 10.0, false);
            ctx.rect(10.0, 10.0, 4.0, 4.0, true);
            for o in [9.5, 14.5] {
                ctx.line(o, 4.0, o, 7.0);
                ctx.line(o, 17.0, o, 20.0);
                ctx.line(4.0, o, 7.0, o);
                ctx.line(17.0, o, 20.0, o);
            }
        }
        // MEMORY / DISK
        '\u{EEA0}' | '\u{EDA2}' => {
            ctx.rect(4.5, 6.5, 15.0, 11.0, false);
            ctx.line(8.0, 10.0, 8.0, 14.0);
            ctx.line(12.0, 10.0, 12.0, 14.0);
            ctx.line(16.0, 10.0, 16.0, 14.0);
        }
        // HEADPHONES
        '\u{E7F6}' => {
            ctx.arc(12.0, 13.0, 7.0, 180.0, 360.0);
            ctx.rect(4.5, 13.0, 3.0, 6.0, false);
            ctx.rect(16.5, 13.0, 3.0, 6.0, false);
        }
        // SPEAKER
        '\u{E7F5}' => {
            ctx.rect(6.5, 4.0, 11.0, 16.0, false);
            ctx.circle(12.0, 14.0, 3.0, false);
            ctx.circle(12.0, 8.0, 1.2, true);
        }
        // KEYBOARD
        '\u{E765}' => {
            ctx.rect(3.5, 7.0, 17.0, 10.0, false);
            ctx.line(7.0, 14.0, 17.0, 14.0);
            ctx.circle(7.0, 10.5, 1.0, true);
            ctx.circle(12.0, 10.5, 1.0, true);
            ctx.circle(17.0, 10.5, 1.0, true);
        }
        // PERSON
        '\u{E77B}' => {
            ctx.circle(12.0, 8.0, 3.5, false);
            ctx.arc(12.0, 19.5, 6.5, 195.0, 345.0);
        }
        // BRUSH
        '\u{E771}' => {
            ctx.poly(&[(18.4, 3.8), (20.2, 5.6), (12.8, 13.0), (11.0, 11.2)], true, false);
            let mut pb = PathBuilder::new();
            pb.move_to(10.6, 11.6);
            pb.cubic_to(7.5, 11.8, 6.2, 14.0, 6.0, 16.2);
            pb.cubic_to(5.8, 17.6, 4.8, 18.8, 3.8, 19.6);
            pb.cubic_to(6.8, 19.8, 9.8, 18.6, 11.2, 16.4);
            pb.cubic_to(12.2, 14.8, 12.2, 13.2, 11.8, 12.6);
            pb.close();
            if let Some(p) = pb.finish() {
                ctx.fill(&p);
            }
        }
        // PICKER (eyedropper)
        '\u{EF3C}' => {
            ctx.circle(17.8, 6.2, 2.5, true);
            ctx.line(12.6, 6.8, 17.2, 11.4);
            ctx.poly(&[(13.8, 8.2), (15.8, 10.2), (8.0, 18.0), (4.8, 19.2), (6.0, 16.0)], true, false);
        }
        // EDIT (pencil)
        '\u{E70F}' => {
            ctx.poly(&[(16.4, 4.0), (20.0, 7.6), (8.4, 19.2), (4.6, 19.4), (4.8, 15.6)], true, false);
            ctx.line(14.2, 6.2, 17.8, 9.8);
        }
        // APPS
        '\u{E71D}' => {
            for x in [6.0, 14.0] {
                for y in [6.0, 14.0] {
                    ctx.rect(x, y, 4.5, 4.5, true);
                }
            }
        }
        // INFO
        '\u{E946}' => {
            ctx.circle(12.0, 12.0, 8.0, false);
            ctx.circle(12.0, 8.5, 1.1, true);
            ctx.line(12.0, 11.5, 12.0, 16.5);
        }
        // LINK
        '\u{E71B}' => {
            ctx.rect(4.5, 9.5, 7.5, 5.0, false);
            ctx.rect(12.0, 9.5, 7.5, 5.0, false);
            ctx.line(9.5, 12.0, 14.5, 12.0);
        }
        // SHIELD
        '\u{EA18}' => {
            ctx.poly(&[(12.0, 4.0), (19.0, 7.0), (18.0, 14.5), (12.0, 20.0), (6.0, 14.5), (5.0, 7.0)], true, false);
        }
        // PICTURE
        '\u{E8B9}' => {
            ctx.round_rect(3.8, 5.0, 16.4, 14.0, 2.4, false);
            ctx.circle(8.4, 9.3, 1.35, true);
            ctx.poly(&[(5.2, 17.2), (9.8, 12.6), (12.6, 15.2), (15.6, 11.8), (18.8, 17.2)], false, false);
        }
        // MORE
        '\u{E712}' => {
            for x in [6.0, 12.0, 18.0] {
                ctx.circle(x, 12.0, 1.5, true);
            }
        }
        // FOCUS (concentric target rings)
        '\u{F272}' => {
            ctx.circle(12.0, 12.0, 8.0, false);
            ctx.circle(12.0, 12.0, 4.4, false);
            ctx.circle(12.0, 12.0, 1.5, true);
        }
        // LEAF
        '\u{EC0A}' => {
            let mut pb = PathBuilder::new();
            pb.move_to(5.5, 18.5);
            pb.cubic_to(5.5, 9.5, 10.5, 5.5, 18.5, 5.5);
            pb.cubic_to(18.5, 13.5, 14.5, 18.5, 5.5, 18.5);
            pb.close();
            if let Some(p) = pb.finish() {
                ctx.stroke(&p);
            }
            ctx.line(5.5, 18.5, 13.5, 10.5);
        }
        // SPEED (gauge)
        '\u{EC4A}' => {
            ctx.arc(12.0, 13.8, 7.8, 150.0, 390.0);
            ctx.circle(12.0, 13.8, 1.5, true);
            ctx.line(12.0, 13.8, 16.5, 9.0);
        }
        // BOLT
        '\u{E945}' => {
            ctx.poly(&[(13.5, 3.5), (6.5, 13.0), (11.5, 13.0), (10.5, 20.5), (17.5, 11.0), (12.5, 11.0)], true, false);
        }
        // CODE
        '\u{E943}' => {
            ctx.poly(&[(8.5, 7.5), (4.0, 12.0), (8.5, 16.5)], false, false);
            ctx.poly(&[(15.5, 7.5), (20.0, 12.0), (15.5, 16.5)], false, false);
            ctx.line(13.5, 6.0, 10.5, 18.0);
        }
        // HOME
        '\u{E80F}' => {
            ctx.poly(&[(4.5, 11.5), (12.0, 5.0), (19.5, 11.5)], false, false);
            ctx.poly(&[(7.0, 11.0), (7.0, 19.0), (17.0, 19.0), (17.0, 11.0)], false, false);
        }
        // CAST
        '\u{EC15}' => {
            ctx.poly(&[(3.5, 8.5), (3.5, 5.5), (20.5, 5.5), (20.5, 18.5), (14.2, 18.5)], false, false);
            ctx.circle(4.3, 17.7, 1.15, true);
            ctx.arc(3.8, 18.2, 4.4, -90.0, 0.0);
            ctx.arc(3.8, 18.2, 8.0, -90.0, 0.0);
        }
        // HIDE / SCREEN / WINDOW
        '\u{ED1A}' | '\u{E7F4}' | '\u{E8A7}' => {
            ctx.round_rect(3.8, 5.2, 16.4, 11.4, 2.0, false);
            ctx.line(12.0, 16.6, 12.0, 19.2);
            ctx.line(8.2, 19.4, 15.8, 19.4);
        }
        // TODO
        '\u{E9D5}' => {
            ctx.poly(&[(4.5, 8.0), (7.0, 10.5), (10.5, 6.5)], false, false);
            ctx.line(13.0, 8.5, 19.5, 8.5);
            ctx.line(6.0, 15.5, 19.5, 15.5);
        }
        // PLACE
        '\u{E707}' => {
            ctx.circle(12.0, 10.0, 5.0, false);
            ctx.circle(12.0, 10.0, 1.5, true);
            ctx.line(12.0, 15.0, 12.0, 20.5);
        }
        // ACCESS / KEY / STOP
        '\u{E776}' => {
            ctx.circle(12.0, 12.0, 8.8, false);
            ctx.circle(12.0, 7.2, 1.4, true);
            ctx.line(7.2, 10.6, 16.8, 10.6);
            ctx.line(12.0, 10.6, 12.0, 14.2);
            ctx.line(12.0, 14.2, 9.2, 18.0);
            ctx.line(12.0, 14.2, 14.8, 18.0);
        }
        '\u{E8D7}' => {
            ctx.circle(8.5, 12.0, 3.5, false);
            ctx.line(12.0, 12.0, 20.0, 12.0);
            ctx.line(17.5, 12.0, 17.5, 15.5);
        }
        '\u{E71A}' => ctx.rect(6.5, 6.5, 11.0, 11.0, true),
        // USB / HOTSPOT / VPN / AIRPLANE / CONTRAST / SLIDERS / MOUSE / GAMEPAD / PHONE / TASK_VIEW / BAR / ISLANDS / SEE / QR
        '\u{E88E}' => {
            ctx.round_rect(7.5, 4.0, 9.0, 4.5, 1.0, false);
            ctx.round_rect(6.5, 8.5, 11.0, 10.5, 2.0, false);
            ctx.line(12.0, 19.0, 12.0, 20.8);
        }
        '\u{E88A}' => {
            ctx.circle(12.0, 14.5, 1.6, true);
            ctx.line(12.0, 16.0, 12.0, 20.5);
            ctx.arc(12.0, 14.5, 4.5, -145.0, -35.0);
            ctx.arc(12.0, 14.5, 8.0, -145.0, -35.0);
        }
        '\u{E705}' => {
            ctx.round_rect(5.5, 11.0, 13.0, 8.5, 2.0, false);
            ctx.arc(12.0, 11.0, 3.6, 180.0, 360.0);
            ctx.line(3.8, 15.2, 5.5, 15.2);
            ctx.line(18.5, 15.2, 20.2, 15.2);
        }
        '\u{E709}' => {
            ctx.line(12.0, 3.8, 12.0, 20.2);
            ctx.line(4.0, 13.0, 20.0, 9.5);
            ctx.line(9.0, 18.5, 15.0, 18.5);
        }
        '\u{E793}' => {
            ctx.circle(12.0, 12.0, 7.8, false);
            ctx.line(12.0, 4.2, 12.0, 19.8);
        }
        '\u{E9E9}' => {
            for (y, kx) in [(7.0, 9.0), (12.0, 15.5), (17.0, 10.5)] {
                ctx.line(4.5, y, 19.5, y);
                ctx.circle(kx, y, 1.8, true);
            }
        }
        '\u{E962}' => {
            ctx.round_rect(7.2, 4.2, 9.6, 15.6, 4.8, false);
            ctx.line(12.0, 7.5, 12.0, 10.5);
        }
        '\u{E7FC}' => {
            ctx.round_rect(4.0, 7.5, 16.0, 9.0, 4.0, false);
            ctx.line(7.5, 12.0, 10.5, 12.0);
            ctx.line(9.0, 10.5, 9.0, 13.5);
            ctx.circle(15.5, 11.0, 1.0, true);
            ctx.circle(14.0, 13.0, 1.0, true);
        }
        '\u{E8EA}' => {
            ctx.round_rect(7.2, 3.8, 9.6, 16.4, 2.0, false);
            ctx.line(10.5, 17.6, 13.5, 17.6);
        }
        '\u{E7C4}' => {
            ctx.round_rect(3.8, 6.2, 7.2, 11.6, 1.8, false);
            ctx.round_rect(13.0, 6.2, 7.2, 11.6, 1.8, false);
        }
        '\u{E90E}' => {
            ctx.round_rect(3.8, 13.0, 16.4, 5.2, 2.2, false);
            ctx.line(7.0, 15.6, 17.0, 15.6);
        }
        '\u{F246}' => {
            ctx.round_rect(3.8, 9.0, 4.6, 6.0, 1.8, false);
            ctx.round_rect(9.7, 9.0, 4.6, 6.0, 1.8, false);
            ctx.round_rect(15.6, 9.0, 4.6, 6.0, 1.8, false);
        }
        '\u{E7B3}' => {
            ctx.arc(12.0, 13.5, 7.0, -145.0, -35.0);
            ctx.arc(12.0, 10.5, 7.0, 35.0, 145.0);
            ctx.circle(12.0, 12.0, 2.0, true);
        }
        '\u{ED14}' => {
            ctx.rect(4.5, 4.5, 6.0, 6.0, false);
            ctx.rect(13.5, 4.5, 6.0, 6.0, false);
            ctx.rect(4.5, 13.5, 6.0, 6.0, false);
            ctx.rect(14.0, 14.0, 2.2, 2.2, true);
            ctx.rect(17.3, 17.3, 2.2, 2.2, true);
        }
        // BATTERY, SAVER & CHARGING
        c if ('\u{E850}'..='\u{E86B}').contains(&c) || matches!(c, '\u{E83E}' | '\u{E83F}' | '\u{EA93}' | '\u{EA94}' | '\u{EA95}') => {
            ctx.rect(4.0, 8.0, 14.5, 8.0, false);
            ctx.rect(18.5, 10.5, 1.8, 3.0, true);
            let frac = match c {
                '\u{E850}' | '\u{E85A}' | '\u{E863}' => 0.1,
                '\u{E851}' | '\u{E85B}' | '\u{E864}' => 0.2,
                '\u{E852}' | '\u{E85C}' | '\u{E865}' => 0.3,
                '\u{E853}' | '\u{E85D}' | '\u{E866}' => 0.4,
                '\u{E854}' | '\u{E85E}' | '\u{E867}' => 0.5,
                '\u{E855}' | '\u{E85F}' | '\u{E868}' => 0.6,
                '\u{E856}' | '\u{E860}' | '\u{E869}' => 0.7,
                '\u{E857}' | '\u{E861}' | '\u{E86A}' => 0.8,
                '\u{E858}' | '\u{E862}' | '\u{E86B}' => 0.9,
                '\u{E859}' | '\u{EA94}' => 0.95,
                _ => 1.0,
            };
            ctx.rect(5.5, 9.5, 11.5 * frac, 5.0, true);
        }
        _ => {
            ctx.circle(12.0, 12.0, 4.5, false);
        }
    }
}
