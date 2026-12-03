//! The curtain (`crate::CURTAIN`): the picture covered in black, by copies of a black block of
//! 512 x 512 pixels over the back buffer (in the copy-destination state, as the F1 menu's).
//! The free roam mode (`FATALITY_FREEROAM=1`) plays the story's start behind it.

use std::sync::atomic::Ordering;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::{Host, HostList};

type Rgb = (u8, u8, u8);

fn pixel(format: DXGI_FORMAT, (r, g, b): Rgb) -> Option<Vec<u8>> {
    Some(match format {
        DXGI_FORMAT_R8G8B8A8_UNORM => vec![r, g, b, 0xff],
        DXGI_FORMAT_B8G8R8A8_UNORM => vec![b, g, r, 0xff],
        DXGI_FORMAT_R10G10B10A2_UNORM => {
            let c = |v: u8| u32::from(v) * 1023 / 255;
            (c(r) | c(g) << 10 | c(b) << 20 | 3 << 30).to_le_bytes().to_vec()
        }
        DXGI_FORMAT_R16G16B16A16_FLOAT => {
            let lin = |v: u8| {
                let s = f32::from(v) / 255.0;
                if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
            };
            [lin(r), lin(g), lin(b), 1.0].iter().flat_map(|&x| half(x).to_le_bytes()).collect()
        }
        _ => return None,
    })
}

fn half(x: f32) -> u16 {
    if x <= 0.0 {
        return 0;
    }
    let bits = x.to_bits();
    let exp = ((bits >> 23) & 0xff) as i32 - 127 + 15;
    if exp <= 0 {
        return 0;
    }
    ((exp as u32) << 10 | (bits >> 13) & 0x3ff) as u16
}

/// The part of box `[x, y, w, h]` placed at `(dx, dy)` that falls on a `width` x
/// `height` picture, and where it goes.
fn clip([sx, sy, sw, sh]: [u32; 4], (dx, dy): (i64, i64), (width, height): (u32, u32)) -> Option<(D3D12_BOX, u32, u32)> {
    let (w, h) = (i64::from(width), i64::from(height));
    let left = (-dx).max(0);
    let top = (-dy).max(0);
    let right = (i64::from(sw)).min(w - dx);
    let bottom = (i64::from(sh)).min(h - dy);
    if right <= left || bottom <= top {
        return None;
    }
    let part = D3D12_BOX {
        left: sx + left as u32,
        top: sy + top as u32,
        front: 0,
        right: sx + right as u32,
        bottom: sy + bottom as u32,
        back: 1,
    };
    Some((part, (dx + left) as u32, (dy + top) as u32))
}

const CURTAIN_SIDE: u32 = 512;

#[derive(Default)]
pub(super) struct Curtain {
    block: Option<(ID3D12Resource, DXGI_FORMAT, u32)>,
    loaded: bool,
    failed: bool,
}

// SAFETY: a free-threaded resource, used under the presenter's lock.
unsafe impl Send for Curtain {}

impl Curtain {
    pub(super) fn draw(&mut self, host: &Host, list: &HostList, back: &ID3D12Resource, (width, height): (u32, u32), format: DXGI_FORMAT) {
        if self.failed || !crate::CURTAIN.load(Ordering::Relaxed) {
            return;
        }
        let list = &list.list;
        if self.block.as_ref().is_none_or(|(_, f, _)| *f != format) {
            let Some(black) = pixel(format, (0, 0, 0)) else {
                self.failed = true;
                return;
            };
            let bpp = black.len() as u32;
            let pitch = (CURTAIN_SIDE * bpp).next_multiple_of(256);
            let size = u64::from(pitch) * u64::from(CURTAIN_SIDE);
            let Some((upload, at)) = host.upload_buffer(size) else {
                self.failed = true;
                return;
            };
            let mut bytes = vec![0u8; size as usize];
            for row in 0..CURTAIN_SIDE as usize {
                for col in 0..CURTAIN_SIDE as usize {
                    let o = row * pitch as usize + col * bpp as usize;
                    bytes[o..o + bpp as usize].copy_from_slice(&black);
                }
            }
            // SAFETY: a mapped upload buffer of `size` bytes, ours alone.
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), at, bytes.len()) };
            // The upload buffer itself is the block (read by the card from the upload heap).
            self.block = Some((upload, format, pitch));
            self.loaded = true;
        }
        let Some((block, _, pitch)) = &self.block else { return };
        // SAFETY: an open list and live resources; every copy is clipped to the picture.
        unsafe {
            let from = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(block),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: 0,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: CURTAIN_SIDE, Height: CURTAIN_SIDE, Depth: 1, RowPitch: *pitch },
                    },
                },
            };
            let to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(back),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            let mut y = 0;
            while y < height {
                let mut x = 0;
                while x < width {
                    if let Some((part, px, py)) = clip([0, 0, CURTAIN_SIDE, CURTAIN_SIDE], (i64::from(x), i64::from(y)), (width, height)) {
                        list.CopyTextureRegion(&to, px, py, 0, &from, Some(&part));
                    }
                    x += CURTAIN_SIDE;
                }
                y += CURTAIN_SIDE;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_are_clipped_to_the_picture() {
        // Off the left and the bottom of a 100x100 picture.
        let (b, x, y) = clip([0, 10, 50, 20], (-10, 90), (100, 100)).unwrap();
        assert_eq!((b.left, b.top, b.right, b.bottom, x, y), (10, 10, 50, 20, 0, 90));
        assert!(clip([0, 0, 10, 10], (100, 0), (100, 100)).is_none());
        assert_eq!(pixel(DXGI_FORMAT_R8G8B8A8_UNORM, (0, 0, 0)), Some(vec![0, 0, 0, 0xff]));
    }
}
