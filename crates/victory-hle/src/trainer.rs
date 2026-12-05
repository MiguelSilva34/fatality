//! The F2 trainer menu's content (`FATALITY_MOD_MENU=1`): pages of actions, each one a few
//! calls of the title's own script natives (`script_hook::call`), run on a script thread.
//!
//! The natives are known by their handler's hash in build 1.0.2.1 (PE timestamp 1794606036).
//! Their roles come from our own trace and tests and from the NativeDB of
//! github.com/modpapi/scripthook-vi (`nativedb/db/1794606036/natives.json`, CC BY 4.0), which
//! names handlers by their place in the code and their argument layout; see `natives.rs`. A
//! line whose natives are not known yet is shown greyed out (SOON) and does nothing. Nothing
//! here goes to the network or writes the save itself.
//!
//! Menu v2 (December 2026): the pages, toggles and spawners of Fatality-Neo's trainer (our own
//! code), written again for the new drawing (switches, sliders, hints, badges, notices), plus
//! the vehicle spawner by family with search and favourites, bodyguards, the free camera and
//! its field of view, a time-of-day slider, teleport bookmarks and undo, an info widget, a
//! search over every page, favourites and numeric keypad hotkeys, all kept in the menu's
//! settings file (`modmenu.ini` in the Fatality home folder). What other projects gave is
//! credited where it is used:
//! - modpapi/scripthook-vi (GPL-3.0-or-later; NativeDB and name tables CC BY 4.0): native
//!   arguments (weather form, collections, vehicle natives), vehicle and loadout names;
//! - 0x000NULL/vicehook (MIT, Copyright (c) 2026 Ethan Aldrich; licence text in CREDITS.md):
//!   values and names, no code: weather names, super jump, explosive bullets / one-shot kills,
//!   never wanted, densities, world toggles;
//! - oakboat/gta6master (MIT): the role of the unnamed fuel native;
//! - viper-community/viper and tsuremen2/MandyMenu (GPL-3.0-or-later): story character keys;
//! - edupode/Xbox-game-trainer (GPL-3.0-or-later; "Xbox Game Trainer by edupode —
//!   https://github.com/edupode/Xbox-game-trainer"): bodyguards (collection + group), places;
//! - yrndeen/ghst-trainer, Keel62155/VIctoryTrainer, RomanFama592/victory-probe-mod
//!   (GPL-3.0-or-later): fuel refill, drunk / no gravity natives, places.

mod data;
pub mod natives;
mod pages;
mod vehicle_names;

pub use natives as n;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use victory_gpu::modmenu_api::{self as api, Kind, Model, Row, Tone, set_model};

use crate::script_hook::{TICK_ON, call, f, natives as hooked, now_ms_pub, pack, run_on_script_thread, set_frame_tick, set_tick};

fn known(hash: u64) -> bool {
    hash != 0 && hooked().and_then(|n| n.handler(hash)).is_some()
}

/// What the menu shares with the actions it starts.
#[derive(Default)]
struct State {
    note: String,
    /// The title's vehicle models (64-bit keys), boats marked, read from its vehicle table.
    models: Vec<(u64, bool)>,
}

type St = Arc<Mutex<State>>;

/// A page of the menu.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
enum Page {
    Main,
    Player,
    Weapons,
    Vehicles,
    Spawner,
    /// A family of vehicles (`data::FAMILIES`).
    Family(u8),
    VehicleSearch,
    GameModels,
    World,
    Teleport,
    Places,
    Bookmarks,
    Peds,
    Camera,
    Settings,
    Hotkeys,
    Favourites,
    Misc,
    Search,
}

/// The pages the search and the hotkeys look through.
fn searched_pages() -> Vec<Page> {
    let mut v = vec![Page::Player, Page::Weapons, Page::Vehicles, Page::Spawner, Page::World, Page::Teleport, Page::Places, Page::Bookmarks, Page::Peds, Page::Camera, Page::Settings, Page::Misc];
    v.extend((0..data::FAMILIES.len() as u8).map(Page::Family));
    v
}

impl Page {
    fn title(self) -> String {
        match self {
            Page::Main => "Accueil".into(),
            Page::Player => "Joueur".into(),
            Page::Weapons => "Armes".into(),
            Page::Vehicles => "Véhicules".into(),
            Page::Spawner => "Faire apparaître".into(),
            Page::Family(i) => data::FAMILIES.get(usize::from(i)).copied().unwrap_or("?").into(),
            Page::VehicleSearch => "Chercher un véhicule".into(),
            Page::GameModels => "Modèles du jeu".into(),
            Page::World => "Monde".into(),
            Page::Teleport => "Téléportation".into(),
            Page::Places => "Lieux".into(),
            Page::Bookmarks => "Mes repères".into(),
            Page::Peds => "PNJ et gardes du corps".into(),
            Page::Camera => "Caméra et écran".into(),
            Page::Settings => "Réglages du menu".into(),
            Page::Hotkeys => "Touches rapides".into(),
            Page::Favourites => "Mes favoris".into(),
            Page::Misc => "Divers".into(),
            Page::Search => "Recherche".into(),
        }
    }
    /// The page's name in the settings file.
    fn id(self) -> String {
        match self {
            Page::Family(i) => format!("family{i}"),
            p => format!("{p:?}").to_lowercase(),
        }
    }
    fn from_id(id: &str) -> Option<Page> {
        if let Some(i) = id.strip_prefix("family") {
            return i.parse::<u8>().ok().filter(|&i| usize::from(i) < data::FAMILIES.len()).map(Page::Family);
        }
        searched_pages().into_iter().chain([Page::Main]).find(|p| p.id() == id)
    }
}

