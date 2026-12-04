//! The natives the trainer calls, by their handler's hash in build 1.0.2.1. Argument cells as
//! the handler reads them: an entity and a vector take two cells each, a float one cell (its
//! bits), a boolean or an int one cell.
//!
//! Every hash here was checked against the NativeDB of github.com/modpapi/scripthook-vi
//! (`nativedb/db/1794606036/natives.json`, CC BY 4.0), whose keys are these same handler hashes
//! (6 828 of 6 829 entries match our own scan of the handlers, `scratchpad\trainers\
//! natives-joined.tsv`); the cell layouts are theirs. How a native is used (arguments, flags) comes
//! from the trainers listed in `trainer.rs`.

/// () -> ped
pub const PLAYER_PED_ID: u64 = 0x6471f11ff69d8a77;
/// () -> player index
pub const GET_PLAYER_INDEX: u64 = 0x26a8372bb81c7a4f;
/// (entity, alive) -> vector
pub const GET_ENTITY_COORDS: u64 = 0x6c660bb25792a0f9;
/// (entity, vector, x, y, z, clear area, float)
pub const SET_ENTITY_COORDS: u64 = 0xf9f5fd94f97bc258;
/// (entity, vector, x, y, z, float)
pub const SET_ENTITY_COORDS_NO_OFFSET: u64 = 0x53e25c7adc65ccae;
/// (entity) -> float radians
pub const GET_ENTITY_HEADING: u64 = 0x91d0aaf83dcf226a;
/// (entity, toggle)
pub const SET_ENTITY_INVINCIBLE: u64 = 0x3bd903475a3c78c9;
/// (entity, toggle)
pub const SET_ENTITY_CAN_BE_DAMAGED: u64 = 0x46f179e0f2f92add;
/// (entity, proof mask, toggle): GTA VI packs the proofs in one mask (0xff: all).
pub const SET_ENTITY_PROOFS: u64 = 0x9076f4470511f663;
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
/// (entity, visible)
pub const SET_ENTITY_VISIBLE: u64 = 0x37b27ed0e86b4b03;
/// (entity, vector m/s)
pub const SET_ENTITY_VELOCITY: u64 = 0x91692e90e3664484;
/// (entity) -> model key (64 bits)
pub const GET_ENTITY_MODEL: u64 = 0x6def2c9a2589560c;
/// (entity) -> bool
pub const IS_ENTITY_A_PED: u64 = 0xd225b15a307e896e;
/// (entity) -> float m/s
pub const GET_ENTITY_SPEED: u64 = 0x5acc207e04945aef;

