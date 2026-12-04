//! The F2 trainer menu (`FATALITY_MOD_MENU=1`): a dark panel on the left of the picture with a
//! header, the page's name and a page counter, a list with a selection bar and a status line.
//! F2 (or the pad's View + D-pad Right) shows and hides it; Up/Down or the D-pad pick a line,
//! Left/Right change a value, Enter or A runs the line, Backspace, Esc or B goes back a page
//! (closes it on the first page). While it is shown the title gets neither keyboard nor pad
//! (`crate::modmenu_api::MOD_MENU_OPEN`, read by the input module).
//!
//! What the pages hold and do is the model's (`crate::modmenu_api::Model`, set by the layer
//! above); this file only draws and reads input. Drawn as the settings menu is: a picture made
//! on the CPU, copied onto the swap chain's buffer.

use std::sync::atomic::Ordering;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_BACK, VK_DOWN, VK_ESCAPE, VK_F2, VK_LEFT, VK_RETURN, VK_RIGHT, VK_UP,
};
use windows_sys::Win32::UI::Input::XboxController::{XINPUT_STATE, XInputGetState};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use super::font::glyph;
use super::{Host, HostList, transition};
use crate::modmenu_api::{MOD_MENU_OPEN, MODEL, Row};

/// The panel in unscaled pixels.
const W: u32 = 252;
const HEAD: u32 = 24;
const BAND: u32 = 13;
const ROW: u32 = 13;
const SHOWN: usize = 12;
const H: u32 = HEAD + BAND + ROW * SHOWN as u32 + 2 + BAND + BAND;
const UPLOADS: usize = 3;
/// Letters per row of text at size 1 (6 pixels each, 8 pixels of margin both sides).
pub(crate) const TEXT_COLUMNS: usize = ((W - 16) / 6) as usize;

type Rgb = (u8, u8, u8);
const BG: Rgb = (13, 15, 21);
const BG_ALT: Rgb = (18, 21, 29);
const HEADER: Rgb = (172, 28, 58);
const HEADER_DARK: Rgb = (120, 18, 40);
const BAND_BG: Rgb = (28, 32, 44);
const BAND_TEXT: Rgb = (168, 176, 196);
const TEXT: Rgb = (222, 226, 234);
const DIM: Rgb = (92, 98, 112);
const VALUE: Rgb = (126, 196, 255);
const ON: Rgb = (96, 214, 128);
const BAR: Rgb = (232, 234, 240);
const BAR_TEXT: Rgb = (16, 18, 26);
const NOTE: Rgb = (255, 198, 92);
const WHITE: Rgb = (255, 255, 255);

/// A pixel of `format` for an sRGB colour.
fn pixel(format: DXGI_FORMAT, (r, g, b): Rgb) -> Option<Vec<u8>> {
    Some(match format {
        DXGI_FORMAT_R8G8B8A8_UNORM => vec![r, g, b, 0xff],
        DXGI_FORMAT_B8G8R8A8_UNORM => vec![b, g, r, 0xff],
        DXGI_FORMAT_R10G10B10A2_UNORM => {
            let c = |v: u8| u32::from(v) * 1023 / 255;
            (c(r) | c(g) << 10 | c(b) << 20 | 3 << 30).to_le_bytes().to_vec()
        }
        DXGI_FORMAT_R16G16B16A16_FLOAT => {
            // Linear values for a float swap chain.
            let lin = |v: u8| {
                let s = f32::from(v) / 255.0;
                if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
            };
            [lin(r), lin(g), lin(b), 1.0].iter().flat_map(|&x| half(x).to_le_bytes()).collect()
        }
        _ => return None,
    })
}

/// An f32 in [0, 1] as a half float.
fn half(x: f32) -> u16 {
    if x <= 0.0 {
        return 0;
    }
    let bits = x.to_bits();
    let exp = ((bits >> 23) & 0xff) as i32 - 127 + 15;
    if exp <= 0 {
        return 0;
    }
    let mant = (bits >> 13) & 0x3ff;
    ((exp as u32) << 10 | mant) as u16
}

/// The picture being made, in unscaled pixels of palette colours.
struct Canvas {
    px: Vec<Rgb>,
}

