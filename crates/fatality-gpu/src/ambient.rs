//! A least amount of indirect light (from Belobug's VIctory fork, 4f45ab8
//! to c3bd561, and voidopcode's vilocity for the cleared programs; both
//! GPL-3.0-or-later).
//!
//! Grand Theft Auto VI's indirect diffuse light comes from probes it fills
//! by tracing rays, which do not run here: its program that resolves them
//! (`CS_ScreenProbes_TemporalResolve_*`) leaves next to nothing, and
//! whatever the sun does not reach directly is black. Right after that
//! program, its output is replaced by a constant, shaded in creases and
//! corners from the depth image. The title's own lighting then applies it
//! with the surfaces' colors; the result is the next frame's history.
//!
//! `FATALITY_AMBIENT=<level>` sets it (0.6 by default, 0 for none); `off`
//! keeps the title's own output (black shadows).
//! shortcut: the same light everywhere, from everywhere; gone once rays run.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::s;

use crate::host::{HostList, host};
use crate::object::This;

/// The programs it follows, by the start of their name.
pub(crate) const PROGRAM: &[u8] = b"CS_ScreenProbes_TemporalResolve";
/// Where they write the indirect diffuse light (R9G9B9E5 as 32-bit
/// integers): root parameter and place in its table.
pub(crate) const LIGHT: (u8, u32) = (1, 176);
/// Where the resolve reads the scene's depth (reversed, D32 with stencil):
/// root parameter and place in its table.
pub(crate) const DEPTH: (u8, u32) = (0, 464);

/// The program that writes the title's reflections for the last time in a
/// frame, and where it writes them (R9G9B9E5 as 32-bit integers). Without
/// rays the reflections are the sky's, unoccluded, wherever a surface is
/// glossy: floors and counters wore a white glaze five to ten times
/// brighter than anything in the room (Belobug, run ciel1). They are held
/// to a part of the light around ([`keep`]).
pub(crate) const REFLECTED: &[u8] = b"CS_UpdateHistory";
pub(crate) const REFLECTIONS: (u8, u32) = (1, 40);

/// The program that puts what the rays found into the screen probes'
/// radiance, ahead of the resolve. Without rays it puts in what their
/// buffers held: rainbow glitter through the final gather on faces and
/// clothes (vilocity, run gta6-20261125-173003). When it is cleared
/// ([`zeroed`]), its radiance gets the ambient light instead.
pub(crate) const INJECT: &[u8] = b"CS_ScreenProbes_Inject";
/// Where it writes the probes' radiance (R9G9B9E5 as 32-bit integers, a
/// 2048x456 atlas): root parameter and place in its table.
pub(crate) const INJECTED: (u8, u32) = (1, 112);

/// 0.6 looked balanced (Belobug, run a2).
const DEFAULT: f32 = 0.6;

/// The level; `None` if off.
pub(crate) fn level() -> Option<f32> {
    static LEVEL: OnceLock<f32> = OnceLock::new();
    let level = *LEVEL.get_or_init(|| {
        let set = std::env::var("FATALITY_AMBIENT").unwrap_or_default();
        if set.trim() == "off" {
            return -1.0;
        }
        set.trim()
            .parse()
            .ok()
            .filter(|l: &f32| l.is_finite() && *l >= 0.0)
            .unwrap_or(DEFAULT)
    });
    (level >= 0.0).then_some(level)
}

/// The level and colour last read from `FATALITY_AMBIENT_FILE`, if any.
static LIVE: std::sync::Mutex<Option<(f32, [f32; 3])>> = std::sync::Mutex::new(None);

/// The light's colour: warm white, or what `FATALITY_AMBIENT_TINT=r,g,b`
/// gives.
fn tint() -> [f32; 3] {
    if let Some((_, tint)) = *LIVE.lock().unwrap_or_else(|e| e.into_inner()) {
        return tint;
    }
    static SET: OnceLock<[f32; 3]> = OnceLock::new();
    *SET.get_or_init(|| {
        let set: Vec<f32> = std::env::var("FATALITY_AMBIENT_TINT")
            .unwrap_or_default()
            .split(',')
            .filter_map(|v| v.trim().parse().ok())
            .collect();
        match set[..] {
            [r, g, b] => [r, g, b],
            _ => [1.0, 0.98, 0.94],
        }
    })
}

