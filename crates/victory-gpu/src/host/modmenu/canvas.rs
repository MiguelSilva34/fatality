//! A picture with transparency made on the CPU: premultiplied RGBA8 pixels (red in the low
//! byte), filled, blended and written on under a clip rectangle.

use super::text::Font;

/// A colour, not premultiplied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rgba(pub u8, pub u8, pub u8, pub u8);

impl Rgba {
    pub(crate) const fn rgb(r: u8, g: u8, b: u8) -> Rgba {
        Rgba(r, g, b, 255)
    }
    pub(crate) const fn alpha(self, a: u8) -> Rgba {
        Rgba(self.0, self.1, self.2, a)
    }
    /// The alpha times `k` (0..=1).
    pub(crate) fn fade(self, k: f32) -> Rgba {
        Rgba(self.0, self.1, self.2, (f32::from(self.3) * k.clamp(0.0, 1.0)).round() as u8)
    }
    /// Between `self` (t = 0) and `o` (t = 1).
    pub(crate) fn mix(self, o: Rgba, t: f32) -> Rgba {
        let t = t.clamp(0.0, 1.0);
        let m = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
        Rgba(m(self.0, o.0), m(self.1, o.1), m(self.2, o.2), m(self.3, o.3))
    }
    /// Premultiplied and packed.
    pub(crate) fn pm(self) -> u32 {
        let a = u32::from(self.3);
        let m = |c: u8| (u32::from(c) * a + 127) / 255;
        m(self.0) | m(self.1) << 8 | m(self.2) << 16 | a << 24
    }
}

/// `s` over `d`, both premultiplied.
#[inline]
pub(crate) fn over(d: u32, s: u32) -> u32 {
    let sa = s >> 24;
    if sa == 255 {
        return s;
    }
    if sa == 0 {
        return d;
    }
    let inv = 255 - sa;
    let mut rb = (d & 0x00ff_00ff) * inv + 0x0080_0080;
    rb = ((rb + ((rb >> 8) & 0x00ff_00ff)) >> 8) & 0x00ff_00ff;
    let mut ag = ((d >> 8) & 0x00ff_00ff) * inv + 0x0080_0080;
    ag = (ag + ((ag >> 8) & 0x00ff_00ff)) & 0xff00_ff00;
    s.wrapping_add(rb | ag)
}

/// `c` (premultiplied) times `k` / 255.
#[inline]
fn scale(c: u32, k: u32) -> u32 {
    let mut rb = (c & 0x00ff_00ff) * k + 0x0080_0080;
    rb = ((rb + ((rb >> 8) & 0x00ff_00ff)) >> 8) & 0x00ff_00ff;
    let mut ag = ((c >> 8) & 0x00ff_00ff) * k + 0x0080_0080;
    ag = (ag + ((ag >> 8) & 0x00ff_00ff)) & 0xff00_ff00;
    rb | ag
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub(crate) const fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }
    pub(crate) fn right(&self) -> i32 {
        self.x + self.w
    }
    pub(crate) fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub(crate) fn and(&self, o: &Rect) -> Rect {
        let (x0, y0) = (self.x.max(o.x), self.y.max(o.y));
        let (x1, y1) = (self.right().min(o.right()), self.bottom().min(o.bottom()));
        Rect::new(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
    }
}

pub(crate) struct Canvas {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
    clip: Rect,
}

