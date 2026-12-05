//! Host textures the host renders to or writes start as zeros
//! (`VICTORY_ZERO_TARGETS=1`, or `FATALITY_ZERO_TARGETS=1`; off by default).
//! Fatality's own fix of the old tree (8d45ecb), brought over.
//!
//! A title texture the host renders to or writes (target or unordered
//! access, [`crate::resource`]'s `fills` is false) has its contents on the
//! host alone: its host copy is a new committed texture, never filled from
//! title memory. On the console that memory starts as the zeros the
//! system gives a new allocation, and programs that only add to what a
//! texture holds (the title's `CS_Accumulate`, which keeps four 256x256
//! textures from frame to frame, read by every `PS_TiledWeathering_*` skin
//! and cloth program, and writes them from scratch only when its constants
//! say so) start from those zeros. On the host a new render target or
//! unordered-access texture holds whatever its memory held: D3D12 asks for
//! a clear, a discard or a copy before such a texture is read, and the
//! driver hands out memory other textures of the process held before. What
//! such a program reads the first time then differs from run to run, and
//! stays.
//!
//! With the switch on, each such host copy (not depth, one sample) gets a copy
//! of zeros into all its subresources, recorded in a list that runs at the
//! start of the next submission, before the title's lists of that
//! submission, and leaves it in the state it was made in.
//! shortcut: a texture made while a submission is prepared, after its
//! zeros were recorded, gets them at the next one; one the title aliases
//! with another placed in the same memory still gets the other's contents
//! through `alias copy` after its zeros.
//!
//! Off by default (review of 2026-12-05): the zeros run at the start of the
//! submission after the one being prepared when the texture was made, with
//! the state it was made in. A texture a list of the earlier submission had
//! already drawn into, or had moved to another state, would be cleared or
//! given a wrong state there; the zeros are not recorded with the
//! texture's creation, which would make them safe. The buffer of zeros is
//! given back when the PC memory shared with the card is high and at an
//! emergency release ([`let_go`]).

use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

/// Whether the switch is on (`VICTORY_ZERO_TARGETS=1`).
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::flag("ZERO_TARGETS").is_some_and(|v| v.trim() == "1"))
}

/// The buffer of zeros given back (kept until the submissions that read it
/// have finished, [`crate::host::retire`]); made again at the next need.
pub(crate) fn let_go() {
    if let Some((old, _)) = ZEROS.lock().unwrap_or_else(|e| e.into_inner()).take() {
        crate::host::retire(old);
    }
}

/// The largest texture zeroed (bytes of its copyable footprints): one
/// bigger is left as the host gave it.
const MOST: u64 = 256 << 20;

/// Textures made since the last [`take`], with the state each was made in.
static PENDING: Mutex<Vec<(ID3D12Resource, u32)>> = Mutex::new(Vec::new());

/// The upload buffer of zeros the copies read, and its size.
static ZEROS: Mutex<Option<(ID3D12Resource, u64)>> = Mutex::new(None);

/// Textures zeroed and their bytes, for the log line.
static DONE: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];

/// Notes a host copy just made, in host state `state`, for a texture the
/// host renders to or writes (`flags`: the title's resource flags;
/// `samples`: its sample count).
pub(crate) fn note(texture: &ID3D12Resource, state: u32, flags: u32, samples: u32) {
    const DEPTH: u32 = 2;
    if !on() || flags & DEPTH != 0 || samples > 1 {
        return;
    }
    PENDING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((texture.clone(), state));
}

