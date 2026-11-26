//! Which console the title runs on. Titles pick settings (resolution,
//! memory budgets) by it, so the user chooses; Series X unless told.

use std::sync::atomic::{AtomicBool, Ordering};

const GIB: usize = 1 << 30;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Console {
    #[default]
    SeriesX,
    SeriesS,
}

impl Console {
    /// Title memory in bytes: (GPU-optimal, standard). Series X in the
    /// advanced configuration; Series S has one range, counted as standard
    /// (7,776 MiB, the published console-mode figure).
    // shortcut: later system updates gave Series S titles more (amount not
    // published here); the title sizes nothing from this figure
    // (it goes by the device type), so update it if a title does.
    pub const fn title_memory(self) -> (usize, usize) {
        match self {
            Console::SeriesX => (10 * GIB, 7 * GIB / 2),
            Console::SeriesS => (0, 7_776 << 20),
        }
    }

    /// The GPU's pipe configuration, which the addresses of the XOR swizzle
    /// modes follow (textures the title's CPU reads or writes in one).
    /// From klbf-lab ee7081b / XTP (GPL-3.0).
    pub const fn pipes(self) -> fatality_formats::texture::Pipes {
        match self {
            Console::SeriesX => fatality_formats::texture::Pipes::SERIES_X,
            Console::SeriesS => fatality_formats::texture::Pipes::SERIES_S,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Console::SeriesX => "Xbox Series X",
            Console::SeriesS => "Xbox Series S",
        }
    }
}

static SERIES_S: AtomicBool = AtomicBool::new(false);

/// Set before the title starts.
pub fn set(console: Console) {
    SERIES_S.store(console == Console::SeriesS, Ordering::Relaxed);
}

pub fn current() -> Console {
    if SERIES_S.load(Ordering::Relaxed) {
        Console::SeriesS
    } else {
        Console::SeriesX
    }
}

/// Whether title memory is read or written through the pipe and bank XOR
/// swizzle modes (`_X`, `_T`): textures the title fills in one are uploaded,
/// and the layout library's copies and element offsets serve them
/// (`FATALITY_XOR_TEXTURES=1`; off by default).
///
/// Without it such textures are refused as before: their contents are not
/// uploaded, and the library's copies answer "not implemented". The
/// addressing (klbf-lab ee7081b / XTP, GPL-3.0) is checked against addrlib
/// in `fatality-formats`, but has not yet run against the title; the switch
/// keeps a wrong address from scrambling textures that today stay blank.
/// Textures copied back from the GPU into title memory (`texback.rs`,
/// `FATALITY_TEXTURE_BACK`) are opted into by that switch on its own.
pub fn xor_textures() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("FATALITY_XOR_TEXTURES").is_some_and(|v| v == "1");
        if on {
            tracing::info!("textures in the XOR swizzle modes are read and written in title memory (FATALITY_XOR_TEXTURES)");
        }
        on
    })
}
