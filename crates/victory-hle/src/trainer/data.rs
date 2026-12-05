//! The trainer's lists: weather types, weapon collections, places, choices, story characters,
//! vehicle families. (From Fatality-Neo's `data.rs`; labels written for the menu v2.)

/// Weather types, by the joaat hash of their name (computed here). The names and the fact that
/// SET_WEATHER_TYPE takes them come from 0x000NULL/vicehook (MIT, "tried in game 2026-11-30")
/// and modpapi/scripthook-vi's trainer (overcast, thunderstorm; read back in game 2026-11-26).
pub const WEATHERS: [(&str, &str); 13] = [
    ("Ensoleillé", "sunny"),
    ("Dégagé", "am_clear"),
    ("Anticyclone", "highpressure"),
    ("Mitigé", "am_mixed"),
    ("Couvert", "overcast"),
    ("Brouillard", "fog"),
    ("Brouillard épais", "am_fog"),
    ("Forte pluie", "am_heavyrain"),
    ("Orage", "thunderstorm"),
    ("Orage violent", "am_thunder_storm"),
    ("Éclairs", "am_thunder_lightning_au"),
    ("Tempête tropicale", "am_tropical_storm"),
    ("Ouragan", "hurricane"),
];

/// Weapon collections for GIVE_WEAPON_COLLECTION_TO_PED (they replace the weapons carried):
/// the game's own cheat loadouts and a few of its mission loadouts. Names: modpapi/scripthook-vi
/// `names/loadouts.tsv` (CC BY 4.0); the cheat ones were given in game by vicehook and modpapi.
pub const LOADOUTS: [(&str, &str); 8] = [
    ("Kit de triche : armes de base", "LOADOUT_CHEAT_BASIC_WEAPONS"),
    ("Kit de triche : pistolero", "LOADOUT_CHEAT_GUNSLINGER_WEAPONS"),
    ("Kit de triche : armes lourdes", "LOADOUT_CHEAT_HEAVY_WEAPONS"),
    ("Kit de triche : discrétion", "LOADOUT_CHEAT_STEALTH_WEAPONS"),
    ("Kit par défaut", "LOADOUT_DEFAULT"),
    ("Kit SWAT : fusil", "LO_BAN_FINAL_SWAT_RIFLE"),
    ("Kit SWAT : fusil à pompe", "LO_BAN_FINAL_SWAT_SHOTGUN"),
    ("Armurerie du shérif", "LO_BIL_PRECI_DEPUTY_ARMOURY"),
];

/// Places: label, x, y, z (ground looked for when 0). Jason's house and its surroundings from
/// RomanFama592/victory-probe-mod `examples/spots.cfg` (GPL-3.0-or-later) and
/// edupode/Xbox-game-trainer (GPL-3.0-or-later; "Xbox Game Trainer by edupode —
/// https://github.com/edupode/Xbox-game-trainer"), the parking lot from our free roam mode.
pub const PLACES: [(&str, f32, f32, f32); 11] = [
    ("Maison de Jason", -2354.25, -5519.25, 5.98),
    ("Maison de Jason (dedans)", -2352.36, -5529.27, 7.00),
    ("Porche de la maison", -2341.98, -5526.71, 2.99),
    ("Boîte aux lettres", -2325.37, -5550.42, 2.94),
    ("Coffre-fort de la maison", -2352.34, -5533.29, 7.00),
    ("Sortie de la maison", -2294.03, -5563.36, 2.91),
    ("Avenue", -2111.14, -5636.82, 5.92),
    ("Station-service", -2014.90, -5327.68, 6.18),
    ("Cache de marchandise", -1841.14, -2886.64, 4.97),
    ("Base militaire", -6460.77, -6529.10, 3.51),
    ("Parking du Blast Zone Snack", -1271.0, 313.2, 1.3),
];

/// Choices: what Left / Right steps through.
pub const RUN_RATES: [f32; 5] = [1.0, 1.25, 1.5, 2.0, 3.0];
pub const POWERS: [f32; 6] = [1.0, 2.0, 5.0, 10.0, 25.0, 50.0];
/// Traffic and passers-by: multiplier, or the game's own (last).
pub const DENSITIES: [(&str, f32); 5] = [("Aucun", 0.0), ("Peu", 0.25), ("Moitié", 0.5), ("Double", 2.0), ("Normal", -1.0)];
pub const GRAVITIES: [&str; 4] = ["Normale", "Lune", "Très faible", "Aucune"];
pub const SPEEDS: [f32; 4] = [1.0, 0.75, 0.5, 0.25];
/// How many bodyguards a line makes.
pub const GUARD_COUNTS: [usize; 4] = [1, 2, 3, 5];
/// The free camera's field of view, degrees.
pub const FOVS: [f32; 8] = [30.0, 40.0, 50.0, 60.0, 70.0, 80.0, 90.0, 110.0];

/// Story characters' model keys (64 bits, from viper-community/viper and tsuremen2/MandyMenu).
pub const CHARACTERS: [(&str, u64); 3] = [("Jason", 0xfbf1_dae4_1545_b75d), ("Lucia", 0x6b13_b6b4_3f95_9856), ("Mandy", 0x9546_0bfd_b390_7738)];