impl Canvas {
    fn new() -> Canvas {
        Canvas { px: vec![BG; (W * H) as usize] }
    }
    fn fill(&mut self, x: u32, y: u32, w: u32, h: u32, c: Rgb) {
        for yy in y..(y + h).min(H) {
            for xx in x..(x + w).min(W) {
                self.px[(yy * W + xx) as usize] = c;
            }
        }
    }
    /// Text at (x, y), `size` pixels per dot.
    fn text(&mut self, x: u32, y: u32, s: &str, c: Rgb, size: u32) {
        let mut cx = x;
        for ch in s.bytes() {
            let g = glyph(ch.to_ascii_uppercase());
            for (row, bits) in g.iter().enumerate() {
                for col in 0..5u32 {
                    if (bits >> (4 - col)) & 1 != 0 {
                        self.fill(cx + col * size, y + row as u32 * size, size, size, c);
                    }
                }
            }
            cx += 6 * size;
            if cx >= W {
                break;
            }
        }
    }
    fn text_right(&mut self, right: u32, y: u32, s: &str, c: Rgb) {
        let w = s.len() as u32 * 6;
        self.text(right.saturating_sub(w), y, s, c, 1);
    }
}

/// What is drawn: the page's name, the rows, the one picked, the note.
#[derive(Clone, PartialEq, Default)]
struct View {
    page: String,
    rows: Vec<Row>,
    at: usize,
    note: String,
}

fn fit(s: &str, n: usize) -> String {
    s.chars()
        .map(|c| c.to_ascii_uppercase())
        .map(|c| if c.is_ascii() && (glyph(c as u8) != glyph(b'#') || c == '#') { c } else { ' ' })
        .take(n)
        .collect()
}

fn paint(v: &View) -> Canvas {
    let mut c = Canvas::new();
    // Header: a band with a darker foot, the name large.
    c.fill(0, 0, W, HEAD, HEADER);
    c.fill(0, HEAD - 3, W, 3, HEADER_DARK);
    c.text(8, 4, "FATALITY", WHITE, 2);
    c.text_right(W - 8, 9, "TRAINER", (255, 214, 222));
    // The page and the counter.
    let y = HEAD;
    c.fill(0, y, W, BAND, BAND_BG);
    let total = v.rows.len().max(1);
    let counter = format!("{}/{}", (v.at + 1).min(total), total);
    c.text(8, y + 3, &fit(&v.page, TEXT_COLUMNS - counter.len() - 1), BAND_TEXT, 1);
    c.text_right(W - 8, y + 3, &counter, BAND_TEXT);
    // The rows, scrolled so the one picked is shown.
    let first = v.at.saturating_sub(SHOWN / 2).min(v.rows.len().saturating_sub(SHOWN));
    let top = HEAD + BAND + 1;
    for (k, row) in v.rows.iter().enumerate().skip(first).take(SHOWN) {
        let ry = top + (k - first) as u32 * ROW;
        let picked = k == v.at;
        if picked {
            c.fill(0, ry, W, ROW, BAR);
            c.fill(0, ry, 3, ROW, HEADER);
        } else if (k - first) % 2 == 1 {
            c.fill(0, ry, W, ROW, BG_ALT);
        }
        let value = fit(&row.value, 12);
        let room = TEXT_COLUMNS - if value.is_empty() { 0 } else { value.len() + 1 };
        let label = fit(&row.label, room);
        let colour = if picked { BAR_TEXT } else if row.disabled { DIM } else { TEXT };
        c.text(8, ry + 3, &label, colour, 1);
        let vc = if row.disabled {
            DIM
        } else if picked {
            if value == "ON" { (20, 140, 60) } else { HEADER }
        } else if value == "ON" {
            ON
        } else if value == "OFF" {
            DIM
        } else {
            VALUE
        };
        c.text_right(W - 8, ry + 3, &value, vc);
    }
    // A scroll mark when there is more than is shown.
    if v.rows.len() > SHOWN {
        let span = ROW * SHOWN as u32;
        let h = (span * SHOWN as u32 / v.rows.len() as u32).max(6);
        let y0 = top + (span - h) * first as u32 / (v.rows.len() - SHOWN) as u32;
        c.fill(W - 3, top, 2, span, BG_ALT);
        c.fill(W - 3, y0, 2, h, DIM);
    }
    // The note, then the keys.
    let ny = top + ROW * SHOWN as u32 + 1;
    c.fill(0, ny, W, BAND, BAND_BG);
    c.text(8, ny + 3, &fit(&v.note, TEXT_COLUMNS), NOTE, 1);
    let ky = ny + BAND;
    c.fill(0, ky, W, BAND, HEADER_DARK);
    c.text(8, ky + 3, "ENTREE/A OK  RETOUR/B ARRIERE  F2 FERME", (255, 214, 222), 1);
    c
}