/// A line of the menu by where it is: its page and its label.
type Spot = (Page, String);

/// A spot as a key of the settings file: `<page>|<label>`, the label's `%`, `=` and line
/// breaks written `%25`, `%3D`, `%0A`, `%0D` (a key keeps none of them).
fn spot_key((page, label): &Spot) -> String {
    format!("{}|{}", page.id(), label.replace('%', "%25").replace('=', "%3D").replace('\n', "%0A").replace('\r', "%0D"))
}

fn spot_from(key: &str) -> Option<Spot> {
    let (page, label) = key.split_once('|')?;
    let label = label.replace("%0D", "\r").replace("%0A", "\n").replace("%3D", "=").replace("%25", "%");
    Some((Page::from_id(page)?, label))
}

/// Bumped when what the pages show changes by an action, a notice or a job's end (the menu then
/// reads the page again; see [`Trainer::revision`]).
static REV: AtomicU64 = AtomicU64::new(1);

fn changed() {
    REV.fetch_add(1, Ordering::Relaxed);
}

/// What a notice says and how it looks.
fn tell(state: &St, text: impl Into<String>, tone: Tone) {
    let text = text.into();
    tracing::info!(note = %text, "trainer");
    api::toast(text.clone(), tone);
    state.lock().unwrap_or_else(|e| e.into_inner()).note = text;
    changed();
}

/// Something done.
fn note(state: &St, text: impl Into<String>) {
    tell(state, text, Tone::Ok);
}

/// Something not done (and why).
fn warn(state: &St, text: impl Into<String>) {
    tell(state, text, Tone::Warn);
}

/// The player's ped.
///
/// # Safety
/// On a script thread between natives.
pub(crate) unsafe fn ped() -> [u64; 2] {
    // SAFETY: as the caller promises.
    let r = unsafe { call(n::PLAYER_PED_ID, &[]) }.unwrap_or_default();
    [r[0], r[1]]
}

pub(crate) fn unpack3(r: [u64; 4]) -> (f32, f32, f32) {
    (f32::from_bits(r[0] as u32), f32::from_bits((r[0] >> 32) as u32), f32::from_bits(r[1] as u32))
}

fn is_none(e: [u64; 2]) -> bool {
    e[0] == 0 && e[1] == 0
}

/// An entity's position.
///
/// # Safety
/// On a script thread between natives.
unsafe fn coords(e: [u64; 2]) -> (f32, f32, f32) {
    // SAFETY: as the caller promises.
    unpack3(unsafe { call(n::GET_ENTITY_COORDS, &[e[0], e[1], 0]) }.unwrap_or_default())
}

/// The player's position.
///
/// # Safety
/// On a script thread between natives.
pub(crate) unsafe fn position() -> (f32, f32, f32) {
    // SAFETY: as the caller promises.
    unsafe { coords(ped()) }
}

/// The vehicle the player is in (or uses).
///
/// # Safety
/// On a script thread between natives.
unsafe fn vehicle() -> Option<[u64; 2]> {
    // SAFETY: as the caller promises.
    unsafe {
        let p = ped();
        let v = call(n::GET_VEHICLE_PED_IS_USING, &[p[0], p[1], 0]).unwrap_or_default();
        let v = [v[0], v[1]];
        (!is_none(v)).then_some(v)
    }
}

/// Where the player was before each teleport of the menu (the last 20).
static UNDO: Mutex<Vec<(f32, f32, f32)>> = Mutex::new(Vec::new());

/// Puts the player (or the vehicle it drives) at (x, y, z); where it was is kept for undo.
///
/// # Safety
/// On a script thread between natives.
pub(crate) unsafe fn teleport(x: f32, y: f32, z: f32) {
    // SAFETY: as the caller promises.
    unsafe {
        let here = position();
        if here.0.is_finite() && here.1.is_finite() && here.2.is_finite() {
            let mut undo = UNDO.lock().unwrap_or_else(|e| e.into_inner());
            if undo.len() >= 20 {
                undo.remove(0);
            }
            undo.push(here);
        }
        put(x, y, z);
    }
}

/// Puts the player (or the vehicle it drives) at (x, y, z).
///
/// # Safety
/// On a script thread between natives.
unsafe fn put(x: f32, y: f32, z: f32) {
    if !(x.is_finite() && y.is_finite() && z.is_finite()) {
        tracing::warn!(x, y, z, "trainer: a place that is not a number; not gone to");
        return;
    }
    // SAFETY: as the caller promises.
    unsafe {
        let who = vehicle().unwrap_or_else(|| ped());
        call(n::SET_ENTITY_COORDS, &[who[0], who[1], pack(x, y), pack(z, 0.0), 0, 0, 0, 1, 0]);
    }
}

/// Teleports to (x, y) on the ground when it is loaded (`z` when it is not 0, else 150 m up).
///
/// # Safety
/// On a script thread between natives.
unsafe fn teleport_ground(x: f32, y: f32, z: f32) -> f32 {
    // SAFETY: as the caller promises.
    unsafe {
        call(n::REQUEST_COLLISION_AT_COORD, &[pack(x, y), pack(if z != 0.0 { z } else { 100.0 }, 0.0)]);
        let to = if z != 0.0 { z + 0.5 } else { ground(x, y).map_or(150.0, |g| g + 1.0) };
        teleport(x, y, to);
        to
    }
}

