//! The F2 trainer menu (`FATALITY_MOD_MENU=1`), version 2: a see-through panel on the left of
//! the picture ("FATALITY" header, breadcrumbs, a list with a gliding selection bar, switches,
//! sliders, badges, a hint line and the keys), notices sliding in at the top right, and an
//! optional info widget (FPS, position, speed).
//!
//! Keys: F2 (or the pad's View + D-pad Right) shows and hides it; Up/Down or the D-pad pick a
//! line (PgUp/PgDn or LB/RB ten at a time, Home/End), Left/Right change a value, Enter or A runs
//! the line, Backspace, Esc or B goes back a page (closes it on the first page), F or Y marks a
//! favourite, Tab or X searches every page (type letters), a numeric keypad key 1-9 ties the
//! line to that key, which then runs it with the menu closed. While it is shown the title gets
//! neither keyboard nor pad (`crate::modmenu_api::MOD_MENU_OPEN`, read by the input module).
//! A key that closes it is kept from the title until it is let go (`HELD`). The F1 menu and
//! this one are never shown together: F1 shown hides this one, and only F2 is read meanwhile.
//!
//! Everything moves by the clock (`anim.rs`), so the slides take the same time at 16 or 60
//! frames a second. The picture is made on the CPU (`paint.rs`, letters from Windows in
//! `text.rs`) and only when something changed or moves; it is laid over the game's picture
//! with real transparency by a small blending pass (`gpu.rs`). Closed, it draws nothing (its
//! keys thread still reads F2, the keypad and the pad). The model's page is read again only when
//! its revision changes (`Model::revision`).
//!
//! What the pages hold and do is the model's (`crate::modmenu_api::Model`, set by the layer
//! above); this file only draws and reads input.

mod anim;
mod canvas;
mod gpu;
mod paint;
mod text;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_BACK, VK_DOWN, VK_END, VK_ESCAPE, VK_F2, VK_HOME, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SPACE, VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::Input::XboxController::{XINPUT_STATE, XInputGetState};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use self::anim::{Ease, Tween, first_shown};
use self::paint::{List, Painter, Scene};
use super::{Host, HostList};
use crate::modmenu_api::{ALWAYS, CLEAN, INFO, INFO_ON, Kind, MOD_MENU_OPEN, MODEL, Tone};

/// How long things move.
const OPEN: Duration = Duration::from_millis(170);
const CLOSE: Duration = Duration::from_millis(130);
const GLIDE: Duration = Duration::from_millis(120);
const SCROLL: Duration = Duration::from_millis(150);
const SLIDE: Duration = Duration::from_millis(160);
const KNOB: Duration = Duration::from_millis(140);
const TOAST_IN: Duration = Duration::from_millis(180);
const TOAST_OUT: Duration = Duration::from_millis(160);
const TOAST_LIFE: Duration = Duration::from_millis(2600);

/// Letters are read for the model (its page takes typed text).
static TYPING: AtomicBool = AtomicBool::new(false);

/// The menu's keys and pad buttons held down now (bit `i` for `read_keys`'s `KEYS[i]`, the
/// pad's buttons from bit 16), with the game's window in front.
static HELD: AtomicU64 = AtomicU64::new(0);

/// A key held for a REPL test ([`Key::Hold`]) until then.
static TEST_HELD: Mutex<Option<Instant>> = Mutex::new(None);

/// [`HELD`], with the REPL's held key (bit 63).
fn held() -> u64 {
    let test = TEST_HELD.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| Instant::now() < t);
    HELD.load(Ordering::Relaxed) | if test { 1 << 63 } else { 0 }
}

/// How long a closed menu may keep the game's input while keys stay held.
const HOLD_MAX: Duration = Duration::from_millis(1500);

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
    /// Backspace or B: erases a letter of a search, else goes back.
    Back,
    /// Backspace held: erases letters only (never leaves the page or closes the menu).
    BackRepeat,
    /// Esc: goes back.
    Esc,
    PgUp,
    PgDn,
    Home,
    End,
    Fav,
    Tab,
    /// A numeric keypad key, 1..=9.
    Num(u8),
    Char(char),
    /// From the REPL only (`Hold:<ms>`): a key counted as held for that long (tests of the
    /// closing that waits for keys to be let go).
    Hold(u16),
    /// From the REPL only (`F1`): the F1 menu shown, as its key does.
    Settings,
}

fn pressed() -> &'static Mutex<Vec<Key>> {
    static KEYS: OnceLock<Mutex<Vec<Key>>> = OnceLock::new();
    KEYS.get_or_init(|| {
        let _ = std::thread::Builder::new().name("mod menu keys".into()).spawn(read_keys);
        Mutex::new(Vec::new())
    })
}

/// The keys a name stands for (the REPL's `menu` line, `FATALITY_MOD_MENU_KEYS`).
fn keys_named(k: &str) -> Vec<Key> {
    let k = k.trim();
    if let Some(text) = k.strip_prefix("Text:") {
        return text.chars().map(|c| Key::Char(if c == '_' { ' ' } else { c.to_ascii_lowercase() })).collect();
    }
    if let Some(n) = k.strip_prefix("Num").and_then(|n| n.parse::<u8>().ok()).filter(|n| (1..=9).contains(n)) {
        return vec![Key::Num(n)];
    }
    if let Some(ms) = k.strip_prefix("Hold:").and_then(|n| n.parse::<u16>().ok()) {
        return vec![Key::Hold(ms)];
    }
    let key = match k {
        "F2" => Key::Toggle,
        "F1" => Key::Settings,
        "Up" => Key::Up,
        "Down" => Key::Down,
        "Left" => Key::Left,
        "Right" => Key::Right,
        "Enter" => Key::Enter,
        "Back" => Key::Back,
        "Esc" => Key::Esc,
        "PgUp" => Key::PgUp,
        "PgDn" => Key::PgDn,
        "Home" => Key::Home,
        "End" => Key::End,
        "Fav" => Key::Fav,
        "Tab" => Key::Tab,
        _ => return Vec::new(),
    };
    vec![key]
}