/// (ped)
pub const CLEAR_PLAYER_WANTED_LEVEL: u64 = 0x6d738559b1b46693;
/// (ped) -> level
pub const GET_PLAYER_WANTED_LEVEL: u64 = 0xf6740262543acd06;
/// (max level)
pub const SET_MAX_WANTED_LEVEL: u64 = 0x11dc91e6d75b42d3;
/// (ped, level): raises only.
pub const VI_RAISE_PLAYER_WANTED_LEVEL: u64 = 0x88c97e5e37d82c5f;
/// (ped, toggle)
pub const SET_DISABLE_PLAYER_WANTED_LEVEL: u64 = 0xc6e004e4798b2ec7;
/// (ped, toggle)
pub const SET_POLICE_IGNORE_PLAYER: u64 = 0x3cdc5451252f7504;
/// (ped, toggle)
pub const SET_EVERYONE_IGNORE_PLAYER: u64 = 0x76da47adcb9cf589;
/// (player index, float)
pub const SET_PLAYER_HEALTH_RECHARGE_MULTIPLIER: u64 = 0x14308f2177663dbb;
/// (ped) -> bool
pub const IS_PED_JUMPING: u64 = 0xff5f4068312543a6;
/// (ped) -> bool
pub const IS_PED_SHOOTING: u64 = 0x32f80e5ecb9e97d7;
/// (player index, *entity ref) -> bool
pub const GET_ENTITY_PLAYER_IS_FREE_AIMING_AT: u64 = 0xf47cf152597e83ee;
/// (ped, toggle)
pub const SET_PED_CAN_RAGDOLL: u64 = 0xa95ab1d54ed7c88f;
/// (ped, float)
pub const RESTORE_PED_STAMINA: u64 = 0x76405de098a97f2f;
/// (ped) -> float
pub const GET_PED_MAX_STAMINA: u64 = 0x49ec11aa34bd501d;
/// (ped, float rate)
pub const SET_PED_MOVE_RATE_OVERRIDE: u64 = 0x5af5c62ef7a407f0;
/// (ped, float seconds)
pub const SET_PED_MAX_TIME_UNDERWATER: u64 = 0xd7261add945bd73a;
/// (ped, toggle, float strength)
pub const SET_PED_DRUNKNESS: u64 = 0xa4fb052cbf9330aa;
/// (ped, toggle)
pub const SET_PED_GRAVITY: u64 = 0x495269f5600bb849;
/// (ped)
pub const CLEAR_PED_BLOOD_DAMAGE: u64 = 0x5a5ba7e8701dd98a;
/// (ped, index 0..5) -> float: the ped's vitals (health, armour and the other pools)
pub const VI_GET_PED_VITAL_MAX: u64 = 0x9b2b5774602469a3;
/// (ped, float value, index)
pub const VI_SET_PED_VITAL: u64 = 0xc3357af4a6e5dec9;
/// () -> ped: the other story character
pub const VI_GET_SECONDARY_PLAYER_PED: u64 = 0xda47d31e9be29968;
/// (ped): the random peds flee the player this frame
pub const SET_ALL_RANDOM_PEDS_FLEE_THIS_FRAME: u64 = 0xd0e214f52a3e6759;

/// (ped, toggle)
pub const SET_PED_INFINITE_AMMO_CLIP: u64 = 0x494358be0455e1f9;
/// (ped) -> bool
pub const REFILL_AMMO_IN_CURRENT_PED_WEAPON: u64 = 0x543faa0bf5d54848;
/// (ped)
pub const REMOVE_ALL_PED_AMMO: u64 = 0x14344debe47c3f21;
/// (ped, collection hash, joaat("loadout")): the collection replaces the weapons carried.
pub const GIVE_WEAPON_COLLECTION_TO_PED: u64 = 0x338da2fb7665fb50;
/// (vector, type, damage scale, audible, invisible, camera shake)
pub const ADD_EXPLOSION: u64 = 0x6256dacf8290a709;

