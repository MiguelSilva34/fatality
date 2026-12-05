//! The menu's pages and the ticks that keep their toggles applied.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;

use victory_gpu::modmenu_api::{self as api, Badge, Kind, Tone};

use super::{
    BOOKMARKS, CLOCK, Item, Page, St, Trainer, UNDO, action, ahead, call, choice, clock_text, coords, data, f, ground, heading, is_none, known, link, local_choice, local_switch, n, note,
    now_ms_pub, on_vehicle, pack, ped, position, put, read_clock, save_bookmarks, slider, soon, switch, teleport, teleport_ground, tell, truth, unpack3, update_tick, vehicle, vehicle_label,
    vehicles, warn,
};

// Toggles: on until turned off; the ticks keep them applied.
static GOD: AtomicBool = AtomicBool::new(false);
static NOCLIP: AtomicBool = AtomicBool::new(false);
static NEVER_WANTED: AtomicBool = AtomicBool::new(false);
static IGNORED: AtomicBool = AtomicBool::new(false);
static INVISIBLE: AtomicBool = AtomicBool::new(false);
static NO_RAGDOLL: AtomicBool = AtomicBool::new(false);
static STAMINA: AtomicBool = AtomicBool::new(false);
static SUPER_JUMP: AtomicBool = AtomicBool::new(false);
static REGEN: AtomicBool = AtomicBool::new(false);
static DRUNK: AtomicBool = AtomicBool::new(false);
static NO_GRAVITY: AtomicBool = AtomicBool::new(false);
static AMMO: AtomicBool = AtomicBool::new(false);
static EXPLOSIVE: AtomicBool = AtomicBool::new(false);
static ONE_SHOT: AtomicBool = AtomicBool::new(false);
static VEH_GOD: AtomicBool = AtomicBool::new(false);
static VEH_AUTOFIX: AtomicBool = AtomicBool::new(false);
static LIGHTS: AtomicBool = AtomicBool::new(false);
static CLOCK_PAUSED: AtomicBool = AtomicBool::new(false);
static NO_COPS: AtomicBool = AtomicBool::new(false);
static NO_TRAINS: AtomicBool = AtomicBool::new(false);
static FLEE: AtomicBool = AtomicBool::new(false);
static SPAWN_INTO: AtomicBool = AtomicBool::new(true);
static FREECAM: AtomicBool = AtomicBool::new(false);
static STEADY_CAM: AtomicBool = AtomicBool::new(false);

// Choices (index into the lists of `data`).
static RUN: AtomicUsize = AtomicUsize::new(0);
static POWER: AtomicUsize = AtomicUsize::new(0);
static TRAFFIC: AtomicUsize = AtomicUsize::new(data::DENSITIES.len() - 1);
static PEDS: AtomicUsize = AtomicUsize::new(data::DENSITIES.len() - 1);
static GRAVITY: AtomicUsize = AtomicUsize::new(0);
static SPEED: AtomicUsize = AtomicUsize::new(0);
static WEATHER: AtomicUsize = AtomicUsize::new(0);
static GUARD_COUNT: AtomicUsize = AtomicUsize::new(0);
static FOV: AtomicUsize = AtomicUsize::new(3);
/// The hour slider's place (0..=23), shown from [`CLOCK`].
static HOUR: AtomicUsize = AtomicUsize::new(12);
/// The vehicle the engine power was set for (`POWER`); the tick keeps it there only.
static POWER_VEHICLE: Mutex<Option<[u64; 2]>> = Mutex::new(None);

/// What a later tick still has to do: a vehicle or peds just asked for (to sit in, to make
/// bodyguards of).
struct Pending {
    vehicle: Option<(u64, u64)>,
    guards: Vec<(u64, (f32, f32, f32), u64)>,
}

static PENDING: Mutex<Pending> = Mutex::new(Pending { vehicle: None, guards: Vec::new() });
/// The bodyguards made (entity refs).
static GUARDS: Mutex<Vec<[u64; 2]>> = Mutex::new(Vec::new());
/// The free camera (its id + 1) and where it is.
static CAM: AtomicU64 = AtomicU64::new(0);
static CAM_AT: Mutex<(f32, f32, f32)> = Mutex::new((0.0, 0.0, 0.0));

// SAFETY (every `apply`, `job` and vehicle body below): they run on a script thread between
// natives, through `Trainer::job` or the ticks.

impl Trainer {
    pub(super) fn items_of(&self, page: Page) -> Vec<Item> {
        match page {
            Page::Main => main_items(),
            Page::Player => player_items(),
            Page::Weapons => weapon_items(),
            Page::Vehicles => vehicle_items(),
            Page::Spawner => self.spawner_items(),
            Page::Family(i) => family_items(usize::from(i)),
            Page::GameModels => self.game_models(),
            Page::World => world_items(),
            Page::Teleport => teleport_items(),
            Page::Places => data::PLACES
                .iter()
                .map(|&(label, x, y, z)| {
                    action(label, &[n::SET_ENTITY_COORDS], move |s| {
                        let to = unsafe { teleport_ground(x, y, z) };
                        note(s, format!("Téléporté : {label} ({x:.0}, {y:.0}, {to:.0})"));
                    })
                })
                .collect(),
            Page::Bookmarks => bookmark_items(),
            Page::Peds => ped_items(),
            Page::Camera => camera_items(),
            Page::Settings => settings_items(),
            Page::Misc => misc_items(),
            Page::Search | Page::VehicleSearch | Page::Favourites | Page::Hotkeys => Vec::new(),
        }
    }

    fn spawner_items(&self) -> Vec<Item> {
        let can = can_make(crate::script_hook::ASYNC_VEHICLE);
        let mut v = vec![
            link("Chercher un véhicule", Page::VehicleSearch).hint("Tapez une partie du nom (Tab : chercher partout)"),
            local_switch("Monter dedans", &SPAWN_INTO, |on| if on { "Vous monterez dans le véhicule apparu".into() } else { "Le véhicule apparaîtra devant vous".into() })
                .hint("S'asseoir au volant dès que le véhicule est là"),
        ];
        let list = vehicles();
        v.push(if can {
            Item::new("Au hasard", "", &[], move |t| {
                if let Some(pick) = list.get((now_ms_pub() as usize).wrapping_mul(7919) % list.len().max(1)) {
                    spawn(&t.state, pick.name.clone(), pick.key);
                }
            })
            .hint("Un véhicule nommé pris au hasard")
        } else {
            soon("Au hasard")
        });
        v.push(link("Mes favoris", Page::Favourites).hint("F (ou Y) sur un véhicule le met ici"));
        for (i, name) in data::FAMILIES.iter().enumerate() {
            let count = list.iter().filter(|e| e.family == i).count();
            let mut it = link(*name, Page::Family(i as u8)).hint(format!("{count} véhicules · familles devinées d'après le nom du modèle"));
            it.row.value = ">".into();
            v.push(it);
        }
        v.push(link("Modèles du jeu (sans nom)", Page::GameModels).hint("Lus dans la table des véhicules du jeu").badge(Badge::Exp));
        v
    }

    fn game_models(&self) -> Vec<Item> {
        let can = can_make(crate::script_hook::ASYNC_VEHICLE);
        let models = self.state.lock().unwrap_or_else(|e| e.into_inner()).models.clone();
        if models.is_empty() {
            return vec![if can {
                action("Lire la liste des modèles du jeu", &[], |s| {
                    let list = read_models();
                    let n = list.len();
                    s.lock().unwrap_or_else(|e| e.into_inner()).models = list;
                    note(s, format!("{n} modèles de véhicules lus"));
                })
            } else {
                soon("Lire la liste des modèles du jeu")
            }];
        }
        models
            .iter()
            .enumerate()
            .map(|(i, &(key, boat))| {
                let label = vehicle_label(key, i + 1);
                let l = label.clone();
                let mut it = if can { Item::new(format!("{label} · {:04X}", key >> 48), "", &[], move |t| spawn(&t.state, l, key)) } else { soon(label) };
                if boat {
                    it.row.value = "Bateau".into();
                    it.row.kind = Kind::Choice;
                }
                it
            })
            .collect()
    }
}

fn main_items() -> Vec<Item> {
    vec![
        link("Rechercher partout", Page::Search).hint("Tab : une ligne de n'importe quelle page, par son nom").badge(Badge::New),
        link("Mes favoris", Page::Favourites).hint("F (ou Y) sur une ligne l'ajoute ici").badge(Badge::New),
        link("Joueur", Page::Player).hint("Santé, recherche, course, saut, noclip"),
        link("Armes", Page::Weapons).hint("Munitions, kits, balles explosives"),
        link("Véhicules", Page::Vehicles).hint("Réparer, indestructible, puissance, portes"),
        link("Faire apparaître un véhicule", Page::Spawner).hint("Par famille, par nom, favoris").badge(Badge::New),
        link("Monde", Page::World).hint("Heure, météo, vitesse du jeu, circulation"),
        link("Téléportation", Page::Teleport).hint("Point de passage, lieux, repères, annuler"),
        link("PNJ et gardes du corps", Page::Peds).hint("Passants, personnages, gardes du corps"),
        link("Caméra et écran", Page::Camera).hint("Caméra libre, champ de vision, mode tournage, infos"),
        link("Réglages du menu", Page::Settings).hint("Thème, neige, touches rapides"),
        link("Divers", Page::Misc).hint("Argent, missions : pas encore"),
    ]
}