/// The most a reflection may hold, as a part of the ambient light's level:
/// `FATALITY_AMBIENT_REFLECT=<part>` (0.5 by default; 0 leaves the title's
/// reflections alone).
static KEEP: std::sync::Mutex<Option<f32>> = std::sync::Mutex::new(None);

/// The least a reflection holds, as a part of the light around (0 leaves
/// dark reflections dark). shortcut: without rays, what should mirror the
/// sky (still water) sees nothing and is black.
static LEAST: std::sync::Mutex<f32> = std::sync::Mutex::new(0.0);

fn keep() -> f32 {
    if let Some(live) = *KEEP.lock().unwrap_or_else(|e| e.into_inner()) {
        return live;
    }
    static SET: OnceLock<f32> = OnceLock::new();
    *SET.get_or_init(|| {
        std::env::var("FATALITY_AMBIENT_REFLECT")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .filter(|k: &f32| k.is_finite() && *k >= 0.0)
            .unwrap_or(0.5)
    })
}

/// How much less of the light reaches creases and corners, worked out from
/// the depth image alone: strength (0 for none), the radius looked at in
/// metres, the near plane's distance, and the tangent of half the vertical
/// field of view (guesses the picture is not sensitive to).
/// `FATALITY_AMBIENT_SHADE=s,r,n,t` sets them.
/// shortcut: stands in for the occlusion the title's traced probes carry.
static SHADE: std::sync::Mutex<Option<[f32; 4]>> = std::sync::Mutex::new(None);

fn shade() -> [f32; 4] {
    if let Some(live) = *SHADE.lock().unwrap_or_else(|e| e.into_inner()) {
        return live;
    }
    static SET: OnceLock<[f32; 4]> = OnceLock::new();
    *SET.get_or_init(|| {
        let mut shade = [1.0, 0.6, 0.1, 0.45];
        let set = std::env::var("FATALITY_AMBIENT_SHADE").unwrap_or_default();
        for (to, v) in shade.iter_mut().zip(set.split(',')) {
            if let Ok(v) = v.trim().parse() {
                *to = v;
            }
        }
        shade
    })
}

/// With `FATALITY_AMBIENT_FILE=<file>` (diagnostics builds) the file's
/// `level r g b [s r n t [reflect [least]]]` is read again twice a second,
/// to tune the light by eye in a running game. The level from it, if any.
fn live_level() -> Option<f32> {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        if !cfg!(feature = "diagnostics") {
            return;
        }
        let Some(file) = std::env::var_os("FATALITY_AMBIENT_FILE") else {
            return;
        };
        let _ = std::thread::Builder::new()
            .name("fatality-ambient".into())
            .spawn(move || {
                loop {
                    let read: Vec<f32> = std::fs::read_to_string(&file)
                        .unwrap_or_default()
                        .split_whitespace()
                        .filter_map(|v| v.parse().ok())
                        .collect();
                    if let [level, r, g, b, ref rest @ ..] = read[..] {
                        if let [s, rad, n, t, ref last @ ..] = rest[..] {
                            *SHADE.lock().unwrap_or_else(|e| e.into_inner()) = Some([s, rad, n, t]);
                            if let [k, ref floor @ ..] = last[..] {
                                *KEEP.lock().unwrap_or_else(|e| e.into_inner()) = Some(k.max(0.0));
                                *LEAST.lock().unwrap_or_else(|e| e.into_inner()) =
                                    floor.first().map_or(0.0, |f| f.max(0.0));
                            }
                        }
                        let new = Some((level.max(0.0), [r, g, b]));
                        let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
                        if *live != new {
                            tracing::info!(level, r, g, b, "ambient light set from the file");
                            *live = new;
                        }
                    }
                    std::thread::sleep(std::time::Duration::from_millis(500));
                }
            });
    });
    LIVE.lock()
        .unwrap_or_else(|e| e.into_inner())
        .map(|(level, _)| level)
}