/// The heading of the camera, else the player's, in radians (GTA VI's natives give radians:
/// GET_ENTITY_HEADING read 2.478 and the camera's yaw stayed within +-pi in run r4).
///
/// # Safety
/// On a script thread between natives.
unsafe fn heading() -> f32 {
    // SAFETY: as the caller promises.
    unsafe {
        if let Some(r) = call(n::GET_GAMEPLAY_CAM_ROT, &[2]) {
            let (_, _, z) = unpack3(r);
            if z.is_finite() && z.abs() <= 7.0 {
                return z;
            }
        }
        let p = ped();
        f32::from_bits(call(n::GET_ENTITY_HEADING, &[p[0], p[1]]).unwrap_or_default()[0] as u32)
    }
}

/// A point `d` metres ahead of the player, along the camera.
///
/// # Safety
/// On a script thread between natives.
unsafe fn ahead(d: f32) -> (f32, f32, f32) {
    // SAFETY: as the caller promises.
    unsafe {
        let (x, y, z) = position();
        let h = heading();
        (x - d * h.sin(), y + d * h.cos(), z)
    }
}

/// The ground's height under (x, y), looked for from high up; `None` where nothing is loaded.
///
/// # Safety
/// On a script thread between natives.
pub(crate) unsafe fn ground(x: f32, y: f32) -> Option<f32> {
    for from in [1000.0f32, 500.0, 200.0, 100.0, 50.0] {
        let mut z = [0u64; 2];
        let mut normal = [0u64; 4];
        // SAFETY: as the caller promises; the native writes the height and normal through the pointers.
        let r = unsafe { call(n::GET_GROUND_Z_AND_NORMAL, &[pack(x, y), pack(from, 0.0), z.as_mut_ptr() as u64, normal.as_mut_ptr() as u64]) }?;
        if r[0] & 0xff != 0 {
            let g = f32::from_bits(z[0] as u32);
            if g.is_finite() {
                return Some(g);
            }
        }
    }
    None
}

/// The first result as a boolean.
///
/// # Safety
/// On a script thread between natives.
unsafe fn truth(hash: u64, args: &[u64]) -> bool {
    // SAFETY: as the caller promises.
    unsafe { call(hash, args) }.is_some_and(|r| r[0] & 0xff != 0)
}

fn toggle(on: bool) -> &'static str {
    if on { "ON" } else { "OFF" }
}

type Act = Box<dyn FnOnce(&mut Trainer)>;
type Step = Box<dyn FnOnce(&mut Trainer, i32)>;

/// A line of a page and what Enter (and Left / Right) do on it.
struct Item {
    row: Row,
    act: Option<Act>,
    step: Option<Step>,
}

impl Item {
    fn new(label: impl Into<String>, value: impl Into<String>, needs: &[u64], act: impl FnOnce(&mut Trainer) + 'static) -> Item {
        if needs.iter().all(|&h| known(h)) {
            Item { row: Row::new(label, value), act: Some(Box::new(act)), step: None }
        } else {
            soon(label)
        }
    }
    fn hint(mut self, hint: impl Into<String>) -> Item {
        self.row.hint = hint.into();
        self
    }
    fn badge(mut self, badge: api::Badge) -> Item {
        if !self.row.disabled {
            self.row.badge = badge;
        }
        self
    }
    fn kind(mut self, kind: Kind) -> Item {
        if !self.row.disabled {
            self.row.kind = kind;
        }
        self
    }
}

/// A line that does nothing yet: its natives are not known (or not checked) in this build.
fn soon(label: impl Into<String>) -> Item {
    Item { row: Row::off(label, ""), act: None, step: None }
}

/// A sub-page.
fn link(label: impl Into<String>, page: Page) -> Item {
    Item { row: Row::new(label, ">"), act: Some(Box::new(move |t: &mut Trainer| t.go(page))), step: None }
}

/// An action run on a script thread.
fn action(label: impl Into<String>, needs: &[u64], job: impl FnOnce(&St) + Send + 'static) -> Item {
    Item::new(label, "", needs, move |t| t.job(job))
}

/// An action on the player's vehicle.
fn on_vehicle(label: &str, needs: &[u64], job: unsafe fn([u64; 2]) -> &'static str) -> Item {
    let mut needs = needs.to_vec();
    needs.push(n::GET_VEHICLE_PED_IS_USING);
    action(label, &needs, move |s| {
        // SAFETY: run on a script thread between natives.
        match unsafe { vehicle() } {
            Some(v) => note(s, unsafe { job(v) }),
            None => warn(s, "Vous n'êtes pas dans un véhicule"),
        }
    })
}

/// A toggle: `apply(on)` runs on a script thread when it changes; the ticks keep it applied.
fn switch(label: &str, flag: &'static AtomicBool, needs: &[u64], apply: unsafe fn(bool) -> &'static str) -> Item {
    let on = flag.load(Ordering::Relaxed);
    Item::new(label, toggle(on), needs, move |t| {
        let on = !flag.load(Ordering::Relaxed);
        flag.store(on, Ordering::Relaxed);
        update_tick();
        t.job(move |s| {
            // SAFETY: run on a script thread between natives.
            let text = unsafe { apply(on) };
            tell(s, text, Tone::Info);
        });
    })
    .kind(Kind::Toggle(on))
}

/// The next place of a choice of `len` values: Enter (`wrap`) goes round, Left and Right stop
/// at the ends.
fn next_choice(at: usize, len: usize, d: i32, wrap: bool) -> usize {
    if len == 0 {
        return at;
    }
    let to = at as i32 + d;
    if wrap { to.rem_euclid(len as i32) as usize } else { to.clamp(0, len as i32 - 1) as usize }
}

