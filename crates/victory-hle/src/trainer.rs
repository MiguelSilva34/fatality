//! The F2 trainer menu's content (`FATALITY_MOD_MENU=1`): pages of actions, each one a few
//! calls of the title's own script natives (`script_hook::call`), run on a script thread.
//!
//! The natives are known by their handler's hash in build 1.0.2.1 (PE timestamp 1794606036).
//! Their roles come from our own trace and tests and from the NativeDB of
//! github.com/modpapi/scripthook-vi (`nativedb/db/1794606036/natives.json`, CC BY 4.0), which
//! names handlers by their place in the code and their argument layout; see
//! `scratchpad\faces-notes\42-modmenu.md`. A line whose natives are not known yet is shown
//! greyed out ("BIENTOT") and does nothing. Nothing here goes to the network or writes the
//! save itself.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use victory_gpu::modmenu_api::{Model, Row, set_model};

use crate::script_hook::{TICK_ON, call, natives, pack, run_on_script_thread, set_tick};

/// The natives used, by their hash in build 1.0.2.1. Argument cells as the handler reads them:
/// an entity and a vector take two cells each.
pub mod n {
    /// () -> ped
    pub const PLAYER_PED_ID: u64 = 0x6471f11ff69d8a77;
    /// (entity, alive) -> vector
    pub const GET_ENTITY_COORDS: u64 = 0x6c660bb25792a0f9;
    /// (entity, vector, x, y, z, clear area, float)
    pub const SET_ENTITY_COORDS: u64 = 0xf9f5fd94f97bc258;
    /// (entity, vector, x, y, z, float)
    pub const SET_ENTITY_COORDS_NO_OFFSET: u64 = 0x53e25c7adc65ccae;
    /// (entity) -> float degrees
    pub const GET_ENTITY_HEADING: u64 = 0x91d0aaf83dcf226a;
    /// (entity, toggle)
    pub const SET_ENTITY_INVINCIBLE: u64 = 0x3bd903475a3c78c9;
    /// (entity, toggle)
    pub const SET_ENTITY_CAN_BE_DAMAGED: u64 = 0x46f179e0f2f92add;
    /// (entity, p1) -> int
    pub const GET_ENTITY_MAX_HEALTH: u64 = 0x92e8f3c3ea28a89f;
    /// (entity) -> int
    pub const GET_ENTITY_HEALTH: u64 = 0x158c3f087dc97878;
    /// (entity, health, killer entity, b3, b4)
    pub const SET_ENTITY_HEALTH: u64 = 0x742054ea53d89812;
    /// (entity, toggle)
    pub const FREEZE_ENTITY_POSITION: u64 = 0x294e68ab82610485;
    /// (entity, b1, toggle, keep physics)
    pub const SET_ENTITY_COLLISION: u64 = 0xf6bac47309907df6;
    /// (ped)
    pub const CLEAR_PLAYER_WANTED_LEVEL: u64 = 0x6d738559b1b46693;
    /// (max level)
    pub const SET_MAX_WANTED_LEVEL: u64 = 0x11dc91e6d75b42d3;
    /// (ped, toggle)
    pub const SET_POLICE_IGNORE_PLAYER: u64 = 0x3cdc5451252f7504;
    /// (ped, toggle)
    pub const SET_PED_INFINITE_AMMO_CLIP: u64 = 0x494358be0455e1f9;
    /// (ped) -> bool
    pub const REFILL_AMMO_IN_CURRENT_PED_WEAPON: u64 = 0x543faa0bf5d54848;
    /// (ped, last) -> vehicle
    pub const GET_VEHICLE_PED_IS_USING: u64 = 0xe5d157829f6b52fe;
    /// (vehicle)
    pub const SET_VEHICLE_FIXED: u64 = 0x562e51a9867eed7d;
    /// () -> bool
    pub const IS_WAYPOINT_ACTIVE: u64 = 0x3954a11bdfd4e440;
    /// () -> vector
    pub const GET_WAYPOINT_COORDS: u64 = 0x3c0878c4d64cf2f8;
    /// (vector, *float z, *normal) -> bool
    pub const GET_GROUND_Z_AND_NORMAL: u64 = 0x9ce61954d5d63565;
    /// (hour, minute, second, b)
    pub const SET_CLOCK_TIME: u64 = 0x04d21127c5ad3a60;
    /// (weather hash, b, b, b, transition seconds, b, b)
    pub const SET_WEATHER_TYPE: u64 = 0x01f6a4a5a6e8b0e5;
    /// (int rotation order) -> vector
    pub const GET_GAMEPLAY_CAM_ROT: u64 = 0xa7d6a859fdad2d4a;
    /// (ped, index 0..5) -> float: the ped's vitals (health and the other pools)
    pub const VI_GET_PED_VITAL_MAX: u64 = 0x9b2b5774602469a3;
    /// (ped, float value, index)
    pub const VI_SET_PED_VITAL: u64 = 0xc3357af4a6e5dec9;
    /// (b, b): the game picks a weather type
    pub const SET_RANDOM_WEATHER_TYPE: u64 = 0x1354c38d91a58041;
    /// () -> weather type hash
    pub const GET_NEXT_WEATHER_TYPE: u64 = 0x09d5557caefde2c9;
    /// (float scale)
    pub const SET_TIME_SCALE: u64 = 0xaf7ab7a9697d509f;
    /// (ped)
    pub const CLEAR_PED_BLOOD_DAMAGE: u64 = 0x5a5ba7e8701dd98a;
}

