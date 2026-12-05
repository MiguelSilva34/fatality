//! The menu's sheet on the GPU, and its parts laid on the picture.
//!
//! The sheet's changed rows go through an upload buffer into a texture; each part (panel,
//! notices, widget) is then drawn as a quad blended over the picture ("over", premultiplied
//! alpha), with its own opacity and place: real transparency, fades and slides at no cost to
//! the CPU. When that pipeline cannot be made, the parts are copied as before (opaque, over a
//! dark background, no fades).

use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::super::{Host, transition};
use super::canvas::{Canvas, Rect};

const UPLOADS: usize = 3;

const SOURCE: &str = r#"
#define RS "RootConstants(num32BitConstants=12, b0), DescriptorTable(SRV(t0), visibility=SHADER_VISIBILITY_PIXEL), StaticSampler(s0, filter=FILTER_MIN_MAG_MIP_LINEAR, addressU=TEXTURE_ADDRESS_CLAMP, addressV=TEXTURE_ADDRESS_CLAMP)"
cbuffer Part : register(b0) { float4 dst; float4 src; float4 misc; };
Texture2D<float4> sheet : register(t0);
SamplerState smooth_ : register(s0);
struct V { float4 at : SV_Position; float2 uv : TEXCOORD0; };
[RootSignature(RS)]
V vs(uint id : SV_VertexID) {
    float2 t = float2(id & 1, id >> 1);
    V v;
    v.at = float4(lerp(dst.xy, dst.zw, t), 0, 1);
    v.uv = lerp(src.xy, src.zw, t);
    return v;
}
[RootSignature(RS)]
float4 ps(V v) : SV_Target {
    float4 c = sheet.SampleLevel(smooth_, v.uv, 0) * misc.x;
    if (misc.y > 0.5) {
        // A float (linear) swap chain: the sheet's sRGB colours made linear.
        float3 u = c.a > 0 ? c.rgb / c.a : 0;
        u = u <= 0.04045 ? u / 12.92 : pow((u + 0.055) / 1.055, 2.4);
        c.rgb = u * c.a;
    }
    return c;
}
"#;

/// One part to lay: its rows of the sheet, where its top left goes on the picture (pixels; may
/// be off the picture), how big it is drawn there, its opacity.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Part {
    pub src: Rect,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub opacity: f32,
}

struct Blend {
    root: ID3D12RootSignature,
    vs: ID3DBlob,
    ps: ID3DBlob,
    psos: Vec<(DXGI_FORMAT, ID3D12PipelineState)>,
    views: ID3D12DescriptorHeap,
    texture: ID3D12Resource,
    shader_side: bool,
}

pub(crate) struct Gpu {
    pub size: (i32, i32),
    pitch: u32,
    uploads: Vec<(ID3D12Resource, *mut u8)>,
    turn: usize,
    blend: Option<Blend>,
    /// The copy path: the sheet in the picture's format, in a buffer.
    card: Option<(ID3D12Resource, DXGI_FORMAT, bool)>,
    /// Rows changed since the last upload.
    dirty: Vec<(i32, i32)>,
}

// SAFETY: free-threaded D3D12 objects; the mapped memory is only written under the presenter's
// lock.
unsafe impl Send for Gpu {}

fn bytes_per_pixel(format: DXGI_FORMAT) -> Option<u32> {
    match format {
        DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_R10G10B10A2_UNORM => Some(4),
        DXGI_FORMAT_R16G16B16A16_FLOAT => Some(8),
        _ => None,
    }
}

