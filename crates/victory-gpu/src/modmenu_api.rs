//! What the F2 trainer menu (`host/modmenu.rs`, `FATALITY_MOD_MENU=1`) shows and does: the
//! pages come from a model the layer above sets (`victory-hle`'s trainer, which calls the
//! title's script natives); this crate draws them and reads the keys and the pad.

use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

/// The menu is shown: the title gets neither keyboard nor pad meanwhile (read by the input
/// module).
pub static MOD_MENU_OPEN: AtomicBool = AtomicBool::new(false);

/// One line of a page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub label: String,
    /// Shown on the right: a toggle's state, an amount, `>` for a sub-page.
    pub value: String,
    /// Greyed out and not run (an action that does not work yet).
    pub disabled: bool,
}

impl Row {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Row {
        Row { label: label.into(), value: value.into(), disabled: false }
    }
    pub fn off(label: impl Into<String>, value: impl Into<String>) -> Row {
        Row { label: label.into(), value: value.into(), disabled: true }
    }
}

/// The menu's content.
pub trait Model: Send {
    /// The page's name, shown under the header.
    fn page(&self) -> String;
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
}

pub static MODEL: Mutex<Option<Box<dyn Model>>> = Mutex::new(None);

/// Sets the menu's content.
pub fn set_model(model: Box<dyn Model>) {
    *MODEL.lock().unwrap_or_else(|e| e.into_inner()) = Some(model);
}

/// The menu is asked for (`FATALITY_MOD_MENU=1`).
pub fn wanted() -> bool {
    flag("MOD_MENU").as_deref() == Some("1")
}

/// A switch of the menu, by its `FATALITY_...` name or its `VICTORY_...` one (the launcher
/// passes the first, `victory play` turns it into the second); empty is unset.
pub fn flag(name: &str) -> Option<String> {
    [format!("FATALITY_{name}"), format!("VICTORY_{name}")]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
}

/// Keys for the menu from elsewhere (the research REPL, tests): `F2`, `Up`, `Down`, `Left`,
/// `Right`, `Enter`, `Back`.
pub static INJECTED: Mutex<Vec<String>> = Mutex::new(Vec::new());