fn known(hash: u64) -> bool {
    hash != 0 && natives().and_then(|n| n.handler(hash)).is_some()
}

/// What the menu shares with the actions it starts.
#[derive(Default)]
struct State {
    note: String,
    saved: Option<(f32, f32, f32)>,
    /// The title's vehicle models (64-bit keys), boats marked, read from its vehicle table.
    models: Vec<(u64, bool)>,
}

static GOD: AtomicBool = AtomicBool::new(false);
static NOCLIP: AtomicBool = AtomicBool::new(false);
static NEVER_WANTED: AtomicBool = AtomicBool::new(false);
static AMMO: AtomicBool = AtomicBool::new(false);
static SLOW: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Page {
    Main,
    Player,
    Teleport,
    Vehicles,
    Weapons,
    World,
    Money,
    Missions,
}

/// Times of day: label, hour.
const TIMES: [(&str, u64); 4] = [("MATIN (8 H)", 8), ("MIDI (12 H)", 12), ("SOIR (19 H)", 19), ("NUIT (0 H)", 0)];
/// Weather types: GTA V's names do not hash to GTA VI's types (run r4: EXTRASUNNY, RAIN...
/// changed nothing); these two hashes are types the game itself picked at random in run r4,
/// names unknown. SET_WEATHER_TYPE took 0x631a746f (read back as the next type).
const WEATHERS: [(&str, u32); 2] = [("TYPE A (0X631A746F)", 0x631a_746f), ("TYPE B (0X57F53C65)", 0x57f5_3c65)];

struct Trainer {
    page: Page,
    stack: Vec<(Page, usize)>,
    cursor: Option<usize>,
    state: Arc<Mutex<State>>,
}

fn note(state: &Arc<Mutex<State>>, text: impl Into<String>) {
    state.lock().unwrap_or_else(|e| e.into_inner()).note = text.into();
}

/// The player's ped.
///
/// # Safety
/// On a script thread between natives.
unsafe fn ped() -> [u64; 2] {
    // SAFETY: as the caller promises.
    let r = unsafe { call(n::PLAYER_PED_ID, &[]) }.unwrap_or_default();
    [r[0], r[1]]
}

fn unpack3(r: [u64; 4]) -> (f32, f32, f32) {
    (f32::from_bits(r[0] as u32), f32::from_bits((r[0] >> 32) as u32), f32::from_bits(r[1] as u32))
}

/// The player's position.
///
/// # Safety
/// On a script thread between natives.
unsafe fn position() -> (f32, f32, f32) {
    // SAFETY: as the caller promises.
    unsafe {
        let p = ped();
        unpack3(call(n::GET_ENTITY_COORDS, &[p[0], p[1], 0]).unwrap_or_default())
    }
}

