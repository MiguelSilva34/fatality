//! The menu's letters: drawn once at start-up by Windows (GDI, the system's own Segoe UI, grey
//! anti-aliasing) into coverage masks, then laid on the picture by the CPU. Upper and lower
//! case, French accents, a few signs (‹ › « » · … ↑ ↓ ← →). Without GDI: the 5 × 7 dot letters
//! of `font.rs`, enlarged.

use std::collections::HashMap;

/// A letter: how far the pen moves, and its coverage mask (`w` × `h`, from the cell's top,
/// `x0` from the pen).
pub(crate) struct Glyph {
    pub adv: i32,
    pub x0: i32,
    pub w: i32,
    pub h: i32,
    pub cov: Vec<u8>,
}

pub(crate) struct Font {
    /// The cell's height (ascent + descent), in pixels.
    pub height: i32,
    /// From the cell's top to the base line.
    pub ascent: i32,
    glyphs: HashMap<char, Glyph>,
    blank: Glyph,
}

/// The letters made: ASCII, French accents, and signs the menu writes.
pub(crate) fn charset() -> impl Iterator<Item = char> {
    (' '..='~').chain("àâäáçéèêëîïíôöóùûüúÿœæÀÂÄÇÉÈÊËÎÏÔÖÙÛÜŸŒÆ«»‹›’·•…—–°×€↑↓←→".chars())
}

impl Font {
    /// The width of `s` in pixels.
    pub(crate) fn width(&self, s: &str) -> i32 {
        s.chars().map(|c| self.glyph(c).adv).sum()
    }
    pub(crate) fn glyph(&self, c: char) -> &Glyph {
        self.glyphs.get(&c).or_else(|| self.glyphs.get(&fallback(c))).unwrap_or(&self.blank)
    }
    /// `s` cut to `max` pixels, with an ellipsis when cut.
    pub(crate) fn fit(&self, s: &str, max: i32) -> String {
        if self.width(s) <= max {
            return s.to_owned();
        }
        let dots = self.glyph('…').adv;
        let mut w = 0;
        let mut out = String::new();
        for c in s.chars() {
            let a = self.glyph(c).adv;
            if w + a + dots > max {
                break;
            }
            w += a;
            out.push(c);
        }
        let trimmed = out.trim_end().len();
        out.truncate(trimmed);
        out.push('…');
        out
    }