/// The programs whose dispatches clear the views they write instead of
/// running: `FATALITY_ZERO_OUT=a,b` (names that hold one of these). For a
/// program whose inputs nothing makes here (the ray passes do not run): left
/// to run, it reads whatever their memory held, which changes from run to
/// run (vilocity: rainbow glitter from `CS_CombinedReflections` and
/// `CS_ScreenProbes_Inject` on some runs and not on others).
pub(crate) fn zero_out(container: &[u8]) -> bool {
    static NAMES: OnceLock<Vec<String>> = OnceLock::new();
    let names = NAMES.get_or_init(|| {
        std::env::var("FATALITY_ZERO_OUT")
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_owned)
            .collect()
    });
    if names.is_empty() {
        return false;
    }
    let Some(name) = program_name(container) else {
        return false;
    };
    let zeroed = names
        .iter()
        .any(|n| name.windows(n.len()).any(|w| w == n.as_bytes()));
    if zeroed {
        tracing::info!(
            program = %String::from_utf8_lossy(name),
            "cleared instead of run (FATALITY_ZERO_OUT)"
        );
    }
    zeroed
}

/// The program's name in a container: the word before `_Wrapped`.
fn program_name(container: &[u8]) -> Option<&[u8]> {
    const END: &[u8] = b"_Wrapped";
    let at = container.windows(END.len()).position(|w| w == END)?;
    let before = &container[at.saturating_sub(100)..at];
    before
        .rsplit(|b| !b.is_ascii_alphanumeric() && *b != b'_')
        .next()
}

/// Whether `bytes` (a shader container) holds `name`.
pub(crate) fn holds(bytes: &[u8], name: &[u8]) -> bool {
    bytes.windows(name.len()).any(|w| w == name)
}

const SOURCE: &str = r#"
#define RS "RootConstants(num32BitConstants=10, b0), DescriptorTable(UAV(u0), SRV(t0))"
cbuffer Floor : register(b0) {
    float level; float3 tint;
    float strength; float radius; float near; float tan_y;
    float held; float floor_part;
};
RWTexture2D<uint> light : register(u0);
Texture2D<float> depth : register(t0);
// The point seen at a texel, in metres from the eye (x right, y up, z away).
float3 seen(int2 p, float2 size) {
    float d = depth.Load(int3(clamp(p, int2(0, 0), int2(size) - 1), 0));
    float z = near / max(d, 1e-7);
    float2 ndc = (float2(p) + 0.5) / size * 2.0 - 1.0;
    return float3(ndc.x * tan_y * size.x / size.y * z, -ndc.y * tan_y * z, z);
}
// How much of the light from around reaches the texel: 1 in the open.
float open_to_light(int2 p, float2 size) {
    float3 c = seen(p, size);
    if (c.z > 400.0) return 1.0;
    float3 l = seen(p + int2(-1, 0), size), r = seen(p + int2(1, 0), size);
    float3 u = seen(p + int2(0, -1), size), d = seen(p + int2(0, 1), size);
    float3 dx = abs(l.z - c.z) < abs(r.z - c.z) ? c - l : r - c;
    float3 dy = abs(u.z - c.z) < abs(d.z - c.z) ? c - u : d - c;
    float3 n = normalize(cross(dy, dx));
    if (dot(n, c) > 0.0) n = -n;
    float px = radius * size.y / (2.0 * tan_y * c.z);
    if (px < 1.5) return 1.0;
    px = min(px, 128.0);
    float noise = frac(52.9829189 * frac(dot(float2(p), float2(0.06711056, 0.00583715))));
    float sum = 0.0;
    const int N = 16;
    for (int i = 0; i < N; i++) {
        float a = i * 2.399963 + noise * 6.2831853;
        float2 o = float2(cos(a), sin(a)) * (sqrt((i + 0.5) / N) * px);
        float3 v = seen(p + int2(round(o)), size) - c;
        float vv = dot(v, v);
        float over = dot(v, n) - 0.004 * c.z - 0.005;
        sum += max(over, 0.0) / sqrt(vv + 1e-6) * saturate(1.0 - vv / (radius * radius));
    }
    return saturate(1.0 - strength * 2.0 * sum / N);
}
float3 unpack(uint v) {
    return float3(v & 511, (v >> 9) & 511, (v >> 18) & 511) * exp2(float(v >> 27) - 24.0);
}
uint pack(float3 c) {
    c = clamp(c, 0.0, 65408.0);
    float most = max(c.r, max(c.g, c.b));
    int e = clamp(int(floor(log2(max(most, 1e-9)))) + 16, 0, 31);
    float scale = exp2(float(24 - e));
    if (most * scale >= 511.5) { e = min(e + 1, 31); scale = exp2(float(24 - e)); }
    uint3 m = min(uint3(c * scale + 0.5), 511u);
    return m.r | (m.g << 9) | (m.b << 18) | (uint(e) << 27);
}
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void main(uint3 at : SV_DispatchThreadID) {
    uint w, h;
    light.GetDimensions(w, h);
    if (at.x >= w || at.y >= h) return;
    float3 around = tint * level;
    if (held > 0.0) {
        // Reflections: no brighter than a part of the light around.
        const float3 LUMA = float3(0.2126, 0.7152, 0.0722);
        float3 there = unpack(light[at.xy]);
        float most = dot(around, LUMA) * held;
        float has = dot(there, LUMA);
        float3 floor_light = around * floor_part;
        if (has > most) light[at.xy] = pack(there * (most / has));
        else if (has < dot(floor_light, LUMA)) light[at.xy] = pack(floor_light);
        return;
    }
    // What the resolve left is not kept: without rays its inputs are never
    // written and it holds whatever their memory did (bright magenta on
    // translucent surfaces, blocks of colours indoors).
    float open = strength > 0.0 ? open_to_light(int2(at.xy), float2(w, h)) : 1.0;
    light[at.xy] = pack(around * open);
}
"#;

