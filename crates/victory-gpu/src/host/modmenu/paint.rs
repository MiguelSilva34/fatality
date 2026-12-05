//! What the menu looks like: the panel (header, breadcrumbs, list, hint, keys), the notices and
//! the info widget, painted into one sheet whose parts the presenter lays on the picture.
//!
//! Sizes are in units of a 540-line picture; `rs` pixels a unit. The parts that never move
//! (shadow, background, header, footer) are painted once into `base`; a repaint copies them and
//! paints the rest, so a frame of an animation stays well under a millisecond.

use std::time::Instant;

use super::canvas::{Canvas, Rect, Rgba};
use super::text::Font;
use crate::modmenu_api::{Badge, Kind, Row, Tone};

/// Shadow margin around the panel.
pub(crate) const M: f32 = 8.0;
pub(crate) const PW: f32 = 300.0;
pub(crate) const HEAD: f32 = 46.0;
pub(crate) const CRUMB: f32 = 18.0;
pub(crate) const ROW: f32 = 18.0;
pub(crate) const SHOWN: usize = 11;
pub(crate) const HINT: f32 = 17.0;
pub(crate) const FOOT: f32 = 18.0;
pub(crate) const PH: f32 = HEAD + CRUMB + ROW * SHOWN as f32 + HINT + FOOT;
/// A notice, and how many are shown at once.
pub(crate) const TW: f32 = 232.0;
pub(crate) const TH: f32 = 30.0;
pub(crate) const TOASTS: usize = 3;
/// The info widget's strip (its text is right-aligned in it).
pub(crate) const WW: f32 = 340.0;
pub(crate) const WH: f32 = 18.0;

pub(crate) struct Theme {
    pub accent: Rgba,
    pub accent2: Rgba,
    pub bg: Rgba,
    pub band: Rgba,
    pub sel: Rgba,
    pub text: Rgba,
    pub dim: Rgba,
    pub on: Rgba,
    pub value: Rgba,
    pub warn: Rgba,
    pub err: Rgba,
    /// The Christmas lights (none: no lights, no snow).
    pub lights: Option<[Rgba; 3]>,
}

pub(crate) fn theme(i: usize) -> Theme {
    let base = Theme {
        accent: Rgba::rgb(214, 40, 72),
        accent2: Rgba::rgb(120, 18, 44),
        bg: Rgba(13, 15, 21, 228),
        band: Rgba(24, 27, 38, 236),
        sel: Rgba(44, 50, 70, 255),
        text: Rgba::rgb(230, 233, 240),
        dim: Rgba::rgb(128, 136, 156),
        on: Rgba::rgb(86, 214, 128),
        value: Rgba::rgb(126, 196, 255),
        warn: Rgba::rgb(255, 198, 92),
        err: Rgba::rgb(236, 84, 96),
        lights: None,
    };
    match i {
        1 => Theme { accent: Rgba::rgb(40, 180, 240), accent2: Rgba::rgb(14, 62, 120), sel: Rgba(34, 56, 76, 255), ..base },
        2 => Theme { accent: Rgba::rgb(255, 44, 150), accent2: Rgba::rgb(255, 116, 6), bg: Rgba(21, 10, 31, 228), band: Rgba(30, 16, 42, 236), sel: Rgba(58, 30, 70, 255), ..base },
        3 => Theme {
            accent: Rgba::rgb(206, 32, 52),
            accent2: Rgba::rgb(18, 104, 58),
            sel: Rgba(46, 56, 52, 255),
            lights: Some([Rgba::rgb(255, 70, 70), Rgba::rgb(80, 230, 120), Rgba::rgb(255, 204, 80)]),
            ..base
        },
        _ => base,
    }
}

pub(crate) struct Fonts {
    pub body: Font,
    pub bold: Font,
    pub small: Font,
    pub banner: Font,
    /// The system's letters (else the dot letters).
    pub system: bool,
}