/// The bytes of `canvas` at `scale`, rows `pitch` apart.
fn bytes(canvas: &Canvas, scale: u32, format: DXGI_FORMAT, pitch: usize) -> Option<Vec<u8>> {
    let mut lut: Vec<(Rgb, Vec<u8>)> = Vec::new();
    let mut get = |c: Rgb| -> Option<Vec<u8>> {
        if let Some((_, b)) = lut.iter().find(|(k, _)| *k == c) {
            return Some(b.clone());
        }
        let b = pixel(format, c)?;
        lut.push((c, b.clone()));
        Some(b)
    };
    let bpp = pixel(format, BG)?.len();
    let mut out = vec![0u8; pitch * (H * scale) as usize];
    for y in 0..H {
        let top = pitch * (y * scale) as usize;
        for x in 0..W {
            let p = get(canvas.px[(y * W + x) as usize])?;
            for i in 0..scale {
                let at = top + (x * scale + i) as usize * bpp;
                out[at..at + bpp].copy_from_slice(&p);
            }
        }
        for i in 1..scale as usize {
            out.copy_within(top..top + pitch, top + i * pitch);
        }
    }
    Some(out)
}

// ---------------------------------------------------------------------------------------------
// Input: the keyboard (with the focus) and the pads, read on a thread of their own.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Toggle,
    Up,
    Down,
    Left,
    Right,
    Enter,
    Back,
}

fn pressed() -> &'static Mutex<Vec<Key>> {
    static KEYS: OnceLock<Mutex<Vec<Key>>> = OnceLock::new();
    KEYS.get_or_init(|| {
        let _ = std::thread::Builder::new().name("mod menu keys".into()).spawn(read_keys);
        Mutex::new(Vec::new())
    })
}

/// `FATALITY_MOD_MENU_KEYS=<seconds>:<key>,...` (keys F2 Up Down Left Right Enter Back): keys
/// pressed at those times after the menu starts, with or without the focus (for test runs).
fn scripted() -> Vec<(Duration, Key)> {
    crate::modmenu_api::flag("MOD_MENU_KEYS")
        .unwrap_or_default()
        .split(',')
        .filter_map(|e| {
            let (t, k) = e.split_once(':')?;
            let key = match k.trim() {
                "F2" => Key::Toggle,
                "Up" => Key::Up,
                "Down" => Key::Down,
                "Left" => Key::Left,
                "Right" => Key::Right,
                "Enter" => Key::Enter,
                "Back" | "Esc" => Key::Back,
                _ => return None,
            };
            Some((Duration::try_from_secs_f64(t.trim().parse().ok()?).ok()?, key))
        })
        .collect()
}

fn key_named(k: &str) -> Option<Key> {
    Some(match k.trim() {
        "F2" => Key::Toggle,
        "Up" => Key::Up,
        "Down" => Key::Down,
        "Left" => Key::Left,
        "Right" => Key::Right,
        "Enter" => Key::Enter,
        "Back" | "Esc" => Key::Back,
        _ => return None,
    })
}