/// `FATALITY_MOD_MENU_KEYS=<seconds>:<key>,...` (keys as [`keys_named`]): keys pressed at those
/// times after the menu starts, with or without the focus (for test runs).
fn scripted() -> Vec<(Duration, Key)> {
    crate::modmenu_api::flag("MOD_MENU_KEYS")
        .unwrap_or_default()
        .split(',')
        .filter_map(|e| {
            let (t, k) = e.split_once(':')?;
            let at = Duration::try_from_secs_f64(t.trim().parse().ok()?).ok()?;
            Some(keys_named(k).into_iter().map(move |key| (at, key)))
        })
        .flatten()
        .collect()
}

fn read_keys() {
    const KEYS: [(u16, Key); 14] = [
        (VK_F2, Key::Toggle),
        (VK_UP, Key::Up),
        (VK_DOWN, Key::Down),
        (VK_LEFT, Key::Left),
        (VK_RIGHT, Key::Right),
        (VK_RETURN, Key::Enter),
        (VK_BACK, Key::Back),
        (VK_ESCAPE, Key::Esc),
        (VK_PRIOR, Key::PgUp),
        (VK_NEXT, Key::PgDn),
        (VK_HOME, Key::Home),
        (VK_END, Key::End),
        (VK_TAB, Key::Tab),
        (b'F' as u16, Key::Fav),
    ];
    // Pad buttons: D-pad, A, B, Y, X, LB, RB; View + D-pad right toggles.
    const PAD: [(u16, Key); 10] = [
        (0x0001, Key::Up),
        (0x0002, Key::Down),
        (0x0004, Key::Left),
        (0x0008, Key::Right),
        (0x1000, Key::Enter),
        (0x2000, Key::Back),
        (0x8000, Key::Fav),
        (0x4000, Key::Tab),
        (0x0100, Key::PgUp),
        (0x0200, Key::PgDn),
    ];
    let start = Instant::now();
    let mut script = scripted();
    script.sort_by_key(|(t, _)| *t);
    let mut was = [false; KEYS.len()];
    let mut held_since: [Option<Instant>; KEYS.len()] = [None; KEYS.len()];
    // Letters, digits and space for a search; the numeric keypad's 1-9.
    let mut letters_was = [false; 256];
    let mut pad_was = 0u16;
    let mut pad_since: Option<(u16, Instant)> = None;
    // The pad's slot, and when the empty slots were last looked at (XInput is slow on empty
    // slots on some machines: they are looked at again every 2 s only).
    let mut pad_slot: Option<u32> = None;
    let mut slots_seen: Option<Instant> = None;
    // Held keys repeat after 0.35 s, every 70 ms; Backspace only while typing, and then it only
    // erases.
    let repeats = |k: Key, typing: bool| matches!(k, Key::Up | Key::Down | Key::Left | Key::Right | Key::PgUp | Key::PgDn) || (k == Key::Back && typing);
    let letters: Vec<u16> = (u16::from(b'A')..=u16::from(b'Z')).chain(u16::from(b'0')..=u16::from(b'9')).chain([VK_SPACE]).collect();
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
        let open = MOD_MENU_OPEN.load(Ordering::Relaxed);
        let typing = open && TYPING.load(Ordering::Relaxed);
        // The F1 menu has the keys while it is shown: only F2 (which shows this one) is read.
        let f1 = crate::SETTINGS_MENU_OPEN.load(Ordering::Relaxed);
        let mut held = 0u64;
        for (i, &(vk, key)) in KEYS.iter().enumerate() {
            // F is a letter while typing.
            let skip = typing && key == Key::Fav;
            // SAFETY: a plain query.
            let down = ours && !skip && unsafe { GetAsyncKeyState(i32::from(vk)) } < 0;
            if down {
                held |= 1 << i;
            }
            let read = !f1 || key == Key::Toggle;
            if down && !was[i] && read {
                out.push(key);
                held_since[i] = Some(Instant::now());
            } else if down
                && read
                && repeats(key, typing)
                && let Some(t) = held_since[i]
                && t.elapsed() > Duration::from_millis(350)
            {
                out.push(if key == Key::Back { Key::BackRepeat } else { key });
                held_since[i] = Some(t + Duration::from_millis(70));
            }
            was[i] = down;
        }
        let mut edge = |vk: u16| -> bool {
            // SAFETY: a plain query.
            let down = ours && unsafe { GetAsyncKeyState(i32::from(vk)) } < 0;
            let new = down && !letters_was[vk as usize];
            letters_was[vk as usize] = down;
            new
        };
        for n in 1..=9u8 {
            if edge(0x60 + u16::from(n)) && !f1 {
                out.push(Key::Num(n));
            }
        }
        if typing && !f1 {
            for &vk in &letters {
                if edge(vk) {
                    out.push(Key::Char((vk as u8 as char).to_ascii_lowercase()));
                }
            }
        } else {
            // Not typing: a letter let go meanwhile is seen pressed at the next search.
            for &vk in &letters {
                letters_was[vk as usize] = false;
            }
        }
        // The pad XInput has; only with the game's window in front, as the keyboard (a pad used
        // in another window must not open the menu or run its lines).
        let mut buttons = 0u16;
        if ours {
            if pad_slot.is_none() && slots_seen.is_none_or(|t| t.elapsed() >= Duration::from_secs(2)) {
                slots_seen = Some(Instant::now());
                pad_slot = (0..4).find(|&slot| {
                    let mut st: XINPUT_STATE = unsafe { std::mem::zeroed() };
                    // SAFETY: room for the state.
                    unsafe { XInputGetState(slot, &mut st) == 0 }
                });
            }
            if let Some(slot) = pad_slot {
                let mut st: XINPUT_STATE = unsafe { std::mem::zeroed() };
                // SAFETY: room for the state.
                if unsafe { XInputGetState(slot, &mut st) } == 0 {
                    buttons = st.Gamepad.wButtons;
                } else {
                    pad_slot = None;
                }
            }
        }
        held |= u64::from(buttons) << 16;
        HELD.store(held, Ordering::Relaxed);
        let new = buttons & !pad_was;
        if new & 0x0008 != 0 && buttons & 0x0020 != 0 {
            out.push(Key::Toggle);
        } else if open && !f1 {
            for &(b, key) in &PAD {
                if new & b != 0 {
                    out.push(key);
                    pad_since = Some((b, Instant::now()));
                }
            }
            if let Some((b, t)) = pad_since {
                if buttons & b == 0 {
                    pad_since = None;
                } else if b & 0x030f != 0 && t.elapsed() > Duration::from_millis(350) {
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

/// A notice on its way: its slot in the sheet, when it came.
struct Toast {
    text: String,
    tone: Tone,
    slot: usize,
    born: Instant,
    painted: bool,
}

impl Toast {
    fn gone(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.born) > TOAST_IN + TOAST_LIFE + TOAST_OUT
    }
    /// How far it is in (0..=1) at `now`.
    fn shown(&self, now: Instant) -> f32 {
        let age = now.saturating_duration_since(self.born);
        if age < TOAST_IN {
            anim::ease_out(age.as_secs_f32() / TOAST_IN.as_secs_f32())
        } else if age < TOAST_IN + TOAST_LIFE {
            1.0
        } else {
            1.0 - anim::ease_in((age - TOAST_IN - TOAST_LIFE).as_secs_f32() / TOAST_OUT.as_secs_f32())
        }
    }
}

/// Everything a panel repaint depends on, rounded: a repaint only when it differs. The page's
/// text (path, rows, note) is told by its generation, not copied.
#[derive(Clone, PartialEq, Default)]
struct Painted {
    content: u64,
    at: usize,
    bar: i32,
    scroll: i32,
    slide: i32,
    knobs: Vec<i32>,
    theme: usize,
}

/// The frames shown each second.
#[derive(Default)]
struct Fps {
    count: u32,
    since: Option<Instant>,
    value: f32,
}

#[derive(Default)]
struct Cost {
    n: u32,
    total: Duration,
    max: Duration,
    /// The frames' own work (keys, the page read from the model) meanwhile.
    frames: u32,
    frame_total: Duration,
    frame_max: Duration,
    since: Option<Instant>,
}

/// The trainer menu of a presenter.
pub(super) struct ModMenu {
    on: bool,
    at: usize,
    /// The model's page as last read: path, list, note; `content` changes when they do.
    path: Vec<String>,
    list: List,
    note: String,
    content: u64,
    /// The model's revision they were read at (`None`: not read yet).
    read_at: Option<u64>,
    /// Closed by a key still held: the game gets its input back once the keys held then are
    /// let go (or after [`HOLD_MAX`]), so it never sees them pressed.
    closing: Option<(Instant, u64)>,
    first: usize,
    open: Tween,
    bar: Tween,
    scroll: Tween,
    /// A page sliding out: its list, scroll, which way, when it started.
    slide: Option<(List, f32, i32, Instant)>,
    knobs: Vec<(String, Tween)>,
    painter: Option<Painter>,
    /// A painter being made on a thread of its own (letters, the still parts) for a scale: the
    /// first opening then costs no hitch.
    making: Option<(i32, std::sync::mpsc::Receiver<Painter>)>,
    gpu: Option<gpu::Gpu>,
    /// Drawings of a former scale, let go some frames later (the card may still read them).
    retired: Vec<(gpu::Gpu, u32)>,
    failed: bool,
    painted: Option<Painted>,
    header_at: Option<Instant>,
    toasts: Vec<Toast>,
    waiting: VecDeque<(String, Tone)>,
    widget: String,
    widget_painted: Option<String>,
    widget_at: Option<Instant>,
    fps: Fps,
    cost: Cost,
}

impl ModMenu {
    pub(super) fn new() -> ModMenu {
        let on = crate::modmenu_api::wanted();
        if on {
            let _ = pressed();
            crate::modmenu_api::load_drawing_settings();
            if crate::modmenu_api::flag("MOD_MENU_OPEN").as_deref() == Some("1") {
                MOD_MENU_OPEN.store(true, Ordering::Relaxed);
            }
        }
        let now = Instant::now();
        ModMenu {
            on,
            at: 0,
            path: Vec::new(),
            list: List::default(),
            note: String::new(),
            content: 0,
            read_at: None,
            closing: None,
            first: 0,
            open: Tween::still(0.0, now),
            bar: Tween::still(0.0, now),
            scroll: Tween::still(0.0, now),
            slide: None,
            knobs: Vec::new(),
            painter: None,
            making: None,
            gpu: None,
            retired: Vec::new(),
            failed: false,
            painted: None,
            header_at: None,
            toasts: Vec::new(),
            waiting: VecDeque::new(),
            widget: String::new(),
            widget_painted: None,
            widget_at: None,
            fps: Fps::default(),
            cost: Cost::default(),
        }
    }

    /// A frame was presented: the keys pressed since the last one, the page as it is now.
    pub(super) fn frame(&mut self) {
        if !self.on {
            return;
        }
        let now = Instant::now();
        self.count_frame(now);
        let mut keys = std::mem::take(&mut *pressed().lock().unwrap_or_else(|e| e.into_inner()));
        keys.extend(std::mem::take(&mut *crate::modmenu_api::INJECTED.lock().unwrap_or_else(|e| e.into_inner())).iter().flat_map(|k| keys_named(k)));
        // The REPL's test keys.
        keys.retain(|k| match *k {
            Key::Hold(ms) => {
                *TEST_HELD.lock().unwrap_or_else(|e| e.into_inner()) = Some(now + Duration::from_millis(u64::from(ms)));
                false
            }
            Key::Settings => {
                crate::SETTINGS_MENU_OPEN.store(true, Ordering::Relaxed);
                false
            }
            _ => true,
        });
        // The F1 menu and this one are not shown together: F1 shown closes this one (F1 keeps the
        // game's input itself), and only F2 is read meanwhile (no line, no hotkey).
        let f1 = crate::SETTINGS_MENU_OPEN.load(Ordering::Relaxed);
        if f1 {
            keys.retain(|k| *k == Key::Toggle);
            if MOD_MENU_OPEN.swap(false, Ordering::Relaxed) {
                tracing::info!("mod menu: hidden by the F1 menu");
            }
            self.closing = None;
        }
        self.release_held(now);
        let mut guard = MODEL.lock().unwrap_or_else(|e| e.into_inner());
        let Some(model) = guard.as_mut() else { return };
        model.frame();
        for key in keys {
            let shown = MOD_MENU_OPEN.load(Ordering::Relaxed) && self.closing.is_none();
            if key == Key::Toggle {
                let show = toggled(shown, CLEAN.swap(false, Ordering::Relaxed));
                if show {
                    MOD_MENU_OPEN.store(true, Ordering::Relaxed);
                    self.closing = None;
                    crate::SETTINGS_MENU_OPEN.store(false, Ordering::Relaxed);
                } else {
                    self.close(now);
                }
                tracing::info!(open = show, "mod menu: shown or hidden");
                continue;
            }
            if self.closing.is_some() {
                continue;
            }
            if !shown {
                if let Key::Num(n) = key {
                    model.hotkey(n);
                }
                continue;
            }
            self.refresh(&**model, now);
            let n = self.list.rows.len().max(1);
            let typing = model.query().is_some();
            match key {
                Key::Up => self.at = (self.at + n - 1) % n,
                Key::Down => self.at = (self.at + 1) % n,
                Key::PgUp => self.at = self.at.saturating_sub(10),
                Key::PgDn => self.at = (self.at + 10).min(n - 1),
                Key::Home => self.at = 0,
                Key::End => self.at = n - 1,
                Key::Left => model.adjust(self.at, -1),
                Key::Right => model.adjust(self.at, 1),
                Key::Enter => {
                    if self.list.rows.get(self.at).is_some_and(|r| !r.disabled) {
                        model.activate(self.at);
                    }
                }
                Key::BackRepeat => {
                    if typing {
                        model.erase();
                    }
                }
                Key::Back if typing && model.erase() => {}
                Key::Back | Key::Esc => {
                    if !model.back() {
                        self.close(now);
                    }
                }
                Key::Char(c) if typing => model.type_char(c),
                Key::Fav => model.favourite(self.at),
                Key::Tab => model.search(),
                Key::Num(k) => model.bind(self.at, k),
                Key::Char(_) | Key::Toggle | Key::Hold(_) | Key::Settings => {}
            }
            if let Some(at) = model.take_cursor() {
                self.at = at;
            }
            // A line that hid the menu (clean recording): the keys held kept from the game too.
            if !MOD_MENU_OPEN.load(Ordering::Relaxed) {
                MOD_MENU_OPEN.store(true, Ordering::Relaxed);
                self.close(now);
            }
        }
        if let Some(at) = model.take_cursor() {
            self.at = at;
        }
        let visible = MOD_MENU_OPEN.load(Ordering::Relaxed) && self.closing.is_none();
        if visible {
            self.refresh(&**model, now);
        } else {
            TYPING.store(false, Ordering::Relaxed);
        }
        drop(guard);
        let shown = self.open.target() > 0.5;
        if visible != shown {
            if visible {
                self.open.go(1.0, OPEN, Ease::Out, now);
            } else {
                self.open.go(0.0, CLOSE, Ease::In, now);
            }
        }
        self.notices(now);
        if visible || shown {
            let c = &mut self.cost;
            let took = now.elapsed();
            c.frames += 1;
            c.frame_total += took;
            c.frame_max = c.frame_max.max(took);
        }
        self.log_cost(now);
    }

    /// Hides the menu; the game gets its input back once the keys held now are let go.
    fn close(&mut self, now: Instant) {
        let held = held();
        if held == 0 {
            MOD_MENU_OPEN.store(false, Ordering::Relaxed);
            self.closing = None;
        } else {
            self.closing = Some((now, held));
        }
    }

    /// Closed with keys held: the game's input back once they are let go.
    fn release_held(&mut self, now: Instant) {
        if let Some((since, keys)) = self.closing
            && (held() & keys == 0 || now.saturating_duration_since(since) >= HOLD_MAX)
        {
            self.closing = None;
            MOD_MENU_OPEN.store(false, Ordering::Relaxed);
            tracing::info!(held_ms = now.saturating_duration_since(since).as_millis() as u64, "mod menu: the game's input given back (the keys were let go)");
        }
    }

    /// The model's page read again when its revision changed (every frame for [`ALWAYS`]); the
    /// picked line followed in any case.
    fn refresh(&mut self, model: &dyn crate::modmenu_api::Model, now: Instant) {
        let rev = model.revision();
        if rev != ALWAYS && self.read_at == Some(rev) {
            self.follow_cursor(now);
            return;
        }
        self.read_at = Some(rev);
        let rows = model.rows();
        self.at = self.at.min(rows.len().saturating_sub(1));
        let path = model.path();
        TYPING.store(model.query().is_some(), Ordering::Relaxed);
        let note = model.note();
        if note != self.note {
            self.note = note;
            self.content += 1;
        }
        self.follow(path, List { rows, at: self.at }, now);
    }

    fn count_frame(&mut self, now: Instant) {
        let since = *self.fps.since.get_or_insert(now);
        self.fps.count += 1;
        let dt = now.saturating_duration_since(since);
        if dt >= Duration::from_millis(500) {
            self.fps.value = self.fps.count as f32 / dt.as_secs_f32();
            self.fps.count = 0;
            self.fps.since = Some(now);
        }
    }

    /// The animations that follow the model's page: the bar, the scroll, a page sliding, the
    /// switches.
    fn follow(&mut self, path: Vec<String>, list: List, now: Instant) {
        let n = list.rows.len();
        if path != self.path {
            // Another page: it slides in (from the right going deeper, from the left back).
            let dir = if path.len() >= self.path.len() { 1 } else { -1 };
            if !self.path.is_empty() && self.open.at(now) > 0.5 {
                self.slide = Some((std::mem::take(&mut self.list), self.scroll.at(now), dir, now));
            }
            self.first = first_shown(list.at, n, paint::SHOWN, 0);
            self.bar.set(list.at as f32, now);
            self.scroll.set(self.first as f32, now);
            self.knobs.clear();
            self.path = path;
            self.list = list;
            self.content += 1;
            return;
        }
        if list.at != self.list.at {
            self.bar.go(list.at as f32, GLIDE, Ease::Out, now);
        }
        let first = first_shown(list.at, n, paint::SHOWN, self.first);
        if first != self.first {
            self.first = first;
            self.scroll.go(first as f32, SCROLL, Ease::Out, now);
        }
        // A switch that changed slides its knob.
        for (k, row) in list.rows.iter().enumerate() {
            if let (Kind::Toggle(on), Some(old)) = (row.shown_kind(), self.list.rows.get(k))
                && old.label == row.label
                && old.shown_kind() == Kind::Toggle(!on)
            {
                let mut tw = Tween::still(if on { 0.0 } else { 1.0 }, now);
                tw.go(if on { 1.0 } else { 0.0 }, KNOB, Ease::InOut, now);
                self.knobs.retain(|(l, _)| *l != row.label);
                self.knobs.push((row.label.clone(), tw));
            }
        }
        self.knobs.retain(|(_, tw)| tw.moving(now));
        if self.slide.as_ref().is_some_and(|s| now.saturating_duration_since(s.3) >= SLIDE) {
            self.slide = None;
        }
        if list.rows != self.list.rows {
            self.content += 1;
        }
        self.list = list;
    }

    /// [`ModMenu::follow`] for the picked line only (the page unchanged).
    fn follow_cursor(&mut self, now: Instant) {
        let n = self.list.rows.len();
        self.at = self.at.min(n.saturating_sub(1));
        if self.at != self.list.at {
            self.bar.go(self.at as f32, GLIDE, Ease::Out, now);
            self.list.at = self.at;
            let first = first_shown(self.at, n, paint::SHOWN, self.first);
            if first != self.first {
                self.first = first;
                self.scroll.go(first as f32, SCROLL, Ease::Out, now);
            }
        }
        self.knobs.retain(|(_, tw)| tw.moving(now));
        if self.slide.as_ref().is_some_and(|s| now.saturating_duration_since(s.3) >= SLIDE) {
            self.slide = None;
        }
    }

    /// New notices into free slots; old ones out.
    fn notices(&mut self, now: Instant) {
        self.waiting.extend(crate::modmenu_api::take_toasts());
        while self.waiting.len() > 8 {
            self.waiting.pop_front();
        }
        self.toasts.retain(|t| !t.gone(now));
        while self.toasts.len() < paint::TOASTS
            && let Some((text, tone)) = self.waiting.pop_front()
        {
            let slot = (0..paint::TOASTS).find(|s| self.toasts.iter().all(|t| t.slot != *s)).unwrap_or(0);
            self.toasts.push(Toast { text, tone, slot, born: now, painted: false });
        }
        if INFO_ON.load(Ordering::Relaxed) && self.widget_at.is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_millis(500)) {
            self.widget_at = Some(now);
            let game = INFO.lock().unwrap_or_else(|e| e.into_inner()).clone();
            self.widget = if game.is_empty() { format!("{:.0} FPS", self.fps.value) } else { format!("{:.0} FPS  ·  {game}", self.fps.value) };
        }
    }

    /// The painter for this scale: asked of a thread at once, taken when made, with the card's
    /// parts made then (on this thread). A frame or two without the menu until then.
    fn prepare(&mut self, host: &Host, scale: i32) {
        if self.painter.as_ref().is_some_and(|p| p.lay.rs == scale) {
            return;
        }
        // One made at a time: one for another scale (the window was being sized) is waited for,
        // then let go.
        if let Some((s, rx)) = &self.making {
            let s = *s;
            match rx.try_recv() {
                Ok(p) if s == scale => {
                    self.making = None;
                    self.install(host, p);
                }
                Ok(_) => self.making = None,
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.making = None;
                    if s == scale {
                        self.install(host, Painter::new(scale, crate::modmenu_api::theme()));
                    }
                }
            }
            return;
        }
        let theme = crate::modmenu_api::theme();
        let (tx, rx) = std::sync::mpsc::channel();
        let made = std::thread::Builder::new().name("fatality mod menu letters".into()).spawn(move || {
            let _ = tx.send(Painter::new(scale, theme));
        });
        match made {
            Ok(_) => self.making = Some((scale, rx)),
            Err(_) => self.install(host, Painter::new(scale, theme)),
        }
    }

    fn install(&mut self, host: &Host, p: Painter) {
        let t0 = Instant::now();
        let blend = crate::modmenu_api::flag("MOD_MENU_BLEND").as_deref() != Some("0");
        // The former scale's drawing may still be read by the card: let go some frames later.
        if let Some(old) = self.gpu.take() {
            self.retired.push((old, RETIRE_FRAMES));
        }
        self.gpu = gpu::Gpu::new(host, p.lay.sheet, blend);
        self.failed = self.gpu.is_none();
        tracing::info!(
            scale = p.lay.rs,
            system_letters = p.fonts.system,
            blending = self.gpu.as_ref().is_some_and(|g| g.blends()),
            card_parts_us = t0.elapsed().as_micros() as u64,
            "mod menu: drawing made (ahead of its first opening)"
        );
        self.painter = Some(p);
        self.painted = None;
        self.widget_painted = None;
        for t in &mut self.toasts {
            t.painted = false;
        }
    }

    /// Records the menu's parts onto `back` (in the copy-destination state).
    pub(super) fn draw(&mut self, host: &Host, list: &HostList, back: &ID3D12Resource, (width, height): (u32, u32), format: DXGI_FORMAT) {
        if !self.on || self.failed || CLEAN.load(Ordering::Relaxed) {
            return;
        }
        let now = Instant::now();
        for r in &mut self.retired {
            r.1 = r.1.saturating_sub(1);
        }
        self.retired.retain(|r| r.1 > 0);
        // Made ahead, from the first frames (the loading screens), not at the first opening.
        self.prepare(host, (height / 540).max(1) as i32);
        let open = self.open.at(now);
        let widget = INFO_ON.load(Ordering::Relaxed);
        if open <= 0.001 && self.toasts.is_empty() && !widget {
            return;
        }
        let t0 = Instant::now();
        let (Some(painter), Some(gpu)) = (self.painter.as_mut(), self.gpu.as_mut()) else { return };
        let theme = crate::modmenu_api::theme();
        if theme != painter.theme {
            painter.set_theme(theme);
            self.painted = None;
            self.widget_painted = None;
            for t in &mut self.toasts {
                t.painted = false;
            }
        }
        let lay = painter.lay;
        let mut painted_any = false;
        // The panel.
        if open > 0.001 {
            let slide_t = self.slide.as_ref().map(|s| anim::ease_out(now.saturating_duration_since(s.3).as_secs_f32() / SLIDE.as_secs_f32()));
            let lw = lay.list().w as f32;
            let knobs: Vec<i32> = self.knobs.iter().map(|(_, tw)| (tw.at(now) * 100.0) as i32).collect();
            let key = Painted {
                content: self.content,
                at: self.list.at,
                bar: (self.bar.at(now) * 100.0).round() as i32,
                scroll: (self.scroll.at(now) * 100.0).round() as i32,
                slide: slide_t.map_or(1000, |t| (t * 1000.0) as i32),
                knobs,
                theme,
            };
            if self.painted.as_ref() != Some(&key) {
                let hint = self.list.rows.get(self.list.at).map(|r| r.hint.as_str()).unwrap_or("");
                let knob = |k: usize, on: bool| {
                    let label = self.list.rows.get(k).map(|r| r.label.as_str()).unwrap_or("");
                    self.knobs.iter().find(|(l, _)| l == label).map_or(if on { 1.0 } else { 0.0 }, |(_, tw)| tw.at(now))
                };
                let (dx, out) = match (&self.slide, slide_t) {
                    (Some((old, scroll, dir, _)), Some(t)) if t < 1.0 => ((*dir as f32 * lw * (1.0 - t)) as i32, Some((old, *scroll, (-(*dir) as f32 * lw * t) as i32))),
                    _ => (0, None),
                };
                let scene = Scene { path: &self.path, list: &self.list, bar: self.bar.at(now), scroll: self.scroll.at(now), dx, out, knob: &knob, hint, note: &self.note };
                painter.panel(&scene, now);
                gpu.touch(lay.panel.y, lay.panel.bottom());
                self.painted = Some(key);
                self.header_at = Some(now);
                painted_any = true;
            } else if painter_has_lights(painter) && self.header_at.is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_millis(33)) {
                painter.header_anim(now, true);
                let h = lay.header();
                gpu.touch(h.y, h.bottom());
                self.header_at = Some(now);
                painted_any = true;
            }
        }
        // The notices and the widget.
        for t in self.toasts.iter_mut().filter(|t| !t.painted) {
            painter.toast(t.slot, &t.text, t.tone);
            let r = lay.toasts[t.slot];
            gpu.touch(r.y, r.bottom());
            t.painted = true;
            painted_any = true;
        }
        if widget && self.widget_painted.as_deref() != Some(self.widget.as_str()) {
            painter.widget(&self.widget);
            gpu.touch(lay.widget.y, lay.widget.bottom());
            self.widget_painted = Some(self.widget.clone());
            painted_any = true;
        }
        // Where the parts go.
        let s = lay.rs;
        let mut parts = Vec::with_capacity(5);
        if open > 0.001 {
            let slide = ((1.0 - open) * -18.0 * s as f32) as i32;
            parts.push(gpu::Part { src: lay.panel, x: 24 * s - lay.p(paint::M) + slide, y: 40 * s - lay.p(paint::M), w: lay.panel.w, h: lay.panel.h, opacity: open });
        }
        let mut sorted: Vec<&Toast> = self.toasts.iter().collect();
        sorted.sort_by_key(|t| t.born);
        for (k, t) in sorted.iter().enumerate() {
            let shown = t.shown(now);
            let r = lay.toasts[t.slot];
            let x = width as i32 - r.w - 14 * s + ((1.0 - shown) * (r.w + 20 * s) as f32) as i32;
            parts.push(gpu::Part { src: r, x, y: 34 * s + k as i32 * (r.h + 2 * s), w: r.w, h: r.h, opacity: shown });
        }
        if widget {
            let r = lay.widget;
            parts.push(gpu::Part { src: r, x: width as i32 - r.w - 14 * s, y: 10 * s, w: r.w, h: r.h, opacity: 1.0 });
        }
        if let (Some(painter), Some(gpu)) = (self.painter.as_ref(), self.gpu.as_mut()) {
            gpu.record(host, &list.list, back, (width, height), format, &painter.sheet, &parts);
        }
        if painted_any {
            self.account(t0.elapsed(), now);
        }
    }

    /// A repaint's cost.
    fn account(&mut self, took: Duration, now: Instant) {
        let c = &mut self.cost;
        c.n += 1;
        c.total += took;
        c.max = c.max.max(took);
        c.since.get_or_insert(now);
    }

    /// The costs in the log every 10 s while the menu is shown or repaints: the repaints
    /// (drawing + upload) and the frames' own work (keys, the page read from the model).
    fn log_cost(&mut self, now: Instant) {
        let c = &mut self.cost;
        let since = *c.since.get_or_insert(now);
        if now.saturating_duration_since(since) < Duration::from_secs(10) {
            return;
        }
        if c.n > 0 || c.frames > 0 {
            tracing::info!(
                repaints = c.n,
                mean_us = (c.total / c.n.max(1)).as_micros() as u64,
                max_us = c.max.as_micros() as u64,
                frames = c.frames,
                frame_mean_us = (c.frame_total / c.frames.max(1)).as_micros() as u64,
                frame_max_us = c.frame_max.as_micros() as u64,
                "mod menu: drawing cost (repaint + upload; frame: keys + page)"
            );
        }
        *c = Cost { since: Some(now), ..Cost::default() };
    }
}