impl Fonts {
    pub(crate) fn new(rs: i32) -> Fonts {
        let px = |u: f32| (u * rs as f32).round() as i32;
        let sys = (|| {
            Some(Fonts {
                body: Font::system("Segoe UI", px(11.0), 400, false)?,
                bold: Font::system("Segoe UI Semibold", px(11.0), 600, false)?,
                small: Font::system("Segoe UI", px(9.0), 400, false)?,
                banner: Font::system("Segoe UI Black", px(25.0), 900, true)?,
                system: true,
            })
        })();
        sys.unwrap_or_else(|| Fonts { body: Font::dots(rs), bold: Font::dots(rs), small: Font::dots(rs), banner: Font::dots(rs * 3), system: false })
    }
}

/// Where each part lies in the sheet, in pixels.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Layout {
    pub rs: i32,
    pub sheet: (i32, i32),
    pub panel: Rect,
    pub toasts: [Rect; TOASTS],
    pub widget: Rect,
}

impl Layout {
    pub(crate) fn new(rs: i32) -> Layout {
        let p = |u: f32| (u * rs as f32).round() as i32;
        let panel = Rect::new(0, 0, p(PW + 2.0 * M), p(PH + 2.0 * M));
        let mut y = panel.h;
        let toasts = std::array::from_fn(|_| {
            let r = Rect::new(0, y, p(TW), p(TH));
            y += r.h;
            r
        });
        let widget = Rect::new(0, y, p(WW), p(WH));
        y += widget.h;
        let w = panel.w.max(p(TW)).max(widget.w);
        Layout { rs, sheet: (w, y), panel, toasts, widget }
    }
    pub(crate) fn p(&self, u: f32) -> i32 {
        (u * self.rs as f32).round() as i32
    }
    /// The panel's inside (no shadow margin).
    pub(crate) fn inner(&self) -> Rect {
        Rect::new(self.p(M), self.p(M), self.p(PW), self.p(PH))
    }
    pub(crate) fn list(&self) -> Rect {
        let i = self.inner();
        Rect::new(i.x, i.y + self.p(HEAD + CRUMB), i.w, self.p(ROW * SHOWN as f32))
    }
    pub(crate) fn header(&self) -> Rect {
        let i = self.inner();
        Rect::new(i.x, i.y, i.w, self.p(HEAD))
    }
}

/// A list as shown: its rows, the one picked, how far it is scrolled.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct List {
    pub rows: Vec<Row>,
    pub at: usize,
}

/// What a repaint of the panel shows.
pub(crate) struct Scene<'a> {
    pub path: &'a [String],
    pub list: &'a List,
    /// The selection bar's place, in rows (animated).
    pub bar: f32,
    /// The first row shown (animated).
    pub scroll: f32,
    /// The list's horizontal place (a page sliding in), in pixels.
    pub dx: i32,
    /// The page sliding out, its scroll and place.
    pub out: Option<(&'a List, f32, i32)>,
    /// A switch's knob, by row (0 off .. 1 on), while one moves.
    pub knob: &'a dyn Fn(usize, bool) -> f32,
    pub hint: &'a str,
    pub note: &'a str,
}

pub(crate) struct Painter {
    pub lay: Layout,
    pub fonts: Fonts,
    pub theme: usize,
    pub sheet: Canvas,
    /// The panel's still parts.
    base: Vec<u32>,
}

/// The vertical place of a font's cell centred (by its capitals) in a band.
fn mid(font: &Font, top: i32, h: i32) -> i32 {
    let cap = (font.ascent as f32 * 0.72).round() as i32;
    top + (h + cap) / 2 - font.ascent
}

impl Painter {
    pub(crate) fn new(rs: i32, theme_index: usize) -> Painter {
        let lay = Layout::new(rs);
        let mut p = Painter { lay, fonts: Fonts::new(rs), theme: theme_index, sheet: Canvas::new(lay.sheet.0, lay.sheet.1), base: Vec::new() };
        p.make_base();
        p
    }

    pub(crate) fn set_theme(&mut self, i: usize) {
        if i != self.theme {
            self.theme = i;
            self.make_base();
        }
    }