fn player_items() -> Vec<Item> {
    use n::*;
    vec![
        switch("Mode dieu", &GOD, &[SET_ENTITY_INVINCIBLE, SET_ENTITY_HEALTH, GET_ENTITY_MAX_HEALTH], |on| {
            unsafe {
                let p = ped();
                call(SET_ENTITY_INVINCIBLE, &[p[0], p[1], u64::from(on)]);
                call(SET_ENTITY_CAN_BE_DAMAGED, &[p[0], p[1], u64::from(!on)]);
                call(SET_ENTITY_PROOFS, &[p[0], p[1], if on { 0xff } else { 0 }, u64::from(on)]);
                if on {
                    heal();
                }
            }
            if on { "Mode dieu activé" } else { "Mode dieu coupé" }
        })
        .hint("Invincible, soigné en continu"),
        action("Soigner", &[SET_ENTITY_HEALTH, GET_ENTITY_MAX_HEALTH], |s| {
            let (before, after) = unsafe { heal() };
            note(s, format!("Soigné : santé {before} → {after}"));
        })
        .hint("Santé au maximum, sang nettoyé"),
        soon("Armure").hint("Les vitaux du joueur ne répondent pas en balade libre"),
        switch("Régénération rapide", &REGEN, &[SET_PLAYER_HEALTH_RECHARGE_MULTIPLIER, GET_PLAYER_INDEX], |on| {
            unsafe {
                let me = call(GET_PLAYER_INDEX, &[]).unwrap_or_default()[0];
                call(SET_PLAYER_HEALTH_RECHARGE_MULTIPLIER, &[me, f(if on { 10.0 } else { 1.0 })]);
            }
            if on { "Santé régénérée 10 fois plus vite" } else { "Régénération normale" }
        }),
        switch("Jamais recherché", &NEVER_WANTED, &[CLEAR_PLAYER_WANTED_LEVEL, SET_MAX_WANTED_LEVEL], |on| {
            unsafe {
                let p = ped();
                call(CLEAR_PLAYER_WANTED_LEVEL, &[p[0], p[1]]);
                call(SET_MAX_WANTED_LEVEL, &[if on { 0 } else { 5 }]);
                call(SET_DISABLE_PLAYER_WANTED_LEVEL, &[p[0], p[1], u64::from(on)]);
                call(SET_POLICE_IGNORE_PLAYER, &[p[0], p[1], u64::from(on)]);
            }
            if on { "Plus jamais recherché" } else { "Recherche normale" }
        })
        .hint("La police vous oublie"),
        action("Effacer la recherche", &[CLEAR_PLAYER_WANTED_LEVEL], |s| {
            unsafe {
                let p = ped();
                call(CLEAR_PLAYER_WANTED_LEVEL, &[p[0], p[1]]);
            }
            note(s, "Recherche effacée");
        }),
        action("Recherche +1 étoile", &[GET_PLAYER_WANTED_LEVEL, VI_RAISE_PLAYER_WANTED_LEVEL, SET_MAX_WANTED_LEVEL], |s| {
            if NEVER_WANTED.load(Ordering::Relaxed) {
                warn(s, "Coupez d'abord « Jamais recherché »");
                return;
            }
            let (before, after) = unsafe {
                let p = ped();
                let before = call(GET_PLAYER_WANTED_LEVEL, &[p[0], p[1]]).unwrap_or_default()[0] as u32;
                call(SET_MAX_WANTED_LEVEL, &[6]);
                let after = (before + 1).min(6);
                call(VI_RAISE_PLAYER_WANTED_LEVEL, &[p[0], p[1], u64::from(after)]);
                (before, after)
            };
            note(s, format!("Étoiles : {before} → {after}"));
        }),
        switch("Tout le monde m'ignore", &IGNORED, &[SET_EVERYONE_IGNORE_PLAYER], |on| {
            unsafe { ignored(on) };
            if on { "Personne ne vous remarque" } else { "Comportement normal" }
        }),
        switch("Invisible", &INVISIBLE, &[SET_ENTITY_VISIBLE], |on| {
            unsafe {
                let p = ped();
                call(SET_ENTITY_VISIBLE, &[p[0], p[1], u64::from(!on)]);
            }
            if on { "Invisible" } else { "Visible" }
        }),
        switch("Pas de chute (ragdoll)", &NO_RAGDOLL, &[SET_PED_CAN_RAGDOLL], |on| {
            unsafe {
                let p = ped();
                call(SET_PED_CAN_RAGDOLL, &[p[0], p[1], u64::from(!on)]);
            }
            if on { "Plus de chute" } else { "Chutes normales" }
        }),
        switch("Endurance infinie", &STAMINA, &[RESTORE_PED_STAMINA], |on| {
            if on {
                unsafe { stamina() };
            }
            if on { "Endurance infinie" } else { "Endurance normale" }
        }),
        slider("Course rapide", &RUN, data::RUN_RATES.len(), format!("×{}", data::RUN_RATES[RUN.load(Ordering::Relaxed)]), &[SET_PED_MOVE_RATE_OVERRIDE], |i| {
            let rate = data::RUN_RATES[i];
            unsafe {
                let p = ped();
                call(SET_PED_MOVE_RATE_OVERRIDE, &[p[0], p[1], f(rate)]);
            }
            format!("Vitesse de course ×{rate}")
        })
        .hint("← → pour régler"),
        switch("Super saut", &SUPER_JUMP, &[IS_PED_JUMPING, SET_ENTITY_VELOCITY], |on| if on { "Super saut : sautez !" } else { "Saut normal" }),
        action("Propulser en l'air", &[SET_ENTITY_VELOCITY], |s| {
            unsafe {
                let p = ped();
                call(SET_ENTITY_VELOCITY, &[p[0], p[1], pack(0.0, 0.0), pack(18.0, 0.0)]);
            }
            note(s, "Propulsé");
        }),
        switch("Apesanteur", &NO_GRAVITY, &[SET_PED_GRAVITY], |on| {
            unsafe {
                let p = ped();
                call(SET_PED_GRAVITY, &[p[0], p[1], u64::from(!on)]);
            }
            if on { "Plus de gravité" } else { "Gravité normale" }
        }),
        switch("Ivre", &DRUNK, &[SET_PED_DRUNKNESS], |on| {
            unsafe {
                let p = ped();
                call(SET_PED_DRUNKNESS, &[p[0], p[1], u64::from(on), f(if on { 1.0 } else { 0.0 })]);
            }
            if on { "Ivre" } else { "Sobre" }
        }),
        action("Souffle illimité sous l'eau", &[SET_PED_MAX_TIME_UNDERWATER], |s| {
            unsafe {
                let p = ped();
                call(SET_PED_MAX_TIME_UNDERWATER, &[p[0], p[1], f(100_000.0)]);
            }
            note(s, "Souffle illimité (jusqu'au rechargement)");
        }),
        action("Nettoyer le sang", &[CLEAR_PED_BLOOD_DAMAGE], |s| {
            unsafe {
                let p = ped();
                call(CLEAR_PED_BLOOD_DAMAGE, &[p[0], p[1]]);
            }
            note(s, "Propre");
        }),
        switch("Noclip", &NOCLIP, &[SET_ENTITY_COORDS_NO_OFFSET, FREEZE_ENTITY_POSITION], |on| {
            unsafe {
                let p = ped();
                call(FREEZE_ENTITY_POSITION, &[p[0], p[1], u64::from(on)]);
                call(SET_ENTITY_COLLISION, &[p[0], p[1], u64::from(!on), u64::from(!on), 1]);
            }
            if on { "Noclip : ZQSD, Espace, Ctrl, Maj" } else { "Noclip coupé" }
        })
        .hint("Menu fermé : ZQSD ou WASD, Espace monte, Ctrl descend, Maj va vite"),
        action("Ma position", &[GET_ENTITY_COORDS], |s| {
            let p = unsafe { position() };
            tell(s, format!("X {:.1}  Y {:.1}  Z {:.1}", p.0, p.1, p.2), Tone::Info);
        }),
    ]
}

fn weapon_items() -> Vec<Item> {
    use n::*;
    let mut v = vec![
        switch("Munitions infinies", &AMMO, &[SET_PED_INFINITE_AMMO_CLIP], |on| {
            unsafe {
                let p = ped();
                call(SET_PED_INFINITE_AMMO_CLIP, &[p[0], p[1], u64::from(on)]);
            }
            if on { "Munitions infinies" } else { "Munitions normales" }
        }),
        action("Recharger l'arme en main", &[REFILL_AMMO_IN_CURRENT_PED_WEAPON], |s| {
            let ok = unsafe {
                let p = ped();
                truth(REFILL_AMMO_IN_CURRENT_PED_WEAPON, &[p[0], p[1]])
            };
            if ok { note(s, "Arme rechargée") } else { warn(s, "Rien à recharger") }
        }),
        switch("Balles explosives", &EXPLOSIVE, &[IS_PED_SHOOTING, GET_ENTITY_PLAYER_IS_FREE_AIMING_AT, ADD_EXPLOSION], |on| {
            if on { "Balles explosives (visez puis tirez)" } else { "Balles normales" }
        }),
        switch("Tir mortel", &ONE_SHOT, &[IS_PED_SHOOTING, GET_ENTITY_PLAYER_IS_FREE_AIMING_AT, IS_ENTITY_A_PED], |on| {
            if on { "Une balle suffit (visez puis tirez)" } else { "Dégâts normaux" }
        }),
        soon("Donner une arme").hint("Demande l'inventaire du jeu : pas encore dans cette version"),
    ];
    for &(label, name) in &data::LOADOUTS {
        let hash = data::joaat(name);
        v.push(
            action(label, &[GIVE_WEAPON_COLLECTION_TO_PED], move |s| {
                unsafe {
                    let p = ped();
                    call(GIVE_WEAPON_COLLECTION_TO_PED, &[p[0], p[1], u64::from(hash), u64::from(data::joaat("loadout"))]);
                }
                note(s, format!("{label} : donné"));
            })
            .hint("Remplace les armes portées"),
        );
    }
    v.push(action("Retirer toutes les munitions", &[REMOVE_ALL_PED_AMMO], |s| {
        unsafe {
            let p = ped();
            call(REMOVE_ALL_PED_AMMO, &[p[0], p[1]]);
        }
        note(s, "Munitions retirées");
    }));
    v
}

