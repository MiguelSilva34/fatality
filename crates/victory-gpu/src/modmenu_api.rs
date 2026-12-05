//! What the F2 trainer menu (`host/modmenu.rs`, `FATALITY_MOD_MENU=1`) shows and does: the
//! pages come from a model the layer above sets (`victory-hle`'s trainer, which calls the
//! title's script natives); this crate draws them and reads the keys and the pad.
//!
//! Besides the model: short notices ("toasts") any thread can post, a few switches shared by the
//! drawing and the trainer (clean recording, the info widget and its line), the menu's saved
//! settings (`modmenu.ini`) and the text matching the menu's search uses.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};

/// The menu is shown: the title gets neither keyboard nor pad meanwhile (read by the input
/// module).
pub static MOD_MENU_OPEN: AtomicBool = AtomicBool::new(false);

/// What a line is, for how it is drawn and what Left / Right do.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Kind {
    /// Told by the value: `ON` / `OFF` a switch, `>` a sub-page, anything else a value.
    #[default]
    Auto,
    /// Runs something.
    Action,
    /// Opens a page.
    Link,
    /// A switch, drawn as a pill whose knob slides.
    Toggle(bool),
    /// A value among several (‹ value ›), stepped with Left / Right.
    Choice,
    /// A value on a track (`at` in 0..=1), stepped with Left / Right.
    Slider(f32),
    /// The text typed for a search (the value), with a caret.
    Input,
}

/// A small mark on the right of a line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Badge {
    #[default]
    None,
    /// New in this version.
    New,
    /// Not done yet (its natives are not known): the line is greyed out.
    Soon,
    /// Works, but not checked everywhere yet.
    Exp,
}

/// One line of a page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub label: String,
    /// Shown on the right: a toggle's state, an amount, `>` for a sub-page.
    pub value: String,
    /// Greyed out and not run (an action that does not work yet).
    pub disabled: bool,
    pub kind: Kind,
    pub badge: Badge,
    /// A sentence under the list while the line is picked.
    pub hint: String,
    /// Marked as a favourite (a star).
    pub fav: bool,
}

impl Row {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Row {
        Row { label: label.into(), value: value.into(), ..Row::default() }
    }
    /// A line that does nothing yet.
    pub fn off(label: impl Into<String>, value: impl Into<String>) -> Row {
        Row { label: label.into(), value: value.into(), disabled: true, badge: Badge::Soon, ..Row::default() }
    }
    pub fn kind(mut self, kind: Kind) -> Row {
        self.kind = kind;
        self
    }
    pub fn badge(mut self, badge: Badge) -> Row {
        self.badge = badge;
        self
    }
    pub fn hint(mut self, hint: impl Into<String>) -> Row {
        self.hint = hint.into();
        self
    }
    /// The kind, `Auto` told by the value.
    pub fn shown_kind(&self) -> Kind {
        match self.kind {
            Kind::Auto => match self.value.as_str() {
                "ON" => Kind::Toggle(true),
                "OFF" => Kind::Toggle(false),
                ">" => Kind::Link,
                "" => Kind::Action,
                _ => Kind::Choice,
            },
            k => k,
        }
    }
}

/// The menu's content.
pub trait Model: Send {
    /// The page's name, shown under the header.
    fn page(&self) -> String;
    /// The pages from the first one to this one (the breadcrumbs).
    fn path(&self) -> Vec<String> {
        vec![self.page()]
    }
    fn rows(&self) -> Vec<Row>;
    /// Enter / A on row `i`.
    fn activate(&mut self, i: usize);
    /// Left / Right on row `i` (`step` -1 or +1).
    fn adjust(&mut self, _i: usize, _step: i32) {}
    /// Backspace / B: `false` when already on the first page (the menu then closes).
    fn back(&mut self) -> bool;
    /// A line under the list: what the last action did.
    fn note(&self) -> String;
    /// The row to pick after a page change (`None`: keep it).
    fn take_cursor(&mut self) -> Option<usize> {
        None
    }
    /// Called while the menu is open and also closed, about every frame.
    fn frame(&mut self) {}
    /// The page takes typed text (a search): what was typed so far.
    fn query(&self) -> Option<String> {
        None
    }
    /// A letter typed while [`Model::query`] is `Some`.
    fn type_char(&mut self, _c: char) {}
    /// Backspace while [`Model::query`] is `Some`: `false` when there was nothing to erase.
    fn erase(&mut self) -> bool {
        false
    }
    /// F / Y on row `i`: a favourite, or not.
    fn favourite(&mut self, _i: usize) {}
    /// Tab: the search over every page.
    fn search(&mut self) {}
    /// A numeric keypad key (1..=9) pressed on row `i` with the menu open: that key runs the
    /// row from now on.
    fn bind(&mut self, _i: usize, _key: u8) {}
    /// A numeric keypad key (1..=9) pressed with the menu closed.
    fn hotkey(&mut self, _key: u8) {}
    /// Changes whenever [`Model::path`], [`Model::rows`], [`Model::note`] or [`Model::query`]
    /// may have changed: the menu reads them again only then. [`ALWAYS`] (the default): read
    /// them every frame.
    fn revision(&self) -> u64 {
        ALWAYS
    }
}

