//! The player's ped and where it stands, through the title's own script natives
//! (`script_hook::call`), for the free roam mode.
//!
//! The natives are known by their handler's hash in build 1.0.2.1 (PE timestamp 1794606036).
//! Every hash here was checked against the NativeDB of github.com/modpapi/scripthook-vi
//! (`nativedb/db/1794606036/natives.json`, CC BY 4.0), whose keys are these same handler hashes;
//! the argument cells are as the handler reads them (an entity and a vector take two cells each,
//! a float one cell, its bits).

use crate::script_hook::{call, pack};

/// The natives used, by their handler's hash in build 1.0.2.1.
pub mod n {
    /// () -> ped
    pub const PLAYER_PED_ID: u64 = 0x6471f11ff69d8a77;
    /// (entity, alive) -> vector
    pub const GET_ENTITY_COORDS: u64 = 0x6c660bb25792a0f9;
    /// (entity, vector, x, y, z, clear area, float)
    pub const SET_ENTITY_COORDS: u64 = 0xf9f5fd94f97bc258;
    /// (vector, *float z, *normal) -> bool
    pub const GET_GROUND_Z_AND_NORMAL: u64 = 0x9ce61954d5d63565;
    /// (hour, minute, second, b)
    pub const SET_CLOCK_TIME: u64 = 0x04d21127c5ad3a60;
    /// (weather hash, b, b, b, transition seconds, b, b)
    pub const SET_WEATHER_TYPE: u64 = 0x01f6a4a5a6e8b0e5;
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

/// A vector result (x, y in the first cell, z in the second).
pub(crate) fn unpack3(r: [u64; 4]) -> (f32, f32, f32) {
    (f32::from_bits(r[0] as u32), f32::from_bits((r[0] >> 32) as u32), f32::from_bits(r[1] as u32))
}

/// The player's position.
///
/// # Safety
/// On a script thread between natives.
pub(crate) unsafe fn position() -> (f32, f32, f32) {
    // SAFETY: as the caller promises.
    unsafe {
        let p = ped();
        unpack3(call(n::GET_ENTITY_COORDS, &[p[0], p[1], 0]).unwrap_or_default())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vector_result_unpacks() {
        let r = [u64::from(1.5f32.to_bits()) | u64::from((-2.0f32).to_bits()) << 32, u64::from(3.25f32.to_bits()), 0, 0];
        assert_eq!(unpack3(r), (1.5, -2.0, 3.25));
    }
}