fn vehicle_items() -> Vec<Item> {
    use n::*;
    vec![
        link("Faire apparaître un véhicule", Page::Spawner),
        on_vehicle("Réparer", &[SET_VEHICLE_FIXED], |v| unsafe {
            call(SET_VEHICLE_FIXED, &[v[0], v[1]]);
            call(SET_VEHICLE_DIRT_LEVEL, &[v[0], v[1], f(0.0)]);
            "Véhicule réparé"
        }),
        switch("Indestructible", &VEH_GOD, &[SET_ENTITY_INVINCIBLE, SET_VEHICLE_TYRES_CAN_BURST], |on| {
            unsafe {
                if let Some(v) = vehicle() {
                    vehicle_god(v, on);
                }
            }
            if on { "Véhicule indestructible" } else { "Véhicule normal" }
        }),
        switch("Réparation automatique", &VEH_AUTOFIX, &[SET_VEHICLE_FIXED], |on| if on { "Réparé toutes les 2 s" } else { "Réparation automatique coupée" }),
        on_vehicle("Laver", &[SET_VEHICLE_DIRT_LEVEL], |v| unsafe {
            call(SET_VEHICLE_DIRT_LEVEL, &[v[0], v[1], f(0.0)]);
            "Véhicule propre"
        }),
        on_vehicle("Remettre sur ses roues", &[SET_VEHICLE_ON_GROUND_PROPERLY], |v| unsafe {
            if truth(SET_VEHICLE_ON_GROUND_PROPERLY, &[v[0], v[1], 1, 0, 0]) { "Remis sur ses roues" } else { "Impossible ici" }
        }),
        on_vehicle("Plein d'essence ou de batterie", &[VEHICLE_REFUEL], |v| unsafe {
            call(VEHICLE_REFUEL, &[v[0], v[1], f(1.0)]);
            "Plein fait"
        })
        .hint("Native sans nom dans la NativeDB : son rôle vient d'autres trainers")
        .badge(Badge::Exp),
        on_vehicle("Boost", &[SET_VEHICLE_FORWARD_SPEED, GET_ENTITY_SPEED], |v| unsafe {
            let speed = f32::from_bits(call(GET_ENTITY_SPEED, &[v[0], v[1]]).unwrap_or_default()[0] as u32);
            let to = if speed.is_finite() { (speed + 20.0).min(70.0) } else { 30.0 };
            call(SET_VEHICLE_FORWARD_SPEED, &[v[0], v[1], f(to), 0]);
            "Boost !"
        }),
        on_vehicle("Arrêt net", &[SET_VEHICLE_FORWARD_SPEED], |v| unsafe {
            call(SET_VEHICLE_FORWARD_SPEED, &[v[0], v[1], f(0.0), 0]);
            "Arrêté"
        }),
        slider("Puissance du moteur", &POWER, data::POWERS.len(), format!("×{}", data::POWERS[POWER.load(Ordering::Relaxed)]), &[SET_VEHICLE_CHEAT_POWER_INCREASE], |i| {
            // For this vehicle only (the tick puts it back to ×1 in another one).
            let Some(v) = (unsafe { vehicle() }) else {
                POWER.store(0, Ordering::Relaxed);
                update_tick();
                return "Puissance : vous n'êtes pas dans un véhicule".into();
            };
            unsafe { call(SET_VEHICLE_CHEAT_POWER_INCREASE, &[v[0], v[1], f(data::POWERS[i])]) };
            *POWER_VEHICLE.lock().unwrap_or_else(|e| e.into_inner()) = (i != 0).then_some(v);
            format!("Puissance ×{} (ce véhicule)", data::POWERS[i])
        })
        .hint("Ce véhicule seulement ; ← → pour régler"),
        on_vehicle("Ouvrir les portes", &[SET_VEHICLE_DOOR_OPEN], |v| unsafe {
            for d in 0..6 {
                call(SET_VEHICLE_DOOR_OPEN, &[v[0], v[1], d, 0, 0]);
            }
            "Portes ouvertes"
        }),
        on_vehicle("Fermer les portes", &[SET_VEHICLE_DOORS_SHUT], |v| unsafe {
            call(SET_VEHICLE_DOORS_SHUT, &[v[0], v[1], 0]);
            "Portes fermées"
        }),
        on_vehicle("Verrouiller", &[SET_VEHICLE_DOORS_LOCKED], |v| unsafe {
            call(SET_VEHICLE_DOORS_LOCKED, &[v[0], v[1], 2]);
            "Verrouillé"
        }),
        on_vehicle("Déverrouiller", &[SET_VEHICLE_DOORS_LOCKED], |v| unsafe {
            call(SET_VEHICLE_DOORS_LOCKED, &[v[0], v[1], 1]);
            "Déverrouillé"
        }),
        switch("Phares allumés", &LIGHTS, &[SET_VEHICLE_LIGHTS], |on| {
            unsafe {
                if let Some(v) = vehicle() {
                    call(SET_VEHICLE_LIGHTS, &[v[0], v[1], if on { 3 } else { 0 }]);
                }
            }
            if on { "Phares allumés" } else { "Phares normaux" }
        }),
        on_vehicle("Réparer les pneus", &[SET_VEHICLE_TYRE_FIXED], |v| unsafe {
            for t in 0..6 {
                call(SET_VEHICLE_TYRE_FIXED, &[v[0], v[1], t]);
            }
            "Pneus réparés"
        }),
        on_vehicle("Démarrer le moteur", &[SET_VEHICLE_ENGINE_ON], |v| unsafe {
            call(SET_VEHICLE_ENGINE_ON, &[v[0], v[1], 1, 1, 0]);
            "Moteur allumé"
        }),
        action("Monter dans le véhicule le plus proche", &[GET_PED_NEARBY_VEHICLES, SET_PED_INTO_VEHICLE], |s| match unsafe { into_nearest() } {
            Ok(t) => note(s, t),
            Err(t) => warn(s, t),
        }),
        Item::new("Coffre (derrière une voiture)", "", &[], |t| {
            t.job(|s| {
                let text = unsafe { crate::freeroam::toggle_trunk() };
                tell(s, text, Tone::Info);
            })
        })
        .hint("Ouvre ou ferme le coffre de la voiture derrière vous (aussi : G)"),
        on_vehicle("Faire exploser", &[EXPLODE_VEHICLE], |v| unsafe {
            call(EXPLODE_VEHICLE, &[v[0], v[1], 1, 0, 0, 0]);
            "Boum"
        }),
    ]
}

/// A creating native can be used: known, and in the build whose collector's handle function
/// keeps what it makes (`script_hook::pin_object`).
fn can_make(hash: u64) -> bool {
    known(hash) && crate::script_hook::known_build()
}

/// Creations asked for and not made yet (they wait for a script of the right type space,
/// during loading screens for instance): a few at most.
static QUEUED: AtomicUsize = AtomicUsize::new(0);
const QUEUED_MAX: usize = 6;

/// A place in the creations' queue, if there is one (else a notice).
fn queue_creation(state: &St) -> bool {
    if QUEUED.fetch_add(1, Ordering::Relaxed) >= QUEUED_MAX {
        QUEUED.fetch_sub(1, Ordering::Relaxed);
        warn(state, "Des créations attendent déjà : patientez");
        return false;
    }
    true
}

fn family_items(family: usize) -> Vec<Item> {
    let can = can_make(crate::script_hook::ASYNC_VEHICLE);
    vehicles()
        .iter()
        .filter(|e| e.family == family)
        .map(|e| {
            let (name, key) = (e.name.clone(), e.key);
            let it = if can { Item::new(name.clone(), "", &[], move |t| spawn(&t.state, name, key)) } else { soon(name) };
            it.hint(format!("Modèle : {} · F : favori", e.model))
        })
        .collect()
}

fn world_items() -> Vec<Item> {
    use n::*;
    let mut v = Vec::new();
    // The hour slider shows the game's clock as last read (on entering the page, then each
    // change and the info widget).
    let m = CLOCK.load(Ordering::Relaxed);
    if m != 0 {
        HOUR.store(((m - 1) / 60) as usize % 24, Ordering::Relaxed);
    }
    v.push(
        slider("Heure", &HOUR, 24, clock_text(), &[GET_CLOCK_HOURS, GET_CLOCK_MINUTES, SET_CLOCK_TIME], |h| {
            unsafe {
                let (_, m) = read_clock();
                call(SET_CLOCK_TIME, &[h as u64, m, 0, 0]);
                read_clock();
            }
            format!("Il est {}", clock_text())
        })
        .hint("← → : une heure de moins, de plus")
        .badge(Badge::New),
    );
    for (label, hour) in [("Matin (8 h)", 8u64), ("Midi", 12), ("Soir (19 h)", 19), ("Nuit (minuit)", 0)] {
        v.push(action(label, &[SET_CLOCK_TIME], move |s| {
            unsafe {
                call(SET_CLOCK_TIME, &[hour, 0, 0, 0]);
                read_clock();
            }
            note(s, format!("Il est {}", clock_text()));
        }));
    }
    v.push(switch("Figer l'heure", &CLOCK_PAUSED, &[PAUSE_CLOCK], |on| {
        unsafe { call(PAUSE_CLOCK, &[u64::from(on), 0]) };
        if on { "Heure figée" } else { "L'heure tourne" }
    }));
    v.push(
        choice("Météo", &WEATHER, data::WEATHERS.len(), data::WEATHERS[WEATHER.load(Ordering::Relaxed)].0.into(), &[SET_WEATHER_TYPE], |i| {
            let (label, name) = data::WEATHERS[i];
            unsafe {
                // The form 34 of the scripts' 55 calls use (modpapi/scripthook-vi, read back in game).
                call(SET_WEATHER_TYPE, &[u64::from(data::joaat(name)), 1, 1, 0, f(0.0), 0, 1]);
            }
            format!("Météo : {label}")
        })
        .hint("← → pour choisir ; la météo change aussitôt"),
    );
    v.push(action("Météo au hasard", &[SET_RANDOM_WEATHER_TYPE], |s| {
        let next = unsafe {
            call(SET_RANDOM_WEATHER_TYPE, &[1, 1]);
            call(GET_NEXT_WEATHER_TYPE, &[]).unwrap_or_default()[0] as u32
        };
        let name = data::WEATHERS.iter().find(|w| data::joaat(w.1) == next).map_or_else(|| format!("type {next:08X}"), |w| w.0.to_owned());
        note(s, format!("Météo au hasard : {name}"));
    }));
    v.push(action("Météo normale", &[CLEAR_WEATHER_TYPE_PERSIST, CLEAR_OVERRIDE_WEATHER], |s| {
        unsafe {
            call(CLEAR_WEATHER_TYPE_PERSIST, &[]);
            call(CLEAR_OVERRIDE_WEATHER, &[]);
        }
        note(s, "La météo suit son cours");
    }));
    v.push(slider("Vitesse du jeu", &SPEED, data::SPEEDS.len(), format!("×{}", data::SPEEDS[SPEED.load(Ordering::Relaxed)]), &[SET_TIME_SCALE], |i| {
        unsafe { call(SET_TIME_SCALE, &[f(data::SPEEDS[i])]) };
        format!("Vitesse du jeu ×{}", data::SPEEDS[i])
    }));
    v.push(choice("Circulation", &TRAFFIC, data::DENSITIES.len(), data::DENSITIES[TRAFFIC.load(Ordering::Relaxed)].0.into(), &[SET_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME], |i| {
        format!("Circulation : {}", data::DENSITIES[i].0)
    }));
    v.push(switch("Pas de police au hasard", &NO_COPS, &[SET_CREATE_RANDOM_COPS], |on| {
        unsafe { call(SET_CREATE_RANDOM_COPS, &[u64::from(!on)]) };
        if on { "Plus de policiers au hasard" } else { "Policiers normaux" }
    }));
    v.push(switch("Pas de trains ni de bateaux", &NO_TRAINS, &[SET_RANDOM_TRAINS, SET_RANDOM_BOATS], |on| {
        unsafe {
            call(SET_RANDOM_TRAINS, &[u64::from(!on)]);
            call(SET_RANDOM_BOATS, &[u64::from(!on)]);
        }
        if on { "Plus de trains ni de bateaux au hasard" } else { "Trains et bateaux normaux" }
    }));
    v.push(choice("Gravité", &GRAVITY, data::GRAVITIES.len(), data::GRAVITIES[GRAVITY.load(Ordering::Relaxed)].into(), &[SET_GRAVITY_LEVEL], |i| {
        unsafe { call(SET_GRAVITY_LEVEL, &[i as u64]) };
        format!("Gravité : {}", data::GRAVITIES[i])
    }));
    v.push(action("Nettoyer la zone (50 m)", &[CLEAR_AREA], |s| {
        unsafe {
            let (x, y, z) = position();
            // The mask the scripts pass (modpapi/scripthook-vi run 54: 0 clears nothing).
            call(CLEAR_AREA, &[pack(x, y), pack(z, 0.0), f(50.0), 0x0b5c_0583]);
        }
        note(s, "Zone nettoyée");
    }));
    v.push(action("Explosion devant", &[ADD_EXPLOSION], |s| {
        unsafe {
            let (x, y, z) = ahead(12.0);
            call(ADD_EXPLOSION, &[pack(x, y), pack(z, 0.0), 2, f(1.0), 1, 0, f(0.5)]);
        }
        note(s, "Boum");
    }));
    v
}