    /// The panel's still parts into `base`.
    fn make_base(&mut self) {
        let t = theme(self.theme);
        let lay = self.lay;
        let c = &mut self.sheet;
        c.unclip();
        c.clear(lay.panel);
        let i = lay.inner();
        let p = |u: f32| lay.p(u);
        // A soft shadow.
        for k in (1..=6).rev() {
            let g = p(k as f32);
            c.round(Rect::new(i.x - g, i.y - g + p(2.0), i.w + 2 * g, i.h + 2 * g), p(6.0) as f32 + g as f32, Rgba(0, 0, 0, (7 - k) as u8 * 7));
        }
        c.round(i, p(6.0) as f32, t.bg);
        // The header: the accent's gradient, a light line at its foot.
        let h = lay.header();
        c.clip(i);
        c.round(Rect::new(h.x, h.y, h.w, h.h + p(8.0)), p(6.0) as f32, t.accent);
        c.clip(h);
        c.gradient(h, t.accent, t.accent2);
        // A sheen across the header's upper half.
        c.fill(Rect::new(h.x, h.y, h.w, h.h / 2), Rgba(255, 255, 255, 14));
        c.unclip();
        c.fill(Rect::new(h.x, h.bottom() - p(1.0).max(1), h.w, p(1.0).max(1)), Rgba(255, 255, 255, 60));
        let f = &self.fonts;
        let by = mid(&f.banner, h.y, h.h);
        c.text(&f.banner, h.x + p(13.0), by + p(1.0), "FATALITY", Rgba(0, 0, 0, 110));
        c.text(&f.banner, h.x + p(12.0), by, "FATALITY", Rgba::rgb(255, 255, 255));
        let right = h.right() - p(12.0);
        c.text_right(&f.small, right, h.y + p(10.0), "MOD MENU", Rgba(255, 255, 255, 230));
        c.text_right(&f.small, right, h.y + p(23.0), if t.lights.is_some() { "v2 · Noël 2026" } else { "v2" }, Rgba(255, 255, 255, 150));
        // The breadcrumbs' band, the hint's band, the keys.
        let cy = h.bottom();
        c.fill(Rect::new(i.x, cy, i.w, p(CRUMB)), t.band);
        c.fill(Rect::new(i.x, cy + p(CRUMB) - 1, i.w, 1), Rgba(255, 255, 255, 18));
        let list = lay.list();
        let hy = list.bottom();
        c.fill(Rect::new(i.x, hy, i.w, 1), Rgba(255, 255, 255, 18));
        let fy = hy + p(HINT);
        c.clip(i);
        c.round(Rect::new(i.x, fy, i.w, p(FOOT) + p(6.0)), p(6.0) as f32, t.band);
        c.fill(Rect::new(i.x, fy, i.w, p(6.0)), t.band);
        c.unclip();
        let mut x = i.x + p(10.0);
        for (key, what) in [("↑↓", "Choisir"), ("Entrée", "OK"), ("Échap", "Retour"), ("Tab", "Chercher"), ("F", "Favori")] {
            x = chip(c, &f.small, x, fy, p(FOOT), lay.rs, key, t.dim) + p(4.0);
            x = c.text(&f.small, x, mid(&f.small, fy, p(FOOT)), what, t.dim) + p(9.0);
        }
        self.base = c.px[..(lay.panel.bottom() * c.w) as usize].to_vec();
    }