/// A choice among `len` values, stepped with Left / Right (Enter: next); `apply(index)` runs
/// on a script thread after each step.
fn choice(label: &str, at: &'static AtomicUsize, len: usize, shown: String, needs: &[u64], apply: unsafe fn(usize) -> String) -> Item {
    let go = move |t: &mut Trainer, d: i32, wrap: bool| {
        let i = next_choice(at.load(Ordering::Relaxed), len, d, wrap);
        at.store(i, Ordering::Relaxed);
        update_tick();
        t.job(move |s| {
            // SAFETY: run on a script thread between natives.
            let text = unsafe { apply(i) };
            tell(s, text, Tone::Info);
        });
    };
    let mut item = Item::new(label, shown, needs, move |t| go(t, 1, true)).kind(Kind::Choice);
    if item.act.is_some() {
        item.step = Some(Box::new(move |t: &mut Trainer, d: i32| go(t, d, false)));
    }
    item
}

/// A choice drawn as a slider (its place along the track).
fn slider(label: &str, at: &'static AtomicUsize, len: usize, shown: String, needs: &[u64], apply: unsafe fn(usize) -> String) -> Item {
    let place = at.load(Ordering::Relaxed) as f32 / (len.max(2) - 1) as f32;
    choice(label, at, len, shown, needs, apply).kind(Kind::Slider(place))
}

/// A choice made on the menu's side only (no native): `apply(index)` runs at once.
fn local_choice(label: &str, at: usize, values: Vec<String>, apply: fn(usize) -> String) -> Item {
    let len = values.len();
    let shown = values.get(at).cloned().unwrap_or_default();
    let go = move |t: &mut Trainer, d: i32, wrap: bool| {
        let i = next_choice(at, len, d, wrap);
        let text = apply(i);
        tell(&t.state, text, Tone::Info);
    };
    Item { row: Row::new(label, shown).kind(Kind::Choice), act: Some(Box::new(move |t| go(t, 1, true))), step: Some(Box::new(move |t, d| go(t, d, false))) }
}

/// A switch on the menu's side only (no native).
fn local_switch(label: &str, flag: &'static AtomicBool, apply: fn(bool) -> String) -> Item {
    let on = flag.load(Ordering::Relaxed);
    Item {
        row: Row::new(label, toggle(on)).kind(Kind::Toggle(on)),
        act: Some(Box::new(move |t: &mut Trainer| {
            let on = !flag.load(Ordering::Relaxed);
            flag.store(on, Ordering::Relaxed);
            update_tick();
            let text = apply(on);
            tell(&t.state, text, Tone::Info);
        })),
        step: None,
    }
}

/// A vehicle model the spawner offers.
struct Vehicle {
    key: u64,
    model: &'static str,
    name: String,
    family: usize,
}

/// The vehicles with a name (`vehicle_names.rs`), by name.
fn vehicles() -> &'static [Vehicle] {
    static LIST: OnceLock<Vec<Vehicle>> = OnceLock::new();
    LIST.get_or_init(|| {
        let mut v: Vec<Vehicle> = vehicle_names::VEHICLE_NAMES
            .iter()
            .filter(|e| data::spawnable(e.1))
            .map(|&(key, model, name)| Vehicle { key, model, name: data::shown_name(model, name), family: data::family(model) })
            .collect();
        // The same shown name twice: the model name tells them apart.
        let names: Vec<String> = v.iter().map(|e| e.name.clone()).collect();
        for (i, e) in v.iter_mut().enumerate() {
            if names.iter().enumerate().any(|(j, n)| j != i && *n == e.name) {
                e.name = format!("{} ({})", e.name, e.model);
            }
        }
        v.sort_by_cached_key(|e| sort_key(&e.name));
        v
    })
}

/// A vehicle's place in the lists: its name without a leading model year ('85 ...).
fn sort_key(name: &str) -> String {
    let rest = name.strip_prefix('\u{27}').filter(|r| r.len() > 3 && r.as_bytes()[..2].iter().all(u8::is_ascii_digit) && r.as_bytes()[2] == b' ').map_or(name, |r| &r[3..]);
    api::fold(rest)
}

/// A vehicle model's name when known.
fn vehicle_label(key: u64, n: usize) -> String {
    match vehicles().iter().find(|v| v.key == key) {
        Some(v) => v.name.clone(),
        None if n == 0 => format!("Modèle {:04X}", key >> 48),
        None => format!("Modèle {n:03}"),
    }
}

/// The user's teleport bookmarks: name, x, y, z (kept in the settings as `bookmark.<n>`).
static BOOKMARKS: Mutex<Vec<(String, f32, f32, f32)>> = Mutex::new(Vec::new());

fn load_bookmarks() {
    // The settings are let go before the bookmarks are taken (saving takes them the other way).
    let mut list: Vec<(u32, (String, f32, f32, f32))> = api::settings()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .with_prefix("bookmark.")
        .filter_map(|(k, v)| {
            let n = k.parse::<u32>().ok()?;
            Some((n, parse_bookmark(v)?))
        })
        .collect();
    list.sort_by_key(|e| e.0);
    *BOOKMARKS.lock().unwrap_or_else(|e| e.into_inner()) = list.into_iter().map(|e| e.1).collect();
}

fn parse_bookmark(v: &str) -> Option<(String, f32, f32, f32)> {
    let mut parts = v.split(';').map(str::trim);
    let name = parts.next()?.to_owned();
    let mut num = || parts.next()?.parse::<f32>().ok().filter(|v| v.is_finite());
    let (x, y, z) = (num()?, num()?, num()?);
    (!name.is_empty()).then_some((name, x, y, z))
}

/// Writes the bookmarks back (all of them: their numbers follow their order).
fn save_bookmarks(list: &[(String, f32, f32, f32)], before: usize) {
    for (i, (name, x, y, z)) in list.iter().enumerate() {
        api::save_setting(&format!("bookmark.{}", i + 1), Some(format!("{};{x:.2};{y:.2};{z:.2}", name.replace(';', ","))));
    }
    for i in list.len()..before {
        api::save_setting(&format!("bookmark.{}", i + 1), None);
    }
}