/// Puts the player (or the vehicle it drives) at (x, y, z).
///
/// # Safety
/// On a script thread between natives.
unsafe fn teleport(x: f32, y: f32, z: f32) {
    // SAFETY: as the caller promises.
    unsafe {
        let p = ped();
        let v = call(n::GET_VEHICLE_PED_IS_USING, &[p[0], p[1], 0]).unwrap_or_default();
        let who = if v[0] != 0 || v[1] != 0 { [v[0], v[1]] } else { p };
        call(n::SET_ENTITY_COORDS, &[who[0], who[1], pack(x, y), pack(z, 0.0), 0, 0, 0, 1, 0]);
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

/// The ground's height under (x, y), looked for from high up; `None` where nothing is loaded.
///
/// # Safety
/// On a script thread between natives.
unsafe fn ground(x: f32, y: f32) -> Option<f32> {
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

fn soon(label: &str) -> Row {
    Row::off(label, "BIENTOT")
}

fn toggle(on: bool) -> &'static str {
    if on { "ON" } else { "OFF" }
}

fn row(label: &str, value: &str, needs: &[u64]) -> Row {
    if needs.iter().all(|&h| known(h)) { Row::new(label, value) } else { soon(label) }
}

impl Trainer {
    fn go(&mut self, page: Page, at: usize) {
        self.stack.push((self.page, at));
        self.page = page;
        self.cursor = Some(0);
    }
    fn job(&self, f: impl FnOnce(&Arc<Mutex<State>>) + Send + 'static) {
        let state = self.state.clone();
        if natives().is_none() {
            note(&self.state, "LES NATIVES DU JEU NE SONT PAS ACCROCHEES");
            return;
        }
        note(&self.state, "...");
        run_on_script_thread(move || f(&state));
    }
}

const MAIN: [(&str, Page); 7] = [
    ("JOUEUR", Page::Player),
    ("TELEPORTATION", Page::Teleport),
    ("VEHICULES", Page::Vehicles),
    ("ARMES", Page::Weapons),
    ("MONDE (HEURE, METEO)", Page::World),
    ("ARGENT", Page::Money),
    ("MISSIONS ET HISTOIRE", Page::Missions),
];

impl Model for Trainer {
    fn page(&self) -> String {
        match self.page {
            Page::Main => "MENU PRINCIPAL",
            Page::Player => "JOUEUR",
            Page::Teleport => "TELEPORTATION",
            Page::Vehicles => "VEHICULES",
            Page::Weapons => "ARMES",
            Page::World => "MONDE",
            Page::Money => "ARGENT",
            Page::Missions => "MISSIONS ET HISTOIRE",
        }
        .into()
    }

    fn rows(&self) -> Vec<Row> {
        use n::*;
        match self.page {
            Page::Main => MAIN.iter().map(|(l, _)| Row::new(*l, ">")).collect(),
            Page::Player => vec![
                row("MODE DIEU", toggle(GOD.load(Ordering::Relaxed)), &[SET_ENTITY_INVINCIBLE, SET_ENTITY_HEALTH, GET_ENTITY_MAX_HEALTH]),
                row("SOIGNER (SANTE ET VITAUX)", "", &[SET_ENTITY_HEALTH, GET_ENTITY_MAX_HEALTH]),
                soon("ARMURE"),
                row("JAMAIS RECHERCHE", toggle(NEVER_WANTED.load(Ordering::Relaxed)), &[CLEAR_PLAYER_WANTED_LEVEL, SET_MAX_WANTED_LEVEL]),
                row("NOCLIP (ZQSD, ESPACE, CTRL)", toggle(NOCLIP.load(Ordering::Relaxed)), &[SET_ENTITY_COORDS_NO_OFFSET, FREEZE_ENTITY_POSITION]),
                row("MA POSITION", "", &[GET_ENTITY_COORDS]),
            ],
            Page::Teleport => vec![
                row("AU POINT DE PASSAGE", "", &[IS_WAYPOINT_ACTIVE, GET_WAYPOINT_COORDS, SET_ENTITY_COORDS]),
                Row::new("MEMORISER LA POSITION", ""),
                row("RETOUR A LA POSITION MEMORISEE", "", &[SET_ENTITY_COORDS]),
                row("AVANCER DE 10 M", "", &[SET_ENTITY_COORDS]),
                row("MONTER DE 30 M", "", &[SET_ENTITY_COORDS]),
            ],
            Page::Vehicles => {
                let mut v = vec![row("REPARER LE VEHICULE", "", &[GET_VEHICLE_PED_IS_USING, SET_VEHICLE_FIXED])];
                let can = known(crate::script_hook::ASYNC_VEHICLE);
                for &(label, _) in &NAMED_VEHICLES {
                    v.push(if can { Row::new(label, "") } else { soon(label) });
                }
                v.push(if can { Row::new("VEHICULE AU HASARD", "") } else { soon("VEHICULE AU HASARD") });
                let models = self.state.lock().unwrap_or_else(|e| e.into_inner()).models.clone();
                if models.is_empty() {
                    v.push(if can { Row::new("LIRE LA LISTE DES MODELES DU JEU", "") } else { soon("LIRE LA LISTE DES MODELES DU JEU") });
                } else {
                    let (mut cars, mut boats) = (0, 0);
                    for (key, boat) in models {
                        let label = if boat {
                            boats += 1;
                            format!("BATEAU {boats:02}")
                        } else {
                            cars += 1;
                            format!("MODELE {cars:03}")
                        };
                        v.push(Row::new(label, format!("{:04X}", key >> 48)));
                    }
                }
                v
            }
            Page::Weapons => vec![
                row("MUNITIONS INFINIES", toggle(AMMO.load(Ordering::Relaxed)), &[SET_PED_INFINITE_AMMO_CLIP]),
                row("RECHARGER L'ARME EN MAIN", "", &[REFILL_AMMO_IN_CURRENT_PED_WEAPON]),
                soon("DONNER UNE ARME"),
                soon("TOUTES LES ARMES"),
            ],
            Page::World => {
                let mut v: Vec<Row> = TIMES.iter().map(|(l, _)| row(l, "", &[SET_CLOCK_TIME])).collect();
                v.extend(WEATHERS.iter().map(|(l, _)| row(&format!("METEO: {l}"), "", &[SET_WEATHER_TYPE])));
                v.push(row("METEO ALEATOIRE", "", &[SET_RANDOM_WEATHER_TYPE]));
                v.push(row("RALENTI", toggle(SLOW.load(Ordering::Relaxed)), &[SET_TIME_SCALE]));
                v
            }
            Page::Money => vec![soon("+10 000 $"), soon("+100 000 $"), soon("+1 000 000 $")],
            Page::Missions => vec![soon("FINIR LA MISSION EN COURS"), soon("FINIR L'HISTOIRE")],
        }
    }

    fn activate(&mut self, i: usize) {
        match self.page {
            Page::Main => {
                if let Some((_, p)) = MAIN.get(i) {
                    self.go(*p, i);
                }
            }
            Page::Player => match i {
                0 => {
                    let on = !GOD.load(Ordering::Relaxed);
                    GOD.store(on, Ordering::Relaxed);
                    self.job(move |s| {
                        // SAFETY: run on a script thread between natives.
                        unsafe {
                            let p = ped();
                            call(n::SET_ENTITY_INVINCIBLE, &[p[0], p[1], u64::from(on)]);
                            if on {
                                heal();
                            }
                        }
                        note(s, if on { "MODE DIEU ACTIVE" } else { "MODE DIEU COUPE" });
                    });
                    update_tick();
                }
                1 => self.job(|s| {
                    // SAFETY: run on a script thread between natives.
                    let (before, after) = unsafe { heal() };
                    note(s, format!("SANTE {before} -> {after}"));
                }),
                3 => {
                    let on = !NEVER_WANTED.load(Ordering::Relaxed);
                    NEVER_WANTED.store(on, Ordering::Relaxed);
                    self.job(move |s| {
                        // SAFETY: run on a script thread between natives.
                        unsafe {
                            let p = ped();
                            call(n::CLEAR_PLAYER_WANTED_LEVEL, &[p[0], p[1]]);
                            call(n::SET_MAX_WANTED_LEVEL, &[if on { 0 } else { 5 }]);
                            call(n::SET_POLICE_IGNORE_PLAYER, &[p[0], p[1], u64::from(on)]);
                        }
                        note(s, if on { "PLUS DE RECHERCHE" } else { "RECHERCHE NORMALE" });
                    });
                    update_tick();
                }
                4 => {
                    let on = !NOCLIP.load(Ordering::Relaxed);
                    NOCLIP.store(on, Ordering::Relaxed);
                    self.job(move |s| {
                        // SAFETY: run on a script thread between natives.
                        unsafe {
                            let p = ped();
                            call(n::FREEZE_ENTITY_POSITION, &[p[0], p[1], u64::from(on)]);
                            call(n::SET_ENTITY_COLLISION, &[p[0], p[1], u64::from(!on), u64::from(!on), 1]);
                        }
                        note(s, if on { "NOCLIP: ZQSD/WASD, ESPACE, CTRL, MAJ" } else { "NOCLIP COUPE" });
                    });
                    update_tick();
                }
                5 => self.job(|s| {
                    // SAFETY: run on a script thread between natives.
                    let p = unsafe { position() };
                    note(s, format!("X {:.1} Y {:.1} Z {:.1}", p.0, p.1, p.2));
                }),
                _ => {}
            },
            Page::Teleport => match i {
                0 => self.job(|s| {
                    // SAFETY: run on a script thread between natives.
                    unsafe {
                        let active = call(n::IS_WAYPOINT_ACTIVE, &[]).unwrap_or_default()[0] & 0xff != 0;
                        if !active {
                            note(s, "AUCUN POINT DE PASSAGE SUR LA CARTE");
                            return;
                        }
                        let (x, y, z) = unpack3(call(n::GET_WAYPOINT_COORDS, &[]).unwrap_or_default());
                        if !(x.is_finite() && y.is_finite()) || (x == 0.0 && y == 0.0) {
                            note(s, "POINT DE PASSAGE ILLISIBLE");
                            return;
                        }
                        let g = ground(x, y);
                        let z = g.map_or(if z.is_finite() && z != 0.0 { z + 2.0 } else { 150.0 }, |g| g + 1.0);
                        teleport(x, y, z);
                        note(s, format!("TELEPORTE: {x:.0} {y:.0} {z:.0}{}", if g.is_none() { " (SOL INCONNU)" } else { "" }));
                    }
                }),
                1 => self.job(|s| {
                    // SAFETY: run on a script thread between natives.
                    let p = unsafe { position() };
                    let mut st = s.lock().unwrap_or_else(|e| e.into_inner());
                    st.saved = Some(p);
                    st.note = format!("MEMORISE: {:.0} {:.0} {:.0}", p.0, p.1, p.2);
                }),
                2 => self.job(|s| {
                    let saved = s.lock().unwrap_or_else(|e| e.into_inner()).saved;
                    match saved {
                        Some((x, y, z)) => {
                            // SAFETY: run on a script thread between natives.
                            unsafe { teleport(x, y, z) };
                            note(s, "RETOUR FAIT");
                        }
                        None => note(s, "AUCUNE POSITION MEMORISEE"),
                    }
                }),
                3 => self.job(|s| {
                    // SAFETY: run on a script thread between natives.
                    unsafe {
                        let (x, y, z) = position();
                        let h = heading();
                        teleport(x - 10.0 * h.sin(), y + 10.0 * h.cos(), z);
                    }
                    note(s, "10 M PLUS LOIN");
                }),
                4 => self.job(|s| {
                    // SAFETY: run on a script thread between natives.
                    unsafe {
                        let (x, y, z) = position();
                        teleport(x, y, z + 30.0);
                    }
                    note(s, "30 M PLUS HAUT");
                }),
                _ => {}
            },
            Page::Vehicles => {
                let named = NAMED_VEHICLES.len();
                let models = self.state.lock().unwrap_or_else(|e| e.into_inner()).models.clone();
                if (1..=named).contains(&i) {
                    let (label, key) = NAMED_VEHICLES[i - 1];
                    spawn(&self.state, label.to_owned(), key);
                } else if i == named + 1 {
                    if models.is_empty() {
                        note(&self.state, "LISEZ D'ABORD LA LISTE DES MODELES (DERNIERE LIGNE)");
                    } else {
                        let pick = models[(crate::script_hook::now_ms_pub() as usize).wrapping_mul(7919) % models.len()].0;
                        spawn(&self.state, format!("MODELE {:04X}", pick >> 48), pick);
                    }
                } else if i == named + 2 && models.is_empty() {
                    self.job(|s| {
                        let list = read_models();
                        let n = list.len();
                        let mut st = s.lock().unwrap_or_else(|e| e.into_inner());
                        st.models = list;
                        st.note = format!("{n} MODELES DE VEHICULES LUS");
                    });
                } else if i >= named + 2 {
                    if let Some(&(key, _)) = models.get(i - named - 2) {
                        spawn(&self.state, format!("MODELE {:04X}", key >> 48), key);
                    }
                }
                if i == 0 {
                    self.job(|s| {
                        // SAFETY: run on a script thread between natives.
                        unsafe {
                            let p = ped();
                            let v = call(n::GET_VEHICLE_PED_IS_USING, &[p[0], p[1], 0]).unwrap_or_default();
                            if v[0] == 0 && v[1] == 0 {
                                note(s, "PAS DANS UN VEHICULE");
                                return;
                            }
                            call(n::SET_VEHICLE_FIXED, &[v[0], v[1]]);
                        }
                        note(s, "VEHICULE REPARE");
                    });
                }
            }
            Page::Weapons => match i {
                0 => {
                    let on = !AMMO.load(Ordering::Relaxed);
                    AMMO.store(on, Ordering::Relaxed);
                    self.job(move |s| {
                        // SAFETY: run on a script thread between natives.
                        unsafe {
                            let p = ped();
                            call(n::SET_PED_INFINITE_AMMO_CLIP, &[p[0], p[1], u64::from(on)]);
                        }
                        note(s, if on { "MUNITIONS INFINIES" } else { "MUNITIONS NORMALES" });
                    });
                }
                1 => self.job(|s| {
                    // SAFETY: run on a script thread between natives.
                    let ok = unsafe {
                        let p = ped();
                        call(n::REFILL_AMMO_IN_CURRENT_PED_WEAPON, &[p[0], p[1]]).unwrap_or_default()[0] & 0xff != 0
                    };
                    note(s, if ok { "ARME RECHARGEE" } else { "RIEN A RECHARGER" });
                }),
                _ => {}
            },
            Page::World => {
                if let Some((label, hour)) = TIMES.get(i) {
                    let (label, hour) = (label.to_string(), *hour);
                    self.job(move |s| {
                        // SAFETY: run on a script thread between natives.
                        unsafe { call(n::SET_CLOCK_TIME, &[hour, 0, 0, 0]) };
                        note(s, format!("HEURE: {label}"));
                    });
                } else if i == TIMES.len() + WEATHERS.len() {
                    self.job(|s| {
                        // SAFETY: run on a script thread between natives.
                        let next = unsafe {
                            call(n::SET_RANDOM_WEATHER_TYPE, &[1, 1]);
                            call(n::GET_NEXT_WEATHER_TYPE, &[]).unwrap_or_default()[0] as u32
                        };
                        note(s, format!("METEO ALEATOIRE: TYPE {next:08X}"));
                    });
                } else if i == TIMES.len() + WEATHERS.len() + 1 {
                    let on = !SLOW.load(Ordering::Relaxed);
                    SLOW.store(on, Ordering::Relaxed);
                    self.job(move |s| {
                        // SAFETY: run on a script thread between natives.
                        unsafe { call(n::SET_TIME_SCALE, &[u64::from(if on { 0.4f32 } else { 1.0f32 }.to_bits())]) };
                        note(s, if on { "RALENTI ACTIVE" } else { "VITESSE NORMALE" });
                    });
                } else if let Some((label, name)) = WEATHERS.get(i - TIMES.len()) {
                    let (label, hash) = (label.to_string(), *name);
                    self.job(move |s| {
                        // SAFETY: run on a script thread between natives.
                        unsafe { call(n::SET_WEATHER_TYPE, &[u64::from(hash), 1, 0, 1, u64::from(2.0f32.to_bits()), 0, 0]) };
                        note(s, format!("METEO: {label}"));
                    });
                }
            }
            Page::Money | Page::Missions => {}
        }
    }

    fn back(&mut self) -> bool {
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
}

/// Vehicles known by what the title does with them (their 64-bit model keys, build 1.0.2.1).
const NAMED_VEHICLES: [(&str, u64); 2] = [("PICK-UP (MISSION BATEAU)", 0x65a4_6d35_b8a9_cfad), ("BATEAU DE PECHE (JASON)", 0x4788_466d_317a_c90c)];

const IS_MODEL_A_VEHICLE: u64 = 0xd21824f5cab09d98;
const IS_THIS_MODEL_A_TRAIN: u64 = 0x3e120e8b03f73707;
const IS_THIS_MODEL_A_BOAT: u64 = 0xa48bc4ea86630383;

/// The title's vehicle models: the distinct 64-bit keys of its vehicle table (title RVA
/// 0xA922F18; entries at offsets from the heap base at RVA 0xAB83EC0, key at +0x28), trains left
/// out, boats marked. On a script thread (the model natives).
fn read_models() -> Vec<(u64, bool)> {
    let Some(nat) = natives() else { return Vec::new() };
    let mut keys = std::collections::BTreeSet::new();
    // SAFETY: the title's globals and vehicle table, read as the title reads them.
    unsafe {
        let t = ((nat.base + 0xA922F18) as *const usize).read();
        if t == 0 {
            return Vec::new();
        }
        let count = ((t + 0x14) as *const u32).read() as usize;
        let offs = ((t + 0x18) as *const usize).read();
        let heap = ((nat.base + 0xAB83EC0) as *const usize).read();
        for k in 0..count.min(20000) {
            let off = ((offs + k * 4) as *const u32).read() as usize;
            if off != 0 {
                keys.insert(((heap + off + 0x28) as *const u64).read());
            }
        }
        keys.into_iter()
            .filter(|&k| call(IS_MODEL_A_VEHICLE, &[k]).is_some_and(|r| r[0] & 0xff != 0))
            .filter(|&k| !call(IS_THIS_MODEL_A_TRAIN, &[k]).is_some_and(|r| r[0] & 0xff != 0))
            .map(|k| (k, call(IS_THIS_MODEL_A_BOAT, &[k]).is_some_and(|r| r[0] & 0xff != 0)))
            .collect()
    }
}

/// Makes vehicle `key` 6 m in front of the camera with the title's own asynchronous maker
/// (VI_CREATE_VEHICLE_ASYNC). Its task type token only resolves in some scripts' type spaces,
/// so the job waits for a script of such a space (`script_hook::VEHICLE_SPACE_ANY`).
fn spawn(state: &Arc<Mutex<State>>, label: String, key: u64) {
    if natives().is_none() {
        return;
    }
    note(state, format!("{label}: EN ATTENTE"));
    let s = state.clone();
    crate::script_hook::run_in_space(crate::script_hook::VEHICLE_SPACE_ANY, move || {
        // SAFETY: on a script thread between natives, in a script whose type space has the
        // vehicle task type.
        unsafe {
            let (x, y, z) = position();
            let h = heading();
            let (vx, vy) = (x - 6.0 * h.sin(), y + 6.0 * h.cos());
            let token = crate::script_hook::VEHICLE_SPACE.lock().unwrap_or_else(|e| e.into_inner()).map_or(crate::script_hook::VEHICLE_TOKEN, |(_, t)| t);
            // The cells the title's own call passes (run r6), the model given as a 64-bit key
            // (flag byte +0x45 set, +0x46 and +0x47 clear: no lookup in the vehicle table).
            let cells = [
                key,
                0,
                0,
                0xffff_ffff_0000_0000,
                pack(vx, vy),
                pack(z + 0.5, 0.0),
                u64::from(h.to_bits()),
                0xffff_ffff_0001_0000,
                0x0000_0100_0000_0000,
                1,
                0xbf80_0000_0000_0000,
                0,
                0,
                u64::from(token),
            ];
            match call(crate::script_hook::ASYNC_VEHICLE, &cells) {
                Some(_) => note(&s, format!("{label}: CREE")),
                None => note(&s, format!("{label}: REFUSE PAR LE JEU")),
            }
        }
    });
}

/// Full health: (health before, after).
///
/// # Safety
/// On a script thread between natives.
unsafe fn heal() -> (i32, i32) {
    // SAFETY: as the caller promises.
    unsafe {
        let p = ped();
        let before = call(n::GET_ENTITY_HEALTH, &[p[0], p[1]]).unwrap_or_default()[0] as i32;
        let max = call(n::GET_ENTITY_MAX_HEALTH, &[p[0], p[1], 0]).unwrap_or_default()[0] as i32;
        if max > 0 && before < max {
            call(n::SET_ENTITY_HEALTH, &[p[0], p[1], max as u64, 0, 0, 0, 0]);
        }
        call(n::CLEAR_PED_BLOOD_DAMAGE, &[p[0], p[1]]);
        // The ped's six vitals to their maximum, as the game's own restore-all does.
        for k in 0..6u64 {
            if let Some(r) = call(n::VI_GET_PED_VITAL_MAX, &[p[0], p[1], k]) {
                let m = f32::from_bits(r[0] as u32);
                if m.is_finite() && m > 0.0 {
                    call(n::VI_SET_PED_VITAL, &[p[0], p[1], u64::from(m.to_bits()), k]);
                }
            }
        }
        let after = call(n::GET_ENTITY_HEALTH, &[p[0], p[1]]).unwrap_or_default()[0] as i32;
        (before, after)
    }
}

/// The work done about every 50 ms: god mode, never wanted, noclip.
fn update_tick() {
    let any = GOD.load(Ordering::Relaxed) || NOCLIP.load(Ordering::Relaxed) || NEVER_WANTED.load(Ordering::Relaxed);
    TICK_ON.store(any, Ordering::Relaxed);
}

fn tick() {
    // SAFETY: the tick runs on a script thread between natives.
    unsafe {
        if GOD.load(Ordering::Relaxed) {
            let p = ped();
            call(n::SET_ENTITY_INVINCIBLE, &[p[0], p[1], 1]);
            heal();
        }
        if NEVER_WANTED.load(Ordering::Relaxed) {
            let p = ped();
            call(n::CLEAR_PLAYER_WANTED_LEVEL, &[p[0], p[1]]);
        }
    }
    if NOCLIP.load(Ordering::Relaxed) && !victory_gpu::modmenu_api::MOD_MENU_OPEN.load(Ordering::Relaxed) {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
        // SAFETY: plain queries.
        let down = |vk: u8| unsafe { GetAsyncKeyState(i32::from(vk)) } < 0;
        let fwd = f32::from(i8::from(down(b'W') || down(b'Z'))) - f32::from(i8::from(down(b'S')));
        let side = f32::from(i8::from(down(b'D'))) - f32::from(i8::from(down(b'A') || down(b'Q')));
        let up = f32::from(i8::from(down(0x20))) - f32::from(i8::from(down(0x11)));
        let speed = if down(0x10) { 4.0 } else { 1.0 };
        if fwd == 0.0 && side == 0.0 && up == 0.0 {
            return;
        }
        // SAFETY: as above.
        unsafe {
            let p = ped();
            let (x, y, z) = position();
            let h = heading();
            let (fx, fy) = (-h.sin(), h.cos());
            let (rx, ry) = (fy, -fx);
            let to = (x + speed * (fwd * fx + side * rx), y + speed * (fwd * fy + side * ry), z + speed * up);
            call(n::SET_ENTITY_COORDS_NO_OFFSET, &[p[0], p[1], pack(to.0, to.1), pack(to.2, 0.0), 0, 0, 0, 0]);
        }
    }
}

/// Sets the menu's content, if the menu is asked for.
pub fn start() {
    if !victory_gpu::modmenu_api::wanted() {
        return;
    }
    let state = Arc::new(Mutex::new(State { note: "F2 FERME LE MENU".into(), saved: None, models: Vec::new() }));
    set_model(Box::new(Trainer { page: Page::Main, stack: Vec::new(), cursor: None, state }));
    set_tick(tick);
}
