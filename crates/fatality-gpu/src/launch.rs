//! Mesh draws launched by the card: an amplification shader of ours
//! (`launch.hlsl`, embedded as bytes in `launch_code.rs`) in front of every
//! translated mesh shader (`FATALITY_MESH_LAUNCH=1`; off by default, and
//! then every indirect mesh record is clamped by `crate::indirect` as
//! before).
//!
//! Ported from Kelvaroq 0041 (GPL-3.0), adapted to this tree: the switch is
//! opt-in here, and the translated mesh shaders declare the payload the
//! stage hands them only while it is on
//! (`fatality_shader::emit::mesh_payload_bytes`), so with the switch unset
//! the shaders, pipelines and draws are the ones from before.
//!
//! The title draws its meshes one indirect record a call, each from the
//! next slot of an argument buffer its own compute passes wrote: 1,600
//! records a frame in the first rooms and 3,000 to 5,000 in the prologue's
//! heavy frames. Each was bounded by a compute dispatch of ours between two
//! waits for every earlier shader write (`crate::indirect::bound`), so the
//! card went from drawing to compute and back, emptying itself twice, for
//! every record. In the timing run of the first rooms (RTX 5080, 1,700
//! draws a frame) that was 3,200 of the frame's 3,950 full waits, and an
//! indirect mesh draw cost twice what the same draw did when the CPU knew
//! its group count; the fork's card meter put the title's lists with the
//! clamp at 102 of the card's 130 ms a frame.
//!
//! Here the record is read by the draw itself: the pipeline's amplification
//! stage loads its three words where the title's passes wrote them, bounds
//! them as the clamp does (65,535 groups, one-dimensional), charges the
//! list's budget as the clamp does (a record that does not fit runs empty),
//! and launches the mesh groups. The title's own barrier orders its passes
//! before the draw, as on the console; nothing of ours runs between draws.
//! A mesh dispatch the CPU knows (`DispatchMesh`) gives its count as a root
//! constant and is launched the same way, unbounded by the budget as
//! before.
//!
//! The draws' amplification groups may run in another order than the
//! list's (the card overlaps draws; nothing orders them now), so when the
//! list's budget runs out, which of its records run empty is the card's
//! order and no longer the list's: the bound on the list's total work, the
//! guard against a list that runs for seconds, is the same. The title asks
//! for some 30,000 mesh groups a frame; a list's budget is about a million.
//!
//! An indirect call with a count buffer or more than one record keeps the
//! clamp and runs on the same pipeline made without the amplification
//! stage (`Launch::plain` in `crate::pipeline::host`, made the first time
//! one needs it): the translated mesh shader declares the payload either
//! way (`fatality_shader::emit::MESH_PAYLOAD_BYTES` while the switch is
//! on), which the driver takes with or without an amplification shader.
//! The single records the stage takes never reach the windows of records
//! clamped in one pass (`windows` in `crate::draw`); those go on for draws.

use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Graphics::Direct3D12::*;

use crate::host::HostList;

#[path = "launch_code.rs"]
mod launch_code;

/// The amplification shader's code (see `launch.hlsl`).
const CODE: &[u8] = launch_code::CODE;

/// The root constant that has the card read the record.
pub(crate) const DIRECT_NONE: u32 = u32::MAX;

/// Where the amplification shader binds: `b0`, `t0`, `u0` in this space.
const SPACE: u32 = fatality_shader::emit::LAUNCH_SPACE;

/// Whether mesh pipelines get the amplification stage and indirect mesh
/// records are launched by it (`FATALITY_MESH_LAUNCH=1`; off by default).
/// The shader crate reads the switch: the payload its mesh shaders declare
/// and the stage in front of them must agree.
pub(crate) fn on() -> bool {
    fatality_shader::emit::mesh_launch()
}

/// The amplification stage's code.
pub(crate) fn code() -> D3D12_SHADER_BYTECODE {
    D3D12_SHADER_BYTECODE { pShaderBytecode: CODE.as_ptr().cast(), BytecodeLength: CODE.len() }
}

/// The bytes of [`code`], for the pipeline library's names.
pub(crate) fn bytes() -> &'static [u8] {
    CODE
}

/// The three root parameters the stage reads, in order: the direct group
/// count (one constant), the record (a root SRV), the list's budget (a
/// root UAV). Five root words.
pub(crate) fn params() -> [D3D12_ROOT_PARAMETER1; 3] {
    let descriptor = |kind| D3D12_ROOT_PARAMETER1 {
        ParameterType: kind,
        Anonymous: D3D12_ROOT_PARAMETER1_0 {
            Descriptor: D3D12_ROOT_DESCRIPTOR1 {
                ShaderRegister: 0,
                RegisterSpace: SPACE,
                Flags: D3D12_ROOT_DESCRIPTOR_FLAG_DATA_VOLATILE,
            },
        },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_AMPLIFICATION,
    };
    [
        D3D12_ROOT_PARAMETER1 {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
            Anonymous: D3D12_ROOT_PARAMETER1_0 {
                Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: SPACE, Num32BitValues: 1 },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_AMPLIFICATION,
        },
        descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV),
        descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV),
    ]
}