/// The game's clock as last read: minutes of the day + 1 (0: not read yet).
static CLOCK: AtomicU32 = AtomicU32::new(0);

fn clock_text() -> String {
    match CLOCK.load(Ordering::Relaxed) {
        0 => "--:--".into(),
        m => format!("{:02}:{:02}", (m - 1) / 60, (m - 1) % 60),
    }
}

/// Reads the game's clock into [`CLOCK`].
///
/// # Safety
/// On a script thread between natives.
unsafe fn read_clock() -> (u64, u64) {
    // SAFETY: as the caller promises.
    let (h, m) = unsafe { (u64::from(call(n::GET_CLOCK_HOURS, &[]).unwrap_or_default()[0] as u32) % 24, u64::from(call(n::GET_CLOCK_MINUTES, &[]).unwrap_or_default()[0] as u32) % 60) };
    CLOCK.store((h * 60 + m + 1) as u32, Ordering::Relaxed);
    (h, m)
}

struct Trainer {
    page: Page,
    stack: Vec<(Page, usize)>,
    cursor: Option<usize>,
    state: St,
    /// What was typed on the search pages.
    query: String,
    /// The search's results (their spots), made when the query changes.
    found: Vec<Spot>,
    /// Favourite lines (`fav.<page>|<label>`).
    favs: Vec<Spot>,
    /// Numeric keypad hotkeys (`hotkey.<n>`).
    hotkeys: HashMap<u8, Spot>,
}

impl Trainer {
    fn new(state: St) -> Trainer {
        let s = api::settings().lock().unwrap_or_else(|e| e.into_inner());
        let favs = s.with_prefix("fav.").filter(|(_, v)| *v == "1").filter_map(|(k, _)| spot_from(k)).collect();
        let hotkeys = s.with_prefix("hotkey.").filter_map(|(k, v)| Some((k.parse::<u8>().ok().filter(|k| (1..=9).contains(k))?, spot_from(v)?))).collect();
        drop(s);
        Trainer { page: Page::Main, stack: Vec::new(), cursor: None, state, query: String::new(), found: Vec::new(), favs, hotkeys }
    }

    fn go(&mut self, page: Page) {
        self.stack.push((self.page, self.cursor.unwrap_or(0)));
        self.page = page;
        self.cursor = Some(0);
        if matches!(page, Page::Search | Page::VehicleSearch) {
            self.query.clear();
            self.find();
        }
        if page == Page::World && hooked().is_some() {
            // SAFETY: run on a script thread between natives.
            run_on_script_thread(|| unsafe {
                read_clock();
            });
        }
    }

    fn job(&self, f: impl FnOnce(&St) + Send + 'static) {
        let state = self.state.clone();
        if hooked().is_none() {
            warn(&self.state, "Les natives du jeu ne sont pas accrochées");
            return;
        }
        run_on_script_thread(move || f(&state));
    }

    /// The lines of `page`, with their favourite stars.
    fn items(&self, page: Page) -> Vec<Item> {
        let mut v = self.items_of(page);
        if !matches!(page, Page::Search | Page::Favourites | Page::Hotkeys | Page::VehicleSearch) {
            for it in &mut v {
                it.row.fav = self.favs.iter().any(|(p, l)| *p == page && *l == it.row.label);
            }
        }
        v
    }

    /// The item at a spot.
    fn item_at(&self, spot: &Spot) -> Option<Item> {
        let mut items = self.items(spot.0);
        let i = items.iter().position(|it| it.row.label == spot.1)?;
        Some(items.swap_remove(i))
    }

    /// The spot of line `i` of this page (on the search and favourite pages: the line found).
    fn spot(&self, i: usize) -> Option<Spot> {
        match self.page {
            Page::Search | Page::VehicleSearch => i.checked_sub(1).and_then(|k| self.found.get(k).cloned()),
            Page::Favourites => self.favs.get(i).cloned(),
            // Its lines are numbered as the game's table is read: not kept between games.
            Page::Hotkeys | Page::GameModels => None,
            page => {
                let rows = self.items(page);
                let row = &rows.get(i)?.row;
                (!row.disabled && row.value != ">").then(|| (page, row.label.clone()))
            }
        }
    }

    /// The search's results for [`Trainer::query`].
    fn find(&mut self) {
        let q = self.query.trim().to_owned();
        let pages = if self.page == Page::VehicleSearch { (0..data::FAMILIES.len() as u8).map(Page::Family).collect() } else { searched_pages() };
        let mut hits: Vec<(u32, Spot)> = Vec::new();
        for page in pages {
            for it in self.items_of(page) {
                if it.row.disabled && q.is_empty() || it.row.value == ">" {
                    continue;
                }
                let score = if q.is_empty() { Some(0) } else { api::score(&it.row.label, &q).or_else(|| api::score(&it.row.hint, &q).map(|s| s + 500)) };
                if let Some(s) = score {
                    hits.push((s, (page, it.row.label)));
                }
            }
        }
        hits.sort_by_cached_key(|h| (h.0, api::fold(&h.1.1)));
        if q.is_empty() && self.page == Page::Search {
            hits.clear();
        }
        self.found = hits.into_iter().take(80).map(|h| h.1).collect();
    }