impl Canvas {
    pub(crate) fn new(w: i32, h: i32) -> Canvas {
        Canvas { w, h, px: vec![0; (w.max(0) * h.max(0)) as usize], clip: Rect::new(0, 0, w, h) }
    }
    pub(crate) fn clip(&mut self, r: Rect) {
        self.clip = r.and(&Rect::new(0, 0, self.w, self.h));
    }
    pub(crate) fn unclip(&mut self) {
        self.clip = Rect::new(0, 0, self.w, self.h);
    }
    /// Clears `r` to transparent.
    pub(crate) fn clear(&mut self, r: Rect) {
        let r = r.and(&Rect::new(0, 0, self.w, self.h));
        if r.w <= 0 || r.h <= 0 {
            return;
        }
        for y in r.y..r.bottom() {
            let at = (y * self.w + r.x) as usize;
            self.px[at..at + r.w as usize].fill(0);
        }
    }
    /// Rows `y0..y1` from `from` (a canvas of the same width).
    pub(crate) fn copy_rows(&mut self, from: &[u32], y0: i32, y1: i32) {
        let (a, b) = ((y0.max(0) * self.w) as usize, (y1.min(self.h) * self.w) as usize);
        if a < b && b <= from.len() {
            self.px[a..b].copy_from_slice(&from[a..b]);
        }
    }

    pub(crate) fn fill(&mut self, r: Rect, c: Rgba) {
        let r = r.and(&self.clip);
        if r.w <= 0 || r.h <= 0 {
            return;
        }
        let s = c.pm();
        for y in r.y..r.bottom() {
            let at = (y * self.w + r.x) as usize;
            let row = &mut self.px[at..at + r.w as usize];
            if s >> 24 == 255 {
                row.fill(s);
            } else {
                for p in row {
                    *p = over(*p, s);
                }
            }
        }
    }

    /// A rectangle whose colour goes from `a` (left) to `b` (right).
    pub(crate) fn gradient(&mut self, r: Rect, a: Rgba, b: Rgba) {
        let cl = r.and(&self.clip);
        if cl.w <= 0 || cl.h <= 0 {
            return;
        }
        let cols: Vec<u32> = (cl.x..cl.right()).map(|x| a.mix(b, (x - r.x) as f32 / (r.w.max(2) - 1) as f32).pm()).collect();
        for y in cl.y..cl.bottom() {
            let at = (y * self.w + cl.x) as usize;
            for (p, &s) in self.px[at..at + cl.w as usize].iter_mut().zip(&cols) {
                *p = over(*p, s);
            }
        }
    }

    /// One pixel with `cover` (0..=255) of `s` (premultiplied).
    #[inline]
    fn dot(&mut self, x: i32, y: i32, s: u32, cover: u32) {
        if x < self.clip.x || y < self.clip.y || x >= self.clip.right() || y >= self.clip.bottom() || cover == 0 {
            return;
        }
        let p = &mut self.px[(y * self.w + x) as usize];
        *p = over(*p, if cover >= 255 { s } else { scale(s, cover) });
    }

    /// A rectangle with round corners of radius `rad` (pixels), smooth edges.
    pub(crate) fn round(&mut self, r: Rect, rad: f32, c: Rgba) {
        let rad = rad.min(r.w as f32 / 2.0).min(r.h as f32 / 2.0).max(0.0);
        let ri = rad.ceil() as i32;
        if ri == 0 {
            return self.fill(r, c);
        }
        // The middle band and the side bands, plain.
        self.fill(Rect::new(r.x, r.y + ri, r.w, r.h - 2 * ri), c);
        self.fill(Rect::new(r.x + ri, r.y, r.w - 2 * ri, ri), c);
        self.fill(Rect::new(r.x + ri, r.bottom() - ri, r.w - 2 * ri, ri), c);
        // The four corners, by distance from their centres.
        let s = c.pm();
        let corners = [
            (r.x, r.y, r.x as f32 + rad, r.y as f32 + rad),
            (r.right() - ri, r.y, r.right() as f32 - rad, r.y as f32 + rad),
            (r.x, r.bottom() - ri, r.x as f32 + rad, r.bottom() as f32 - rad),
            (r.right() - ri, r.bottom() - ri, r.right() as f32 - rad, r.bottom() as f32 - rad),
        ];
        for (x0, y0, cx, cy) in corners {
            for y in y0..y0 + ri {
                for x in x0..x0 + ri {
                    let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                    let d = (dx * dx + dy * dy).sqrt();
                    let k = (rad + 0.5 - d).clamp(0.0, 1.0);
                    self.dot(x, y, s, (k * 255.0) as u32);
                }
            }
        }
    }