fn teleport_items() -> Vec<Item> {
    use n::*;
    let undo = UNDO.lock().unwrap_or_else(|e| e.into_inner()).len();
    let marks = BOOKMARKS.lock().unwrap_or_else(|e| e.into_inner()).len();
    vec![
        action("Au point de passage", &[IS_WAYPOINT_ACTIVE, GET_WAYPOINT_COORDS, SET_ENTITY_COORDS], |s| unsafe {
            if !truth(IS_WAYPOINT_ACTIVE, &[]) {
                warn(s, "Aucun point de passage sur la carte");
                return;
            }
            let (x, y, z) = unpack3(call(GET_WAYPOINT_COORDS, &[]).unwrap_or_default());
            if !(x.is_finite() && y.is_finite()) || (x == 0.0 && y == 0.0) {
                warn(s, "Point de passage illisible");
                return;
            }
            call(REQUEST_COLLISION_AT_COORD, &[pack(x, y), pack(100.0, 0.0)]);
            let g = ground(x, y);
            let z = g.map_or(if z.is_finite() && z != 0.0 { z + 2.0 } else { 150.0 }, |g| g + 1.0);
            teleport(x, y, z);
            note(s, format!("Téléporté : {x:.0}, {y:.0}, {z:.0}{}", if g.is_none() { " (sol inconnu)" } else { "" }));
        })
        .hint("Le point posé sur la carte"),
        Item::new("Annuler la dernière téléportation", "", &[SET_ENTITY_COORDS, GET_ENTITY_COORDS], |t| {
            t.job(|s| {
                let last = UNDO.lock().unwrap_or_else(|e| e.into_inner()).pop();
                match last {
                    Some((x, y, z)) => {
                        unsafe { put(x, y, z) };
                        note(s, format!("Retour : {x:.0}, {y:.0}, {z:.0}"));
                    }
                    None => warn(s, "Rien à annuler"),
                }
            })
        })
        .hint(if undo == 0 { "Revient où vous étiez avant une téléportation du menu".to_string() } else { format!("Revient où vous étiez avant ({undo} en mémoire)") })
        .badge(Badge::New),
        link("Lieux", Page::Places),
        {
            let mut it = link("Mes repères", Page::Bookmarks).hint("Vos positions enregistrées, gardées entre les parties").badge(Badge::New);
            if marks > 0 {
                it.row.hint = format!("{marks} repère(s) · gardés entre les parties");
            }
            it
        },
        action("Vers l'autre personnage", &[VI_GET_SECONDARY_PLAYER_PED, SET_ENTITY_COORDS], |s| unsafe {
            let o = call(VI_GET_SECONDARY_PLAYER_PED, &[]).unwrap_or_default();
            if is_none([o[0], o[1]]) {
                warn(s, "Pas d'autre personnage ici");
                return;
            }
            let (x, y, z) = coords([o[0], o[1]]);
            // Not streamed in: the game parks it far up (4000, 4000, 2500 in run t4).
            if !(x.is_finite() && y.is_finite() && z.is_finite()) || z > 1500.0 {
                warn(s, "L'autre personnage n'est pas chargé");
                return;
            }
            teleport(x + 1.5, y, z);
            note(s, format!("Téléporté : {x:.0}, {y:.0}, {z:.0}"));
        }),
        action("Dans le véhicule le plus proche", &[GET_PED_NEARBY_VEHICLES, SET_PED_INTO_VEHICLE], |s| match unsafe { into_nearest() } {
            Ok(t) => note(s, t),
            Err(t) => warn(s, t),
        }),
        action("Avancer de 10 m", &[SET_ENTITY_COORDS], |s| {
            unsafe {
                let (x, y, z) = ahead(10.0);
                teleport(x, y, z);
            }
            note(s, "10 m plus loin");
        }),
        action("Monter de 30 m", &[SET_ENTITY_COORDS], |s| {
            unsafe {
                let (x, y, z) = position();
                teleport(x, y, z + 30.0);
            }
            note(s, "30 m plus haut");
        }),
        action("Descendre au sol", &[SET_ENTITY_COORDS, GET_GROUND_Z_AND_NORMAL], |s| unsafe {
            let (x, y, _) = position();
            match ground(x, y) {
                Some(g) => {
                    teleport(x, y, g + 1.0);
                    note(s, format!("Au sol ({g:.0})"));
                }
                None => warn(s, "Sol inconnu ici"),
            }
        }),
    ]
}

fn bookmark_items() -> Vec<Item> {
    use n::*;
    let list = BOOKMARKS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut v = vec![
        action("Enregistrer ma position", &[GET_ENTITY_COORDS], |s| {
            let (x, y, z) = unsafe { position() };
            if !(x.is_finite() && y.is_finite() && z.is_finite()) {
                warn(s, "Position illisible");
                return;
            }
            let mut marks = BOOKMARKS.lock().unwrap_or_else(|e| e.into_inner());
            let before = marks.len();
            let name = (1..).map(|k| format!("Repère {k}")).find(|n| marks.iter().all(|m| m.0 != *n)).unwrap_or_default();
            marks.push((name.clone(), x, y, z));
            save_bookmarks(&marks, before);
            note(s, format!("{name} enregistré ({x:.0}, {y:.0}, {z:.0})"));
        })
        .hint("Ajoute un repère ici ; gardé dans les réglages"),
    ];
    for (name, x, y, z) in list.iter().cloned() {
        let label = name.clone();
        v.push(
            action(name, &[SET_ENTITY_COORDS], move |s| {
                unsafe {
                    call(REQUEST_COLLISION_AT_COORD, &[pack(x, y), pack(z, 0.0)]);
                    teleport(x, y, z + 0.3);
                }
                note(s, format!("Téléporté : {label}"));
            })
            .hint(format!("{x:.0}, {y:.0}, {z:.0}")),
        );
    }
    if !list.is_empty() {
        v.push(
            Item::new("Supprimer le dernier repère", "", &[], |t| {
                let mut marks = BOOKMARKS.lock().unwrap_or_else(|e| e.into_inner());
                let before = marks.len();
                if let Some((name, ..)) = marks.pop() {
                    save_bookmarks(&marks, before);
                    tell(&t.state, format!("{name} supprimé"), Tone::Info);
                }
            })
            .hint("Le dernier de la liste"),
        );
    }
    v
}