    /// The rows standing for spots elsewhere (search, favourites): their own row, the page
    /// they are on as the hint.
    fn spot_rows(&self, spots: &[Spot]) -> Vec<Row> {
        let mut cache: HashMap<Page, Vec<Item>> = HashMap::new();
        spots
            .iter()
            .map(|(page, label)| {
                let items = cache.entry(*page).or_insert_with(|| self.items(*page));
                let mut row = items.iter().find(|it| it.row.label == *label).map_or_else(|| Row::off(label.clone(), ""), |it| it.row.clone());
                let place = format!("Dans : {}", page.title());
                row.hint = if row.hint.is_empty() { place } else { format!("{place} · {}", row.hint) };
                row
            })
            .collect()
    }

    /// Favourites and hotkeys whose page or line is gone (a page renamed, a vehicle renamed)
    /// are taken out of the settings file.
    fn forget_lost_lines(&mut self) {
        let mut labels: HashMap<Page, Vec<String>> = HashMap::new();
        let mut there = |(page, label): &Spot| labels.entry(*page).or_insert_with(|| self.items_of(*page).into_iter().map(|it| it.row.label).collect()).contains(label);
        let keys: Vec<(String, Option<Spot>)> = {
            let s = api::settings().lock().unwrap_or_else(|e| e.into_inner());
            s.with_prefix("fav.").map(|(k, _)| (format!("fav.{k}"), spot_from(k))).chain(s.with_prefix("hotkey.").map(|(k, v)| (format!("hotkey.{k}"), spot_from(v)))).collect()
        };
        let mut keep = |s: &Spot| s.0 != Page::GameModels && there(s);
        let lost: Vec<String> = keys.into_iter().filter(|(_, spot)| !spot.as_ref().is_some_and(&mut keep)).map(|(k, _)| k).collect();
        if lost.is_empty() {
            return;
        }
        let favs: Vec<Spot> = self.favs.iter().filter(|s| keep(s)).cloned().collect();
        let hotkeys: HashMap<u8, Spot> = self.hotkeys.iter().filter(|(_, s)| keep(s)).map(|(k, s)| (*k, s.clone())).collect();
        tracing::info!(lost = lost.len(), "trainer: favourites and hotkeys of lines that are gone taken out");
        for k in &lost {
            api::save_setting(k, None);
        }
        self.favs = favs;
        self.hotkeys = hotkeys;
    }

    fn run_spot(&mut self, spot: &Spot) -> bool {
        match self.item_at(spot) {
            Some(Item { act: Some(act), row, .. }) if !row.disabled => {
                act(self);
                true
            }
            _ => false,
        }
    }
}

/// The trainer's per-frame work is wanted (the frame tick: run rate, super jump, aimed shots,
/// densities, fleeing peds, the free camera).
static FRAME_ON: AtomicBool = AtomicBool::new(false);
static FRAME_SET: AtomicBool = AtomicBool::new(false);

/// Turns the ticks on while something needs them.
fn update_tick() {
    TICK_ON.store(pages::slow_on(), Ordering::Relaxed);
    let frame = pages::frame_on();
    FRAME_ON.store(frame, Ordering::Relaxed);
    if frame && !FRAME_SET.swap(true, Ordering::Relaxed) {
        set_frame_tick(|| {
            if FRAME_ON.load(Ordering::Relaxed) {
                pages::frame_tick();
            }
        });
    }
}

impl Model for Trainer {
    fn page(&self) -> String {
        self.page.title()
    }

    fn path(&self) -> Vec<String> {
        self.stack.iter().map(|(p, _)| p.title()).chain([self.page.title()]).collect()
    }

    fn rows(&self) -> Vec<Row> {
        match self.page {
            Page::Search | Page::VehicleSearch => {
                let mut v = vec![Row::new(if self.page == Page::Search { "Rechercher" } else { "Nom du véhicule" }, self.query.clone()).kind(Kind::Input).hint("Tapez quelques lettres ; Entrée sur un résultat le lance")];
                v.extend(self.spot_rows(&self.found));
                if v.len() == 1 && !self.query.is_empty() {
                    v.push(Row::off("Rien trouvé", "").badge(api::Badge::None));
                }
                v
            }
            Page::Favourites => {
                let mut v = self.spot_rows(&self.favs);
                for r in &mut v {
                    r.fav = true;
                }
                if v.is_empty() {
                    v.push(Row::off("Aucun favori : F (ou Y) sur une ligne l'ajoute", "").badge(api::Badge::None));
                }
                v
            }
            Page::Hotkeys => (1..=9u8)
                .map(|k| {
                    let (value, hint) = match self.hotkeys.get(&k) {
                        Some((page, label)) => (label.clone(), format!("Dans : {} · Entrée l'efface", page.title())),
                        None => ("—".into(), "Pavé numérique : sur une ligne, menu ouvert, la touche la lance ensuite menu fermé".into()),
                    };
                    Row::new(format!("Pavé numérique {k}"), value).kind(Kind::Choice).hint(hint)
                })
                .collect(),
            page => self.items(page).into_iter().map(|it| it.row).collect(),
        }
    }

    fn activate(&mut self, i: usize) {
        changed();
        match self.page {
            Page::Search | Page::VehicleSearch | Page::Favourites => {
                if let Some(spot) = self.spot(i) {
                    self.run_spot(&spot);
                    if matches!(self.page, Page::Search | Page::VehicleSearch) {
                        self.find();
                    }
                }
            }
            Page::Hotkeys => {
                let k = i as u8 + 1;
                if self.hotkeys.remove(&k).is_some() {
                    api::save_setting(&format!("hotkey.{k}"), None);
                    tell(&self.state, format!("Pavé numérique {k} libéré"), Tone::Info);
                }
            }
            page => {
                let mut items = self.items(page);
                if i < items.len()
                    && let Some(act) = items.swap_remove(i).act
                {
                    act(self);
                }
            }
        }
    }