    /// Repaints the whole panel.
    pub(crate) fn panel(&mut self, s: &Scene, now: Instant) {
        let t = theme(self.theme);
        let lay = self.lay;
        let p = |u: f32| lay.p(u);
        let c = &mut self.sheet;
        c.unclip();
        c.copy_rows(&self.base, lay.panel.y, lay.panel.bottom());
        let f = &self.fonts;
        let i = lay.inner();
        // Breadcrumbs, the last one bright; the counter on the right.
        let cy = lay.header().bottom();
        let total = s.list.rows.len();
        let counter = if total == 0 { "0 / 0".to_owned() } else { format!("{} / {}", s.list.at.min(total - 1) + 1, total) };
        let right = i.right() - p(12.0);
        let ty = mid(&f.small, cy, p(CRUMB));
        let cx = c.text_right(&f.small, right, ty, &counter, t.dim);
        let room = cx - p(12.0) - (i.x + p(12.0));
        let sep = " › ";
        let mut shown: Vec<&str> = s.path.iter().map(String::as_str).collect();
        let width = |v: &[&str]| f.small.width(&v.join(sep));
        let mut cut = false;
        while shown.len() > 1 && width(&shown) + f.small.width("… › ") > room {
            shown.remove(0);
            cut = true;
        }
        let mut x = i.x + p(12.0);
        if cut {
            x = c.text(&f.small, x, ty, "… › ", t.dim);
        }
        for (k, part) in shown.iter().enumerate() {
            let last = k + 1 == shown.len();
            let text = if last { f.small.fit(part, room - (x - i.x - p(12.0))) } else { (*part).to_owned() };
            x = c.text(&f.small, x, ty, &text, if last { t.text } else { t.dim });
            if !last {
                x = c.text(&f.small, x, ty, sep, t.dim.fade(0.7));
            }
        }
        // The list (and the one sliding out).
        let list = lay.list();
        c.clip(list);
        if let Some((old, scroll, dx)) = s.out {
            paint_list(c, f, &t, &lay, old, old.at as f32, scroll, dx, &|_, on| if on { 1.0 } else { 0.0 });
        }
        paint_list(c, f, &t, &lay, s.list, s.bar, s.scroll, s.dx, s.knob);
        c.unclip();
        // The scroll bar.
        if total > SHOWN {
            let track = Rect::new(i.right() - p(4.0), list.y + p(3.0), p(2.0).max(2), list.h - p(6.0));
            c.fill(track, Rgba(255, 255, 255, 16));
            let h = ((track.h as f32 * SHOWN as f32 / total as f32) as i32).max(p(10.0));
            let y = track.y + ((track.h - h) as f32 * (s.scroll / (total - SHOWN) as f32).clamp(0.0, 1.0)) as i32;
            c.round(Rect::new(track.x, y, track.w, h), track.w as f32 / 2.0, t.accent.fade(0.9));
        }
        // The hint (else the last note).
        let hy = list.bottom();
        let (text, colour) = if !s.hint.is_empty() { (s.hint, t.dim) } else { (s.note, t.warn) };
        let text = f.small.fit(text, i.w - p(24.0));
        c.text(&f.small, i.x + p(12.0), mid(&f.small, hy, p(HINT)), &text, colour);
        self.header_anim(now, false);
    }

    /// The header's snow and lights (the Christmas theme): repainted alone at most 30 times a
    /// second while the menu is shown. With `alone`, the header's still parts are put back first.
    pub(crate) fn header_anim(&mut self, now: Instant, alone: bool) {
        let t = theme(self.theme);
        let Some(lights) = t.lights else { return };
        let lay = self.lay;
        let h = lay.header();
        let c = &mut self.sheet;
        if alone {
            c.copy_rows(&self.base, h.y, h.bottom());
        }
        let secs = clock(now);
        c.clip(Rect::new(h.x, h.y, h.w, h.h - 1));
        if crate::modmenu_api::SNOW.load(std::sync::atomic::Ordering::Relaxed) {
            for k in 0..22u32 {
                let r = hash(k);
                let speed = 6.0 + 10.0 * frac(r, 8);
                let fall = HEAD + 8.0;
                let y = ((secs * speed + frac(r, 16) * fall) % fall) - 4.0;
                let x = frac(r, 0) * PW + (secs * (0.7 + frac(r, 24)) + k as f32).sin() * 4.0;
                let size = 0.7 + 0.8 * frac(r, 4);
                c.disc(h.x as f32 + x * lay.rs as f32, h.y as f32 + y * lay.rs as f32, size * lay.rs as f32, Rgba(255, 255, 255, 150 + (frac(r, 12) * 90.0) as u8));
            }
        }
        // A string of lights along the header's foot, each going out in turn.
        let n = 11;
        let foot = h.bottom() as f32 - lay.p(3.0) as f32;
        let step = h.w as f32 / n as f32;
        let lit = (secs / 0.45) as u32;
        for k in 0..n {
            let x = h.x as f32 + step * (k as f32 + 0.5);
            let sag = ((k as f32 + 0.5) / n as f32 * std::f32::consts::PI * 4.0).sin().abs() * lay.p(2.0) as f32;
            let colour = lights[k as usize % 3];
            let on = !(k + lit).is_multiple_of(4);
            let rad = lay.p(2.2) as f32;
            if on {
                c.disc(x, foot - sag, rad * 2.2, colour.alpha(45));
            }
            c.disc(x, foot - sag, rad, if on { colour } else { colour.mix(Rgba::rgb(40, 40, 40), 0.7) });
        }
        c.unclip();
    }