/// (ped, last) -> vehicle
pub const GET_VEHICLE_PED_IS_USING: u64 = 0xe5d157829f6b52fe;
/// (vehicle)
pub const SET_VEHICLE_FIXED: u64 = 0x562e51a9867eed7d;
/// (vehicle, float 0..15)
pub const SET_VEHICLE_DIRT_LEVEL: u64 = 0x116ea2f58a73cb9f;
/// (vehicle, toggle)
pub const SET_VEHICLE_STRONG: u64 = 0x36077fc254ceaaea;
/// (vehicle, toggle)
pub const SET_VEHICLE_TYRES_CAN_BURST: u64 = 0xcaef901a142f5b16;
/// (vehicle, toggle)
pub const SET_VEHICLE_CAN_BE_VISIBLY_DAMAGED: u64 = 0x17eeabe3b407ece5;
/// (vehicle, b, i, b) -> bool
pub const SET_VEHICLE_ON_GROUND_PROPERLY: u64 = 0xfe1f80ad8d9cccda;
/// (vehicle, float m/s, b)
pub const SET_VEHICLE_FORWARD_SPEED: u64 = 0x60ed09180606d50b;
/// (vehicle, float multiplier)
pub const SET_VEHICLE_CHEAT_POWER_INCREASE: u64 = 0xad41e5e73182066b;
/// (vehicle, door, loose, instantly)
pub const SET_VEHICLE_DOOR_OPEN: u64 = 0x5b98dbedaaf31c6d;
/// (vehicle, instantly)
pub const SET_VEHICLE_DOORS_SHUT: u64 = 0xa4ee0da55b00329b;
/// (vehicle, state: 1 open, 2 locked)
pub const SET_VEHICLE_DOORS_LOCKED: u64 = 0xf8a2aa2669087595;
/// (vehicle, state: 0 normal, 3 on)
pub const SET_VEHICLE_LIGHTS: u64 = 0x6ad351829d60f5f1;
/// (vehicle, tyre 0..7)
pub const SET_VEHICLE_TYRE_FIXED: u64 = 0xe96df8fd94b93678;
/// (vehicle, on, instantly, b)
pub const SET_VEHICLE_ENGINE_ON: u64 = 0x3465d18749b305eb;
/// (vehicle, audible, invisible, killer entity)
pub const EXPLODE_VEHICLE: u64 = 0x13a896288a231261;
/// (ped, *array out): the vehicles around the ped (array object, see `trainer::nearby`)
pub const GET_PED_NEARBY_VEHICLES: u64 = 0x05def27d30079634;
/// (ped, *array out, ped type left out)
pub const GET_PED_NEARBY_PEDS: u64 = 0x8173b594dc070a03;
/// (ped, vehicle, seat: -1 driver)
pub const SET_PED_INTO_VEHICLE: u64 = 0x61e3f9c208a4f29d;
/// (vehicle, float 0..1): the fuel or charge (unnamed in the NativeDB; used so by
/// oakboat/gta6master and yrndeen/ghst-trainer)
pub const VEHICLE_REFUEL: u64 = 0x27af2b2cb362ac7b;

/// () -> bool
pub const IS_WAYPOINT_ACTIVE: u64 = 0x3954a11bdfd4e440;
/// () -> vector
pub const GET_WAYPOINT_COORDS: u64 = 0x3c0878c4d64cf2f8;
/// (vector, *float z, *normal) -> bool
pub const GET_GROUND_Z_AND_NORMAL: u64 = 0x9ce61954d5d63565;
/// (vector)
pub const REQUEST_COLLISION_AT_COORD: u64 = 0x9d5fcc36f5c8df0e;
/// (int rotation order) -> vector
pub const GET_GAMEPLAY_CAM_ROT: u64 = 0xa7d6a859fdad2d4a;

/// (hour, minute, second, b)
pub const SET_CLOCK_TIME: u64 = 0x04d21127c5ad3a60;
/// () -> hour
pub const GET_CLOCK_HOURS: u64 = 0x3d4e6e6637d30df7;
/// () -> minute
pub const GET_CLOCK_MINUTES: u64 = 0x47dc2440b1e9ddce;
/// (paused, b)
pub const PAUSE_CLOCK: u64 = 0x6d40c881b2e5a6f3;
/// (weather hash, b, b, b, transition seconds, b, b)
pub const SET_WEATHER_TYPE: u64 = 0x01f6a4a5a6e8b0e5;
/// ()
pub const CLEAR_WEATHER_TYPE_PERSIST: u64 = 0xece1b51627a201a3;
/// ()
pub const CLEAR_OVERRIDE_WEATHER: u64 = 0x9001c33c7f5c670e;
/// (b, b): the game picks a weather type
pub const SET_RANDOM_WEATHER_TYPE: u64 = 0x1354c38d91a58041;
/// () -> weather type hash
pub const GET_NEXT_WEATHER_TYPE: u64 = 0x09d5557caefde2c9;
/// (float scale)
pub const SET_TIME_SCALE: u64 = 0xaf7ab7a9697d509f;
/// (float)
pub const SET_PED_DENSITY_MULTIPLIER_THIS_FRAME: u64 = 0x20e10293d13add21;
/// (float)
pub const SET_SCENARIO_PED_DENSITY_MULTIPLIER_THIS_FRAME: u64 = 0x5e3fc76785aa9ebc;
/// (float)
pub const SET_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME: u64 = 0x03d84ecc9f9c8b14;
/// (float)
pub const SET_RANDOM_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME: u64 = 0x6f1e15f3e06e2bbb;
/// (float)
pub const SET_PARKED_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME: u64 = 0xc729e2b501205689;
/// (toggle)
pub const SET_CREATE_RANDOM_COPS: u64 = 0xfdb2ac92efd1974d;
/// (toggle)
pub const SET_RANDOM_TRAINS: u64 = 0x817d5675eea93911;
/// (toggle)
pub const SET_RANDOM_BOATS: u64 = 0xb1c924780bb2bb92;
/// (level 0..3)
pub const SET_GRAVITY_LEVEL: u64 = 0x469b4d7149a5cd26;
/// (vector, radius, mask)
pub const CLEAR_AREA: u64 = 0x15882a4ec477d569;