fn ped_items() -> Vec<Item> {
    use n::*;
    let mut v = vec![
        choice("Passants", &PEDS, data::DENSITIES.len(), data::DENSITIES[PEDS.load(Ordering::Relaxed)].0.into(), &[SET_PED_DENSITY_MULTIPLIER_THIS_FRAME], |i| {
            format!("Passants : {}", data::DENSITIES[i].0)
        }),
        switch("Les passants fuient", &FLEE, &[SET_ALL_RANDOM_PEDS_FLEE_THIS_FRAME], |on| if on { "Les passants vous fuient" } else { "Passants normaux" }),
        action("Tuer le PNJ le plus proche", &[GET_PED_NEARBY_PEDS, SET_ENTITY_HEALTH], |s| unsafe {
            match nearest_ped(30.0) {
                Some(o) => {
                    let p = ped();
                    call(SET_ENTITY_HEALTH, &[o[0], o[1], 0, p[0], p[1], 0, 0]);
                    note(s, "PNJ abattu");
                }
                None => warn(s, "Aucun PNJ à 30 m"),
            }
        }),
        action("Ramener l'autre personnage ici", &[VI_GET_SECONDARY_PLAYER_PED, SET_ENTITY_COORDS], |s| unsafe {
            let o = call(VI_GET_SECONDARY_PLAYER_PED, &[]).unwrap_or_default();
            if is_none([o[0], o[1]]) {
                warn(s, "Pas d'autre personnage ici");
                return;
            }
            let (x, y, z) = ahead(2.0);
            call(SET_ENTITY_COORDS, &[o[0], o[1], pack(x, y), pack(z, 0.0), 0, 0, 0, 1, 0]);
            note(s, "L'autre personnage est là");
        }),
    ];
    let can = can_make(crate::script_hook::ASYNC_PED);
    let make = |label: String, key: Option<u64>| -> Item {
        if !can {
            return soon(label);
        }
        let l = label.clone();
        Item::new(label, "", &[], move |t| spawn_ped(&t.state, l, key)).hint("Apparaît à 3 m devant vous")
    };
    v.push(make("Faire apparaître : copie de moi".into(), None));
    for &(name, key) in &data::CHARACTERS {
        v.push(make(format!("Faire apparaître : {name}"), Some(key)));
    }
    let count = data::GUARD_COUNTS[GUARD_COUNT.load(Ordering::Relaxed)];
    v.push(local_choice("Gardes du corps à la fois", GUARD_COUNT.load(Ordering::Relaxed), data::GUARD_COUNTS.iter().map(|c| c.to_string()).collect(), |i| {
        GUARD_COUNT.store(i, Ordering::Relaxed);
        format!("{} garde(s) du corps à la fois", data::GUARD_COUNTS[i])
    }));
    let guard = |label: String, key: Option<u64>| -> Item {
        if !can {
            return soon(label);
        }
        let l = label.clone();
        Item::new(label, "", &[SET_PED_AS_GROUP_MEMBER, GET_PED_GROUP_INDEX, GIVE_WEAPON_COLLECTION_TO_PED], move |t| {
            let state = t.state.clone();
            t.job(move |s| unsafe {
                let me = ped();
                let k = key.unwrap_or_else(|| call(GET_ENTITY_MODEL, &[me[0], me[1]]).unwrap_or_default()[0]);
                let now = now_ms_pub();
                let mut p = PENDING.lock().unwrap_or_else(|e| e.into_inner());
                for i in 0..count {
                    let (x, y, z) = ahead(3.0);
                    p.guards.push((k, (x + i as f32 * 1.2, y, z), now));
                }
                drop(p);
                super::TICK_ON.store(true, Ordering::Relaxed);
                tell(s, format!("{l} : en route ({count})"), Tone::Info);
            });
            for _ in 0..count {
                spawn_ped(&state, "Garde du corps".into(), key);
            }
        })
        .hint("Armé, invincible, vous suit (groupe du joueur)")
        .badge(Badge::Exp)
    };
    v.push(guard("Garde du corps : copie de moi".into(), None));
    for &(name, key) in &data::CHARACTERS {
        v.push(guard(format!("Garde du corps : {name}"), Some(key)));
    }
    v.push(action("Renvoyer les gardes du corps", &[REMOVE_PED_FROM_GROUP], |s| {
        let list = std::mem::take(&mut *GUARDS.lock().unwrap_or_else(|e| e.into_inner()));
        unsafe {
            for g in &list {
                call(REMOVE_PED_FROM_GROUP, &[g[0], g[1]]);
                call(SET_ENTITY_INVINCIBLE, &[g[0], g[1], 0]);
            }
        }
        note(s, format!("{} garde(s) renvoyé(s)", list.len()));
    }));
    v.push(
        action("Rendre les PNJ proches alliés", &[SET_PED_AS_GROUP_MEMBER, GET_PED_GROUP_INDEX, GET_PED_NEARBY_PEDS], |s| {
            let (k, members) = unsafe {
                let list = peds_around(25.0);
                let mut members = 0;
                for p in list.iter().take(7) {
                    if make_guard(*p, false) {
                        members += 1;
                    }
                }
                (list.len().min(7), members)
            };
            note(s, format!("{members} PNJ sur {k} vous suivent"));
        })
        .badge(Badge::Exp),
    );
    v
}

fn camera_items() -> Vec<Item> {
    use n::*;
    vec![
        switch("Caméra libre", &FREECAM, &[CREATE_CAMERA, RENDER_SCRIPT_CAMS, SET_CAM_COORD, GET_GAMEPLAY_CAM_COORD], |on| unsafe { if on { freecam_on() } else { freecam_off() } })
            .hint("Menu fermé : ZQSD, Espace, Ctrl, Maj ; le joueur reste sur place")
            .badge(Badge::Exp),
        slider("Champ de vision", &FOV, data::FOVS.len(), format!("{:.0}°", data::FOVS[FOV.load(Ordering::Relaxed)]), &[SET_CAM_FOV], |i| {
            let cam = CAM.load(Ordering::Relaxed);
            if cam == 0 {
                return format!("Champ de vision {:.0}° (pour la caméra libre)", data::FOVS[i]);
            }
            unsafe { call(SET_CAM_FOV, &[cam - 1, f(data::FOVS[i])]) };
            format!("Champ de vision {:.0}°", data::FOVS[i])
        })
        .hint("Celui de la caméra libre ; ← → pour régler")
        .badge(Badge::Exp),
        switch("Caméra stable", &STEADY_CAM, &[STOP_GAMEPLAY_CAM_SHAKING], |on| if on { "Plus de secousses de caméra" } else { "Secousses normales" }).hint("Sans secousses"),
        Item::new("Mode tournage", "", &[], |_| {
            api::CLEAN.store(true, std::sync::atomic::Ordering::Relaxed);
            api::MOD_MENU_OPEN.store(false, std::sync::atomic::Ordering::Relaxed);
        })
        .hint("Cache le menu, les notifications et la ligne d'images/s ; F2 les rend")
        .badge(Badge::New),
        local_switch("Infos à l'écran", &api::INFO_ON, |on| {
            api::save_setting("info", Some(if on { "1" } else { "0" }.into()));
            if on { "Infos : images/s, position, vitesse, heure".into() } else { "Infos cachées".into() }
        })
        .hint("En haut à droite : images/s, position, vitesse, heure du jeu")
        .badge(Badge::New),
        action("Effacer les effets d'écran", &[ANIMPOSTFX_STOP_ALL, CLEAR_TIMECYCLE_MODIFIER], |s| {
            unsafe {
                call(ANIMPOSTFX_STOP_ALL, &[]);
                call(CLEAR_TIMECYCLE_MODIFIER, &[]);
            }
            note(s, "Effets d'écran effacés");
        }),
        action("Station de radio suivante", &[SKIP_RADIO_FORWARD], |s| {
            unsafe { call(SKIP_RADIO_FORWARD, &[]) };
            note(s, "Radio suivante");
        }),
        soon("Masquer l'interface du jeu").hint("Pas de native connue pour le HUD dans cette version"),
    ]
}

fn settings_items() -> Vec<Item> {
    let names: Vec<String> = std::iter::once("Auto (Noël en décembre)".to_string()).chain(api::THEMES.iter().map(|t| t.to_string())).collect();
    let at = match api::THEME.load(Ordering::Relaxed) {
        api::THEME_AUTO => 0,
        t => usize::from(t) + 1,
    };
    // Not the folder itself: it holds the user's name, and the menu is seen in pictures.
    let path = if api::settings_file().is_none() {
        "aucun dossier".to_string()
    } else if std::env::var_os("FATALITY_HOME").is_some_and(|v| !v.is_empty()) {
        "modmenu.ini dans le dossier FATALITY_HOME".to_string()
    } else if std::env::var_os("VICTORY_HOME").is_some_and(|v| !v.is_empty()) {
        "modmenu.ini dans le dossier VICTORY_HOME".to_string()
    } else {
        "%LOCALAPPDATA%\\Fatality\\modmenu.ini".to_string()
    };
    vec![
        local_choice("Thème", at, names, |i| {
            let (value, name) = if i == 0 { (api::THEME_AUTO, "auto".to_string()) } else { ((i - 1) as u8, api::THEMES[i - 1].to_string()) };
            api::THEME.store(value, Ordering::Relaxed);
            api::save_setting("theme", Some(name.clone()));
            format!("Thème : {}", if i == 0 { "auto" } else { &name })
        })
        .hint("← → pour changer ; gardé entre les parties"),
        local_switch("Neige (thème Noël)", &api::SNOW, |on| {
            api::save_setting("snow", Some(if on { "1" } else { "0" }.into()));
            if on { "Il neige".into() } else { "Plus de neige".into() }
        }),
        link("Touches rapides", Page::Hotkeys).hint("Pavé numérique 1 à 9 : sur une ligne, menu ouvert, pour l'y attacher").badge(Badge::New),
        link("Mes favoris", Page::Favourites),
        Item { row: victory_gpu::modmenu_api::Row::new("Fichier des réglages", "").hint(path), act: None, step: None },
    ]
}

fn misc_items() -> Vec<Item> {
    vec![
        soon("Argent : +10 000 $").hint("Demande l'inventaire du jeu : pas encore dans cette version"),
        soon("Finir la mission en cours"),
        soon("Finir l'histoire"),
        soon("Sauvegarder maintenant"),
        soon("Changer de personnage"),
        soon("Couleurs et pièces du véhicule"),
    ]
}

/// The entities a "nearby" native lists for the player's ped: it writes the pointer of an
/// array object (count +8, element size +0x10, 16-byte entity references from +0x28), a layout
/// of build 1.0.2.1 (read behind the guard, and only in that build).
///
/// # Safety
/// On a script thread between natives.
unsafe fn nearby(hash: u64, extra: &[u64]) -> Vec<[u64; 2]> {
    let p = unsafe { ped() };
    let mut out = [0u64; 2];
    let mut cells = vec![p[0], p[1], out.as_mut_ptr() as u64];
    cells.extend_from_slice(extra);
    // SAFETY: as the caller promises; the native writes the array object's pointer.
    if unsafe { call(hash, &cells) }.is_none() {
        return Vec::new();
    }
    let arr = out[0] as usize;
    if !crate::script_hook::readable(arr) || !crate::script_hook::known_build() {
        return Vec::new();
    }
    // SAFETY: the array object the native just made, read behind the guard.
    let (count, size) = unsafe { (crate::script_hook::peek_u32(arr + 8), crate::script_hook::peek_u32(arr + 0x10)) };
    let (Some(count), Some(16)) = (count, size) else { return Vec::new() };
    let count = count as usize;
    if count > 64 {
        return Vec::new();
    }
    let mut bytes = vec![0u8; count * 16];
    // SAFETY: as above.
    if !unsafe { crate::script_hook::read_guarded(arr + 0x28, &mut bytes) } {
        return Vec::new();
    }
    bytes
        .chunks_exact(16)
        .map(|c| [u64::from_le_bytes(c[..8].try_into().unwrap_or_default()), u64::from_le_bytes(c[8..].try_into().unwrap_or_default())])
        .filter(|e| !is_none(*e) && *e != p)
        .collect()
}