    /// A notice into slot `k`.
    pub(crate) fn toast(&mut self, k: usize, text: &str, tone: Tone) {
        let t = theme(self.theme);
        let lay = self.lay;
        let r = lay.toasts[k];
        let p = |u: f32| lay.p(u);
        let c = &mut self.sheet;
        c.unclip();
        c.clear(r);
        let card = Rect::new(r.x + p(2.0), r.y + p(2.0), r.w - p(4.0), r.h - p(6.0));
        c.round(Rect::new(card.x, card.y + p(1.5), card.w, card.h), p(5.0) as f32, Rgba(0, 0, 0, 70));
        c.round(card, p(5.0) as f32, Rgba(20, 23, 32, 240));
        let colour = match tone {
            Tone::Ok => t.on,
            Tone::Info => t.value,
            Tone::Warn => t.warn,
            Tone::Err => t.err,
        };
        c.clip(card);
        c.round(Rect::new(card.x, card.y, p(7.0), card.h), p(5.0) as f32, colour);
        c.fill(Rect::new(card.x + p(3.0), card.y, p(4.0), card.h), Rgba(20, 23, 32, 255));
        c.unclip();
        c.disc((card.x + p(15.0)) as f32, (card.y + card.h / 2) as f32, p(3.0) as f32, colour);
        let f = &self.fonts;
        let text = f.body.fit(text, card.w - p(32.0));
        c.text(&f.body, card.x + p(24.0), mid(&f.body, card.y, card.h), &text, t.text);
    }

    /// The info widget's line, right-aligned in its strip.
    pub(crate) fn widget(&mut self, text: &str) {
        let t = theme(self.theme);
        let lay = self.lay;
        let r = lay.widget;
        let p = |u: f32| lay.p(u);
        let c = &mut self.sheet;
        c.unclip();
        c.clear(r);
        let f = &self.fonts;
        let text = f.small.fit(text, r.w - p(16.0));
        let w = f.small.width(&text) + p(16.0);
        let card = Rect::new(r.right() - w, r.y + p(1.0), w, r.h - p(2.0));
        c.round(card, p(4.0) as f32, Rgba(13, 15, 21, 200));
        c.fill(Rect::new(card.x + p(4.0), card.bottom() - 1, card.w - p(8.0), 1), t.accent.fade(0.8));
        c.text(&f.small, card.x + p(8.0), mid(&f.small, card.y, card.h), &text, t.text);
    }
}

/// A key drawn as a chip: where it ends.
#[allow(clippy::too_many_arguments)]
fn chip(c: &mut Canvas, f: &Font, x: i32, band: i32, band_h: i32, rs: i32, key: &str, colour: Rgba) -> i32 {
    let w = f.width(key) + 6 * rs;
    let h = (f.ascent as f32 * 0.72) as i32 + 6 * rs;
    let y = band + (band_h - h) / 2;
    c.round(Rect::new(x, y, w, h), 2.0 * rs as f32, Rgba(255, 255, 255, 26));
    c.text(f, x + 3 * rs, mid(f, y, h), key, colour.mix(Rgba::rgb(255, 255, 255), 0.4));
    x + w
}

