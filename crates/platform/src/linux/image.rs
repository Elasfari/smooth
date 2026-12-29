//! Pictures in and out of memory on Linux using the pure-Rust `image` crate.
//! Pixels are stored as premultiplied BGRA to match Smooth's cross-platform `Bitmap`.
use crate::{Error, Result};
use image::imageops::FilterType;
use image::{ColorType, ImageEncoder};
use std::fs::File;
use std::io::BufWriter;

/// Premultiplied BGRA.
#[derive(Clone, PartialEq)]
pub struct Pixels {
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
}

impl std::fmt::Debug for Pixels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}x{}", self.w, self.h)
    }
}

impl Pixels {
    pub fn rgba(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.bgra.len());
        for p in self.bgra.as_chunks::<4>().0 {
            out.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
        }
        out
    }

    pub fn shrink(&self, w: u32, h: u32) -> Pixels {
        let (w, h) = (w.clamp(1, self.w.max(1)), h.clamp(1, self.h.max(1)));
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            let (y0, y1) = (y * self.h / h, ((y + 1) * self.h / h).max(y * self.h / h + 1));
            for x in 0..w {
                let (x0, x1) = (x * self.w / w, ((x + 1) * self.w / w).max(x * self.w / w + 1));
                let mut s = [0u32; 4];
                for yy in y0..y1 {
                    let row = &self.bgra[((yy * self.w + x0) * 4) as usize..((yy * self.w + x1) * 4) as usize];
                    for p in row.as_chunks::<4>().0 {
                        for i in 0..4 {
                            s[i] += p[i] as u32;
                        }
                    }
                }
                let n = (y1 - y0) * (x1 - x0);
                out.extend(s.map(|v| (v / n) as u8));
            }
        }
        Pixels { w, h, bgra: out }
    }

    pub fn blur(&mut self, radius: usize) {
        let (w, h) = (self.w as usize, self.h as usize);
        if w == 0 || h == 0 || radius == 0 {
            return;
        }
        let mut tmp = vec![0u8; self.bgra.len()];
        let pass = |src: &[u8], dst: &mut [u8], n: usize, lines: usize, step: usize, line: usize| {
            for l in 0..lines {
                let at = |i: isize| l * line + (i.clamp(0, n as isize - 1) as usize) * step;
                for c in 0..4 {
                    let r = radius as isize;
                    let mut sum: u32 = (-r..=r).map(|i| src[at(i) + c] as u32).sum();
                    for i in 0..n as isize {
                        dst[at(i) + c] = (sum / (2 * r as u32 + 1)) as u8;
                        sum = sum + src[at(i + r + 1) + c] as u32 - src[at(i - r) + c] as u32;
                    }
                }
            }
        };
        for _ in 0..3 {
            pass(&self.bgra, &mut tmp, w, h, 4, w * 4);
            pass(&tmp, &mut self.bgra, h, w, w * 4, 4);
        }
    }
}

fn from_dynamic(mut img: image::DynamicImage, max: u32) -> Result<Pixels> {
    let (mut w, mut h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return Err(Error::from("empty image"));
    }
    if max > 0 && w.max(h) > max {
        let k = max as f64 / w.max(h) as f64;
        w = ((w as f64 * k) as u32).max(1);
        h = ((h as f64 * k) as u32).max(1);
        img = img.resize_exact(w, h, FilterType::Triangle);
    }
    let rgba = img.to_rgba8();
    let mut bgra = Vec::with_capacity((w * h * 4) as usize);
    for p in rgba.pixels() {
        let a = p[3] as u16;
        let pm = |c: u8| ((c as u16 * a + 127) / 255) as u8;
        bgra.extend_from_slice(&[pm(p[2]), pm(p[1]), pm(p[0]), p[3]]);
    }
    Ok(Pixels { w, h, bgra })
}

pub fn load(path: &str, max: u32) -> Result<Pixels> {
    let img = image::open(path).map_err(|e| Error::from(e.to_string()))?;
    from_dynamic(img, max)
}

pub fn decode(bytes: &[u8], max: u32) -> Result<Pixels> {
    let img = image::load_from_memory(bytes).map_err(|e| Error::from(e.to_string()))?;
    from_dynamic(img, max)
}

pub fn save_png(path: &std::path::Path, p: &Pixels) -> Result<()> {
    let f = File::create(path)?;
    let w = BufWriter::new(f);
    let mut rgba = Vec::with_capacity(p.bgra.len());
    for q in p.bgra.as_chunks::<4>().0 {
        let a = q[3];
        if a == 0 {
            rgba.extend_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            rgba.extend_from_slice(&[q[2], q[1], q[0], 255]);
        } else {
            let un = |c: u8| ((c as u16 * 255 + (a as u16 / 2)) / a as u16).min(255) as u8;
            rgba.extend_from_slice(&[un(q[2]), un(q[1]), un(q[0]), a]);
        }
    }
    image::codecs::png::PngEncoder::new(w).write_image(&rgba, p.w, p.h, ColorType::Rgba8.into()).map_err(|e| Error::from(e.to_string()))
}

pub fn trim(p: Pixels) -> Pixels {
    let (w, h) = (p.w as usize, p.h as usize);
    let has = |x: usize, y: usize| p.bgra[(y * w + x) * 4 + 3] > 8;
    let mut l = w;
    let mut r = 0usize;
    let mut t = h;
    let mut b = 0usize;
    for y in 0..h {
        for x in 0..w {
            if has(x, y) {
                l = l.min(x);
                r = r.max(x + 1);
                t = t.min(y);
                b = b.max(y + 1);
            }
        }
    }
    if r <= l || b <= t || (r - l == w && b - t == h) {
        return p;
    }
    let nw = (r - l) as u32;
    let nh = (b - t) as u32;
    let mut bgra = Vec::with_capacity((nw * nh * 4) as usize);
    for y in t..b {
        let start = (y * w + l) * 4;
        bgra.extend_from_slice(&p.bgra[start..start + (r - l) * 4]);
    }
    Pixels { w: nw, h: nh, bgra }
}