/// A [`Model::revision`] that asks for the page to be read every frame.
pub const ALWAYS: u64 = u64::MAX;

pub static MODEL: Mutex<Option<Box<dyn Model>>> = Mutex::new(None);

/// Sets the menu's content.
pub fn set_model(model: Box<dyn Model>) {
    *MODEL.lock().unwrap_or_else(|e| e.into_inner()) = Some(model);
}

/// The menu is asked for (`FATALITY_MOD_MENU=1`; read once).
pub fn wanted() -> bool {
    static WANTED: OnceLock<bool> = OnceLock::new();
    *WANTED.get_or_init(|| flag("MOD_MENU").as_deref() == Some("1"))
}

/// A switch of the menu, by its `FATALITY_...` name or its `VICTORY_...` one (the launcher
/// passes the first, `victory play` turns it into the second); empty is unset.
pub fn flag(name: &str) -> Option<String> {
    [format!("FATALITY_{name}"), format!("VICTORY_{name}")]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
}

/// Keys for the menu from elsewhere (the research REPL, tests): `F2`, `Up`, `Down`, `Left`,
/// `Right`, `Enter`, `Back`, `Esc`, `PgUp`, `PgDn`, `Home`, `End`, `Fav`, `Tab`, `Num<1-9>`
/// (a hotkey: bound when the menu is open, run when closed), `Text:<letters>` (typed; `_` is a
/// space); for tests, `Hold:<ms>` (a key counted as held that long) and `F1` (the F1 menu
/// shown).
pub static INJECTED: Mutex<Vec<String>> = Mutex::new(Vec::new());

// ---------------------------------------------------------------------------------------------
// Notices.

/// A notice's colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Done.
    Ok,
    /// Said for information.
    Info,
    /// Done in part, or waiting.
    Warn,
    /// Refused.
    Err,
}

static TOASTS: Mutex<Vec<(String, Tone)>> = Mutex::new(Vec::new());

/// A short notice slid in at the top right of the picture for a few seconds (any thread).
pub fn toast(text: impl Into<String>, tone: Tone) {
    if !wanted() && !cfg!(test) {
        return;
    }
    let mut t = TOASTS.lock().unwrap_or_else(|e| e.into_inner());
    if t.len() < 16 {
        t.push((text.into(), tone));
    }
}

/// The notices posted since the last call (the drawing).
pub fn take_toasts() -> Vec<(String, Tone)> {
    std::mem::take(&mut *TOASTS.lock().unwrap_or_else(|e| e.into_inner()))
}

// ---------------------------------------------------------------------------------------------
// Shared switches.

/// Clean recording: nothing of ours is drawn (menu, notices, widget, the stats line).
pub static CLEAN: AtomicBool = AtomicBool::new(false);
/// The info widget (position, speed, FPS) is drawn at the top right.
pub static INFO_ON: AtomicBool = AtomicBool::new(false);
/// The widget's line from the game (position, speed, time of day), set by the trainer.
pub static INFO: Mutex<String> = Mutex::new(String::new());
/// The colour theme (an index into the drawing's themes); [`THEME_AUTO`]: by the date.
pub static THEME: AtomicU8 = AtomicU8::new(THEME_AUTO);
pub const THEME_AUTO: u8 = u8::MAX;
/// The names of the themes, in their order.
pub const THEMES: [&str; 4] = ["Fatality", "Océan", "Coucher de soleil", "Noël"];
/// Snow falls in the header (the Christmas theme).
pub static SNOW: AtomicBool = AtomicBool::new(true);