/// Frames a former drawing is kept before it is let go (more than the frames the card can be
/// behind).
const RETIRE_FRAMES: u32 = 8;

/// What F2 does: whether the menu is shown after it. `shown`: it is shown now; `was_clean`:
/// clean recording was on (F2 ends it and always shows the menu).
fn toggled(shown: bool, was_clean: bool) -> bool {
    was_clean || !shown
}

fn painter_has_lights(p: &Painter) -> bool {
    paint::theme(p.theme).lights.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_names_from_the_repl() {
        assert_eq!(keys_named("F2"), vec![Key::Toggle]);
        assert_eq!(keys_named(" Down "), vec![Key::Down]);
        assert_eq!(keys_named("Num3"), vec![Key::Num(3)]);
        assert_eq!(keys_named("Num0"), Vec::<Key>::new());
        assert_eq!(keys_named("Text:Ad_m"), vec![Key::Char('a'), Key::Char('d'), Key::Char(' '), Key::Char('m')]);
        assert_eq!(keys_named("Nope"), Vec::<Key>::new());
        assert_eq!(keys_named("Esc"), vec![Key::Esc]);
        assert_eq!(keys_named("Hold:400"), vec![Key::Hold(400)]);
        assert_eq!(keys_named("F1"), vec![Key::Settings]);
    }

    #[test]
    fn a_notice_slides_in_stays_and_leaves() {
        let born = Instant::now();
        let t = Toast { text: "x".into(), tone: Tone::Ok, slot: 0, born, painted: false };
        assert_eq!(t.shown(born), 0.0);
        assert_eq!(t.shown(born + TOAST_IN + Duration::from_millis(5)), 1.0);
        assert!(t.shown(born + TOAST_IN + TOAST_LIFE + TOAST_OUT / 2) < 1.0);
        assert!(!t.gone(born + TOAST_IN + TOAST_LIFE));
        assert!(t.gone(born + TOAST_IN + TOAST_LIFE + TOAST_OUT + Duration::from_millis(1)));
    }

    #[test]
    fn f2_ends_clean_recording_and_shows_the_menu() {
        assert!(toggled(false, false), "hidden: F2 shows it");
        assert!(!toggled(true, false), "shown: F2 hides it");
        assert!(toggled(false, true), "clean recording (hidden): F2 shows it at once");
        assert!(toggled(true, true));
    }

    #[test]
    fn a_menu_closed_with_a_key_held_keeps_it_from_the_game() {
        let mut m = ModMenu::new();
        let now = Instant::now();
        // Nothing held (a key from the REPL): closed at once.
        HELD.store(0, Ordering::Relaxed);
        MOD_MENU_OPEN.store(true, Ordering::Relaxed);
        m.close(now);
        assert!(!MOD_MENU_OPEN.load(Ordering::Relaxed) && m.closing.is_none());
        // Esc still held: the game's input stays blocked until it is let go.
        HELD.store(1 << 7, Ordering::Relaxed);
        MOD_MENU_OPEN.store(true, Ordering::Relaxed);
        m.close(now);
        assert!(MOD_MENU_OPEN.load(Ordering::Relaxed) && m.closing.is_some());
        m.release_held(now + Duration::from_millis(100));
        assert!(MOD_MENU_OPEN.load(Ordering::Relaxed), "still held");
        // Another key pressed meanwhile does not keep it.
        HELD.store(1 << 2, Ordering::Relaxed);
        m.release_held(now + Duration::from_millis(150));
        assert!(!MOD_MENU_OPEN.load(Ordering::Relaxed) && m.closing.is_none());
        // Held for ever (a stuck key): let go after a while.
        HELD.store(1 << 16 << 13, Ordering::Relaxed);
        MOD_MENU_OPEN.store(true, Ordering::Relaxed);
        m.close(now);
        m.release_held(now + HOLD_MAX);
        assert!(!MOD_MENU_OPEN.load(Ordering::Relaxed));
        HELD.store(0, Ordering::Relaxed);
    }

    /// A model of `n` lines that counts its reads.
    struct Lines {
        n: usize,
        rev: u64,
        reads: std::sync::Arc<std::sync::atomic::AtomicU32>,
    }

    impl crate::modmenu_api::Model for Lines {
        fn page(&self) -> String {
            "Modèles".into()
        }
        fn rows(&self) -> Vec<crate::modmenu_api::Row> {
            self.reads.fetch_add(1, Ordering::Relaxed);
            (0..self.n).map(|i| crate::modmenu_api::Row::new(format!("Modèle {i:03}"), "").hint("Entrée le fait apparaître")).collect()
        }
        fn activate(&mut self, _i: usize) {}
        fn back(&mut self) -> bool {
            false
        }
        fn note(&self) -> String {
            String::new()
        }
        fn revision(&self) -> u64 {
            self.rev
        }
    }

    #[test]
    fn the_page_is_read_again_only_when_it_changed() {
        let reads = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
        let mut model = Lines { n: 340, rev: 1, reads: reads.clone() };
        let mut m = ModMenu::new();
        let now = Instant::now();
        m.refresh(&model, now);
        assert_eq!(reads.load(Ordering::Relaxed), 1);
        let content = m.content;
        // The same revision: not read, the picked line still followed.
        m.at = 25;
        m.refresh(&model, now);
        assert_eq!(reads.load(Ordering::Relaxed), 1);
        assert_eq!((m.list.at, m.content), (25, content));
        assert!(m.bar.moving(now + Duration::from_millis(10)));
        // A new revision with the same lines: read, but nothing to repaint.
        model.rev = 2;
        m.refresh(&model, now);
        assert_eq!((reads.load(Ordering::Relaxed), m.content), (2, content));
        // Other lines: repainted.
        model.n = 12;
        model.rev = 3;
        m.refresh(&model, now);
        assert!(m.content > content);
        assert_eq!(m.list.at, 11, "the picked line kept on the page");
        // A model without revisions is read every frame.
        model.rev = ALWAYS;
        m.refresh(&model, now);
        m.refresh(&model, now);
        assert_eq!(reads.load(Ordering::Relaxed), 5);
        // What a frame costs on a page of 340 lines, read every frame or by revision.
        model.n = 340;
        let t = Instant::now();
        for _ in 0..200 {
            m.refresh(&model, now);
        }
        let every = t.elapsed() / 200;
        model.rev = 4;
        let t = Instant::now();
        for _ in 0..200 {
            m.refresh(&model, now);
        }
        let cached = t.elapsed() / 200;
        eprintln!("a frame on 340 lines: read every frame {every:?}, by revision {cached:?}");
        assert!(cached < every);
    }

    #[test]
    fn following_a_page_glides_the_bar_and_slides_pages() {
        let mut m = ModMenu::new();
        let now = Instant::now();
        m.open.set(1.0, now);
        let rows: Vec<_> = (0..30).map(|i| crate::modmenu_api::Row::new(format!("L{i}"), if i == 3 { "OFF" } else { "" })).collect();
        m.follow(vec!["Accueil".into()], List { rows: rows.clone(), at: 0 }, now);
        assert!(m.slide.is_none(), "the first page does not slide");
        m.follow(vec!["Accueil".into()], List { rows: rows.clone(), at: 20 }, now);
        assert!(m.bar.moving(now + Duration::from_millis(50)));
        assert_eq!(m.bar.at(now + GLIDE), 20.0);
        assert!(m.first > 0 && m.scroll.target() == m.first as f32);
        let mut flipped = rows.clone();
        flipped[3].value = "ON".into();
        m.follow(vec!["Accueil".into()], List { rows: flipped, at: 20 }, now);
        assert_eq!(m.knobs.len(), 1, "the switch's knob moves");
        m.follow(vec!["Accueil".into(), "Joueur".into()], List { rows, at: 0 }, now);
        assert!(m.slide.as_ref().is_some_and(|s| s.2 == 1), "deeper: slides from the right");
        assert_eq!(m.bar.at(now), 0.0);
        assert!(m.knobs.is_empty());
    }
}