/// The closest of `list` to the player within `radius` m.
///
/// # Safety
/// On a script thread between natives.
unsafe fn closest(list: Vec<[u64; 2]>, radius: f32) -> Option<[u64; 2]> {
    // SAFETY: as the caller promises.
    unsafe {
        let (x, y, z) = position();
        list.into_iter()
            .map(|e| {
                let (ex, ey, ez) = coords(e);
                ((ex - x).powi(2) + (ey - y).powi(2) + (ez - z).powi(2), e)
            })
            .filter(|(d, _)| d.is_finite() && *d <= radius * radius)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, e)| e)
    }
}

/// The closest ped to the player within `radius` m, not the player (GET_PED_NEARBY_PEDS).
///
/// # Safety
/// On a script thread between natives.
unsafe fn nearest_ped(radius: f32) -> Option<[u64; 2]> {
    // SAFETY: as the caller promises; no ped type left out (-1).
    unsafe { closest(nearby(n::GET_PED_NEARBY_PEDS, &[u64::MAX]), radius) }
}

/// Peds around the player within `radius` m, not the other character nor mission peds.
///
/// # Safety
/// On a script thread between natives.
unsafe fn peds_around(radius: f32) -> Vec<[u64; 2]> {
    // SAFETY: as the caller promises.
    unsafe {
        let other = call(n::VI_GET_SECONDARY_PLAYER_PED, &[]).map(|r| [r[0], r[1]]).unwrap_or_default();
        let (px, py, pz) = position();
        nearby(n::GET_PED_NEARBY_PEDS, &[u64::MAX])
            .into_iter()
            .filter(|e| *e != other && !truth(n::IS_ENTITY_A_MISSION_ENTITY, &[e[0], e[1]]))
            .filter(|e| {
                let (ex, ey, ez) = coords(*e);
                let d = (ex - px).powi(2) + (ey - py).powi(2) + (ez - pz).powi(2);
                d.is_finite() && d <= radius * radius
            })
            .collect()
    }
}

/// Into the closest vehicle (driver's seat).
///
/// # Safety
/// On a script thread between natives.
unsafe fn into_nearest() -> Result<&'static str, &'static str> {
    // SAFETY: as the caller promises.
    unsafe {
        let Some(v) = closest(nearby(n::GET_PED_NEARBY_VEHICLES, &[]), 50.0) else { return Err("Aucun véhicule à 50 m") };
        let p = ped();
        call(n::SET_PED_INTO_VEHICLE, &[p[0], p[1], v[0], v[1], u64::MAX]);
        Ok("Dans le véhicule")
    }
}

/// A ped in the player's group (a bodyguard when `armed`): whether the game took it in.
///
/// # Safety
/// On a script thread between natives.
unsafe fn make_guard(p: [u64; 2], armed: bool) -> bool {
    use n::*;
    // SAFETY: as the caller promises.
    unsafe {
        let me = ped();
        let group = call(GET_PED_GROUP_INDEX, &[me[0], me[1]]).unwrap_or_default();
        let rel = call(GET_PED_RELATIONSHIP_GROUP_HASH, &[me[0], me[1]]).unwrap_or_default()[0] as u32;
        call(SET_PED_AS_GROUP_MEMBER, &[p[0], p[1], group[0], group[1]]);
        if rel != 0 {
            call(SET_PED_RELATIONSHIP_GROUP_HASH, &[p[0], p[1], u64::from(rel)]);
        }
        call(FREEZE_ENTITY_POSITION, &[p[0], p[1], 0]);
        if armed {
            call(GIVE_WEAPON_COLLECTION_TO_PED, &[p[0], p[1], u64::from(data::joaat("LOADOUT_CHEAT_BASIC_WEAPONS")), u64::from(data::joaat("loadout"))]);
            call(SET_PED_COMBAT_ABILITY, &[p[0], p[1], 2]);
            call(SET_ENTITY_INVINCIBLE, &[p[0], p[1], 1]);
            call(SET_PED_KEEP_TASK, &[p[0], p[1], 1]);
        }
        truth(IS_PED_GROUP_MEMBER, &[p[0], p[1], group[0], group[1], 0])
    }
}

/// Indestructible (or back to normal).
///
/// # Safety
/// On a script thread between natives.
unsafe fn vehicle_god(v: [u64; 2], on: bool) {
    // SAFETY: as the caller promises.
    unsafe {
        call(n::SET_ENTITY_INVINCIBLE, &[v[0], v[1], u64::from(on)]);
        call(n::SET_VEHICLE_STRONG, &[v[0], v[1], u64::from(on)]);
        call(n::SET_VEHICLE_TYRES_CAN_BURST, &[v[0], v[1], u64::from(!on)]);
        call(n::SET_VEHICLE_CAN_BE_VISIBLY_DAMAGED, &[v[0], v[1], u64::from(!on)]);
    }
}

/// Everyone (and the police) ignores the player, or not.
///
/// # Safety
/// On a script thread between natives.
unsafe fn ignored(on: bool) {
    // SAFETY: as the caller promises.
    unsafe {
        let p = ped();
        call(n::SET_EVERYONE_IGNORE_PLAYER, &[p[0], p[1], u64::from(on)]);
        if !NEVER_WANTED.load(Ordering::Relaxed) {
            call(n::SET_POLICE_IGNORE_PLAYER, &[p[0], p[1], u64::from(on)]);
        }
    }
}

/// Stamina back to its maximum.
///
/// # Safety
/// On a script thread between natives.
unsafe fn stamina() {
    // SAFETY: as the caller promises.
    unsafe {
        let p = ped();
        let max = call(n::GET_PED_MAX_STAMINA, &[p[0], p[1]]).map(|r| f32::from_bits(r[0] as u32)).filter(|m| m.is_finite() && *m > 0.0).unwrap_or(100.0);
        call(n::RESTORE_PED_STAMINA, &[p[0], p[1], f(max)]);
    }
}

/// Makes vehicle `key` 6 m in front of the camera with the title's own asynchronous maker
/// (VI_CREATE_VEHICLE_ASYNC). Its task type token only resolves in some scripts' type spaces,
/// so the job waits for a script of such a space (`script_hook::VEHICLE_SPACE_ANY`).
fn spawn(state: &St, label: String, key: u64) {
    if super::hooked().is_none() {
        return;
    }
    if !queue_creation(state) {
        return;
    }
    tell(state, format!("{label} : en route…"), Tone::Info);
    let s = state.clone();
    crate::script_hook::run_in_space(crate::script_hook::VEHICLE_SPACE_ANY, move || {
        QUEUED.fetch_sub(1, Ordering::Relaxed);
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
                Some(r) => {
                    // The task is kept from the collector (see `script_hook::pin_object`).
                    crate::script_hook::pin_object(r[0]);
                    if SPAWN_INTO.load(Ordering::Relaxed) {
                        PENDING.lock().unwrap_or_else(|e| e.into_inner()).vehicle = Some((key, now_ms_pub()));
                        super::TICK_ON.store(true, Ordering::Relaxed);
                    }
                    note(&s, format!("Véhicule apparu : {label}"));
                }
                None => tell(&s, format!("{label} : refusé par le jeu"), Tone::Err),
            }
        }
    });
}

/// Makes a ped 3 m in front of the player with VI_CREATE_PED_ASYNC (the cells as the title's
/// own calls pass them): of model `key`, else of the player's own model.
fn spawn_ped(state: &St, label: String, key: Option<u64>) {
    if super::hooked().is_none() {
        return;
    }
    if !queue_creation(state) {
        return;
    }
    let s = state.clone();
    crate::script_hook::run_in_space(crate::script_hook::PED_SPACE_ANY, move || {
        QUEUED.fetch_sub(1, Ordering::Relaxed);
        // SAFETY: on a script thread between natives, in a script whose type space has the ped
        // task type.
        unsafe {
            let me = ped();
            let key = key.unwrap_or_else(|| call(n::GET_ENTITY_MODEL, &[me[0], me[1]]).unwrap_or_default()[0]);
            if key == 0 {
                warn(&s, format!("{label} : modèle inconnu"));
                return;
            }
            let (x, y, z) = ahead(3.0);
            let h = heading() + std::f32::consts::PI;
            let token = crate::script_hook::ped_token();
            let cells = [key, pack(x, y), pack(z, 0.0), f(h), 0, 0, 0, 0, 0, 0, 0, 0, 0, u64::from(token)];
            match call(crate::script_hook::ASYNC_PED, &cells) {
                Some(r) => {
                    crate::script_hook::pin_object(r[0]);
                    note(&s, format!("{label} : apparu"));
                }
                None => tell(&s, format!("{label} : refusé par le jeu"), Tone::Err),
            }
        }
    });
}

const IS_MODEL_A_VEHICLE: u64 = 0xd21824f5cab09d98;
const IS_THIS_MODEL_A_TRAIN: u64 = 0x3e120e8b03f73707;
const IS_THIS_MODEL_A_BOAT: u64 = 0xa48bc4ea86630383;