    /// Letters made by Windows: `face` at `px` pixels (cell height), `weight` 400 regular, 600
    /// semibold, 900 black.
    #[cfg(windows)]
    pub(crate) fn system(face: &str, px: i32, weight: i32, italic: bool) -> Option<Font> {
        use windows::Win32::Foundation::SIZE;
        use windows::Win32::Graphics::Gdi::*;
        use windows::core::HSTRING;
        let px = px.max(6);
        // SAFETY: a memory DC, a font and a DIB of our own, released before returning; the DIB's
        // bits are read only while it is alive and after GdiFlush.
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return None;
            }
            let font = CreateFontW(
                -px,
                0,
                0,
                0,
                weight,
                u32::from(italic),
                0,
                0,
                DEFAULT_CHARSET,
                OUT_TT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                ANTIALIASED_QUALITY,
                0,
                &HSTRING::from(face),
            );
            if font.is_invalid() {
                let _ = DeleteDC(dc);
                return None;
            }
            let old_font = SelectObject(dc, font.into());
            let mut tm = TEXTMETRICW::default();
            let _ = GetTextMetricsW(dc, &mut tm);
            let (cw, ch) = (px * 3 + 8, tm.tmHeight.max(px));
            let pad = px;
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: cw,
                    biHeight: -ch,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let Ok(dib) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
                SelectObject(dc, old_font);
                let _ = DeleteObject(font.into());
                let _ = DeleteDC(dc);
                return None;
            };
            let old_bmp = SelectObject(dc, dib.into());
            SetTextColor(dc, windows::Win32::Foundation::COLORREF(0x00ff_ffff));
            SetBkColor(dc, windows::Win32::Foundation::COLORREF(0));
            SetBkMode(dc, OPAQUE);
            let pixels = std::slice::from_raw_parts_mut(bits.cast::<u32>(), (cw * ch) as usize);
            let mut glyphs = HashMap::new();
            for c in charset() {
                let mut units = [0u16; 2];
                let units = c.encode_utf16(&mut units);
                pixels.fill(0);
                let _ = TextOutW(dc, pad, 0, units);
                let _ = GdiFlush();
                let mut size = SIZE::default();
                let _ = GetTextExtentPoint32W(dc, units, &mut size);
                let (mut lo, mut hi) = (cw, -1);
                for y in 0..ch {
                    for x in 0..cw {
                        if pixels[(y * cw + x) as usize] & 0xff != 0 {
                            lo = lo.min(x);
                            hi = hi.max(x);
                        }
                    }
                }
                let g = if hi < lo {
                    Glyph { adv: size.cx, x0: 0, w: 0, h: 0, cov: Vec::new() }
                } else {
                    let w = hi - lo + 1;
                    let mut cov = Vec::with_capacity((w * ch) as usize);
                    for y in 0..ch {
                        for x in lo..=hi {
                            // Grey anti-aliasing: the three channels are the same.
                            cov.push((pixels[(y * cw + x) as usize] & 0xff) as u8);
                        }
                    }
                    Glyph { adv: size.cx, x0: lo - pad, w, h: ch, cov }
                };
                glyphs.insert(c, g);
            }
            SelectObject(dc, old_bmp);
            SelectObject(dc, old_font);
            let _ = DeleteObject(dib.into());
            let _ = DeleteObject(font.into());
            let _ = DeleteDC(dc);
            // A font Windows could not draw (nothing came out for the letters): not used.
            if glyphs.get(&'A').is_none_or(|g| g.w == 0) {
                return None;
            }
            Some(Font { height: ch, ascent: tm.tmAscent, glyphs, blank: Glyph { adv: px / 3, x0: 0, w: 0, h: 0, cov: Vec::new() } })
        }
    }

    #[cfg(not(windows))]
    pub(crate) fn system(_face: &str, _px: i32, _weight: i32, _italic: bool) -> Option<Font> {
        None
    }

    /// The 5 × 7 dot letters, `dot` pixels a dot (upper case only, no accents).
    pub(crate) fn dots(dot: i32) -> Font {
        let dot = dot.max(1);
        let h = 9 * dot;
        let mut glyphs = HashMap::new();
        for c in ' '..='~' {
            let rows = super::super::font::glyph(c.to_ascii_uppercase() as u8);
            let w = 5 * dot;
            let mut cov = vec![0u8; (w * h) as usize];
            for (r, bits) in rows.iter().enumerate() {
                for col in 0..5 {
                    if (bits >> (4 - col)) & 1 != 0 {
                        for yy in 0..dot {
                            for xx in 0..dot {
                                cov[((r as i32 * dot + dot + yy) * w + col * dot + xx) as usize] = 255;
                            }
                        }
                    }
                }
            }
            glyphs.insert(c, Glyph { adv: 6 * dot, x0: 0, w, h, cov });
        }
        Font { height: h, ascent: 8 * dot, glyphs, blank: Glyph { adv: 6 * dot, x0: 0, w: 0, h: 0, cov: Vec::new() } }
    }
}

/// The letter drawn for one the font lacks.
fn fallback(c: char) -> char {
    match c {
        'à' | 'â' | 'ä' | 'á' => 'a',
        'ç' => 'c',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'î' | 'ï' | 'í' => 'i',
        'ô' | 'ö' | 'ó' => 'o',
        'ù' | 'û' | 'ü' | 'ú' => 'u',
        'À' | 'Â' | 'Ä' => 'A',
        'Ç' => 'C',
        'É' | 'È' | 'Ê' | 'Ë' => 'E',
        'Î' | 'Ï' => 'I',
        'Ô' | 'Ö' => 'O',
        'Ù' | 'Û' | 'Ü' => 'U',
        '‹' | '«' | '←' => '<',
        '›' | '»' | '→' => '>',
        '’' => '\'',
        '·' | '•' => '-',
        '—' | '–' => '-',
        '…' => '.',
        '↑' => '^',
        '↓' => 'v',
        _ => '?',
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dot_letters_and_fitting() {
        let f = Font::dots(2);
        assert_eq!(f.width("ABC"), 36);
        assert_eq!(f.glyph('é').adv, 12, "an accent falls back to its letter");
        let cut = f.fit("ABCDEFGHIJ", 50);
        assert!(f.width(&cut) <= 50, "{cut}");
        assert!(cut.ends_with('…'));
        assert_eq!(f.fit("AB", 50), "AB");
    }

    #[cfg(windows)]
    #[test]
    fn windows_draws_accents_and_lower_case() {
        let Some(f) = Font::system("Segoe UI", 24, 400, false) else {
            // No GDI here (a service session): the dot letters are used.
            return;
        };
        assert!(f.height >= 24);
        for c in ['a', 'é', 'à', 'ç', 'Ê', 'œ', '‹', '›', 'W'] {
            let g = f.glyph(c);
            assert!(g.w > 0 && g.adv > 0, "{c}");
            assert!(g.cov.iter().any(|&v| v > 200), "{c} is drawn");
        }
        assert!(f.width("Véhicule") > f.width("V"));
        assert!(f.glyph(' ').adv > 0);
    }
}