/// Views, used in turn: more than the passes of every list in flight.
const SLOTS: u32 = 1024;

struct Pass {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
    /// Two views per pass (the light, the depth), shader-visible.
    views: ID3D12DescriptorHeap,
    /// One view per clear, shader-visible, and its CPU-only twin heap
    /// (`ClearUnorderedAccessViewUint` takes both).
    clears: ID3D12DescriptorHeap,
    clears_cpu: ID3D12DescriptorHeap,
    step: u32,
    next: AtomicU32,
    next_clear: AtomicU32,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Pass {}
// SAFETY: as above.
unsafe impl Sync for Pass {}

fn make(device: &ID3D12Device) -> windows::core::Result<Pass> {
    let mut code: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    // SAFETY: the source and names live through the call; out pointers ours.
    let compiled = unsafe {
        D3DCompile(
            SOURCE.as_ptr().cast(),
            SOURCE.len(),
            s!("ambient"),
            None,
            None,
            s!("main"),
            s!("cs_5_1"),
            0,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    let text = |b: &ID3DBlob| {
        // SAFETY: the blob's own bytes.
        unsafe { std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize()) }
            .to_vec()
    };
    if let Err(e) = compiled {
        if let Some(errors) = errors {
            tracing::warn!("ambient light: {}", String::from_utf8_lossy(&text(&errors)));
        }
        return Err(e);
    }
    let code = text(&code.ok_or_else(windows::core::Error::empty)?);
    // SAFETY: the root signature is inside the shader; plain creations.
    unsafe {
        let root: ID3D12RootSignature = device.CreateRootSignature(0, &code)?;
        let pso = device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            CS: D3D12_SHADER_BYTECODE {
                pShaderBytecode: code.as_ptr().cast(),
                BytecodeLength: code.len(),
            },
            ..Default::default()
        })?;
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        let heap = |n: u32, flags| {
            device.CreateDescriptorHeap::<ID3D12DescriptorHeap>(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind,
                NumDescriptors: n,
                Flags: flags,
                NodeMask: 0,
            })
        };
        Ok(Pass {
            root,
            pso,
            views: heap(SLOTS * 2, D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE)?,
            clears: heap(SLOTS, D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE)?,
            clears_cpu: heap(SLOTS, D3D12_DESCRIPTOR_HEAP_FLAG_NONE)?,
            step: device.GetDescriptorHandleIncrementSize(kind),
            next: AtomicU32::new(0),
            next_clear: AtomicU32::new(0),
        })
    }
}