/// The rows of `l`, the bar at `bar` rows, scrolled to `scroll`, moved `dx` pixels.
#[allow(clippy::too_many_arguments)]
fn paint_list(c: &mut Canvas, f: &Fonts, t: &Theme, lay: &Layout, l: &List, bar: f32, scroll: f32, dx: i32, knob: &dyn Fn(usize, bool) -> f32) {
    let p = |u: f32| lay.p(u);
    let list = lay.list();
    let rh = p(ROW);
    let top = |k: f32| list.y + ((k - scroll) * rh as f32).round() as i32;
    let (x0, x1) = (list.x + dx, list.right() + dx);
    // The bar: a lighter row, an accent line on its left.
    if !l.rows.is_empty() {
        let y = top(bar);
        c.round(Rect::new(x0 + p(4.0), y + p(1.0), list.w - p(8.0), rh - p(2.0)), p(3.0) as f32, t.sel);
        c.round(Rect::new(x0 + p(4.0), y + p(3.0), p(3.0), rh - p(6.0)), p(1.5) as f32, t.accent);
    }
    let first = scroll.floor().max(0.0) as usize;
    for (k, row) in l.rows.iter().enumerate().skip(first).take(SHOWN + 1) {
        let y = top(k as f32);
        if y >= list.bottom() || y + rh <= list.y {
            continue;
        }
        let picked = k == l.at;
        let font = if picked { &f.bold } else { &f.body };
        let ty = mid(font, y, rh);
        let mut right = x1 - p(14.0);
        let kind = row.shown_kind();
        let fg = if row.disabled {
            t.dim.fade(0.75)
        } else if picked {
            Rgba::rgb(255, 255, 255)
        } else {
            t.text
        };
        // The right side first (it says how much room the label has).
        match row.badge {
            Badge::None => {}
            b => {
                let (text, colour) = match b {
                    Badge::New => ("NEW", t.accent),
                    Badge::Soon => ("SOON", t.dim),
                    _ => ("EXP", t.warn),
                };
                let w = f.small.width(text) + p(8.0);
                let h = p(11.0);
                let r = Rect::new(right - w, y + (rh - h) / 2, w, h);
                c.round(r, p(3.0) as f32, colour.alpha(if b == Badge::Soon { 60 } else { 210 }));
                c.text(&f.small, r.x + p(4.0), mid(&f.small, r.y, r.h), text, if b == Badge::Soon { t.dim } else { Rgba::rgb(255, 255, 255) });
                right = r.x - p(6.0);
            }
        }
        if !row.disabled || row.badge == Badge::None {
            match kind {
                Kind::Toggle(on) => {
                    let k = knob(k, on);
                    let (w, h) = (p(22.0), p(11.0));
                    let r = Rect::new(right - w, y + (rh - h) / 2, w, h);
                    let track = t.dim.alpha(90).mix(t.on, k);
                    c.round(r, h as f32 / 2.0, track);
                    let d = (h - p(3.0)) as f32;
                    let kx = r.x as f32 + h as f32 / 2.0 + (w - h) as f32 * k;
                    c.disc(kx, r.y as f32 + h as f32 / 2.0, d / 2.0, Rgba::rgb(255, 255, 255));
                    right = r.x - p(6.0);
                }
                Kind::Slider(at) => {
                    let w = p(56.0);
                    let r = Rect::new(right - w, y + rh / 2 - p(1.5), w, p(3.0).max(2));
                    c.round(r, r.h as f32 / 2.0, Rgba(255, 255, 255, 40));
                    let fw = ((w as f32) * at.clamp(0.0, 1.0)).round() as i32;
                    c.round(Rect::new(r.x, r.y, fw.max(r.h), r.h), r.h as f32 / 2.0, if picked { t.accent } else { t.accent.fade(0.7) });
                    c.disc((r.x + fw) as f32, (r.y + r.h / 2) as f32, p(3.5) as f32, Rgba::rgb(255, 255, 255));
                    right = r.x - p(8.0);
                    right = c.text_right(&f.small, right, mid(&f.small, y, rh), &row.value, if picked { Rgba::rgb(255, 255, 255) } else { t.value }) - p(6.0);
                }
                Kind::Choice => {
                    let chev = if picked { t.accent.mix(Rgba::rgb(255, 255, 255), 0.3) } else { t.dim };
                    right = c.text_right(&f.body, right, ty, "›", chev) - p(4.0);
                    right = c.text_right(&f.body, right, ty, &row.value, if picked { Rgba::rgb(255, 255, 255) } else { t.value }) - p(4.0);
                    right = c.text_right(&f.body, right, ty, "‹", chev) - p(6.0);
                }
                Kind::Link => {
                    right = c.text_right(&f.body, right, ty, "›", if picked { Rgba::rgb(255, 255, 255) } else { t.dim }) - p(6.0);
                }
                Kind::Input => {
                    let w = list.w - p(28.0);
                    let r = Rect::new(x0 + p(14.0), y + p(2.0), w, rh - p(4.0));
                    c.round(r, p(3.0) as f32, Rgba(0, 0, 0, 120));
                    let text = if row.value.is_empty() { "Tapez pour chercher…" } else { row.value.as_str() };
                    let end = c.text(&f.body, r.x + p(6.0), mid(&f.body, r.y, r.h), text, if row.value.is_empty() { t.dim } else { t.text });
                    let caret_x = if row.value.is_empty() { r.x + p(6.0) } else { end + p(1.0) };
                    c.fill(Rect::new(caret_x, r.y + p(3.0), p(1.0).max(1), r.h - p(6.0)), t.accent);
                    continue;
                }
                Kind::Action | Kind::Auto => {
                    if !row.value.is_empty() {
                        right = c.text_right(&f.small, right, mid(&f.small, y, rh), &row.value, t.dim) - p(6.0);
                    }
                }
            }
        }
        if row.fav {
            c.star((right - p(4.0)) as f32, (y + rh / 2) as f32, p(4.5) as f32, t.warn);
            right -= p(12.0);
        }
        let x = x0 + p(14.0);
        let label = font.fit(&row.label, right - x);
        c.text(font, x, ty, &label, fg);
    }
}