fn read_keys() {
    const KEYS: [(u16, Key); 8] = [
        (VK_F2, Key::Toggle),
        (VK_UP, Key::Up),
        (VK_DOWN, Key::Down),
        (VK_LEFT, Key::Left),
        (VK_RIGHT, Key::Right),
        (VK_RETURN, Key::Enter),
        (VK_BACK, Key::Back),
        (VK_ESCAPE, Key::Back),
    ];
    // Pad buttons: D-pad up, down, left, right, A, B; View + D-pad right toggles.
    const PAD: [(u16, Key); 6] = [(0x0001, Key::Up), (0x0002, Key::Down), (0x0004, Key::Left), (0x0008, Key::Right), (0x1000, Key::Enter), (0x2000, Key::Back)];
    let start = Instant::now();
    let mut script = scripted();
    script.sort_by_key(|(t, _)| *t);
    let mut was = [false; KEYS.len()];
    let mut held_since: [Option<Instant>; KEYS.len()] = [None; KEYS.len()];
    let mut pad_was = 0u16;
    let mut pad_since: Option<(u16, Instant)> = None;
    loop {
        std::thread::sleep(Duration::from_millis(10));
        let mut out = Vec::new();
        while script.first().is_some_and(|(t, _)| start.elapsed() >= *t) {
            out.push(script.remove(0).1);
        }
        let mut process = 0;
        // SAFETY: plain queries; room for the answer.
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut process) };
        let ours = process == std::process::id();
        for (i, &(vk, key)) in KEYS.iter().enumerate() {
            // SAFETY: a plain query.
            let down = ours && unsafe { GetAsyncKeyState(i32::from(vk)) } < 0;
            if down && !was[i] {
                out.push(key);
                held_since[i] = Some(Instant::now());
            } else if down && matches!(key, Key::Up | Key::Down | Key::Left | Key::Right) {
                // Held: repeats after 0.35 s, every 70 ms.
                if let Some(t) = held_since[i]
                    && t.elapsed() > Duration::from_millis(350)
                {
                    out.push(key);
                    held_since[i] = Some(t + Duration::from_millis(70));
                }
            }
            was[i] = down;
        }
        // The first pad XInput has.
        let mut buttons = 0u16;
        for slot in 0..4 {
            let mut st: XINPUT_STATE = unsafe { std::mem::zeroed() };
            // SAFETY: room for the state.
            if unsafe { XInputGetState(slot, &mut st) } == 0 {
                buttons = st.Gamepad.wButtons;
                break;
            }
        }
        let new = buttons & !pad_was;
        if new & 0x0008 != 0 && buttons & 0x0020 != 0 {
            out.push(Key::Toggle);
        } else if MOD_MENU_OPEN.load(Ordering::Relaxed) {
            for &(b, key) in &PAD {
                if new & b != 0 {
                    out.push(key);
                    pad_since = Some((b, Instant::now()));
                }
            }
            if let Some((b, t)) = pad_since {
                if buttons & b == 0 {
                    pad_since = None;
                } else if b & 0x000f != 0 && t.elapsed() > Duration::from_millis(350) {
                    if let Some(&(_, key)) = PAD.iter().find(|(x, _)| *x == b) {
                        out.push(key);
                    }
                    pad_since = Some((b, t + Duration::from_millis(70)));
                }
            }
        }
        pad_was = buttons;
        if !out.is_empty() {
            pressed().lock().unwrap_or_else(|e| e.into_inner()).extend(out);
        }
    }
}

// ---------------------------------------------------------------------------------------------

struct Buffers {
    format: DXGI_FORMAT,
    scale: u32,
    pitch: u32,
    uploads: Vec<(ID3D12Resource, *mut u8)>,
    card: ID3D12Resource,
    turn: usize,
    fresh: bool,
    used: bool,
}

// SAFETY: free-threaded resources, and memory only written under the presenter's lock.
unsafe impl Send for Buffers {}

impl Buffers {
    fn new(host: &Host, format: DXGI_FORMAT, scale: u32) -> Option<Buffers> {
        let bpp = pixel(format, BG)?.len() as u32;
        let pitch = (W * scale * bpp).next_multiple_of(256);
        let bytes = u64::from(pitch) * u64::from(H * scale);
        let uploads = (0..UPLOADS).map(|_| host.upload_buffer(bytes)).collect::<Option<Vec<_>>>()?;
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: bytes,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let mut card: Option<ID3D12Resource> = None;
        // SAFETY: plain creation of a buffer.
        unsafe {
            host.device
                .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut card)
                .ok()?;
        }
        Some(Buffers { format, scale, pitch, uploads, card: card?, turn: 0, fresh: false, used: false })
    }

    fn write(&mut self, view: &View) {
        let Some(picture) = bytes(&paint(view), self.scale, self.format, self.pitch as usize) else { return };
        self.turn = (self.turn + 1) % UPLOADS;
        // SAFETY: a mapped upload buffer of the picture's size, which the card read frames ago.
        unsafe { std::ptr::copy_nonoverlapping(picture.as_ptr(), self.uploads[self.turn].1, picture.len()) };
        self.fresh = true;
    }
}

/// The trainer menu of a presenter.
pub(super) struct ModMenu {
    at: usize,
    shown: Option<View>,
    buffers: Option<Buffers>,
    failed: bool,
    on: bool,
}

impl ModMenu {
    pub(super) fn new() -> ModMenu {
        let on = crate::modmenu_api::wanted();
        if on {
            let _ = pressed();
            if crate::modmenu_api::flag("MOD_MENU_OPEN").as_deref() == Some("1") {
                MOD_MENU_OPEN.store(true, Ordering::Relaxed);
            }
        }
        ModMenu { at: 0, shown: None, buffers: None, failed: false, on }
    }

