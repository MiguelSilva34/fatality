//! Fatality's game window: its title, the frame rate in the title bar or not
//! (`VICTORY_CAPTION_STATS=0`: the title alone, exactly [`WINDOW_TITLE`]),
//! and its icon: the player's own game logo, read at run time from the game's
//! folder (`xbs_logo_150.png` and `xbs_logo_44.png` beside
//! `game_scarlett_master.exe`; `VICTORY_GAME_ICON=0`: Windows' default icon).
//! Nothing of the game is part of this program: without the files there is
//! simply no icon.
//!
//! Fatality is based on VIctory-Neo by KyleS98, itself based on VIctory by
//! Marvisak and its forks (GPL-3.0-or-later).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::{GENERIC_READ, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeHighQualityCubic,
    WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, GCLP_HICON, GCLP_HICONSM, GetSystemMetrics, HICON, ICON_BIG, ICON_SMALL,
    ICONINFO, PostMessageW, SM_CXSMICON, SetClassLongPtrW, SetWindowTextW, WM_SETICON,
};
use windows::core::{HSTRING, PCWSTR};

/// The game window's title.
pub const WINDOW_TITLE: &str = "Grand Theft Auto VI";

/// The name in the title bar before the frame rate.
pub const CAPTION_NAME: &str = "Fatality";

/// The folder of the title's executable, where its logos are.
static TITLE_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Says where the title's executable is (before its window is made).
pub fn set_title_dir(dir: &Path) {
    let _ = TITLE_DIR.set(dir.to_path_buf());
}

/// Whether the frame rate is put after the title in the title bar
/// (off by default: the title alone; `VICTORY_CAPTION_STATS=1` adds it; the F1 menu changes it).
pub fn caption_stats() -> &'static AtomicBool {
    static ON: OnceLock<AtomicBool> = OnceLock::new();
    ON.get_or_init(|| AtomicBool::new(std::env::var_os("VICTORY_CAPTION_STATS").is_some_and(|v| v == "1")))
}

/// The title bar's text: the title, then the frame rate while that is on.
pub fn caption(base: &str, stats: &str) -> String {
    if caption_stats().load(Ordering::Relaxed) && !stats.is_empty() {
        format!("{base} | {CAPTION_NAME} {stats}")
    } else {
        base.to_owned()
    }
}

fn icon_on() -> bool {
    std::env::var_os("VICTORY_GAME_ICON").is_none_or(|v| v != "0")
}

/// The logo files, the big icon's first: those of them that are there.
pub fn logo_files(dir: &Path) -> Vec<PathBuf> {
    ["xbs_logo_150.png", "xbs_logo_44.png"].iter().map(|n| dir.join(n)).filter(|p| p.is_file()).collect()
}

/// Gives a top-level window of the title its name and, from a thread of
/// ours (COM and the decoding stay off the title's thread), its icon.
pub fn brand_window(hwnd: usize) {
    let wide: Vec<u16> = WINDOW_TITLE.encode_utf16().chain(Some(0)).collect();
    // SAFETY: a window this thread just made; a terminated text.
    unsafe {
        let _ = SetWindowTextW(HWND(hwnd as *mut _), PCWSTR(wide.as_ptr()));
    }
    if !icon_on() {
        return;
    }
    let Some(dir) = TITLE_DIR.get().cloned() else { return };
    let _ = std::thread::Builder::new().name("fatality-icon".into()).spawn(move || {
        let files = logo_files(&dir);
        let (Some(big), small) = (files.first(), files.get(1).or(files.first())) else {
            tracing::info!(dir = %dir.display(), "no game logo beside the title: the window keeps Windows' icon");
            return;
        };
        // SAFETY: plain query.
        let small_size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
        let (Some(big), Some(small)) = (png_icon(big, 64), small.and_then(|s| png_icon(s, small_size))) else {
            tracing::warn!(dir = %dir.display(), "the game logo could not be read: no window icon");
            return;
        };
        let hwnd = HWND(hwnd as *mut _);
        // SAFETY: icons that live as long as the process; a posted message
        // carries no pointer, so the window's thread need not answer.
        unsafe {
            SetClassLongPtrW(hwnd, GCLP_HICON, big.0 as isize);
            SetClassLongPtrW(hwnd, GCLP_HICONSM, small.0 as isize);
            let _ = PostMessageW(Some(hwnd), WM_SETICON, WPARAM(ICON_BIG as usize), LPARAM(big.0 as isize));
            let _ = PostMessageW(Some(hwnd), WM_SETICON, WPARAM(ICON_SMALL as usize), LPARAM(small.0 as isize));
        }
        tracing::info!(dir = %dir.display(), "window icon: the game's logo");
    });
}

/// A `size` x `size` icon of the image at `path` (decoded by Windows' WIC).
/// The thread is put into COM's multithreaded apartment if it is in none.
pub fn png_icon(path: &Path, size: i32) -> Option<HICON> {
    let pixels = decode_bgra(path, size as u32)?;
    // SAFETY: a bitmap of our own size, filled from `pixels`, and freed
    // once the icon (which copies it) is made.
    unsafe {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let colour = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u8>(), pixels.len());
        let mask = CreateBitmap(size, size, 1, 1, None);
        let icon = CreateIconIndirect(&ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: colour,
        });
        let _ = DeleteObject(colour.into());
        let _ = DeleteObject(mask.into());
        icon.ok()
    }
}

/// The image at `path` scaled to `size` x `size`, as BGRA rows (alpha
/// opaque where the image has none).
pub fn decode_bgra(path: &Path, size: u32) -> Option<Vec<u8>> {
    // SAFETY: COM calls on interfaces this function holds; the buffer is ours.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let name = HSTRING::from(path.as_os_str());
        let decoder = factory
            .CreateDecoderFromFilename(&name, None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let scaler = factory.CreateBitmapScaler().ok()?;
        scaler.Initialize(&frame, size, size, WICBitmapInterpolationModeHighQualityCubic).ok()?;
        let converter = factory.CreateFormatConverter().ok()?;
        converter
            .Initialize(&scaler, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)
            .ok()?;
        let mut pixels = vec![0u8; (size * size * 4) as usize];
        converter.CopyPixels(std::ptr::null(), size * 4, &mut pixels).ok()?;
        Some(pixels)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_caption_is_the_title_alone_with_stats_off() {
        caption_stats().store(false, Ordering::Relaxed);
        assert_eq!(caption(WINDOW_TITLE, "30 fps"), "Grand Theft Auto VI");
        caption_stats().store(true, Ordering::Relaxed);
        assert_eq!(caption(WINDOW_TITLE, "30 fps"), "Grand Theft Auto VI | Fatality 30 fps");
        assert_eq!(caption(WINDOW_TITLE, ""), "Grand Theft Auto VI");
    }

    #[test]
    fn no_logo_files_in_an_empty_folder() {
        let dir = tempfile::tempdir().unwrap();
        assert!(logo_files(dir.path()).is_empty());
        std::fs::write(dir.path().join("xbs_logo_44.png"), b"x").unwrap();
        assert_eq!(logo_files(dir.path()), vec![dir.path().join("xbs_logo_44.png")]);
        // not an image: no icon, and no crash
        assert!(png_icon(&dir.path().join("xbs_logo_44.png"), 16).is_none());
    }
}