fn pass() -> Option<&'static Pass> {
    static PASS: OnceLock<Option<Pass>> = OnceLock::new();
    PASS.get_or_init(|| {
        make(&host()?.device)
            .inspect_err(|e| tracing::warn!(error = %e, "no ambient light"))
            .ok()
    })
    .as_ref()
}

fn uav_barrier(list: &ID3D12GraphicsCommandList) {
    let barrier = D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        ..Default::default()
    };
    // SAFETY: an open list; the barrier names no resource.
    unsafe { list.ResourceBarrier(&[barrier]) };
}

/// Replaces what `light` holds by the ambient light, in `list`, after the
/// program that wrote it as an image. Whether it recorded anything (the
/// list's bindings are then ours).
pub(crate) fn raise(list: &HostList, light: This, depth: Option<This>) -> bool {
    record(list, light, depth, 0.0)
}

/// Holds the reflections in `image` to a part of the ambient light, in
/// `list`, after the program that wrote them last. Whether it recorded
/// anything (the list's bindings are then ours).
pub(crate) fn hold(list: &HostList, image: This) -> bool {
    let held = keep();
    if held <= 0.0 || !record(list, image, None, held) {
        return false;
    }
    static HELD: std::sync::Once = std::sync::Once::new();
    HELD.call_once(|| tracing::info!(held, "reflections held to the ambient light"));
    true
}

fn record(list: &HostList, light: This, depth: Option<This>, held: f32) -> bool {
    let (Some(level), Some(host), Some(pass)) = (level(), host(), pass()) else {
        return false;
    };
    let Some(light) = crate::resource::host_resource(light) else {
        return false;
    };
    // SAFETY: a live resource.
    let d = unsafe { light.GetDesc() };
    static ONCE: std::sync::Once = std::sync::Once::new();
    if d.Format != DXGI_FORMAT_R32_UINT && d.Format != DXGI_FORMAT_R32_TYPELESS {
        ONCE.call_once(|| tracing::warn!(format = d.Format.0, "no ambient light: another format"));
        return false;
    }
    ONCE.call_once(|| {
        tracing::info!(level, width = d.Width, height = d.Height, "ambient light");
    });
    let slot = pass.next.fetch_add(1, Ordering::Relaxed) % SLOTS * 2;
    list.keep(light);
    // The depth the resolve just read, in the state it read it in; of the
    // light's size, or the shading is left out.
    let depth = depth.and_then(crate::resource::host_resource).filter(|t| {
        // SAFETY: a live resource.
        let t = unsafe { t.GetDesc() };
        t.Format == DXGI_FORMAT_R32G8X24_TYPELESS && (t.Width, t.Height) == (d.Width, d.Height)
    });
    if let Some(depth) = depth {
        list.keep(depth);
    }
    let l = &list.list;
    uav_barrier(l);
    // SAFETY: an open list; a live texture the list keeps, in the
    // unordered-access state the program before left it in; views in slots
    // no list in flight reads.
    unsafe {
        let cpu = pass.views.GetCPUDescriptorHandleForHeapStart();
        let gpu = pass.views.GetGPUDescriptorHandleForHeapStart();
        let at = D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: cpu.ptr + (slot * pass.step) as usize,
        };
        let view = D3D12_UNORDERED_ACCESS_VIEW_DESC {
            Format: DXGI_FORMAT_R32_UINT,
            ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
            ..Default::default()
        };
        host.device
            .CreateUnorderedAccessView(light, None::<&ID3D12Resource>, Some(&view), at);
        let seen = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS,
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_SRV {
                    MipLevels: 1,
                    ..Default::default()
                },
            },
        };
        let beside = D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: at.ptr + pass.step as usize,
        };
        host.device.CreateShaderResourceView(depth, Some(&seen), beside);
        l.SetDescriptorHeaps(&[Some(pass.views.clone())]);
        l.SetComputeRootSignature(&pass.root);
        l.SetPipelineState(&pass.pso);
        let [r, g, b] = tint();
        let level = live_level().unwrap_or(level);
        let [strength, radius, near, tan_y] = shade();
        let strength = if depth.is_some() { strength } else { 0.0 };
        let floor = *LEAST.lock().unwrap_or_else(|e| e.into_inner());
        let constants = [level, r, g, b, strength, radius, near, tan_y, held, floor];
        l.SetComputeRoot32BitConstants(0, 10, constants.as_ptr().cast(), 0);
        l.SetComputeRootDescriptorTable(
            1,
            D3D12_GPU_DESCRIPTOR_HANDLE {
                ptr: gpu.ptr + u64::from(slot * pass.step),
            },
        );
        l.Dispatch((d.Width as u32).div_ceil(8), d.Height.div_ceil(8), 1);
    }
    uav_barrier(l);
    true
}