/// The theme in use: the one picked, or by the date (Christmas in December).
pub fn theme() -> usize {
    match THEME.load(Ordering::Relaxed) {
        THEME_AUTO => {
            if local_month() == 12 {
                3
            } else {
                0
            }
        }
        t => usize::from(t).min(THEMES.len() - 1),
    }
}

/// The month of the PC's clock (1..=12).
pub fn local_month() -> u16 {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct SystemTime {
            year: u16,
            month: u16,
            weekday: u16,
            day: u16,
            hour: u16,
            minute: u16,
            second: u16,
            ms: u16,
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetLocalTime(t: *mut SystemTime);
        }
        let mut t = SystemTime { year: 0, month: 0, weekday: 0, day: 0, hour: 0, minute: 0, second: 0, ms: 0 };
        // SAFETY: room for the answer.
        unsafe { GetLocalTime(&mut t) };
        t.month
    }
    #[cfg(not(windows))]
    {
        1
    }
}

// ---------------------------------------------------------------------------------------------
// Saved settings: `modmenu.ini` (`key = value` lines) in `FATALITY_HOME`, `VICTORY_HOME` or
// `%LOCALAPPDATA%\Fatality`.

/// The settings, read once and written back at each change.
pub fn settings() -> &'static Mutex<Settings> {
    static S: OnceLock<Mutex<Settings>> = OnceLock::new();
    S.get_or_init(|| {
        let Some(path) = settings_file() else { return Mutex::new(Settings::default()) };
        let (s, keep) = read_settings(std::fs::read(&path));
        if keep {
            // Not read as written: the file is copied aside before the first write.
            tracing::warn!("mod menu: the settings file was not read whole; a copy (modmenu.ini.bak) is kept before it is written");
            BACK_UP.store(true, Ordering::Relaxed);
        }
        Mutex::new(s)
    })
}

/// The settings file must be copied aside (`modmenu.ini.bak`) before it is written: it was
/// there but not read whole.
static BACK_UP: AtomicBool = AtomicBool::new(false);

/// The settings from the file's bytes (a UTF-8 byte order mark is skipped, bytes that are not
/// UTF-8 replaced); `true` when the file must be kept before it is written over (it was not
/// read, or not read whole). A file that is not there is no settings, and nothing to keep.
fn read_settings(read: std::io::Result<Vec<u8>>) -> (Settings, bool) {
    match read {
        Ok(bytes) => {
            let text = String::from_utf8_lossy(&bytes);
            let whole = matches!(text, std::borrow::Cow::Borrowed(_));
            (Settings::parse(text.strip_prefix('\u{feff}').unwrap_or(&text)), !whole)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Settings::default(), false),
        Err(_) => (Settings::default(), true),
    }
}

/// The file the settings are kept in.
pub fn settings_file() -> Option<std::path::PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(std::path::PathBuf::from);
    set("FATALITY_HOME").or_else(|| set("VICTORY_HOME")).or_else(|| set("LOCALAPPDATA").map(|b| b.join("Fatality"))).map(|d| d.join("modmenu.ini"))
}

/// Settings as ordered `key = value` pairs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub map: BTreeMap<String, String>,
}

impl Settings {
    /// Reads `key = value` lines; `#` and `;` start comments, other lines are skipped.
    pub fn parse(text: &str) -> Settings {
        let map = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with(';'))
            .filter_map(|l| l.split_once('='))
            .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
            .filter(|(k, _)| !k.is_empty())
            .collect();
        Settings { map }
    }
    pub fn text(&self) -> String {
        let mut out = String::from("# Fatality: the F2 menu's settings (written by the menu)\n");
        for (k, v) in &self.map {
            out.push_str(&format!("{k} = {v}\n"));
        }
        out
    }
    pub fn get(&self, key: &str) -> Option<&str> {
        self.map.get(key).map(String::as_str)
    }
    pub fn flag(&self, key: &str) -> Option<bool> {
        self.get(key).map(|v| v == "1" || v.eq_ignore_ascii_case("on") || v.eq_ignore_ascii_case("true"))
    }
    /// The values whose keys start with `prefix`, with the rest of their key.
    pub fn with_prefix<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> + 'a {
        self.map.range(prefix.to_owned()..).take_while(move |(k, _)| k.starts_with(prefix)).map(move |(k, v)| (&k[prefix.len()..], v.as_str()))
    }
    /// Sets `key` (`None`: removes it); whether anything changed. A key keeps no `=`, line
    /// break or leading `#` / `;` (they would not read back).
    pub fn set(&mut self, key: &str, value: Option<String>) -> bool {
        let key = key.replace(['=', '\r', '\n'], "-");
        let key = key.trim().trim_start_matches(['#', ';']).trim();
        if key.is_empty() {
            return false;
        }
        let value = value.map(|v| v.replace(['\r', '\n'], " "));
        match value {
            Some(v) => self.map.insert(key.to_owned(), v.clone()).as_ref() != Some(&v),
            None => self.map.remove(key).is_some(),
        }
    }
}