    /// A frame was presented: the keys pressed since the last one.
    pub(super) fn frame(&mut self) {
        if !self.on {
            return;
        }
        let mut keys = std::mem::take(&mut *pressed().lock().unwrap_or_else(|e| e.into_inner()));
        keys.extend(std::mem::take(&mut *crate::modmenu_api::INJECTED.lock().unwrap_or_else(|e| e.into_inner())).iter().filter_map(|k| key_named(k)));
        let mut model = MODEL.lock().unwrap_or_else(|e| e.into_inner());
        let Some(model) = model.as_mut() else { return };
        model.frame();
        for key in keys {
            let open = MOD_MENU_OPEN.load(Ordering::Relaxed);
            if key == Key::Toggle {
                MOD_MENU_OPEN.store(!open, Ordering::Relaxed);
                // The F1 menu and this one are not shown together.
                if !open {
                    crate::SETTINGS_MENU_OPEN.store(false, Ordering::Relaxed);
                }
                continue;
            }
            if !open {
                continue;
            }
            let n = model.rows().len().max(1);
            match key {
                Key::Up => self.at = (self.at + n - 1) % n,
                Key::Down => self.at = (self.at + 1) % n,
                Key::Left => model.adjust(self.at, -1),
                Key::Right => model.adjust(self.at, 1),
                Key::Enter => {
                    if model.rows().get(self.at).is_some_and(|r| !r.disabled) {
                        model.activate(self.at);
                    }
                }
                Key::Back => {
                    if !model.back() {
                        MOD_MENU_OPEN.store(false, Ordering::Relaxed);
                    }
                }
                Key::Toggle => {}
            }
            if let Some(at) = model.take_cursor() {
                self.at = at;
            }
        }
        if let Some(at) = model.take_cursor() {
            self.at = at;
        }
        let rows = model.rows();
        self.at = self.at.min(rows.len().saturating_sub(1));
        let view = View { page: model.page(), rows, at: self.at, note: model.note() };
        if self.shown.as_ref() != Some(&view) {
            self.shown = Some(view);
            if let Some(b) = &mut self.buffers {
                b.fresh = false;
                b.write(self.shown.as_ref().unwrap());
            }
        }
    }

    /// Records the copy of the panel onto `back` (in the copy-destination state).
    pub(super) fn draw(&mut self, host: &Host, list: &HostList, back: &ID3D12Resource, (width, height): (u32, u32), format: DXGI_FORMAT) {
        if !self.on || self.failed || !MOD_MENU_OPEN.load(Ordering::Relaxed) {
            return;
        }
        let Some(view) = self.shown.clone() else { return };
        let scale = (height / 540).max(1);
        if self.buffers.as_ref().is_none_or(|b| (b.format, b.scale) != (format, scale)) {
            std::mem::forget(self.buffers.take());
            self.buffers = Buffers::new(host, format, scale);
            self.failed = self.buffers.is_none();
            if let Some(b) = &mut self.buffers {
                b.write(&view);
            }
        }
        let Some(buffers) = &mut self.buffers else { return };
        let (w, h) = ((W * scale).min(width), (H * scale).min(height));
        let x = (24 * scale).min(width - w);
        let y = (40 * scale).min(height - h);
        let list = &list.list;
        // SAFETY: an open list and live resources; the panel lies within both.
        unsafe {
            if std::mem::take(&mut buffers.fresh) {
                if std::mem::replace(&mut buffers.used, true) {
                    list.ResourceBarrier(&[transition(&buffers.card, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_COPY_DEST)]);
                }
                list.CopyResource(&buffers.card, &buffers.uploads[buffers.turn].0);
                list.ResourceBarrier(&[transition(&buffers.card, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            }
            if !buffers.used {
                return;
            }
            let from = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&buffers.card),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: 0,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: W * scale, Height: H * scale, Depth: 1, RowPitch: buffers.pitch },
                    },
                },
            };
            let to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(back),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            let part = D3D12_BOX { left: 0, top: 0, front: 0, right: w, bottom: h, back: 1 };
            list.CopyTextureRegion(&to, x, y, 0, &from, Some(&part));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panel_paints_and_every_footer_letter_exists() {
        let v = View {
            page: "MENU PRINCIPAL".into(),
            rows: (0..20).map(|i| Row::new(format!("LIGNE {i}"), if i % 2 == 0 { "ON" } else { ">" })).collect(),
            at: 15,
            note: "PRET".into(),
        };
        let c = paint(&v);
        assert_eq!(c.px.len(), (W * H) as usize);
        for s in ["ENTREE/A OK  RETOUR/B ARRIERE  F2 FERME", "FATALITY", "TRAINER"] {
            assert!(s.len() <= TEXT_COLUMNS);
            assert!(s.bytes().all(|b| glyph(b) != glyph(b'#')), "{s}");
        }
        let b = bytes(&c, 2, DXGI_FORMAT_R8G8B8A8_UNORM, (W * 2 * 4).next_multiple_of(256) as usize).unwrap();
        assert!(!b.is_empty());
        assert_eq!(half(1.0), 0x3c00);
    }
}