/// Clears the texture behind the title's unordered-access `view` to zero,
/// in `list` (already in the unordered-access state). Buffers are left as
/// they are. Whether it recorded anything (the list's heaps are then ours).
pub(crate) fn clear(list: &HostList, view: &crate::descriptor::View) -> bool {
    let crate::descriptor::View::Unordered(resource, ..) = view else {
        return false;
    };
    let Some(texture) = crate::resource::host_resource(*resource as This) else {
        return false;
    };
    // SAFETY: a live resource.
    if unsafe { texture.GetDesc() }.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER {
        return false;
    }
    let Some(pass) = pass() else {
        return false;
    };
    let slot = pass.next_clear.fetch_add(1, Ordering::Relaxed) % SLOTS;
    // SAFETY: heap starts of live heaps.
    let (cpu, visible, gpu) = unsafe {
        (
            pass.clears_cpu.GetCPUDescriptorHandleForHeapStart(),
            pass.clears.GetCPUDescriptorHandleForHeapStart(),
            pass.clears.GetGPUDescriptorHandleForHeapStart(),
        )
    };
    let offset = (slot * pass.step) as usize;
    let cpu = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: cpu.ptr + offset };
    let visible = D3D12_CPU_DESCRIPTOR_HANDLE {
        ptr: visible.ptr + offset,
    };
    let gpu = D3D12_GPU_DESCRIPTOR_HANDLE {
        ptr: gpu.ptr + offset as u64,
    };
    let Some(Some(cleared)) = crate::descriptor::host::make_view(view, cpu) else {
        return false;
    };
    if crate::descriptor::host::make_view(view, visible).is_none() {
        return false;
    }
    list.keep(&cleared);
    let l = &list.list;
    // SAFETY: an open list; both slots view the live texture the list keeps,
    // the shader-visible one in the heap set here.
    unsafe {
        l.SetDescriptorHeaps(&[Some(pass.clears.clone())]);
        l.ClearUnorderedAccessViewUint(gpu, cpu, &cleared, &[0; 4], &[]);
    }
    uav_barrier(l);
    true
}

#[cfg(test)]
mod tests {
    /// The pass compiles with the system's compiler and the host takes it.
    #[test]
    fn ambient_pass_builds() {
        let Some(host) = crate::host::host() else {
            return;
        };
        super::make(&host.device).expect("the ambient pass");
    }

    #[test]
    fn program_names_are_found_before_wrapped() {
        assert_eq!(
            super::program_name(b"\0\0CS_ScreenProbes_Inject_1234abcd_Wrapped\0"),
            Some(&b"CS_ScreenProbes_Inject_1234abcd"[..])
        );
        assert_eq!(super::program_name(b"no name"), None);
    }
}