/// Settings are changed in memory only (other crates' tests).
pub static NO_SAVE: AtomicBool = AtomicBool::new(false);

/// Sets a setting and writes the file (off the caller's thread).
pub fn save_setting(key: &str, value: Option<String>) {
    // Writes run off this thread; a later one holds every change, so an older one that comes
    // after it is skipped (the count is taken with the text, under the same lock).
    static GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    static WRITING: Mutex<()> = Mutex::new(());
    let (text, turn) = {
        let mut s = settings().lock().unwrap_or_else(|e| e.into_inner());
        if !s.set(key, value) {
            return;
        }
        (s.text(), GEN.fetch_add(1, Ordering::SeqCst) + 1)
    };
    if cfg!(test) || NO_SAVE.load(Ordering::Relaxed) {
        return;
    }
    let Some(path) = settings_file() else { return };
    std::thread::spawn(move || {
        let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        if GEN.load(Ordering::SeqCst) != turn {
            return;
        }
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // A file that was not read whole is copied aside first, and not written over without it.
        if BACK_UP.load(Ordering::Relaxed) && path.exists() {
            if let Err(e) = std::fs::copy(&path, path.with_extension("ini.bak")) {
                tracing::warn!(error = %e, "mod menu: the settings file could not be copied aside; it is not written");
                return;
            }
            BACK_UP.store(false, Ordering::Relaxed);
        }
        // Written aside then moved, so a crash never leaves half a file.
        let tmp = path.with_extension("ini.tmp");
        if let Err(e) = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, &path)) {
            let _ = std::fs::remove_file(&tmp);
            tracing::warn!(error = %e, "mod menu: the settings file could not be written");
        }
    });
}

/// A saved setting.
pub fn setting(key: &str) -> Option<String> {
    settings().lock().unwrap_or_else(|e| e.into_inner()).get(key).map(str::to_owned)
}

/// Applies the drawing's saved settings (theme, snow, widget).
pub fn load_drawing_settings() {
    let s = settings().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = s.get("theme") {
        let t = THEMES.iter().position(|n| fold(n) == fold(t)).map_or(THEME_AUTO, |i| i as u8);
        THEME.store(t, Ordering::Relaxed);
    }
    if let Some(on) = s.flag("snow") {
        SNOW.store(on, Ordering::Relaxed);
    }
    if let Some(on) = s.flag("info") {
        INFO_ON.store(on, Ordering::Relaxed);
    }
}

// ---------------------------------------------------------------------------------------------
// Search.

/// Text for matching: lower case, French accents taken off, runs of other characters as one
/// space.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = true;
    for c in s.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'à' | 'â' | 'ä' | 'á' => 'a',
            'ç' => 'c',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'í' => 'i',
            'ô' | 'ö' | 'ó' => 'o',
            'ù' | 'û' | 'ü' | 'ú' => 'u',
            'ÿ' => 'y',
            'œ' => {
                out.push('o');
                'e'
            }
            'æ' => {
                out.push('a');
                'e'
            }
            c if c.is_ascii_alphanumeric() => c,
            _ => ' ',
        };
        if c == ' ' {
            if !space {
                out.push(' ');
            }
            space = true;
        } else {
            out.push(c);
            space = false;
        }
    }
    out.trim_end().to_owned()
}