/// Seconds since the menu started (for the header's snow and lights).
fn clock(now: Instant) -> f32 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    now.saturating_duration_since(*START.get_or_init(|| now)).as_secs_f32()
}

fn hash(k: u32) -> u32 {
    let mut x = k.wrapping_mul(0x9e37_79b9) ^ 0x85eb_ca6b;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2c1b_3c6d);
    x ^= x >> 12;
    x
}

/// Eight bits of `r` from `shift`, as 0..1.
fn frac(r: u32, shift: u32) -> f32 {
    ((r >> shift) & 0xff) as f32 / 255.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(n: usize) -> Vec<Row> {
        (0..n)
            .map(|i| match i % 5 {
                0 => Row::new(format!("Ligne {i} à accents é"), "ON"),
                1 => Row::new(format!("Ligne {i}"), ">"),
                2 => Row::new(format!("Ligne {i}"), "x10").kind(Kind::Slider(0.4)),
                3 => Row::off(format!("Ligne {i}"), ""),
                _ => Row::new(format!("Ligne {i}"), "Forte").badge(Badge::New),
            })
            .collect()
    }

    #[test]
    fn the_sheet_holds_every_part() {
        for rs in 1..=4 {
            let l = Layout::new(rs);
            assert!(l.panel.right() <= l.sheet.0 && l.widget.bottom() <= l.sheet.1);
            for t in l.toasts {
                assert!(t.y >= l.panel.bottom() && t.right() <= l.sheet.0);
            }
            assert!(l.list().bottom() < l.inner().bottom());
        }
    }

    #[test]
    fn every_theme_paints_a_page() {
        for th in 0..crate::modmenu_api::THEMES.len() {
            let mut p = Painter::new(2, th);
            let list = List { rows: rows(30), at: 17 };
            let path = vec!["Accueil".to_owned(), "Véhicules".to_owned(), "Apparaître".to_owned()];
            let scene = Scene { path: &path, list: &list, bar: 16.5, scroll: 9.2, dx: 0, out: Some((&list, 3.0, -40)), knob: &|_, on| if on { 1.0 } else { 0.0 }, hint: "Un indice", note: "" };
            let now = Instant::now();
            p.panel(&scene, now);
            p.toast(1, "Véhicule apparu", Tone::Ok);
            p.widget("60 FPS · X 1 Y 2 Z 3");
            p.header_anim(now, true);
            let inner = p.lay.inner();
            let mid_px = p.sheet.px[((inner.y + inner.h / 2) * p.sheet.w + inner.x + inner.w / 2) as usize];
            assert!(mid_px >> 24 > 150, "the panel is mostly opaque");
            assert_eq!(p.sheet.px[0], 0, "the corner of the shadow margin is clear");
        }
    }

    /// A full repaint and a header-only one are cheap (release builds: well under a
    /// millisecond at 1080p; debug builds are far slower, so this only reports).
    #[test]
    fn repaints_are_cheap() {
        let mut p = Painter::new(2, 3);
        let list = List { rows: rows(40), at: 5 };
        let path = vec!["Accueil".to_owned(), "Joueur".to_owned()];
        let now = Instant::now();
        let n = 20;
        let t0 = Instant::now();
        for k in 0..n {
            let scene = Scene { path: &path, list: &list, bar: 5.0 - k as f32 * 0.05, scroll: 0.0, dx: 0, out: None, knob: &|_, on| if on { 1.0 } else { 0.0 }, hint: "", note: "Prêt" };
            p.panel(&scene, now);
        }
        let full = t0.elapsed() / n;
        let t1 = Instant::now();
        for _ in 0..n {
            p.header_anim(now, true);
        }
        let head = t1.elapsed() / n;
        eprintln!("mod menu repaint at 1080p: full {full:?}, header {head:?} (system letters: {})", p.fonts.system);
    }

    /// Writes the painted sheet of every theme over a test background as BMP files, for a
    /// look by eye: `FATALITY_MENU_SHOT=<folder> cargo test -p victory-gpu sheet_pictures -- --ignored`.
    #[test]
    #[ignore]
    fn sheet_pictures() {
        let Some(dir) = std::env::var_os("FATALITY_MENU_SHOT") else { return };
        for th in 0..crate::modmenu_api::THEMES.len() {
            let mut p = Painter::new(2, th);
            let mut list = List { rows: rows(30), at: 4 };
            list.rows[0].fav = true;
            let path = vec!["Accueil".to_owned(), "Véhicules".to_owned(), "Apparaître".to_owned()];
            let scene = Scene { path: &path, list: &list, bar: 4.0, scroll: 0.0, dx: 0, out: None, knob: &|_, on| if on { 1.0 } else { 0.0 }, hint: "Fait apparaître le véhicule choisi devant vous", note: "" };
            let now = Instant::now();
            p.panel(&scene, now);
            p.toast(0, "Véhicule apparu · Pegassi Zentorno", Tone::Ok);
            p.toast(1, "Météo : neige", Tone::Info);
            p.toast(2, "Pas de point sur la carte", Tone::Warn);
            p.widget("62 FPS · X -1034.2 Y 4521.8 Z 31.0 · 14:05");
            p.header_anim(now, true);
            let (w, h) = (p.sheet.w as usize, p.sheet.h as usize);
            let mut bmp = Vec::with_capacity(54 + w * h * 3);
            let row = (w * 3 + 3) & !3;
            let size = 54 + row * h;
            bmp.extend_from_slice(b"BM");
            bmp.extend_from_slice(&(size as u32).to_le_bytes());
            bmp.extend_from_slice(&[0; 4]);
            bmp.extend_from_slice(&54u32.to_le_bytes());
            bmp.extend_from_slice(&40u32.to_le_bytes());
            bmp.extend_from_slice(&(w as i32).to_le_bytes());
            bmp.extend_from_slice(&(h as i32).to_le_bytes());
            bmp.extend_from_slice(&1u16.to_le_bytes());
            bmp.extend_from_slice(&24u16.to_le_bytes());
            bmp.extend_from_slice(&[0; 24]);
            for y in (0..h).rev() {
                for x in 0..w {
                    let s = p.sheet.px[y * w + x];
                    // A street-like background: a sky gradient with checks.
                    let check = if (x / 40 + y / 40) % 2 == 0 { 30 } else { 0 };
                    let bg = [90 + check + (y * 80 / h) as u32, 120 + check, 160 + (x * 60 / w) as u32];
                    let a = s >> 24;
                    let mix = |c: usize| -> u8 { (((s >> (8 * c)) & 0xff) + bg[c] * (255 - a) / 255).min(255) as u8 };
                    bmp.extend_from_slice(&[mix(2), mix(1), mix(0)]);
                }
                bmp.resize(bmp.len() + row - w * 3, 0);
            }
            std::fs::write(std::path::Path::new(&dir).join(format!("theme{th}.bmp")), bmp).unwrap();
        }
    }
}