/// The joaat hash RAGE names things by (lower case).
pub fn joaat(name: &str) -> u32 {
    let mut h: u32 = 0;
    for b in name.bytes().map(|b| b.to_ascii_lowercase()) {
        h = h.wrapping_add(u32::from(b));
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

/// The spawner's families of vehicles.
pub const FAMILIES: [&str; 7] = ["Voitures", "Motos et vélos", "Utilitaires et camions", "Urgences et armée", "Bateaux", "Avions et hélicoptères", "Remorques"];

/// A model's family, guessed from its model name (the game gives no class we can read yet).
pub fn family(model: &str) -> usize {
    let m = model;
    let any = |list: &[&str]| list.iter().any(|w| m.starts_with(w));
    if m.contains("trailer") || m == "trailers" {
        6
    } else if any(&[
        "duster", "dodo", "lazer", "jet", "shamal", "cargobob", "supervolito", "maverick", "buzzard", "valkyrie", "polmav", "swift", "volatus", "seasparrow", "mammatus", "mallard", "nimbus",
        "sprayer", "velum", "cuban",
    ]) {
        5
    } else if any(&[
        "seacab", "airgator", "coastguard", "squalo", "seaenchantress", "seashark", "kayak", "azure", "sedna", "dinghy", "marquis", "pontoon", "lurepredator", "skivvy", "fr36", "bombora", "inflatable",
        "speeder", "swamp", "yakuruna", "dibnah", "shasa", "cretacean", "tug",
    ]) {
        4
    } else if any(&["riot", "ambulance", "firetruk", "apc", "rhino", "stockade", "yosemite1500", "patriot3", "police", "sheriff", "fbi", "barracks", "crusader"]) {
        3
    } else if any(&[
        "sanchez", "manchez", "pulsebike", "sfb1000", "blade500", "lectro", "bmx", "scorcher", "tribike", "enduro", "fcr", "cruiser", "double", "zombie", "nightblade", "esskey", "akane",
        "lombike", "dzy", "faggio", "bati", "hexer", "pcj", "vader", "ruffian", "sovereign", "eboost", "wheelchair", "mobilityscooter",
    ]) {
        1
    } else if any(&[
        "bus", "coach", "rentalbus", "airbus", "dump", "mule", "taco", "forklift", "tractor", "towtruck", "mb210", "digger", "bulldozer", "telehandler", "crane", "rubble", "hauler", "packer",
        "flatdeck", "tiptruck", "benson", "biff", "boxville", "burrito", "rumpo", "speedo", "airtug", "muckspreader", "furrow", "spreader", "metromule", "caddy", "golfcart", "journey",
        "crusher", "airmule", "wastelander", "pounder", "phantom",
    ]) {
        2
    } else {
        0
    }
}

/// Models never offered: trains (they need tracks), wrecks, and the name table's lines that are
/// not vehicles at all.
pub fn spawnable(model: &str) -> bool {
    let not = ["metrotrain", "traincar", "freight", "train", "tankercar"];
    !(model.contains('@')
        || model.contains("_dmg")
        || model.contains("_frag")
        || ["char_", "core_", "head_", "tshirt", "gameplay", "ambient"].iter().any(|p| model.starts_with(p))
        || not.iter().any(|p| model.starts_with(p)))
}

/// The name shown for a model: the table's, unless it is a stray line of text (some rows of the
/// name table hold dialogue or handles), else the model name in capitals.
pub fn shown_name(model: &str, name: &str) -> String {
    let odd = name.starts_with('@') || name.len() > 34 || name.contains('~') || name.chars().filter(|c| c.is_alphabetic()).count() < 2 || name.ends_with('.') || name.ends_with('!');
    if odd || name == model {
        let mut s = model.replace('_', " ");
        if let Some(c) = s.get_mut(0..1) {
            c.make_ascii_uppercase();
        }
        s
    } else {
        name.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_as_the_trainers_give_them() {
        assert_eq!(joaat("sunny"), 0x614a_1f91);
        assert_eq!(joaat("am_mixed"), 0xe606_165b);
        assert_eq!(joaat("hurricane"), 0x320d_0951);
        assert_eq!(joaat("loadout"), 0x0665_32dd);
        assert_eq!(joaat("LOADOUT_CHEAT_BASIC_WEAPONS"), 0xfcaf_bfaa);
        assert_eq!(joaat("LOADOUT_DEFAULT"), 0xafef_2a99);
        assert_eq!(joaat("LO_BIL_PRECI_DEPUTY_ARMOURY"), 0x7048_5b49);
        assert_eq!(joaat("DEFAULT_SCRIPTED_CAMERA"), 0x0192_86a9);
    }

    #[test]
    fn families_and_names() {
        assert_eq!(FAMILIES[family("sanchez")], "Motos et vélos");
        assert_eq!(FAMILIES[family("seashark")], "Bateaux");
        assert_eq!(FAMILIES[family("cargobob")], "Avions et hélicoptères");
        assert_eq!(FAMILIES[family("trailerboats3")], "Remorques");
        assert_eq!(FAMILIES[family("ambulance")], "Urgences et armée");
        assert_eq!(FAMILIES[family("towtruck")], "Utilitaires et camions");
        assert_eq!(FAMILIES[family("banshee")], "Voitures");
        assert!(!spawnable("metrotrain2") && !spawnable("bus2_dmg") && !spawnable("core_6139") && spawnable("banshee"));
        assert_eq!(shown_name("swamp", "@money_mane"), "Swamp");
        assert_eq!(shown_name("banshee", "Bravado Banshee"), "Bravado Banshee");
        assert_eq!(shown_name("shuttle", "Progen Emerus stashed on Waxman Island by some car thieves."), "Shuttle");
    }
}