/// Records the copies of zeros into the textures noted since the last call;
/// the closed list to run first in the submission being prepared, if there
/// is one. Its allocator, list, the textures and the zeros are kept until
/// that submission has finished ([`crate::host::retire`]).
pub(crate) fn take(device: &ID3D12Device) -> Option<ID3D12CommandList> {
    let pending = std::mem::take(&mut *PENDING.lock().unwrap_or_else(|e| e.into_inner()));
    if pending.is_empty() {
        return None;
    }
    // SAFETY: plain creations.
    let (allocator, list) = unsafe {
        let allocator: ID3D12CommandAllocator = device
            .CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)
            .ok()?;
        let list: ID3D12GraphicsCommandList = device
            .CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)
            .ok()?;
        (allocator, list)
    };
    let kept = record(device, &list, pending);
    // SAFETY: an open list of ours.
    unsafe { list.Close().ok()? };
    let (textures, zeros) = kept?;
    let run: ID3D12CommandList = list.cast().ok()?;
    let n = DONE[0].load(Ordering::Relaxed);
    if n.is_power_of_two() || n.is_multiple_of(1024) {
        tracing::info!(
            textures = n,
            mib = DONE[1].load(Ordering::Relaxed) >> 20,
            "target and unordered-access textures zeroed before their first use (VICTORY_ZERO_TARGETS)"
        );
    }
    crate::host::retire((allocator, list, textures, zeros));
    // Not kept while the PC memory shared with the card is high: up to
    // 256 MB of it ([`MOST`]).
    if crate::residency::shared_level() >= 1 {
        let_go();
    }
    Some(run)
}

/// Records into the open `list` copies of zeros into every subresource of
/// each of `textures` (each left in the host state given with it); the
/// textures done and the zeros they read, which must live until the list
/// has run.
fn record(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    textures: Vec<(ID3D12Resource, u32)>,
) -> Option<(Vec<ID3D12Resource>, ID3D12Resource)> {
    // The footprints of every subresource of each texture, and the zeros
    // they need.
    let mut jobs = Vec::with_capacity(textures.len());
    let mut most = 0u64;
    for (texture, state) in textures {
        // SAFETY: a live resource and plain queries; outputs ours.
        let (desc, footprints, total) = unsafe {
            let desc = texture.GetDesc();
            let layers = if desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D {
                1
            } else {
                u32::from(desc.DepthOrArraySize)
            };
            let count = u32::from(desc.MipLevels.max(1)) * layers;
            let mut footprints =
                vec![D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(); count as usize];
            let mut total = 0u64;
            device.GetCopyableFootprints(
                &desc,
                0,
                count,
                0,
                Some(footprints.as_mut_ptr()),
                None,
                None,
                Some(&mut total),
            );
            (desc, footprints, total)
        };
        if total == 0 || total == u64::MAX || total > MOST || desc.SampleDesc.Count > 1 {
            continue;
        }
        most = most.max(total);
        jobs.push((texture, state, footprints, total));
    }
    if jobs.is_empty() {
        return None;
    }
    let zeros = zeros(most)?;
    let copy = D3D12_RESOURCE_STATE_COPY_DEST;
    let mut done = Vec::with_capacity(jobs.len());
    for (texture, state, footprints, total) in jobs {
        let made = D3D12_RESOURCE_STATES(state as i32);
        // SAFETY: an open list; copies between live resources the caller
        // keeps until the list has run; borrowed pointers in the locations.
        unsafe {
            if made != copy {
                list.ResourceBarrier(&[crate::host::transition(&texture, made, copy)]);
            }
            for (i, footprint) in footprints.iter().enumerate() {
                let to = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&texture),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                        SubresourceIndex: i as u32,
                    },
                };
                let from = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&zeros),
                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                        PlacedFootprint: *footprint,
                    },
                };
                list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
            }
            if made != copy {
                list.ResourceBarrier(&[crate::host::transition(&texture, copy, made)]);
            }
        }
        DONE[0].fetch_add(1, Ordering::Relaxed);
        DONE[1].fetch_add(total, Ordering::Relaxed);
        done.push(texture);
    }
    Some((done, zeros))
}

/// The upload buffer of zeros, at least `size` bytes.
fn zeros(size: u64) -> Option<ID3D12Resource> {
    let mut zeros = ZEROS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((buffer, have)) = zeros.as_ref()
        && *have >= size
    {
        return Some(buffer.clone());
    }
    // A step up, so that a few sizes cover the run.
    let size = size.next_power_of_two().max(4 << 20);
    let (buffer, data) = crate::host::host()?.upload_buffer(size)?;
    // SAFETY: the mapping spans the buffer (written all the same, whatever
    // the host gave).
    unsafe { std::ptr::write_bytes(data, 0, size as usize) };
    if let Some((old, _)) = zeros.replace((buffer.clone(), size)) {
        crate::host::retire(old);
    }
    Some(buffer)
}