impl Gpu {
    /// For a sheet of `size` pixels; `blend`: try the blending pipeline.
    pub(crate) fn new(host: &Host, size: (i32, i32), blend: bool) -> Option<Gpu> {
        // Room for the widest pixel (the copy path's half floats).
        let pitch = (size.0 as u32 * 8).next_multiple_of(256);
        let bytes = u64::from(pitch) * size.1 as u64;
        let uploads = (0..UPLOADS).map(|_| host.upload_buffer_own(bytes)).collect::<Option<Vec<_>>>()?;
        let blend = if blend {
            match Blend::new(host, size) {
                Ok(b) => Some(b),
                Err(e) => {
                    tracing::warn!(error = %e, "mod menu: no blending pipeline; the menu is copied opaque");
                    None
                }
            }
        } else {
            None
        };
        Some(Gpu { size, pitch, uploads, turn: 0, blend, card: None, dirty: vec![(0, size.1)] })
    }

    pub(crate) fn blends(&self) -> bool {
        self.blend.is_some()
    }

    /// Rows `y0..y1` of the sheet changed.
    pub(crate) fn touch(&mut self, y0: i32, y1: i32) {
        let (y0, y1) = (y0.max(0), y1.min(self.size.1));
        if y0 >= y1 {
            return;
        }
        for d in &mut self.dirty {
            if y0 <= d.1 && y1 >= d.0 {
                *d = (d.0.min(y0), d.1.max(y1));
                return;
            }
        }
        self.dirty.push((y0, y1));
    }