/// The title's vehicle models: the distinct 64-bit keys of its vehicle table (title RVA
/// 0xA922F18; entries at offsets from the heap base at RVA 0xAB83EC0, key at +0x28), trains left
/// out, boats marked. On a script thread (the model natives).
fn read_models() -> Vec<(u64, bool)> {
    use crate::script_hook::{peek_u32, peek_u64, read_guarded};
    let Some(nat) = super::hooked() else { return Vec::new() };
    if !crate::script_hook::known_build() {
        return Vec::new();
    }
    let mut keys = std::collections::BTreeSet::new();
    // SAFETY: the title's globals and vehicle table, read as the title reads them, behind the
    // guard (a place not mapped ends the reading, not the game).
    unsafe {
        let Some(t) = peek_u64(nat.base + 0xA922F18).map(|t| t as usize).filter(|&t| t != 0) else { return Vec::new() };
        let (Some(count), Some(offs), Some(heap)) = (peek_u32(t + 0x14), peek_u64(t + 0x18), peek_u64(nat.base + 0xAB83EC0)) else { return Vec::new() };
        let mut offsets = vec![0u8; (count as usize).min(20000) * 4];
        if !read_guarded(offs as usize, &mut offsets) {
            return Vec::new();
        }
        for off in offsets.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]) as usize) {
            if off != 0
                && let Some(key) = peek_u64(heap as usize + off + 0x28)
            {
                keys.insert(key);
            }
        }
        keys.into_iter()
            .filter(|&k| call(IS_MODEL_A_VEHICLE, &[k]).is_some_and(|r| r[0] & 0xff != 0))
            .filter(|&k| !call(IS_THIS_MODEL_A_TRAIN, &[k]).is_some_and(|r| r[0] & 0xff != 0))
            .map(|k| (k, call(IS_THIS_MODEL_A_BOAT, &[k]).is_some_and(|r| r[0] & 0xff != 0)))
            .collect()
    }
}

/// The six vitals (health, armour and the other pools) to their maximum.
///
/// # Safety
/// On a script thread between natives.
unsafe fn vitals() {
    // SAFETY: as the caller promises.
    unsafe {
        let p = ped();
        for k in 0..6u64 {
            if let Some(r) = call(n::VI_GET_PED_VITAL_MAX, &[p[0], p[1], k]) {
                let m = f32::from_bits(r[0] as u32);
                if m.is_finite() && m > 0.0 {
                    call(n::VI_SET_PED_VITAL, &[p[0], p[1], u64::from(m.to_bits()), k]);
                }
            }
        }
    }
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
        vitals();
        let after = call(n::GET_ENTITY_HEALTH, &[p[0], p[1]]).unwrap_or_default()[0] as i32;
        (before, after)
    }
}

/// A script camera where the gameplay one is, rendered; the player held in place.
///
/// # Safety
/// On a script thread between natives.
unsafe fn freecam_on() -> &'static str {
    // SAFETY: as the caller promises.
    unsafe {
        let at = unpack3(call(n::GET_GAMEPLAY_CAM_COORD, &[]).unwrap_or_default());
        // joaat("DEFAULT_SCRIPTED_CAMERA").
        let cam = call(n::CREATE_CAMERA, &[0x0192_86a9, 1]).map_or(u64::MAX, |r| r[0] & 0xffff_ffff);
        if cam == 0 || cam == 0xffff_ffff || cam == u64::MAX {
            FREECAM.store(false, Ordering::Relaxed);
            update_tick();
            return "Le jeu refuse la caméra";
        }
        CAM.store(cam + 1, Ordering::Relaxed);
        *CAM_AT.lock().unwrap_or_else(|e| e.into_inner()) = at;
        cam_place(cam, at);
        call(n::SET_CAM_FOV, &[cam, f(data::FOVS[FOV.load(Ordering::Relaxed)])]);
        call(n::SET_CAM_ACTIVE, &[cam, 1]);
        call(n::RENDER_SCRIPT_CAMS, &[1, 0, 0, 1, 0, 0]);
        let p = ped();
        call(n::FREEZE_ENTITY_POSITION, &[p[0], p[1], 1]);
        let rendering = truth(n::IS_CAM_RENDERING, &[cam]);
        tracing::info!(cam, rendering, "trainer: free camera");
        if rendering { "Caméra libre" } else { "Caméra libre (créée, pas encore rendue)" }
    }
}

/// Back to the gameplay camera.
///
/// # Safety
/// On a script thread between natives.
unsafe fn freecam_off() -> &'static str {
    // SAFETY: as the caller promises.
    unsafe {
        let cam = CAM.swap(0, Ordering::Relaxed);
        call(n::RENDER_SCRIPT_CAMS, &[0, 0, 0, 1, 0, 0]);
        if cam != 0 {
            call(n::DESTROY_CAM, &[cam - 1, 0]);
        }
        let p = ped();
        call(n::FREEZE_ENTITY_POSITION, &[p[0], p[1], u64::from(NOCLIP.load(Ordering::Relaxed))]);
        "Caméra du jeu"
    }
}

/// The free camera at `at`, looking where the gameplay camera looks.
///
/// # Safety
/// On a script thread between natives.
unsafe fn cam_place(cam: u64, at: (f32, f32, f32)) {
    // SAFETY: as the caller promises.
    unsafe {
        call(n::SET_CAM_COORD, &[cam, pack(at.0, at.1), pack(at.2, 0.0), 0]);
        if let Some(r) = call(n::GET_GAMEPLAY_CAM_ROT, &[2]) {
            let (rx, ry, rz) = unpack3(r);
            call(n::SET_CAM_ROT, &[cam, pack(rx, ry), pack(rz, 0.0), 2, 0]);
        }
    }
}

/// The slow tick is wanted.
pub(super) fn slow_on() -> bool {
    [&GOD, &NOCLIP, &NEVER_WANTED, &IGNORED, &INVISIBLE, &NO_RAGDOLL, &STAMINA, &VEH_GOD, &VEH_AUTOFIX, &NO_COPS, &NO_TRAINS, &AMMO, &NO_GRAVITY, &api::INFO_ON]
        .iter()
        .any(|f| f.load(Ordering::Relaxed))
        || POWER.load(Ordering::Relaxed) != 0
        || {
            let p = PENDING.lock().unwrap_or_else(|e| e.into_inner());
            p.vehicle.is_some() || !p.guards.is_empty()
        }
}

/// The frame tick is wanted.
pub(super) fn frame_on() -> bool {
    [&SUPER_JUMP, &EXPLOSIVE, &ONE_SHOT, &FLEE, &FREECAM, &STEADY_CAM].iter().any(|f| f.load(Ordering::Relaxed))
        || RUN.load(Ordering::Relaxed) != 0
        || TRAFFIC.load(Ordering::Relaxed) != data::DENSITIES.len() - 1
        || PEDS.load(Ordering::Relaxed) != data::DENSITIES.len() - 1
}

static LAST_SLOW: AtomicU64 = AtomicU64::new(0);
static LAST_FIX: AtomicU64 = AtomicU64::new(0);
static LAST_INFO: AtomicU64 = AtomicU64::new(0);

/// About every 50 ms while a toggle needs it: god mode, never wanted, noclip and the rest, what
/// was asked for (a vehicle to sit in, bodyguards), the info widget's line. `state` is the menu's.
pub(super) fn tick(state: &St) {
    let now = now_ms_pub();
    // Every 500 ms: what the game's scripts set back now and then.
    let slow = now.saturating_sub(LAST_SLOW.load(Ordering::Relaxed)) >= 500;
    if slow {
        LAST_SLOW.store(now, Ordering::Relaxed);
    }
    // SAFETY: the tick runs on a script thread between natives.
    unsafe {
        let p = ped();
        if GOD.load(Ordering::Relaxed) {
            call(n::SET_ENTITY_INVINCIBLE, &[p[0], p[1], 1]);
            heal();
            if slow {
                call(n::SET_ENTITY_CAN_BE_DAMAGED, &[p[0], p[1], 0]);
                call(n::SET_ENTITY_PROOFS, &[p[0], p[1], 0xff, 1]);
            }
        }
        if NEVER_WANTED.load(Ordering::Relaxed) {
            call(n::CLEAR_PLAYER_WANTED_LEVEL, &[p[0], p[1]]);
            if slow {
                call(n::SET_MAX_WANTED_LEVEL, &[0]);
                call(n::SET_DISABLE_PLAYER_WANTED_LEVEL, &[p[0], p[1], 1]);
            }
        }
        if slow {
            if IGNORED.load(Ordering::Relaxed) {
                ignored(true);
            }
            if INVISIBLE.load(Ordering::Relaxed) {
                call(n::SET_ENTITY_VISIBLE, &[p[0], p[1], 0]);
            }
            if NO_RAGDOLL.load(Ordering::Relaxed) {
                call(n::SET_PED_CAN_RAGDOLL, &[p[0], p[1], 0]);
            }
            if STAMINA.load(Ordering::Relaxed) {
                stamina();
            }
            if AMMO.load(Ordering::Relaxed) {
                call(n::SET_PED_INFINITE_AMMO_CLIP, &[p[0], p[1], 1]);
            }
            if NO_GRAVITY.load(Ordering::Relaxed) {
                call(n::SET_PED_GRAVITY, &[p[0], p[1], 0]);
            }
            if NO_COPS.load(Ordering::Relaxed) {
                call(n::SET_CREATE_RANDOM_COPS, &[0]);
            }
            if NO_TRAINS.load(Ordering::Relaxed) {
                call(n::SET_RANDOM_TRAINS, &[0]);
                call(n::SET_RANDOM_BOATS, &[0]);
            }
            if let Some(v) = vehicle() {
                if VEH_GOD.load(Ordering::Relaxed) {
                    vehicle_god(v, true);
                }
                let power = POWER.load(Ordering::Relaxed);
                if power != 0 {
                    let mine = *POWER_VEHICLE.lock().unwrap_or_else(|e| e.into_inner());
                    if mine == Some(v) {
                        call(n::SET_VEHICLE_CHEAT_POWER_INCREASE, &[v[0], v[1], f(data::POWERS[power])]);
                    } else {
                        // Another vehicle: the multiplier was that one's only.
                        if let Some(old) = mine {
                            call(n::SET_VEHICLE_CHEAT_POWER_INCREASE, &[old[0], old[1], f(1.0)]);
                        }
                        *POWER_VEHICLE.lock().unwrap_or_else(|e| e.into_inner()) = None;
                        POWER.store(0, Ordering::Relaxed);
                        update_tick();
                        tell(state, "Puissance remise à ×1 (autre véhicule)", Tone::Info);
                    }
                }
                if VEH_AUTOFIX.load(Ordering::Relaxed) && now.saturating_sub(LAST_FIX.load(Ordering::Relaxed)) >= 2000 {
                    LAST_FIX.store(now, Ordering::Relaxed);
                    call(n::SET_VEHICLE_FIXED, &[v[0], v[1]]);
                }
            }
        }
        if api::INFO_ON.load(Ordering::Relaxed) && now.saturating_sub(LAST_INFO.load(Ordering::Relaxed)) >= 250 {
            LAST_INFO.store(now, Ordering::Relaxed);
            info();
        }
        pending(state, now);
    }
    if NOCLIP.load(Ordering::Relaxed) && !api::MOD_MENU_OPEN.load(Ordering::Relaxed) {
        noclip();
    }
}