/// How well `text` matches the search `query` (both as typed): `None` when some word of the
/// query is in no word of the text; lower is better (a word that starts the same counts more).
pub fn score(text: &str, query: &str) -> Option<u32> {
    let (text, query) = (fold(text), fold(query));
    if query.is_empty() {
        return Some(0);
    }
    let words: Vec<&str> = text.split(' ').collect();
    let mut total = 0;
    for q in query.split(' ') {
        let best = words.iter().enumerate().filter_map(|(i, w)| if w.starts_with(q) { Some(i as u32) } else if w.contains(q) { Some(100 + i as u32) } else { None }).min()?;
        total += best;
    }
    Some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_tell_their_kind() {
        assert_eq!(Row::new("A", "ON").shown_kind(), Kind::Toggle(true));
        assert_eq!(Row::new("A", "OFF").shown_kind(), Kind::Toggle(false));
        assert_eq!(Row::new("A", ">").shown_kind(), Kind::Link);
        assert_eq!(Row::new("A", "").shown_kind(), Kind::Action);
        assert_eq!(Row::new("A", "X2").shown_kind(), Kind::Choice);
        assert_eq!(Row::new("A", "x").kind(Kind::Slider(0.5)).shown_kind(), Kind::Slider(0.5));
        let soon = Row::off("Armure", "");
        assert!(soon.disabled);
        assert_eq!(soon.badge, Badge::Soon);
    }

    #[test]
    fn folding_and_scores() {
        assert_eq!(fold("Véhicule  INDESTRUCTIBLE !"), "vehicule indestructible");
        assert_eq!(fold("Cœur"), "coeur");
        assert_eq!(score("Mode dieu", "dieu"), Some(1));
        assert_eq!(score("Mode dieu", "mod"), Some(0));
        assert_eq!(score("Mode dieu", "ieu"), Some(101));
        assert_eq!(score("Mode dieu", "voiture"), None);
        assert_eq!(score("Téléporter au point", "tele point"), Some(2));
        assert!(score("Bravado Buffalo", "buf").unwrap() < score("Super Buffalo", "uff").unwrap());
        assert_eq!(score("anything", ""), Some(0));
    }

    #[test]
    fn settings_round_trip() {
        let s = Settings::parse("# comment\n theme = Noël \nfav.vehicle.0123=1\n\nbad line\n;x=y\nbookmark.Plage = 1.0 2.0 3.0\n");
        assert_eq!(s.get("theme"), Some("Noël"));
        assert_eq!(s.get("fav.vehicle.0123"), Some("1"));
        assert_eq!(s.get("x"), None);
        let favs: Vec<_> = s.with_prefix("fav.vehicle.").collect();
        assert_eq!(favs, vec![("0123", "1")]);
        let again = Settings::parse(&s.text());
        assert_eq!(again, s);
        let mut t = again;
        assert!(t.set("info", Some("1".into())));
        assert!(!t.set("info", Some("1".into())));
        assert_eq!(t.flag("info"), Some(true));
        assert!(t.set("info", None));
        assert!(!t.set("info", None));
        assert!(t.set("k", Some("a\nb".into())));
        assert_eq!(t.get("k"), Some("a b"));
        // Keys that would not read back are mended.
        assert!(t.set("#a=b\nc", Some("1".into())));
        assert_eq!(t.get("a-b-c"), Some("1"));
        assert!(!t.set(" ;# ", Some("1".into())));
        assert_eq!(Settings::parse(&t.text()), t);
    }

    #[test]
    fn settings_files_not_read_whole_are_kept() {
        let (s, keep) = read_settings(Ok(b"\xef\xbb\xbftheme = Noel\nsnow = 0\n".to_vec()));
        assert_eq!((s.get("theme"), s.get("snow"), keep), (Some("Noel"), Some("0"), false), "a byte order mark is skipped");
        let (s, keep) = read_settings(Ok(b"fav.player|Mode dieu = 1\nname = \xff\n".to_vec()));
        assert_eq!(s.get("fav.player|Mode dieu"), Some("1"));
        assert!(keep, "bytes that are not UTF-8: a copy is kept");
        let (s, keep) = read_settings(Err(std::io::ErrorKind::NotFound.into()));
        assert_eq!((s, keep), (Settings::default(), false));
        let (_, keep) = read_settings(Err(std::io::ErrorKind::PermissionDenied.into()));
        assert!(keep, "a file that could not be read is not written over without a copy");
    }

    #[test]
    fn toasts_queue() {
        toast("Véhicule apparu", Tone::Ok);
        let t = take_toasts();
        assert!(t.iter().any(|(s, tone)| s == "Véhicule apparu" && *tone == Tone::Ok));
    }
}