/// Mesh draws launched since the last line: records read by the card, and
/// dispatches whose count the CPU gave.
static LAUNCHED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Records the launch of one mesh draw, the mesh pipeline with its stage
/// bound and the stage's parameters at `roots`: `record` the record's
/// address on the card (the card reads it), or the group count the CPU
/// knows. False if the list has no budget for a record.
pub(crate) fn record(list: &HostList, roots: [u32; 3], what: Launch) -> bool {
    let l6 = match windows::core::Interface::cast::<ID3D12GraphicsCommandList6>(&list.list) {
        Ok(l6) => l6,
        Err(_) => return false,
    };
    let budget = list.budget();
    let (direct, record, budget) = match what {
        Launch::Record(address) => {
            let Some(budget) = budget else {
                return false;
            };
            (DIRECT_NONE, address, budget)
        }
        // The stage reads neither the record nor the budget; live
        // addresses all the same where the list has them.
        Launch::Direct(x) => (x, budget.unwrap_or(0), budget.unwrap_or(0)),
    };
    // SAFETY: an open list with the mesh pipeline and its root signature
    // set; the record and the budget are live buffers the list keeps.
    unsafe {
        list.list.SetGraphicsRoot32BitConstant(roots[0], direct, 0);
        list.list.SetGraphicsRootShaderResourceView(roots[1], record);
        list.list.SetGraphicsRootUnorderedAccessView(roots[2], budget);
        l6.DispatchMesh(1, 1, 1);
    }
    LAUNCHED[usize::from(matches!(what, Launch::Direct(_)))].fetch_add(1, Ordering::Relaxed);
    true
}

/// What one launch reads.
#[derive(Clone, Copy)]
pub(crate) enum Launch {
    /// The record at this address on the card.
    Record(u64),
    /// A group count known on the CPU.
    Direct(u32),
}

/// For the frame-rate line.
pub(crate) fn line(frames: f64) {
    let [records, direct] = [0, 1].map(|i| LAUNCHED[i].swap(0, Ordering::Relaxed));
    if records + direct > 0 {
        tracing::info!(
            "mesh draws launched by the card per frame: {:.0} records read where the title wrote them, {:.0} counts \
             known on the CPU (no pass of ours between them; without FATALITY_MESH_LAUNCH=1 each record is clamped by one)",
            records as f64 / frames,
            direct as f64 / frames
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The embedded code is a whole DXIL container: its magic, and the size
    /// its header gives is the size of the bytes (a byte lost or added in
    /// the copy from `launch.hlsl`'s compile would break the signature).
    #[test]
    fn the_launch_code_is_a_whole_container() {
        assert_eq!(&CODE[..4], b"DXBC");
        let size = u32::from_le_bytes(CODE[24..28].try_into().unwrap());
        assert_eq!(size as usize, CODE.len());
        assert_eq!(bytes().len(), code().BytecodeLength);
    }

    /// The stage's three parameters bind where `launch.hlsl` reads them
    /// (`b0`, `t0`, `u0` in [`SPACE`], visible to the amplification stage
    /// only) and take five root words: one constant and two root views.
    #[test]
    fn the_launch_parameters_are_the_ones_the_stage_reads() {
        let p = params();
        assert_eq!(p[0].ParameterType, D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS);
        assert_eq!(p[1].ParameterType, D3D12_ROOT_PARAMETER_TYPE_SRV);
        assert_eq!(p[2].ParameterType, D3D12_ROOT_PARAMETER_TYPE_UAV);
        // SAFETY: the union members the types above name.
        unsafe {
            assert_eq!(p[0].Anonymous.Constants.Num32BitValues, 1);
            assert_eq!(p[0].Anonymous.Constants.RegisterSpace, SPACE);
            for d in &p[1..] {
                assert_eq!(d.Anonymous.Descriptor.ShaderRegister, 0);
                assert_eq!(d.Anonymous.Descriptor.RegisterSpace, SPACE);
            }
        }
        assert!(p.iter().all(|p| p.ShaderVisibility == D3D12_SHADER_VISIBILITY_AMPLIFICATION));
        assert_ne!(SPACE, fatality_shader::emit::ROOT_CBV_SPACE);
        assert_ne!(SPACE, fatality_shader::emit::USER_DATA_SPACE);
    }
}