    /// Records the changed rows' upload and the parts' drawing onto `back` (in the
    /// copy-destination state, left so).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn record(&mut self, host: &Host, list: &ID3D12GraphicsCommandList, back: &ID3D12Resource, screen: (u32, u32), format: DXGI_FORMAT, sheet: &Canvas, parts: &[Part]) {
        let Some(bpp) = bytes_per_pixel(format) else { return };
        if self.blend.is_none() && self.card.as_ref().is_none_or(|c| c.1 != format) {
            self.card = self.make_card(host, format);
            self.dirty = vec![(0, self.size.1)];
        }
        let dirty = std::mem::take(&mut self.dirty);
        // SAFETY: an open list; live resources; the upload buffer of this turn was read by the
        // card frames ago.
        unsafe {
            if !dirty.is_empty() {
                self.turn = (self.turn + 1) % UPLOADS;
                let (upload, mem) = (&self.uploads[self.turn].0, self.uploads[self.turn].1);
                for &(y0, y1) in &dirty {
                    for y in y0..y1 {
                        let row = &sheet.px[(y * sheet.w) as usize..((y + 1) * sheet.w) as usize];
                        let out = std::slice::from_raw_parts_mut(mem.add(y as usize * self.pitch as usize), (sheet.w as u32 * bpp.max(4)) as usize);
                        if self.blend.is_some() {
                            std::ptr::copy_nonoverlapping(row.as_ptr().cast::<u8>(), out.as_mut_ptr(), row.len() * 4);
                        } else {
                            convert(row, format, out);
                        }
                    }
                }
                if let Some(b) = &mut self.blend {
                    if b.shader_side {
                        list.ResourceBarrier(&[transition(&b.texture, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_COPY_DEST)]);
                    }
                    for &(y0, y1) in &dirty {
                        let from = footprint(upload, DXGI_FORMAT_R8G8B8A8_UNORM, self.size, self.pitch);
                        let to = D3D12_TEXTURE_COPY_LOCATION {
                            pResource: std::mem::transmute_copy(&b.texture),
                            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
                        };
                        let part = D3D12_BOX { left: 0, top: y0 as u32, front: 0, right: self.size.0 as u32, bottom: y1 as u32, back: 1 };
                        list.CopyTextureRegion(&to, 0, y0 as u32, 0, &from, Some(&part));
                    }
                    list.ResourceBarrier(&[transition(&b.texture, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE)]);
                    b.shader_side = true;
                } else if let Some((card, _, used)) = &mut self.card {
                    if *used {
                        list.ResourceBarrier(&[transition(card, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_COPY_DEST)]);
                    }
                    for &(y0, y1) in &dirty {
                        let at = u64::from(self.pitch) * y0 as u64;
                        list.CopyBufferRegion(&*card, at, upload, at, u64::from(self.pitch) * (y1 - y0) as u64);
                    }
                    list.ResourceBarrier(&[transition(card, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                    *used = true;
                }
            }
            if parts.iter().all(|p| p.opacity <= 0.01) {
                return;
            }
            if let Some(b) = &mut self.blend {
                if !b.shader_side {
                    return;
                }
                let Some(pso) = b.pso(host, format) else {
                    return;
                };
                list.ResourceBarrier(&[transition(back, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_RENDER_TARGET)]);
                let rtv = host.rtv(Some(back), None);
                list.OMSetRenderTargets(1, Some(&rtv), false, None);
                list.SetDescriptorHeaps(&[Some(b.views.clone())]);
                list.SetGraphicsRootSignature(&b.root);
                list.SetPipelineState(&pso);
                list.SetGraphicsRootDescriptorTable(1, b.views.GetGPUDescriptorHandleForHeapStart());
                list.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
                list.RSSetViewports(&[D3D12_VIEWPORT { Width: screen.0 as f32, Height: screen.1 as f32, MaxDepth: 1.0, ..Default::default() }]);
                list.RSSetScissorRects(&[windows::Win32::Foundation::RECT { left: 0, top: 0, right: screen.0 as i32, bottom: screen.1 as i32 }]);
                let (sw, sh) = (screen.0 as f32, screen.1 as f32);
                let (tw, th) = (self.size.0 as f32, self.size.1 as f32);
                let linear = format == DXGI_FORMAT_R16G16B16A16_FLOAT;
                for p in parts.iter().filter(|p| p.opacity > 0.01) {
                    let c = [
                        2.0 * p.x as f32 / sw - 1.0,
                        1.0 - 2.0 * p.y as f32 / sh,
                        2.0 * (p.x + p.w) as f32 / sw - 1.0,
                        1.0 - 2.0 * (p.y + p.h) as f32 / sh,
                        p.src.x as f32 / tw,
                        p.src.y as f32 / th,
                        p.src.right() as f32 / tw,
                        p.src.bottom() as f32 / th,
                        p.opacity.clamp(0.0, 1.0),
                        if linear { 1.0 } else { 0.0 },
                        0.0,
                        0.0,
                    ];
                    list.SetGraphicsRoot32BitConstants(0, 12, c.as_ptr().cast(), 0);
                    list.DrawInstanced(4, 1, 0, 0);
                }
                list.ResourceBarrier(&[transition(back, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_DEST)]);
            } else if let Some((card, _, true)) = &self.card {
                let from = footprint(card, format, self.size, self.pitch);
                let to = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(back),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
                };
                for p in parts.iter().filter(|p| p.opacity > 0.3) {
                    // Copied at the sheet's size, cut to the picture.
                    let (mut sx, mut sy, mut x, mut y) = (p.src.x, p.src.y, p.x, p.y);
                    if x < 0 {
                        sx -= x;
                        x = 0;
                    }
                    if y < 0 {
                        sy -= y;
                        y = 0;
                    }
                    let w = (p.src.right() - sx).min(screen.0 as i32 - x);
                    let h = (p.src.bottom() - sy).min(screen.1 as i32 - y);
                    if w <= 0 || h <= 0 {
                        continue;
                    }
                    let part = D3D12_BOX { left: sx as u32, top: sy as u32, front: 0, right: (sx + w) as u32, bottom: (sy + h) as u32, back: 1 };
                    list.CopyTextureRegion(&to, x as u32, y as u32, 0, &from, Some(&part));
                }
            }
        }
    }

    fn make_card(&self, host: &Host, format: DXGI_FORMAT) -> Option<(ID3D12Resource, DXGI_FORMAT, bool)> {
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: u64::from(self.pitch) * self.size.1 as u64,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let mut card: Option<ID3D12Resource> = None;
        // SAFETY: plain creation of a buffer.
        unsafe { host.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut card).ok()? };
        Some((card?, format, false))
    }
}