    fn adjust(&mut self, i: usize, step: i32) {
        changed();
        let spot = match self.page {
            Page::Search | Page::VehicleSearch | Page::Favourites => self.spot(i),
            Page::Hotkeys => None,
            page => {
                let mut items = self.items(page);
                if i < items.len()
                    && let Some(step_fn) = items.swap_remove(i).step
                {
                    step_fn(self, step);
                }
                return;
            }
        };
        if let Some(spot) = spot
            && let Some(Item { step: Some(step_fn), .. }) = self.item_at(&spot)
        {
            step_fn(self, step);
        }
    }

    fn back(&mut self) -> bool {
        changed();
        match self.stack.pop() {
            Some((page, at)) => {
                self.page = page;
                self.cursor = Some(at);
                true
            }
            None => false,
        }
    }

    fn note(&self) -> String {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).note.clone()
    }

    fn take_cursor(&mut self) -> Option<usize> {
        self.cursor.take()
    }

    /// [`REV`], and a new one every 250 ms: the pages also show values read from the game and
    /// switches the ticks change.
    fn revision(&self) -> u64 {
        static START: OnceLock<std::time::Instant> = OnceLock::new();
        let quarter = START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64 / 250;
        (REV.load(Ordering::Relaxed) << 24) | (quarter & 0xff_ffff)
    }

    fn query(&self) -> Option<String> {
        matches!(self.page, Page::Search | Page::VehicleSearch).then(|| self.query.clone())
    }

    fn type_char(&mut self, c: char) {
        changed();
        if self.query.chars().count() < 32 {
            self.query.push(c.to_ascii_lowercase());
            self.find();
            self.cursor = Some(usize::from(!self.found.is_empty()));
        }
    }

    fn erase(&mut self) -> bool {
        changed();
        if self.query.pop().is_none() {
            return false;
        }
        self.find();
        self.cursor = Some(usize::from(!self.found.is_empty()));
        true
    }

    fn favourite(&mut self, i: usize) {
        changed();
        let Some(spot) = self.spot(i) else { return };
        let key = format!("fav.{}", spot_key(&spot));
        if let Some(k) = self.favs.iter().position(|s| *s == spot) {
            self.favs.remove(k);
            api::save_setting(&key, None);
            tell(&self.state, format!("Retiré des favoris : {}", spot.1), Tone::Info);
        } else {
            tell(&self.state, format!("Ajouté aux favoris : {}", spot.1), Tone::Ok);
            self.favs.push(spot);
            api::save_setting(&key, Some("1".into()));
        }
    }

    /// Tab: the search page; on it, a new search (the text typed is cleared).
    fn search(&mut self) {
        changed();
        if self.page == Page::Search {
            self.query.clear();
            self.find();
            self.cursor = Some(0);
        } else {
            self.go(Page::Search);
        }
    }

    fn bind(&mut self, i: usize, key: u8) {
        changed();
        let Some(spot) = self.spot(i) else {
            warn(&self.state, "Cette ligne ne peut pas avoir de touche rapide");
            return;
        };
        api::save_setting(&format!("hotkey.{key}"), Some(spot_key(&spot)));
        tell(&self.state, format!("Pavé numérique {key} : {}", spot.1), Tone::Ok);
        self.hotkeys.insert(key, spot);
    }

    fn hotkey(&mut self, key: u8) {
        changed();
        let Some(spot) = self.hotkeys.get(&key).cloned() else { return };
        // A line that opens a page or types is not run with the menu closed.
        let (page, stack, cursor) = (self.page, self.stack.clone(), self.cursor);
        if !self.run_spot(&spot) {
            warn(&self.state, format!("Touche {key} : « {} » introuvable", spot.1));
        }
        self.page = page;
        self.stack = stack;
        self.cursor = cursor;
    }
}