/// The info widget's line: position, speed, the game's time.
///
/// # Safety
/// On a script thread between natives.
unsafe fn info() {
    // SAFETY: as the caller promises.
    unsafe {
        let who = vehicle().unwrap_or_else(|| ped());
        let (x, y, z) = coords(who);
        let speed = f32::from_bits(call(n::GET_ENTITY_SPEED, &[who[0], who[1]]).unwrap_or_default()[0] as u32);
        let speed = if speed.is_finite() { speed * 3.6 } else { 0.0 };
        read_clock();
        *api::INFO.lock().unwrap_or_else(|e| e.into_inner()) = format!("X {x:.0}  Y {y:.0}  Z {z:.0}  ·  {speed:.0} km/h  ·  {}", clock_text());
    }
}

/// What was asked for: the vehicle made to sit in, the peds made to turn into bodyguards.
///
/// # Safety
/// On a script thread between natives.
unsafe fn pending(state: &St, now: u64) {
    let (veh, guards) = {
        let p = PENDING.lock().unwrap_or_else(|e| e.into_inner());
        if p.vehicle.is_none() && p.guards.is_empty() {
            return;
        }
        (p.vehicle, p.guards.clone())
    };
    // SAFETY: as the caller promises.
    unsafe {
        if let Some((key, since)) = veh {
            let p = ped();
            let found = closest(
                nearby(n::GET_PED_NEARBY_VEHICLES, &[]).into_iter().filter(|v| call(n::GET_ENTITY_MODEL, &[v[0], v[1]]).is_some_and(|r| r[0] == key)).collect(),
                25.0,
            );
            if let Some(v) = found {
                call(n::SET_PED_INTO_VEHICLE, &[p[0], p[1], v[0], v[1], u64::MAX]);
                PENDING.lock().unwrap_or_else(|e| e.into_inner()).vehicle = None;
                tell(state, "Au volant", Tone::Info);
            } else if now.saturating_sub(since) > 8000 {
                PENDING.lock().unwrap_or_else(|e| e.into_inner()).vehicle = None;
            }
        }
        if !guards.is_empty() {
            let mut keep = Vec::new();
            let mut made = GUARDS.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let around = nearby(n::GET_PED_NEARBY_PEDS, &[u64::MAX]);
            for (key, at, since) in guards {
                let found = around.iter().copied().find(|e| {
                    !made.contains(e) && call(n::GET_ENTITY_MODEL, &[e[0], e[1]]).is_some_and(|r| r[0] == key) && {
                        let (ex, ey, ez) = coords(*e);
                        (ex - at.0).powi(2) + (ey - at.1).powi(2) + (ez - at.2).powi(2) < 36.0
                    }
                });
                match found {
                    Some(g) => {
                        let member = make_guard(g, true);
                        made.push(g);
                        tracing::info!(member, "trainer: bodyguard made");
                        if member {
                            note(state, "Garde du corps prêt (dans votre groupe)");
                        } else {
                            warn(state, "Garde du corps armé (groupe refusé)");
                        }
                    }
                    None if now.saturating_sub(since) < 8000 => keep.push((key, at, since)),
                    None => warn(state, "Garde du corps pas trouvé"),
                }
            }
            *GUARDS.lock().unwrap_or_else(|e| e.into_inner()) = made;
            PENDING.lock().unwrap_or_else(|e| e.into_inner()).guards = keep;
        }
    }
    update_tick();
}

fn keys_down() -> (f32, f32, f32, bool) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut process = 0;
    // SAFETY: plain queries; room for the answer.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut process) };
    // Keys typed in another window (or in a menu of ours) do not move the player.
    let ours = process == std::process::id() && !api::MOD_MENU_OPEN.load(Ordering::Relaxed) && !victory_gpu::SETTINGS_MENU_OPEN.load(Ordering::Relaxed);
    // SAFETY: plain queries.
    let down = |vk: u8| ours && unsafe { GetAsyncKeyState(i32::from(vk)) } < 0;
    let fwd = f32::from(i8::from(down(b'W') || down(b'Z'))) - f32::from(i8::from(down(b'S')));
    let side = f32::from(i8::from(down(b'D'))) - f32::from(i8::from(down(b'A') || down(b'Q')));
    let up = f32::from(i8::from(down(0x20))) - f32::from(i8::from(down(0x11)));
    (fwd, side, up, down(0x10))
}

fn noclip() {
    let (fwd, side, up, fast) = keys_down();
    if fwd == 0.0 && side == 0.0 && up == 0.0 {
        return;
    }
    let speed = if fast { 4.0 } else { 1.0 };
    // SAFETY: the tick runs on a script thread between natives.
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

static WAS_JUMPING: AtomicBool = AtomicBool::new(false);
static LAST_SHOT: AtomicU64 = AtomicU64::new(0);

/// About every 15 ms while wanted: what the game resets each frame, the free camera.
pub(super) fn frame_tick() {
    // SAFETY: the frame tick runs on a script thread between natives.
    unsafe {
        let p = ped();
        let rate = RUN.load(Ordering::Relaxed);
        if rate != 0 {
            call(n::SET_PED_MOVE_RATE_OVERRIDE, &[p[0], p[1], f(data::RUN_RATES[rate])]);
        }
        if SUPER_JUMP.load(Ordering::Relaxed) {
            // When a jump starts: a push forward and up (0x000NULL/vicehook's numbers).
            let jumping = truth(n::IS_PED_JUMPING, &[p[0], p[1]]);
            if jumping && !WAS_JUMPING.load(Ordering::Relaxed) {
                let h = f32::from_bits(call(n::GET_ENTITY_HEADING, &[p[0], p[1]]).unwrap_or_default()[0] as u32);
                call(n::SET_ENTITY_VELOCITY, &[p[0], p[1], pack(-8.0 * h.sin(), 8.0 * h.cos()), pack(16.0, 0.0)]);
            }
            WAS_JUMPING.store(jumping, Ordering::Relaxed);
        }
        if (EXPLOSIVE.load(Ordering::Relaxed) || ONE_SHOT.load(Ordering::Relaxed)) && truth(n::IS_PED_SHOOTING, &[p[0], p[1]]) {
            let now = now_ms_pub();
            if now.saturating_sub(LAST_SHOT.load(Ordering::Relaxed)) >= 120 {
                LAST_SHOT.store(now, Ordering::Relaxed);
                let me = call(n::GET_PLAYER_INDEX, &[]).unwrap_or_default()[0];
                let mut target = [0u64; 2];
                if truth(n::GET_ENTITY_PLAYER_IS_FREE_AIMING_AT, &[me, target.as_mut_ptr() as u64]) && !is_none(target) {
                    if ONE_SHOT.load(Ordering::Relaxed) && truth(n::IS_ENTITY_A_PED, &[target[0], target[1]]) {
                        call(n::SET_ENTITY_HEALTH, &[target[0], target[1], 0, p[0], p[1], 0, 0]);
                    }
                    if EXPLOSIVE.load(Ordering::Relaxed) {
                        let (x, y, z) = coords(target);
                        call(n::ADD_EXPLOSION, &[pack(x, y), pack(z, 0.0), 2, f(1.0), 1, 0, f(0.5)]);
                    }
                }
            }
        }
        if FLEE.load(Ordering::Relaxed) {
            call(n::SET_ALL_RANDOM_PEDS_FLEE_THIS_FRAME, &[p[0], p[1]]);
        }
        let traffic = data::DENSITIES[TRAFFIC.load(Ordering::Relaxed)].1;
        if traffic >= 0.0 {
            for h in [n::SET_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME, n::SET_RANDOM_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME, n::SET_PARKED_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME] {
                call(h, &[f(traffic)]);
            }
        }
        let peds = data::DENSITIES[PEDS.load(Ordering::Relaxed)].1;
        if peds >= 0.0 {
            call(n::SET_PED_DENSITY_MULTIPLIER_THIS_FRAME, &[f(peds)]);
            call(n::SET_SCENARIO_PED_DENSITY_MULTIPLIER_THIS_FRAME, &[f(peds)]);
        }
        if STEADY_CAM.load(Ordering::Relaxed) {
            call(n::STOP_GAMEPLAY_CAM_SHAKING, &[1]);
        }
        let cam = CAM.load(Ordering::Relaxed);
        if FREECAM.load(Ordering::Relaxed) && cam != 0 {
            let (fwd, side, up, fast) = keys_down();
            // The camera's direction (pitch x, yaw z, radians).
            let (rx, _, rz) = call(n::GET_GAMEPLAY_CAM_ROT, &[2]).map(unpack3).unwrap_or_default();
            let (rx, rz) = if rx.is_finite() && rz.is_finite() && rx.abs() < 7.0 && rz.abs() < 7.0 { (rx, rz) } else { (0.0, heading()) };
            let (fx, fy, fz) = (-rz.sin() * rx.cos(), rz.cos() * rx.cos(), rx.sin());
            let (sx, sy) = (rz.cos(), rz.sin());
            let s = if fast { 2.0 } else { 0.5 };
            let at = {
                let mut at = CAM_AT.lock().unwrap_or_else(|e| e.into_inner());
                at.0 += s * (fwd * fx + side * sx);
                at.1 += s * (fwd * fy + side * sy);
                at.2 += s * (fwd * fz + up);
                *at
            };
            cam_place(cam - 1, at);
        }
    }
}