// The menu v2's camera, group and screen natives (checked the same way; how they are used comes
// from Fatality-Neo's second batch and, for the bodyguards, edupode/Xbox-game-trainer, GPL-3.0).

/// (ped) -> group (two cells)
pub const GET_PED_GROUP_INDEX: u64 = 0x4b18598a0e9d1ecc;
/// (ped, group)
pub const SET_PED_AS_GROUP_MEMBER: u64 = 0x9a24ce4a60cb7f01;
/// (ped, group, b) -> bool
pub const IS_PED_GROUP_MEMBER: u64 = 0xcb98ee6e644fe1c7;
/// (ped)
pub const REMOVE_PED_FROM_GROUP: u64 = 0x04eb943d128bff80;
/// (ped) -> hash
pub const GET_PED_RELATIONSHIP_GROUP_HASH: u64 = 0x9d26a0fb82422fb7;
/// (ped, hash)
pub const SET_PED_RELATIONSHIP_GROUP_HASH: u64 = 0x7d62226d37f58b53;
/// (ped, 0..2)
pub const SET_PED_COMBAT_ABILITY: u64 = 0xc94d0257389dd3f2;
/// (ped, b)
pub const SET_PED_KEEP_TASK: u64 = 0xf043fd1068e2c789;
/// (entity) -> bool
pub const IS_ENTITY_A_MISSION_ENTITY: u64 = 0xb24b442eec7e6f09;

/// (camera name hash, b) -> camera
pub const CREATE_CAMERA: u64 = 0x15b993b9a8320786;
/// (camera, b)
pub const SET_CAM_ACTIVE: u64 = 0x9ec7ff3778d6a435;
/// (camera, b)
pub const DESTROY_CAM: u64 = 0x2802aebab1981f49;
/// (b render, b ease, int ms, b, b, b)
pub const RENDER_SCRIPT_CAMS: u64 = 0x1b6bd1b0ccd7ee98;
/// (camera, vector, b)
pub const SET_CAM_COORD: u64 = 0x611b6219061182be;
/// (camera, vector radians, order, b)
pub const SET_CAM_ROT: u64 = 0xf52878e69c20597e;
/// (camera, float degrees)
pub const SET_CAM_FOV: u64 = 0x77262bd6d89991a6;
/// (camera) -> bool
pub const IS_CAM_RENDERING: u64 = 0x3ac92c60bbea0759;
/// () -> vector
pub const GET_GAMEPLAY_CAM_COORD: u64 = 0xf467a691a6acdfdf;
/// (b)
pub const STOP_GAMEPLAY_CAM_SHAKING: u64 = 0x6f049a061f21bc2d;
/// ()
pub const ANIMPOSTFX_STOP_ALL: u64 = 0xb39b02de99a9f5f2;
/// ()
pub const CLEAR_TIMECYCLE_MODIFIER: u64 = 0x29cb6e04f1c0b50d;
/// ()
pub const SKIP_RADIO_FORWARD: u64 = 0x71d163da92244226;