    /// A disc of radius `rad` centred on (cx, cy).
    pub(crate) fn disc(&mut self, cx: f32, cy: f32, rad: f32, c: Rgba) {
        let s = c.pm();
        let (x0, x1) = ((cx - rad - 1.0).floor() as i32, (cx + rad + 1.0).ceil() as i32);
        let (y0, y1) = ((cy - rad - 1.0).floor() as i32, (cy + rad + 1.0).ceil() as i32);
        for y in y0..y1 {
            for x in x0..x1 {
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                let k = (rad + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
                self.dot(x, y, s, (k * 255.0) as u32);
            }
        }
    }

    /// A filled polygon (even-odd), 4 × 4 samples a pixel.
    pub(crate) fn poly(&mut self, pts: &[(f32, f32)], c: Rgba) {
        if pts.len() < 3 {
            return;
        }
        let s = c.pm();
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for &(x, y) in pts {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
        let inside = |px: f32, py: f32| {
            let mut odd = false;
            let mut j = pts.len() - 1;
            for i in 0..pts.len() {
                let ((xi, yi), (xj, yj)) = (pts[i], pts[j]);
                if (yi > py) != (yj > py) && px < (xj - xi) * (py - yi) / (yj - yi) + xi {
                    odd = !odd;
                }
                j = i;
            }
            odd
        };
        for y in y0.floor() as i32..y1.ceil() as i32 {
            for x in x0.floor() as i32..x1.ceil() as i32 {
                let mut n = 0;
                for sy in 0..4 {
                    for sx in 0..4 {
                        if inside(x as f32 + (sx as f32 + 0.5) / 4.0, y as f32 + (sy as f32 + 0.5) / 4.0) {
                            n += 1;
                        }
                    }
                }
                self.dot(x, y, s, n * 255 / 16);
            }
        }
    }

    /// A five-pointed star of outer radius `rad` centred on (cx, cy).
    pub(crate) fn star(&mut self, cx: f32, cy: f32, rad: f32, c: Rgba) {
        let pts: Vec<(f32, f32)> = (0..10)
            .map(|i| {
                let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
                let r = if i % 2 == 0 { rad } else { rad * 0.45 };
                (cx + r * a.cos(), cy + r * a.sin())
            })
            .collect();
        // Non-zero would fill the middle too; a star's points never cross, so even-odd is right.
        self.poly(&pts, c);
    }

    /// Text with its cell's top at `y`, from the pen at `x`: the pen's end.
    pub(crate) fn text(&mut self, font: &Font, x: i32, y: i32, s: &str, c: Rgba) -> i32 {
        let mut pen = x;
        let ca = u32::from(c.3);
        let solid = Rgba(c.0, c.1, c.2, 255).pm();
        for ch in s.chars() {
            let g = font.glyph(ch);
            let gx = pen + g.x0;
            if g.w > 0 && gx + g.w > self.clip.x && gx < self.clip.right() {
                let (cx0, cx1) = (gx.max(self.clip.x), (gx + g.w).min(self.clip.right()));
                let (cy0, cy1) = (y.max(self.clip.y), (y + g.h).min(self.clip.bottom()));
                for yy in cy0..cy1 {
                    let row = &g.cov[((yy - y) * g.w) as usize..];
                    let line = (yy * self.w) as usize;
                    for xx in cx0..cx1 {
                        let cov = u32::from(row[(xx - gx) as usize]);
                        if cov == 0 {
                            continue;
                        }
                        let k = (cov * ca + 127) / 255;
                        let p = &mut self.px[line + xx as usize];
                        *p = over(*p, if k >= 255 { solid } else { scale(solid, k) });
                    }
                }
            }
            pen += g.adv;
            if pen > self.clip.right() + font.height * 2 {
                break;
            }
        }
        pen
    }

    /// Text ending at `right`: where it starts.
    pub(crate) fn text_right(&mut self, font: &Font, right: i32, y: i32, s: &str, c: Rgba) -> i32 {
        let x = right - font.width(s);
        self.text(font, x, y, s, c);
        x
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blending_is_premultiplied_over() {
        let red = Rgba(255, 0, 0, 255).pm();
        assert_eq!(red, 0xff00_00ff);
        assert_eq!(over(0, red), red);
        assert_eq!(over(red, 0), red);
        let half_blue = Rgba(0, 0, 255, 128).pm();
        let mixed = over(red, half_blue);
        let (r, b, a) = (mixed & 0xff, (mixed >> 16) & 0xff, mixed >> 24);
        assert!((126..=128).contains(&r), "{r}");
        assert_eq!(b, 128);
        assert_eq!(a, 255);
        // Over transparent: the colour itself.
        assert_eq!(over(0, half_blue), half_blue);
    }

    #[test]
    fn shapes_off_the_canvas_draw_nothing() {
        let mut c = Canvas::new(40, 20);
        for r in [Rect::new(60, 19, 10, 5), Rect::new(-30, 0, 10, 5), Rect::new(0, 25, 10, 5), Rect::new(5, 5, 0, 0)] {
            c.fill(r, Rgba::rgb(255, 255, 255));
            c.clear(r);
            c.gradient(r, Rgba::rgb(255, 0, 0), Rgba::rgb(0, 0, 255));
        }
        assert!(c.px.iter().all(|&p| p == 0));
    }

    #[test]
    fn shapes_stay_in_the_clip() {
        let mut c = Canvas::new(40, 20);
        c.clip(Rect::new(5, 5, 10, 10));
        c.fill(Rect::new(0, 0, 40, 20), Rgba::rgb(255, 255, 255));
        assert_eq!(c.px.iter().filter(|&&p| p != 0).count(), 100);
        c.unclip();
        c.clear(Rect::new(0, 0, 40, 20));
        c.round(Rect::new(2, 2, 20, 10), 4.0, Rgba::rgb(10, 20, 30));
        assert_eq!(c.px[0], 0);
        assert_eq!(c.px[(6 * 40 + 10) as usize], Rgba::rgb(10, 20, 30).pm(), "the middle is full");
        assert!(c.px[(2 * 40 + 2) as usize] >> 24 < 128, "a corner is cut");
        c.disc(30.0, 10.0, 4.0, Rgba::rgb(255, 0, 0));
        assert_eq!(c.px[(10 * 40 + 30) as usize], Rgba::rgb(255, 0, 0).pm());
        c.star(30.0, 10.0, 6.0, Rgba::rgb(0, 255, 0));
        c.gradient(Rect::new(0, 15, 40, 5), Rgba::rgb(0, 0, 0), Rgba::rgb(255, 255, 255));
        assert_eq!(c.px[(16 * 40) as usize] & 0xff, 0);
        assert_eq!(c.px[(16 * 40 + 39) as usize] & 0xff, 255);
    }

    #[test]
    fn text_is_laid_and_clipped() {
        let f = Font::dots(1);
        let mut c = Canvas::new(30, 12);
        let end = c.text(&f, 0, 0, "AB", Rgba::rgb(255, 255, 255));
        assert_eq!(end, 12);
        assert!(c.px.iter().any(|&p| p != 0));
        c.clear(Rect::new(0, 0, 30, 12));
        c.clip(Rect::new(0, 0, 3, 12));
        c.text(&f, 0, 0, "W", Rgba::rgb(255, 255, 255));
        assert!(c.px.iter().enumerate().all(|(i, &p)| p == 0 || (i as i32 % 30) < 3));
    }
}