/// The sheet's footprint in `buffer`.
fn footprint(buffer: &ID3D12Resource, format: DXGI_FORMAT, size: (i32, i32), pitch: u32) -> D3D12_TEXTURE_COPY_LOCATION {
    D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: a borrowed pointer, not released by the location.
        pResource: unsafe { std::mem::transmute_copy(buffer) },
        Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
            PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                Offset: 0,
                Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: size.0 as u32, Height: size.1 as u32, Depth: 1, RowPitch: pitch },
            },
        },
    }
}

/// The copy path: premultiplied RGBA8 pixels over the panel's dark background, in `format`.
pub(crate) fn convert(row: &[u32], format: DXGI_FORMAT, out: &mut [u8]) {
    // Over (13, 15, 21): what shows where the sheet is clear or see-through.
    let flat = |p: u32| -> (u32, u32, u32) {
        let inv = 255 - (p >> 24);
        let ch = |shift: u32, bg: u32| ((p >> shift) & 0xff) + (bg * inv + 127) / 255;
        (ch(0, 13).min(255), ch(8, 15).min(255), ch(16, 21).min(255))
    };
    match format {
        DXGI_FORMAT_R8G8B8A8_UNORM => {
            for (o, &p) in out.chunks_exact_mut(4).zip(row) {
                let (r, g, b) = flat(p);
                o.copy_from_slice(&[r as u8, g as u8, b as u8, 255]);
            }
        }
        DXGI_FORMAT_B8G8R8A8_UNORM => {
            for (o, &p) in out.chunks_exact_mut(4).zip(row) {
                let (r, g, b) = flat(p);
                o.copy_from_slice(&[b as u8, g as u8, r as u8, 255]);
            }
        }
        DXGI_FORMAT_R10G10B10A2_UNORM => {
            for (o, &p) in out.chunks_exact_mut(4).zip(row) {
                let (r, g, b) = flat(p);
                let c = |v: u32| v * 1023 / 255;
                o.copy_from_slice(&(c(r) | c(g) << 10 | c(b) << 20 | 3 << 30).to_le_bytes());
            }
        }
        DXGI_FORMAT_R16G16B16A16_FLOAT => {
            static LUT: std::sync::OnceLock<[u16; 256]> = std::sync::OnceLock::new();
            let lut = LUT.get_or_init(|| {
                std::array::from_fn(|v| {
                    let s = v as f32 / 255.0;
                    half(if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) })
                })
            });
            for (o, &p) in out.chunks_exact_mut(8).zip(row) {
                let (r, g, b) = flat(p);
                let v = [lut[r as usize], lut[g as usize], lut[b as usize], 0x3c00];
                for (k, x) in v.iter().enumerate() {
                    o[k * 2..k * 2 + 2].copy_from_slice(&x.to_le_bytes());
                }
            }
        }
        _ => {}
    }
}

/// An f32 in [0, 1] as a half float.
pub(crate) fn half(x: f32) -> u16 {
    if x <= 0.0 {
        return 0;
    }
    let bits = x.to_bits();
    let exp = ((bits >> 23) & 0xff) as i32 - 127 + 15;
    if exp <= 0 {
        return 0;
    }
    let mant = (bits >> 13) & 0x3ff;
    ((exp as u32) << 10 | mant) as u16
}