/// Sets the menu's content, if the menu is asked for.
pub fn start() {
    if !api::wanted() {
        return;
    }
    load_bookmarks();
    let state = Arc::new(Mutex::new(State { note: "F2 ferme le menu · Tab cherche · F favori".into(), ..State::default() }));
    let mut trainer = Trainer::new(state.clone());
    trainer.forget_lost_lines();
    set_model(Box::new(trainer));
    set_tick(move || pages::tick(&state));
    update_tick();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn trainer() -> Trainer {
        api::NO_SAVE.store(true, Ordering::Relaxed);
        Trainer { page: Page::Main, stack: Vec::new(), cursor: None, state: Arc::default(), query: String::new(), found: Vec::new(), favs: Vec::new(), hotkeys: HashMap::new() }
    }

    #[test]
    fn vehicle_names_sorted_and_found() {
        assert!(vehicle_names::VEHICLE_NAMES.windows(2).all(|w| w[0].0 < w[1].0));
        assert_eq!(vehicle_label(0x1088_0fec_5b24_5c35, 3), "Airgator Airboat 09");
        assert_eq!(vehicle_label(0x1234, 3), "Modèle 003");
        let v = vehicles();
        assert!(v.len() > 250, "{}", v.len());
        assert!(v.windows(2).all(|w| sort_key(&w[0].name) <= sort_key(&w[1].name)));
        assert_eq!(sort_key("'85 Dinka Blista"), "dinka blista");
        let names: HashSet<&str> = v.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names.len(), v.len(), "every shown name is told apart");
    }

    #[test]
    fn every_page_has_distinct_labels() {
        let t = trainer();
        for p in searched_pages().into_iter().chain([Page::Main]) {
            let mut seen = HashSet::new();
            for it in t.items(p) {
                assert!(seen.insert(it.row.label.clone()), "{p:?}: {} twice", it.row.label);
            }
            assert_eq!(Page::from_id(&p.id()), Some(p));
        }
    }

    #[test]
    fn left_and_right_stop_at_the_ends() {
        assert_eq!(next_choice(0, 6, -1, false), 0);
        assert_eq!(next_choice(5, 6, 1, false), 5);
        assert_eq!(next_choice(2, 6, 1, false), 3);
        assert_eq!(next_choice(5, 6, 1, true), 0);
        assert_eq!(next_choice(0, 6, -1, true), 5);
    }

    #[test]
    fn search_finds_lines_and_vehicles() {
        let mut t = trainer();
        t.go(Page::Search);
        assert_eq!(t.query(), Some(String::new()));
        for c in "meteo".chars() {
            t.type_char(c);
        }
        let rows = t.rows();
        assert_eq!(rows[0].kind, Kind::Input);
        assert_eq!(rows[0].value, "meteo");
        assert!(rows.len() > 1 && rows[1..].iter().all(|r| api::fold(&r.label).contains("meteo") || api::fold(&r.hint).contains("meteo")), "{:?}", rows.iter().map(|r| &r.label).collect::<Vec<_>>());
        assert!(rows[1].hint.starts_with("Dans : "));
        // Tab again: a new search, the text cleared.
        t.search();
        assert_eq!(t.query(), Some(String::new()));
        assert_eq!(t.take_cursor(), Some(0));
        for c in "meteo".chars() {
            t.type_char(c);
        }
        while t.erase() {}
        assert!(!t.erase());
        t.back();
        t.go(Page::VehicleSearch);
        for c in "banshee".chars() {
            t.type_char(c);
        }
        assert_eq!(t.rows()[1].label, "Bravado Banshee");
        assert_eq!(t.spot(1).map(|s| s.0), Some(Page::Family(0)));
    }

    #[test]
    fn spots_survive_the_settings_file() {
        for spot in [(Page::Player, "Mode dieu".to_string()), (Page::Family(4), "Hulls Seacab".to_string()), (Page::Teleport, "Avancer de 10 m".to_string())] {
            assert_eq!(spot_from(&spot_key(&spot)), Some(spot.clone()));
        }
        assert_eq!(spot_from("nowhere|x"), None);
        assert_eq!(parse_bookmark("Plage; -100.5;200;3"), Some(("Plage".into(), -100.5, 200.0, 3.0)));
        assert_eq!(parse_bookmark("Plage;1;2"), None);
        assert_eq!(parse_bookmark("Plage; nan; inf; 0"), None, "not a place");
        assert_eq!(parse_bookmark("Plage; 1; -inf; 0"), None);
        // Labels with the settings file's own signs read back.
        for label in ["A = B", "100 %", "a%3Db", "x\ny"] {
            let spot = (Page::Misc, label.to_string());
            let key = spot_key(&spot);
            assert!(!key.contains(['=', '\n']), "{key}");
            assert_eq!(spot_from(&key), Some(spot));
        }
        // Every line of every page, through the settings file.
        let t = trainer();
        for page in searched_pages() {
            for it in t.items_of(page) {
                let spot = (page, it.row.label);
                let mut s = api::Settings::default();
                s.set(&format!("fav.{}", spot_key(&spot)), Some("1".into()));
                let again = api::Settings::parse(&s.text());
                let back: Vec<_> = again.with_prefix("fav.").filter_map(|(k, _)| spot_from(k)).collect();
                assert_eq!(back, vec![spot.clone()], "{spot:?}");
            }
        }
    }

    #[test]
    fn choices_of_nothing_stay_put() {
        assert_eq!(next_choice(0, 0, 1, true), 0);
        assert_eq!(next_choice(3, 0, -1, false), 3);
    }

    #[test]
    fn the_revision_changes_with_actions_and_notices() {
        let mut t = trainer();
        t.go(Page::Player);
        let r = t.revision();
        t.back();
        assert_ne!(t.revision(), r);
        let r = t.revision();
        tell(&t.state, "x", Tone::Info);
        assert_ne!(t.revision(), r);
        assert_ne!(t.revision(), api::ALWAYS);
    }

    /// What reading the biggest pages costs (once per change now, every frame before).
    #[test]
    fn the_cost_of_the_biggest_pages() {
        let mut t = trainer();
        t.go(Page::Search);
        let at = std::time::Instant::now();
        t.type_char('a');
        let typed = at.elapsed();
        let at = std::time::Instant::now();
        let rows = t.rows();
        let search = at.elapsed();
        let big = (0..data::FAMILIES.len() as u8).max_by_key(|&f| t.items_of(Page::Family(f)).len()).unwrap_or(0);
        t.page = Page::Family(big);
        let at = std::time::Instant::now();
        let family = t.rows();
        let fam = at.elapsed();
        eprintln!("search \"a\": typing {typed:?}, its page ({} lines) {search:?}; family of {} lines {fam:?}", rows.len(), family.len());
    }

    #[test]
    fn game_models_get_no_favourite() {
        let mut t = trainer();
        t.page = Page::GameModels;
        assert_eq!(t.spot(0), None);
    }

    #[test]
    fn favourites_and_hotkeys_point_at_lines() {
        let mut t = trainer();
        t.go(Page::Player);
        let god = t.rows().iter().position(|r| r.label == "Mode dieu");
        // Without the game's natives the lines are greyed out: no spot.
        if let Some(i) = god
            && !t.rows()[i].disabled
        {
            t.favourite(i);
            assert!(t.rows()[i].fav);
        }
        assert_eq!(t.spot(0).is_some(), !t.rows()[0].disabled && t.rows()[0].value != ">");
        t.page = Page::Favourites;
        assert!(!t.rows().is_empty());
    }
}