impl Blend {
    fn new(host: &Host, size: (i32, i32)) -> windows::core::Result<Blend> {
        let compile = |entry: &str, target: &str| crate::hlsl::blob(&crate::hlsl::compile_for("modmenu", SOURCE, entry, target)?);
        let (vs, ps) = (compile("vs", "vs_5_1")?, compile("ps", "ps_5_1")?);
        // SAFETY: the blob's bytes, alive through the call; plain creations.
        unsafe {
            let bytes = std::slice::from_raw_parts(vs.GetBufferPointer().cast::<u8>(), vs.GetBufferSize());
            let root: ID3D12RootSignature = host.device.CreateRootSignature(0, bytes)?;
            let views: ID3D12DescriptorHeap = host.device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: 1,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })?;
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: size.0 as u64,
                Height: size.1 as u32,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            let mut texture: Option<ID3D12Resource> = None;
            host.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut texture)?;
            let texture = texture.ok_or_else(|| windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL))?;
            let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() } },
            };
            host.device.CreateShaderResourceView(Some(&texture), Some(&view), views.GetCPUDescriptorHandleForHeapStart());
            let mut b = Blend { root, vs, ps, psos: Vec::new(), views, texture, shader_side: false };
            // One pipeline now, so a refusal is known at once (the usual swap chain format).
            b.pso(host, DXGI_FORMAT_R8G8B8A8_UNORM).ok_or_else(|| windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL))?;
            Ok(b)
        }
    }

    /// The pipeline for a picture of `format`.
    fn pso(&mut self, host: &Host, format: DXGI_FORMAT) -> Option<ID3D12PipelineState> {
        if let Some((_, p)) = self.psos.iter().find(|(f, _)| *f == format) {
            return Some(p.clone());
        }
        // SAFETY: the blobs' bytes, alive through the call.
        let pso = unsafe {
            let code = |b: &ID3DBlob| D3D12_SHADER_BYTECODE { pShaderBytecode: b.GetBufferPointer(), BytecodeLength: b.GetBufferSize() };
            let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&self.root),
                VS: code(&self.vs),
                PS: code(&self.ps),
                SampleMask: u32::MAX,
                RasterizerState: D3D12_RASTERIZER_DESC { FillMode: D3D12_FILL_MODE_SOLID, CullMode: D3D12_CULL_MODE_NONE, ..Default::default() },
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                NumRenderTargets: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            desc.RTVFormats[0] = format;
            let rt = &mut desc.BlendState.RenderTarget[0];
            rt.BlendEnable = true.into();
            rt.SrcBlend = D3D12_BLEND_ONE;
            rt.DestBlend = D3D12_BLEND_INV_SRC_ALPHA;
            rt.BlendOp = D3D12_BLEND_OP_ADD;
            rt.SrcBlendAlpha = D3D12_BLEND_ONE;
            rt.DestBlendAlpha = D3D12_BLEND_INV_SRC_ALPHA;
            rt.BlendOpAlpha = D3D12_BLEND_OP_ADD;
            rt.LogicOp = D3D12_LOGIC_OP_NOOP;
            rt.RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8;
            let made: windows::core::Result<ID3D12PipelineState> = host.device.CreateGraphicsPipelineState(&desc);
            match made {
                Ok(p) => p,
                Err(e) => {
                    tracing::warn!(error = %e, format = format.0, "mod menu: no blending pipeline for this picture format");
                    return None;
                }
            }
        };
        self.psos.push((format, pso.clone()));
        Some(pso)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::modmenu::canvas::Rgba;

    #[test]
    fn the_copy_path_flattens_over_the_background() {
        let row = [0u32, Rgba::rgb(255, 0, 0).pm(), Rgba(0, 0, 255, 128).pm()];
        let mut out = [0u8; 12];
        convert(&row, DXGI_FORMAT_R8G8B8A8_UNORM, &mut out);
        assert_eq!(&out[0..4], &[13, 15, 21, 255]);
        assert_eq!(&out[4..8], &[255, 0, 0, 255]);
        assert_eq!(out[10], 128 + 10);
        convert(&row, DXGI_FORMAT_B8G8R8A8_UNORM, &mut out);
        assert_eq!(&out[4..8], &[0, 0, 255, 255]);
        let mut wide = [0u8; 24];
        convert(&row, DXGI_FORMAT_R16G16B16A16_FLOAT, &mut wide);
        assert_eq!(u16::from_le_bytes([wide[14], wide[15]]), 0x3c00);
        assert_eq!(u16::from_le_bytes([wide[8], wide[9]]), half(1.0));
        assert_eq!(half(1.0), 0x3c00);
    }
}
