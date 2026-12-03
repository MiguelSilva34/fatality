//! Diagnostics: the region census (`VICTORY_REGION_CENSUS=1`, off by
//! default; diagnostics builds only, nothing of it is in a release build).
//!
//! The frame line says how long refreshes, guards, askings, sends and the
//! card's passes take; this says in which memory. Regions, in the order an
//! address is looked up:
//! - **heap**: the shader-visible descriptor heaps the title places in its
//!   memory. In the game one of 38 MiB is placed at the reservation's base
//!   and covers all of its lead, so the "reservation lead" row stays 0 and
//!   the heap row is the lead; the parts line is the one that separates the
//!   10, 1 and 27 MiB parts;
//! - the title's **reservation** of 32-bit graphics memory (185 MiB in the
//!   game: 10 MiB GPU-read-only, 1, 27 and 47 MiB write-combined, 100 MiB
//!   cached), cut as the title asked for it: **lead**, everything before
//!   the write-combined part with the highest address; **wc**, that part;
//!   **cached**, everything behind it. With nothing told, a reservation of
//!   185 MiB is taken as 38 / 47 / 100 ("split assumed"), another size as
//!   all lead;
//! - the **pool**: the largest committed, write-combined allocation of
//!   1 GiB or more that is not a placeholder;
//! - the **arena**: the first placeholder of 4 GiB or more with a GPU
//!   protection bit (the run's first 16 GiB placeholder has none, and is not
//!   it);
//! - **other views**: the title's other placeholders;
//! - **other**: everything else (other watched memory).
//!
//! What is counted per region, per frame: faults the guards opened and
//! stores done beside them; guard calls, blocks made read-only and their
//! times; kernel askings, the KiB asked, the 4 KiB pages found and the time;
//! refresh steps (known to copy nothing, copied, across a region's edge),
//! the bytes refreshed and the steps' time; runs sent up to the card's
//! copies, hash and compare passes, and the time recording them; the
//! submissions' copies and fills.
//!
//! Estimates (the census lines say which numbers are shares):
//! - a flush's wall time ("refreshes" of the frame line) is shared by the
//!   threads' step time per region; the submission's asking by the time of
//!   the askings in it per region; an asking's time by the KiB asked; a
//!   protection change's by the blocks; the time recording sends by their
//!   bytes, of passes by their number (each pass by its bytes, a hash pass
//!   by its pieces);
//! - steps, guard calls and passes are counted in the region of their first
//!   byte (`across` says how many steps cross an edge); the time of one that
//!   crosses an edge is shared by the bytes it refreshed per region and part
//!   (by its range's own bytes when it copied nothing; a guard call's by its
//!   range's bytes); bytes and hash pieces are cut at every edge, exactly.
//! - the time recording sends and passes is read before anything of theirs
//!   is counted: the census's own work there is outside what it shares.
//!
//! With the switch off nothing is kept: every hook is one relaxed load (the
//! layout's hooks also one look at a `Once`), no clock is read, no line said.
//!
//! After SandBar-developer/VIctory-SandBar 77722f79 (refreshes and guards by
//! region, the "elsewhere" buckets) and d8275266 (the copy counter),
//! GPL-3.0: the ideas only, SandBar's is tied to its pool mirror.
//!
//! Three hooks run in the vectored exception handler (`watch`'s faults):
//! there only relaxed atomics and `copystat`'s bank are touched; the
//! layout is read without a lock (a reader during a change may place one
//! event wrongly at load time).

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

const MIB: usize = 1 << 20;
const GIB: usize = 1 << 30;
/// The guards' block (`crate::watch`'s page).
const BLOCK: usize = crate::watch::PAGE;
/// The console's write-combined protection bit.
const WRITE_COMBINED: u32 = 0x400;
/// The console's GPU protection bits an arena asks with (SandBar's test).
const GPU_BITS: u32 = 0xf800;
/// GPU read-only and writable bits (as `xmem` reads them), for the names of
/// the reservation's parts.
const GPU_READ_ONLY: u32 = 0x1000 | 0x4000 | 0x8000;
const GPU_WRITABLE: u32 = 0x2000 | 0x1_0000;

/// Where an address lies.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Region {
    Heap,
    ReservationLead,
    ReservationWc,
    ReservationCached,
    Pool,
    Arena,
    OtherView,
    OtherWatched,
}

const REGIONS: usize = 8;

impl Region {
    const ALL: [Region; REGIONS] = [
        Region::Heap,
        Region::ReservationLead,
        Region::ReservationWc,
        Region::ReservationCached,
        Region::Pool,
        Region::Arena,
        Region::OtherView,
        Region::OtherWatched,
    ];

    /// Its name in the lines.
    fn name(self) -> &'static str {
        match self {
            Region::Heap => "heap",
            Region::ReservationLead => "reservation lead",
            Region::ReservationWc => "wc",
            Region::ReservationCached => "cached",
            Region::Pool => "pool",
            Region::Arena => "arena",
            Region::OtherView => "other views",
            Region::OtherWatched => "other",
        }
    }
}

/// What is counted.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    /// Faults the guards opened (locked and unlocked), stores done beside
    /// the guard (`crate::titlewrite`), and the locked opens' time.
    FaultsOpened,
    FaultStores,
    FaultNs,
    /// `watch::guard` calls, blocks made read-only, the protection changes'
    /// time (shared by blocks), the guard calls' time.
    GuardCalls,
    GuardBlocks,
    ProtectNs,
    GuardNs,
    /// Kernel askings (by their first byte), bytes asked, 4 KiB pages found
    /// written, their time (shared by bytes), and the time of the
    /// submission's own asking (shared by the askings' time in it).
    Askings,
    AskBytes,
    AskPages,
    AskNs,
    AskNsSubmit,
    /// Refresh steps, those known to copy nothing, those that copied, those
    /// across an edge; bytes refreshed; the steps' time on all threads, the
    /// guards' time inside them, and the flushes' wall time (shared).
    Steps,
    StepsNothing,
    StepsCopied,
    StepsAcross,
    RefreshBytes,
    StepNs,
    StepGuardNs,
    StepWallNs,
    /// Runs sent up to the card's copies, their bytes, and the time taking
    /// and recording them (shared by bytes).
    SendRuns,
    SendBytes,
    SendNs,
    /// The card's hash passes, their pieces, compare passes, and the time
    /// recording them (shared by passes).
    HashPasses,
    HashPieces,
    ComparePasses,
    PassNs,
    /// The submissions' fills (by source), their bytes, copies and fills
    /// left to the card, copies (by source and by destination).
    Fills,
    FillBytes,
    FillsOnCard,
    Copies,
    CopyBytes,
    CopiesInto,
    CopyIntoBytes,
}

const KINDS: usize = 34;

/// How a counter is shown: milliseconds, KiB, MB of 10^6 bytes (as the
/// frame line and `copystat`'s lines say MB).
#[derive(Clone, Copy)]
enum Unit {
    Count,
    Ms,
    Kb,
    Mb,
}

/// Each counter's key in the lines, in [`Kind`]'s order.
const KEYS: [(&str, Unit); KINDS] = [
    ("faults", Unit::Count),
    ("stores", Unit::Count),
    ("fault_ms", Unit::Ms),
    ("guards", Unit::Count),
    ("blocks", Unit::Count),
    ("protect_ms", Unit::Ms),
    ("guard_ms", Unit::Ms),
    ("askings", Unit::Count),
    ("ask_kb", Unit::Kb),
    ("pages", Unit::Count),
    ("ask_ms", Unit::Ms),
    ("ask_submit_ms", Unit::Ms),
    ("steps", Unit::Count),
    ("nothing", Unit::Count),
    ("copied", Unit::Count),
    ("across", Unit::Count),
    ("mb", Unit::Mb),
    ("ms_all", Unit::Ms),
    ("guard_in_steps_ms", Unit::Ms),
    ("ms_submit", Unit::Ms),
    ("send_runs", Unit::Count),
    ("send_mb", Unit::Mb),
    ("send_ms", Unit::Ms),
    ("hash", Unit::Count),
    ("pieces", Unit::Count),
    ("compare", Unit::Count),
    ("pass_ms", Unit::Ms),
    ("fills", Unit::Count),
    ("fill_kb", Unit::Kb),
    ("fills_on_card", Unit::Count),
    ("copies", Unit::Count),
    ("copy_kb", Unit::Kb),
    ("copies_into", Unit::Count),
    ("copy_into_kb", Unit::Kb),
];

/// The reservation's own parts counted (of the first reservation).
const PARTS: usize = 8;
/// Rows of counters: the regions, then the parts.
const ROWS: usize = REGIONS + PARTS;
const SLOTS: usize = ROWS * KINDS;
/// Sets of counters (as `copystat`'s): some 14 threads count.
const BANKS: usize = 32;
const HEAPS: usize = 16;
const RESERVATIONS: usize = 4;
const VIEWS: usize = 64;
/// A hash pass's piece (`crate::shadow`'s: 64 KiB of title memory, cut at
/// multiples of 64 KiB).
const PIECE: usize = 64 << 10;
/// One pass's weight, shared over the regions its bytes lie in.
const PASS: u64 = 1 << 16;

/// Per row (regions, then parts).
type Weights = [u64; ROWS];
/// Counters taken, per row.
type Totals = [[u64; KINDS]; ROWS];

// ---------------------------------------------------------------- switch

static ON: AtomicBool = AtomicBool::new(false);

/// Whether the census counts (set once at start-up: the first look may be
/// in the fault handler, which reads no environment).
#[inline]
pub(crate) fn on() -> bool {
    ON.load(Relaxed)
}

/// The switch from its value and the shared experimental switch's: on for
/// `1` only; any other value of its own wins over the experimental one.
fn switch_on(census: Option<&str>, experimental: Option<&str>) -> bool {
    match census.map(str::trim) {
        Some("1") => true,
        Some(_) => false,
        None => experimental.map(str::trim) == Some("1"),
    }
}

/// Reads the switch, once: from the layout's first hook (the title's first
/// allocation, before the host is made) or where the host is made. Never in
/// the fault handler.
fn start() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let census = std::env::var("VICTORY_REGION_CENSUS").ok();
        // (No shared experimental switch exists yet: when one does, it is
        // passed here.)
        if switch_on(census.as_deref(), None) {
            ON.store(true, Relaxed);
        }
    });
}

/// Where the host is made: the switch, and the start-up line when on.
pub(crate) fn announce() {
    start();
    static SAID: std::sync::Once = std::sync::Once::new();
    if on() {
        SAID.call_once(|| {
            tracing::info!(
                "region census (VICTORY_REGION_CENSUS=1): refreshes, guards, askings, sends, passes and fills are counted \
                 by memory region (diagnostics build)"
            );
        });
    }
}

/// Turns the census on as `VICTORY_REGION_CENSUS=1` does (for tests of other
/// crates, which cannot set the variable before another test reads it).
#[doc(hidden)]
pub fn turn_on() {
    ON.store(true, Relaxed);
}

// ---------------------------------------------------------------- layout

/// `[start, end)`; empty while `end` is 0.
struct Span {
    start: AtomicUsize,
    end: AtomicUsize,
}

impl Span {
    const fn new() -> Span {
        Span {
            start: AtomicUsize::new(0),
            end: AtomicUsize::new(0),
        }
    }

    fn get(&self) -> (usize, usize) {
        (self.start.load(Relaxed), self.end.load(Relaxed))
    }

    fn set(&self, start: usize, end: usize) {
        self.end.store(0, Relaxed);
        self.start.store(start, Relaxed);
        self.end.store(end, Relaxed);
    }

    fn clear(&self) {
        self.end.store(0, Relaxed);
        self.start.store(0, Relaxed);
    }

    fn used(&self) -> bool {
        self.end.load(Relaxed) != 0
    }

    fn has(&self, at: usize) -> bool {
        let (start, end) = self.get();
        start <= at && at < end
    }
}

/// A part of a reservation as the title asked for it: offsets, protection.
struct Part {
    span: Span,
    asked: AtomicU32,
}

/// How a reservation's split is known.
const NOTHING_TOLD: u32 = 0;
const TOLD: u32 = 1;
const ASSUMED: u32 = 2;

struct Reservation {
    span: Span,
    /// The write-combined part, absolute (`(end, end)`: all lead).
    wc: Span,
    how: AtomicU32,
    parts: [Part; PARTS],
}

impl Reservation {
    const fn new() -> Reservation {
        Reservation {
            span: Span::new(),
            wc: Span::new(),
            how: AtomicU32::new(NOTHING_TOLD),
            parts: [const {
                Part {
                    span: Span::new(),
                    asked: AtomicU32::new(0),
                }
            }; PARTS],
        }
    }

    /// The cut from the parts told, or the fallback.
    fn settle(&self) {
        let (start, end) = self.span.get();
        let wc = self
            .parts
            .iter()
            .filter(|p| p.span.used() && p.asked.load(Relaxed) & WRITE_COMBINED != 0)
            .map(|p| p.span.get())
            .max_by_key(|&(from, _)| from);
        let told = self.parts.iter().any(|p| p.span.used());
        let (cut, how) = match wc {
            Some((from, to)) => ((start + from, start + to), TOLD),
            None if told => ((end, end), TOLD),
            None if end - start == 185 * MIB => ((start + 38 * MIB, start + 85 * MIB), ASSUMED),
            None => ((end, end), NOTHING_TOLD),
        };
        self.wc.set(cut.0, cut.1);
        self.how.store(how, Relaxed);
    }

    fn clear(&self) {
        self.span.clear();
        self.wc.clear();
        self.how.store(NOTHING_TOLD, Relaxed);
        for p in &self.parts {
            p.span.clear();
        }
    }
}

/// What the census knows of the title's memory. Read without a lock;
/// changed under `writing`.
pub(crate) struct Layout {
    heaps: [Span; HEAPS],
    reservations: [Reservation; RESERVATIONS],
    pool: Span,
    arena: Span,
    views: [Span; VIEWS],
    /// Slots of each kind ever used (the looks go no further).
    heaps_seen: AtomicUsize,
    reservations_seen: AtomicUsize,
    views_seen: AtomicUsize,
    /// What could not be kept, no slot being free: heaps, reservations,
    /// placeholders, parts (their events land in another region).
    lost: [AtomicU32; 4],
    /// The largest committed write-combined allocation seen (for the layout
    /// line when there is no pool).
    largest_wc: AtomicUsize,
    writing: Mutex<()>,
    changed: AtomicBool,
}

const LOST_HEAPS: usize = 0;
const LOST_RESERVATIONS: usize = 1;
const LOST_VIEWS: usize = 2;
const LOST_PARTS: usize = 3;

/// The first free slot of `slots`, its number of slots ever used raised to
/// cover it; `lost` counted when there is none.
fn free_slot<'a, T>(slots: &'a [T], used: impl Fn(&T) -> bool, seen: &AtomicUsize, lost: &AtomicU32) -> Option<&'a T> {
    let Some(i) = slots.iter().position(|s| !used(s)) else {
        lost.fetch_add(1, Relaxed);
        return None;
    };
    seen.fetch_max(i + 1, Relaxed);
    Some(&slots[i])
}

impl Layout {
    pub(crate) const fn new() -> Layout {
        Layout {
            heaps: [const { Span::new() }; HEAPS],
            reservations: [const { Reservation::new() }; RESERVATIONS],
            pool: Span::new(),
            arena: Span::new(),
            views: [const { Span::new() }; VIEWS],
            heaps_seen: AtomicUsize::new(0),
            reservations_seen: AtomicUsize::new(0),
            views_seen: AtomicUsize::new(0),
            lost: [const { AtomicU32::new(0) }; 4],
            largest_wc: AtomicUsize::new(0),
            writing: Mutex::new(()),
            changed: AtomicBool::new(false),
        }
    }

    fn write(&self) -> std::sync::MutexGuard<'_, ()> {
        self.writing.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The slots ever used.
    fn heaps(&self) -> &[Span] {
        &self.heaps[..self.heaps_seen.load(Relaxed).min(HEAPS)]
    }

    fn reservations(&self) -> &[Reservation] {
        &self.reservations[..self.reservations_seen.load(Relaxed).min(RESERVATIONS)]
    }

    fn views(&self) -> &[Span] {
        &self.views[..self.views_seen.load(Relaxed).min(VIEWS)]
    }

    /// The region that holds `at`.
    pub(crate) fn of(&self, at: usize) -> Region {
        if self.heaps().iter().any(|h| h.has(at)) {
            return Region::Heap;
        }
        for r in self.reservations() {
            if r.span.has(at) {
                let (wc_start, wc_end) = r.wc.get();
                return if at < wc_start {
                    Region::ReservationLead
                } else if at < wc_end {
                    Region::ReservationWc
                } else {
                    Region::ReservationCached
                };
            }
        }
        if self.pool.has(at) {
            Region::Pool
        } else if self.arena.has(at) {
            Region::Arena
        } else if self.views().iter().any(|v| v.has(at)) {
            Region::OtherView
        } else {
            Region::OtherWatched
        }
    }

    /// The part of the first reservation that holds `at`, as the title told
    /// it.
    pub(crate) fn part(&self, at: usize) -> Option<usize> {
        let r = &self.reservations[0];
        let (start, _) = r.span.get();
        if !r.span.has(at) {
            return None;
        }
        let offset = at - start;
        r.parts.iter().position(|p| p.span.has(offset))
    }

    /// The first edge of any region or part after `at` (`usize::MAX`: none).
    fn edge_after(&self, at: usize) -> usize {
        let mut edge = usize::MAX;
        let mut see = |e: usize| {
            if e > at && e < edge {
                edge = e;
            }
        };
        let spans = self
            .heaps()
            .iter()
            .chain([&self.pool, &self.arena])
            .chain(self.views())
            .chain(self.reservations().iter().flat_map(|r| [&r.span, &r.wc]));
        for s in spans.filter(|s| s.used()) {
            let (a, b) = s.get();
            see(a);
            see(b);
        }
        let r = &self.reservations[0];
        if r.span.used() {
            let (base, _) = r.span.get();
            for p in r.parts.iter().filter(|p| p.span.used()) {
                let (a, b) = p.span.get();
                see(base + a);
                see(base + b);
            }
        }
        edge
    }

    /// `f(region, part, bytes)` for each piece of `[from, to)`, cut at every
    /// edge.
    pub(crate) fn split(&self, from: usize, to: usize, mut f: impl FnMut(Region, Option<usize>, usize)) {
        let mut at = from;
        while at < to {
            let next = self.edge_after(at).min(to);
            f(self.of(at), self.part(at), next - at);
            at = next;
        }
    }

    /// The title reserved or allocated `[at, at + size)` (`xmem`'s
    /// `XMemVirtualAlloc`).
    fn reserved(&self, at: usize, size: usize, asked: u32, low32: bool, committed: bool, placeholder: bool) {
        if at == 0 || size == 0 {
            return;
        }
        let _writing = self.write();
        if low32 && !committed {
            let Some(r) =
                free_slot(&self.reservations, |r| r.span.used(), &self.reservations_seen, &self.lost[LOST_RESERVATIONS])
            else {
                self.changed.store(true, Relaxed);
                return;
            };
            r.clear();
            r.span.set(at, at + size);
            r.settle();
        } else if committed && !placeholder && asked & WRITE_COMBINED != 0 {
            self.largest_wc.fetch_max(size, Relaxed);
            let (start, end) = self.pool.get();
            if size < GIB || (self.pool.used() && end - start >= size) {
                return;
            }
            self.pool.set(at, at + size);
        } else if placeholder {
            if size >= 4 * GIB && asked & GPU_BITS != 0 && !self.arena.used() {
                self.arena.set(at, at + size);
            } else if let Some(v) = free_slot(&self.views, Span::used, &self.views_seen, &self.lost[LOST_VIEWS]) {
                v.set(at, at + size);
            }
            // (Not kept: said in the layout line.)
        } else {
            return;
        }
        self.changed.store(true, Relaxed);
    }

    /// The title made `[base, base + size)` of a placeholder it split into
    /// memory of protection `asked`.
    fn part_told(&self, base: usize, size: usize, asked: u32) {
        let _writing = self.write();
        let Some(r) = self.reservations().iter().find(|r| r.span.has(base)) else {
            return;
        };
        let (start, end) = r.span.get();
        let (from, to) = (base - start, (base + size).min(end) - start);
        let slot = r
            .parts
            .iter()
            .find(|p| p.span.used() && p.span.get().0 == from)
            .or_else(|| r.parts.iter().find(|p| !p.span.used()));
        let Some(p) = slot else {
            self.lost[LOST_PARTS].fetch_add(1, Relaxed);
            self.changed.store(true, Relaxed);
            return;
        };
        p.asked.store(asked, Relaxed);
        p.span.set(from, to);
        r.settle();
        self.changed.store(true, Relaxed);
    }

    /// The title freed what began at `at`: released it (`released`), or only
    /// gave back its memory (a decommit), which leaves the layout as it is.
    fn freed(&self, at: usize, released: bool) {
        if !released {
            return;
        }
        let _writing = self.write();
        let mut changed = false;
        for r in self.reservations().iter().filter(|r| r.span.used() && r.span.get().0 == at) {
            r.clear();
            changed = true;
        }
        for s in std::iter::once(&self.pool).chain(std::iter::once(&self.arena)).chain(self.views()) {
            if s.used() && s.get().0 == at {
                s.clear();
                changed = true;
            }
        }
        if changed {
            self.changed.store(true, Relaxed);
        }
    }

    fn heap_made(&self, start: usize, end: usize) {
        let _writing = self.write();
        if let Some(h) = free_slot(&self.heaps, Span::used, &self.heaps_seen, &self.lost[LOST_HEAPS]) {
            h.set(start, end);
        }
        self.changed.store(true, Relaxed);
    }

    fn heap_gone(&self, start: usize) {
        let _writing = self.write();
        if let Some(h) = self.heaps().iter().find(|h| h.used() && h.get().0 == start) {
            h.clear();
            self.changed.store(true, Relaxed);
        }
    }

    /// The first reservation's parts as told: offset, bytes, protection,
    /// row (in address order).
    fn parts(&self) -> Vec<(usize, usize, u32, usize)> {
        let r = &self.reservations[0];
        let mut parts: Vec<_> = r
            .parts
            .iter()
            .enumerate()
            .filter(|(_, p)| p.span.used())
            .map(|(i, p)| {
                let (a, b) = p.span.get();
                (a, b - a, p.asked.load(Relaxed), REGIONS + i)
            })
            .collect();
        parts.sort_unstable();
        parts
    }

    /// The reservation at `base`: bytes of its lead, wc and cached parts,
    /// and how the cut is known.
    fn cut(&self, base: usize) -> Option<([usize; 3], u32)> {
        let r = self.reservations.iter().find(|r| r.span.used() && r.span.get().0 == base)?;
        let (start, end) = r.span.get();
        let (wc_start, wc_end) = r.wc.get();
        Some(([wc_start - start, wc_end - wc_start, end - wc_end], r.how.load(Relaxed)))
    }

    /// The layout line.
    fn text(&self) -> String {
        let mut s = String::from("region census layout: ");
        let heaps: Vec<String> = self
            .heaps()
            .iter()
            .filter(|h| h.used())
            .map(|h| {
                let (a, b) = h.get();
                format!("{a:#x}+{}", mib(b - a))
            })
            .collect();
        let _ = write!(s, "heaps {}", if heaps.is_empty() { "none".into() } else { heaps.join(", ") });
        for r in self.reservations().iter().filter(|r| r.span.used()) {
            let (start, end) = r.span.get();
            let _ = write!(s, "; reservation {start:#x} {}", mib(end - start));
            let how = r.how.load(Relaxed);
            if how == TOLD {
                let mut parts: Vec<(usize, usize, u32)> = r
                    .parts
                    .iter()
                    .filter(|p| p.span.used())
                    .map(|p| {
                        let (a, b) = p.span.get();
                        (a, b, p.asked.load(Relaxed))
                    })
                    .collect();
                parts.sort_unstable();
                let named: Vec<String> = parts
                    .iter()
                    .map(|&(a, b, asked)| format!("{} {}", mib_number(b - a), part_name(asked, start + a >= r.wc.get().1)))
                    .collect();
                let _ = write!(s, ", parts {} (as the title asked)", named.join(" / "));
            }
            let (wc_start, wc_end) = r.wc.get();
            let _ = write!(
                s,
                ", lead {} / wc {} / cached {}{}",
                mib_number(wc_start - start),
                mib_number(wc_end - wc_start),
                mib_number(end - wc_end),
                match how {
                    TOLD => "",
                    ASSUMED => " (split assumed)",
                    _ => " (nothing told: all lead)",
                }
            );
        }
        if !self.reservations().iter().any(|r| r.span.used()) {
            s.push_str("; reservation none");
        }
        let (a, b) = self.pool.get();
        if self.pool.used() {
            let _ = write!(s, "; pool {a:#x} {}", mib(b - a));
        } else {
            let _ = write!(s, "; pool none, largest write-combined allocation {}", mib(self.largest_wc.load(Relaxed)));
        }
        let (a, b) = self.arena.get();
        if self.arena.used() {
            let _ = write!(s, "; arena {a:#x} {}", mib(b - a));
        } else {
            s.push_str("; arena none");
        }
        let views = self.views().iter().filter(|v| v.used()).count();
        let _ = write!(s, "; {views} other placeholders");
        let [heaps, reservations, views, parts] = [LOST_HEAPS, LOST_RESERVATIONS, LOST_VIEWS, LOST_PARTS].map(|i| self.lost[i].load(Relaxed));
        let _ = write!(
            s,
            "; not kept: {heaps} heaps, {reservations} reservations, {views} placeholders, {parts} parts"
        );
        s
    }
}

/// A part's name from its protection (`cached_side`: it lies behind the
/// write-combined part).
fn part_name(asked: u32, cached_side: bool) -> &'static str {
    if asked & WRITE_COMBINED != 0 {
        "wc"
    } else if asked & GPU_READ_ONLY != 0 && asked & GPU_WRITABLE == 0 {
        "ro"
    } else if cached_side {
        "cached"
    } else {
        "plain"
    }
}

fn mib_number(bytes: usize) -> String {
    if bytes.is_multiple_of(MIB) {
        format!("{}", bytes / MIB)
    } else {
        format!("{:.2}", bytes as f64 / MIB as f64)
    }
}

fn mib(bytes: usize) -> String {
    if bytes >= 4 * GIB && bytes.is_multiple_of(GIB) {
        format!("{} GiB", bytes / GIB)
    } else {
        format!("{} MiB", mib_number(bytes))
    }
}

// ---------------------------------------------------------------- counters

#[repr(align(64))]
struct Bank([AtomicU64; SLOTS]);

/// The heaviest frame since the last line.
struct Heaviest {
    frames: u64,
    sum: u64,
    split: [u64; REGIONS],
}

/// Refresh steps that copied in other views and other memory, by 64 MiB:
/// the first address seen, steps, bytes, nanoseconds.
#[derive(Default, Clone, Copy)]
struct Bucket {
    first: usize,
    steps: u64,
    bytes: u64,
    ns: u64,
}

pub(crate) struct Census {
    layout: Layout,
    banks: [Bank; BANKS],
    /// Bytes refreshed in this frame, per region.
    frame: [AtomicU64; REGIONS],
    heaviest: Mutex<Heaviest>,
    elsewhere: Mutex<BTreeMap<usize, Bucket>>,
}

/// The game's.
static LIVE: Census = Census::new();

/// This thread's set of counters.
#[inline]
fn bank() -> usize {
    crate::copystat::bank()
}

impl Census {
    const fn new() -> Census {
        Census {
            layout: Layout::new(),
            banks: [const { Bank([const { AtomicU64::new(0) }; SLOTS]) }; BANKS],
            frame: [const { AtomicU64::new(0) }; REGIONS],
            heaviest: Mutex::new(Heaviest {
                frames: 0,
                sum: 0,
                split: [0; REGIONS],
            }),
            elsewhere: Mutex::new(BTreeMap::new()),
        }
    }

    #[inline]
    fn add_row(&self, bank: usize, row: usize, kind: Kind, n: u64) {
        if n != 0 {
            self.banks[bank % BANKS].0[row * KINDS + kind as usize].fetch_add(n, Relaxed);
        }
    }

    /// `n` of `kind` at `at` (its region, and its part of the reservation).
    fn add_at(&self, bank: usize, kind: Kind, at: usize, n: u64) {
        self.add_row(bank, self.layout.of(at) as usize, kind, n);
        if let Some(p) = self.layout.part(at) {
            self.add_row(bank, REGIONS + p, kind, n);
        }
    }

    /// The bytes of `[from, to)` divided by `per` into `kind`, cut at the
    /// edges; their weights added to `w`.
    fn add_range(&self, bank: usize, kind: Kind, from: usize, to: usize, per: usize, mut w: Option<&mut Weights>) {
        self.layout.split(from, to, |region, part, bytes| {
            let n = (bytes / per) as u64;
            self.add_row(bank, region as usize, kind, n);
            if let Some(w) = w.as_deref_mut() {
                w[region as usize] += n;
            }
            if let Some(p) = part {
                self.add_row(bank, REGIONS + p, kind, n);
                if let Some(w) = w.as_deref_mut() {
                    w[REGIONS + p] += n;
                }
            }
        });
    }

    /// Every row's `w` into `kind`.
    fn add_rows(&self, bank: usize, kind: Kind, w: &Weights) {
        for (row, &n) in w.iter().enumerate() {
            self.add_row(bank, row, kind, n);
        }
    }

    /// `[from, to)`'s bytes per row (regions and parts).
    fn range_weights(&self, from: usize, to: usize) -> Weights {
        let mut w = [0; ROWS];
        self.layout.split(from, to, |region, part, bytes| {
            w[region as usize] += bytes as u64;
            if let Some(p) = part {
                w[REGIONS + p] += bytes as u64;
            }
        });
        w
    }

    /// Ranges `[base + a, base + b)`: per row, how many begin there (into
    /// `runs`) and their bytes (into `bytes`). One look when they all lie
    /// between two edges (a copy inside one region, nearly always);
    /// otherwise a region is looked up again only past an edge.
    fn ranges(&self, base: usize, ranges: impl Iterator<Item = (usize, usize)> + Clone, runs: &mut Weights, bytes: &mut Weights) {
        let (mut lo, mut hi, mut n, mut total) = (usize::MAX, 0, 0u64, 0u64);
        for (a, b) in ranges.clone().filter(|&(a, b)| a < b) {
            (lo, hi) = (lo.min(a), hi.max(b));
            n += 1;
            total += (b - a) as u64;
        }
        if n == 0 {
            return;
        }
        let (lo, hi) = (base + lo, base + hi);
        if self.layout.edge_after(lo) >= hi {
            let row = self.layout.of(lo) as usize;
            runs[row] += n;
            bytes[row] += total;
            if let Some(p) = self.layout.part(lo) {
                runs[REGIONS + p] += n;
                bytes[REGIONS + p] += total;
            }
            return;
        }
        // (since, until, row, part): the stretch between two edges looked up
        // last; its region and part hold all through it.
        let mut stretch = (usize::MAX, 0, 0, None);
        for (a, b) in ranges {
            let (mut at, end, mut first) = (base + a, base + b, 1);
            while at < end {
                if at < stretch.0 || at >= stretch.1 {
                    stretch = (at, self.layout.edge_after(at), self.layout.of(at) as usize, self.layout.part(at));
                }
                let next = stretch.1.min(end);
                let n = (next - at) as u64;
                runs[stretch.2] += first;
                bytes[stretch.2] += n;
                if let Some(p) = stretch.3 {
                    runs[REGIONS + p] += first;
                    bytes[REGIONS + p] += n;
                }
                first = 0;
                at = next;
            }
        }
    }

    /// `ns` shared into `kind` by `w`.
    fn share_into(&self, bank: usize, kind: Kind, ns: u64, w: &Weights) {
        for (row, n) in share(ns, w).into_iter().enumerate() {
            self.add_row(bank, row, kind, n);
        }
    }

    /// `kind` per row as it is now, all sets together.
    fn rows(&self, kind: Kind) -> Weights {
        std::array::from_fn(|row| self.banks.iter().map(|b| b.0[row * KINDS + kind as usize].load(Relaxed)).sum())
    }

    /// Every counter, all sets together, from now on 0.
    fn take(&self) -> Totals {
        let mut t = [[0; KINDS]; ROWS];
        for b in &self.banks {
            for (i, c) in b.0.iter().enumerate() {
                t[i / KINDS][i % KINDS] += c.swap(0, Relaxed);
            }
        }
        t
    }

    /// Bytes refreshed, `[from, to)` each: counted, and returned per row.
    fn refreshed(&self, bank: usize, runs: impl Iterator<Item = (usize, usize)> + Clone) -> Weights {
        let (mut n, mut bytes) = ([0; ROWS], [0; ROWS]);
        self.ranges(0, runs, &mut n, &mut bytes);
        self.add_rows(bank, Kind::RefreshBytes, &bytes);
        for (r, &b) in bytes.iter().take(REGIONS).enumerate() {
            if b != 0 {
                self.frame[r].fetch_add(b, Relaxed);
            }
        }
        bytes
    }

    fn fault_opened(&self, bank: usize, at: usize, ns: u64) {
        self.add_at(bank, Kind::FaultsOpened, at, 1);
        self.add_at(bank, Kind::FaultNs, at, ns);
    }

    fn protected(&self, bank: usize, from: usize, to: usize, ns: u64) {
        let mut w = [0; ROWS];
        self.add_range(bank, Kind::GuardBlocks, from, to, BLOCK, Some(&mut w));
        self.share_into(bank, Kind::ProtectNs, ns, &w);
    }

    fn kernel_asked(&self, bank: usize, from: usize, to: usize, found: &[usize], ns: u64) {
        self.add_at(bank, Kind::Askings, from, 1);
        let mut w = [0; ROWS];
        self.add_range(bank, Kind::AskBytes, from, to, 1, Some(&mut w));
        self.share_into(bank, Kind::AskNs, ns, &w);
        // In address order: looked up again only past an edge.
        let (mut row, mut part, mut until, mut since) = (0, None, 0, usize::MAX);
        let (mut n, mut n_part) = (0u64, 0u64);
        for &at in found {
            if at < since || at >= until {
                self.add_row(bank, row, Kind::AskPages, n);
                if let Some(p) = part {
                    self.add_row(bank, REGIONS + p, Kind::AskPages, n_part);
                }
                (row, part, since, until) = (self.layout.of(at) as usize, self.layout.part(at), at, self.layout.edge_after(at));
                (n, n_part) = (0, 0);
            }
            n += 1;
            n_part += 1;
        }
        self.add_row(bank, row, Kind::AskPages, n);
        if let Some(p) = part {
            self.add_row(bank, REGIONS + p, Kind::AskPages, n_part);
        }
    }

    /// For work over `[from, to)` that crosses an edge: the weights its time
    /// is shared by, the bytes it refreshed (`refreshed`) or else its
    /// range's bytes. `None` when it lies between two edges.
    fn across(&self, from: usize, to: usize, refreshed: Option<&Weights>) -> Option<Weights> {
        if to <= from || self.layout.edge_after(from) >= to {
            return None;
        }
        Some(match refreshed {
            Some(w) if w[..REGIONS].iter().any(|&b| b != 0) => *w,
            _ => self.range_weights(from, to),
        })
    }

    /// `ns` of `kind`: at `from`, or shared by `across`.
    fn timed(&self, bank: usize, kind: Kind, from: usize, ns: u64, across: Option<&Weights>) {
        match across {
            Some(w) => self.share_into(bank, kind, ns, w),
            None => self.add_at(bank, kind, from, ns),
        }
    }

    /// A refresh step of `[from, to)` that copied `copied` bytes (`refreshed`
    /// per row) in `ns`, of which `guard_ns` in guard calls.
    fn step(&self, bank: usize, (from, to): (usize, usize), copied: usize, ns: u64, guard_ns: u64, refreshed: &Weights) {
        self.add_at(bank, Kind::Steps, from, 1);
        if copied > 0 {
            self.add_at(bank, Kind::StepsCopied, from, 1);
        }
        let across = self.across(from, to, Some(refreshed));
        if across.is_some() {
            self.add_at(bank, Kind::StepsAcross, from, 1);
        }
        self.timed(bank, Kind::StepNs, from, ns, across.as_ref());
        self.timed(bank, Kind::StepGuardNs, from, guard_ns, across.as_ref());
        if copied > 0 && matches!(self.layout.of(from), Region::OtherView | Region::OtherWatched) {
            let mut buckets = self.elsewhere.lock().unwrap_or_else(|e| e.into_inner());
            let b = buckets.entry(from / (64 * MIB)).or_insert(Bucket {
                first: from,
                ..Bucket::default()
            });
            b.steps += 1;
            b.bytes += copied as u64;
            b.ns += ns;
        }
    }

    /// A step of `[from, to)` known to copy nothing, in `ns`.
    fn nothing_new(&self, bank: usize, from: usize, to: usize, ns: u64) {
        self.add_at(bank, Kind::Steps, from, 1);
        self.add_at(bank, Kind::StepsNothing, from, 1);
        let across = self.across(from, to, None);
        if across.is_some() {
            self.add_at(bank, Kind::StepsAcross, from, 1);
        }
        self.timed(bank, Kind::StepNs, from, ns, across.as_ref());
    }

    /// A guard call over `[from, to)` in `ns`.
    fn guard_call(&self, bank: usize, from: usize, to: usize, ns: u64) {
        self.add_at(bank, Kind::GuardCalls, from, 1);
        let across = self.across(from, to, None);
        self.timed(bank, Kind::GuardNs, from, ns, across.as_ref());
    }

    /// Sends and passes recorded (see [`Timed`]), their time `ns` shared
    /// into `kind`.
    fn recorded(&self, bank: usize, copies: &[(usize, &[(usize, usize)], bool)], passes: &[(Kind, usize, usize)], kind: Kind, ns: u64) {
        let mut w = [0; ROWS];
        let (mut runs, mut bytes) = ([0; ROWS], [0; ROWS]);
        for &(base, ranges, counted) in copies {
            let (mut r, mut b) = ([0; ROWS], [0; ROWS]);
            self.ranges(base, ranges.iter().copied(), &mut r, &mut b);
            for row in 0..ROWS {
                w[row] += b[row];
                if counted {
                    runs[row] += r[row];
                    bytes[row] += b[row];
                }
            }
        }
        self.add_rows(bank, Kind::SendRuns, &runs);
        self.add_rows(bank, Kind::SendBytes, &bytes);
        let mut pieces = [0; ROWS];
        for &(pass, from, to) in passes {
            self.add_at(bank, pass, from, 1);
            // A pass's weight, by its bytes (a hash pass's by its pieces).
            let mut by = [0; ROWS];
            if pass == Kind::HashPasses {
                let (mut at, mut last) = (from, None::<usize>);
                self.layout.split(from, to, |region, part, n| {
                    let (first, end) = (at / PIECE, (at + n - 1) / PIECE);
                    let first = last.map_or(first, |l| first.max(l + 1));
                    let k = (end + 1).saturating_sub(first) as u64;
                    last = Some(last.map_or(end, |l| l.max(end)));
                    by[region as usize] += k;
                    if let Some(p) = part {
                        by[REGIONS + p] += k;
                    }
                    at += n;
                });
                for row in 0..ROWS {
                    pieces[row] += by[row];
                }
            } else {
                by = self.range_weights(from, to);
            }
            let sum: u64 = by[..REGIONS].iter().sum();
            if sum == 0 {
                w[self.layout.of(from) as usize] += PASS;
                if let Some(p) = self.layout.part(from) {
                    w[REGIONS + p] += PASS;
                }
                continue;
            }
            for row in 0..ROWS {
                w[row] += (u128::from(PASS) * u128::from(by[row]) / u128::from(sum)) as u64;
            }
        }
        self.add_rows(bank, Kind::HashPieces, &pieces);
        self.share_into(bank, kind, ns, &w);
    }

    /// A frame was presented: its bytes refreshed per region, the heaviest
    /// kept.
    fn frame_ends(&self) {
        let split: [u64; REGIONS] = std::array::from_fn(|r| self.frame[r].swap(0, Relaxed));
        let sum = split.iter().sum();
        let mut h = self.heaviest.lock().unwrap_or_else(|e| e.into_inner());
        h.frames += 1;
        if sum > h.sum {
            h.sum = sum;
            h.split = split;
        }
    }

    /// The heaviest frame since the last line, from now on none: frames,
    /// bytes per region.
    fn heaviest(&self) -> (u64, [u64; REGIONS]) {
        let mut h = self.heaviest.lock().unwrap_or_else(|e| e.into_inner());
        let out = (h.frames, h.split);
        *h = Heaviest {
            frames: 0,
            sum: 0,
            split: [0; REGIONS],
        };
        out
    }
}

/// `ns` shared by `w`: the regions' rows share it all (the last one
/// weighed takes what rounding left), each part its share of the regions'
/// weight.
fn share(ns: u64, w: &Weights) -> Weights {
    let mut out = [0; ROWS];
    let sum: u64 = w[..REGIONS].iter().sum();
    if sum == 0 || ns == 0 {
        return out;
    }
    let of = |weight: u64| (u128::from(ns) * u128::from(weight) / u128::from(sum)) as u64;
    let last = (0..REGIONS).rev().find(|&r| w[r] != 0).unwrap_or(0);
    let mut given = 0;
    for r in 0..REGIONS {
        out[r] = if r == last { ns - given } else { of(w[r]) };
        given += out[r];
    }
    for p in REGIONS..ROWS {
        out[p] = of(w[p]);
    }
    out
}

// ---------------------------------------------------------------- this thread

struct Here {
    /// Nanoseconds of guard calls since the step began.
    guard_ns: Cell<u64>,
    /// Inside a timed `nothing_new`.
    probing: Cell<bool>,
    /// Inside a timed refresh step, and the bytes it refreshed per row so
    /// far (`Shadow::take_all` and the whole copy run on the step's thread
    /// and spread the copying only after counting).
    stepping: Cell<bool>,
    step_bytes: Cell<Weights>,
}

thread_local!(static HERE: Here = const {
    Here {
        guard_ns: Cell::new(0),
        probing: Cell::new(false),
        stepping: Cell::new(false),
        step_bytes: Cell::new([0; ROWS]),
    }
});

// ---------------------------------------------------------------- hooks

/// From `xmem`: the title made `[base, base + size)` of a placeholder it
/// split into memory of protection `asked` (kind 0x20406000). Ignored
/// outside the title's 32-bit reservations.
pub fn title_part(base: usize, size: usize, asked: u32) {
    start();
    if on() {
        LIVE.layout.part_told(base, size, asked);
    }
}

/// From `xmem`: the title reserved or allocated `[at, at + size)` with
/// protection `asked`; `low32`: a 32-bit reservation of graphics memory;
/// `committed`: memory, not only addresses; `placeholder`: a reservation
/// for 64 KiB pages.
pub fn title_reserved(at: usize, size: usize, asked: u32, low32: bool, committed: bool, placeholder: bool) {
    start();
    if on() {
        LIVE.layout.reserved(at, size, asked, low32, committed, placeholder);
    }
}

/// From `xmem`: the title freed what began at `at` (not a split or join):
/// released it (`released`), or decommitted it (the layout keeps it).
pub fn title_freed(at: usize, released: bool) {
    start();
    if on() {
        LIVE.layout.freed(at, released);
    }
}

/// The reservation at `base` as the census cuts it: bytes of its lead, its
/// write-combined part and its cached part; whether the title told it
/// (else assumed, or all lead).
pub fn reservation_cut(base: usize) -> Option<([usize; 3], bool)> {
    LIVE.layout.cut(base).map(|(cut, how)| (cut, how == TOLD))
}

/// A shader-visible descriptor heap in title memory.
pub(crate) fn heap_made(start_at: usize, end: usize) {
    start();
    if on() {
        LIVE.layout.heap_made(start_at, end);
    }
}

pub(crate) fn heap_gone(start_at: usize) {
    if on() {
        LIVE.layout.heap_gone(start_at);
    }
}

/// In the fault handler: a store done beside the guard.
#[inline]
pub(crate) fn fault_store(at: usize) {
    if on() {
        LIVE.add_at(bank(), Kind::FaultStores, at, 1);
    }
}

/// In the fault handler: a guarded block opened (`ns`: the locked open's
/// time, 0 for an unlocked one).
#[inline]
pub(crate) fn fault_opened(at: usize, ns: u64) {
    if on() {
        LIVE.fault_opened(bank(), at, ns);
    }
}

/// Blocks `[from, to)` were made read-only in `ns`.
pub(crate) fn protected(from_block: usize, to_block: usize, ns: u64) {
    if on() {
        LIVE.protected(bank(), from_block * BLOCK, to_block * BLOCK, ns);
    }
}

/// A kernel asking of `[from, to)` found `found` (addresses of 4 KiB pages)
/// in `took`.
pub(crate) fn kernel_asked(from: usize, to: usize, found: &[usize], took: std::time::Duration) {
    if on() {
        LIVE.kernel_asked(bank(), from, to, found, took.as_nanos() as u64);
    }
}

/// This thread's step, if one is timed: `bytes` were refreshed in it.
fn step_refreshed(bytes: &Weights) {
    let _ = HERE.try_with(|h| {
        if h.stepping.get() {
            let mut sum = h.step_bytes.get();
            for (s, b) in sum.iter_mut().zip(bytes) {
                *s += b;
            }
            h.step_bytes.set(sum);
        }
    });
}

/// Bytes `[from, to)` copied whole.
pub(crate) fn refreshed(from: usize, to: usize) {
    if on() {
        step_refreshed(&LIVE.refreshed(bank(), std::iter::once((from, to))));
    }
}

/// `Shadow::take_all`'s runs `(from, to, _)`, on the step's thread before
/// they are spread.
pub(crate) fn refreshed_runs(runs: &[(usize, usize, bool)]) {
    if on() {
        step_refreshed(&LIVE.refreshed(bank(), runs.iter().map(|r| (r.0, r.1))));
    }
}

/// A submission's copy of `len` bytes from `src` to `dst`.
pub(crate) fn copied(dst: usize, src: usize, len: usize) {
    if on() {
        let b = bank();
        LIVE.add_at(b, Kind::Copies, src, 1);
        LIVE.add_range(b, Kind::CopyBytes, src, src + len, 1, None);
        LIVE.add_at(b, Kind::CopiesInto, dst, 1);
        LIVE.add_range(b, Kind::CopyIntoBytes, dst, dst + len, 1, None);
    }
}

/// A submission's fill of `len` bytes from `src`.
pub(crate) fn filled(src: usize, len: usize) {
    if on() {
        let b = bank();
        LIVE.add_at(b, Kind::Fills, src, 1);
        LIVE.add_range(b, Kind::FillBytes, src, src + len, 1, None);
    }
}

/// A copy or fill from `src` left to the card.
pub(crate) fn left_to_card(src: usize) {
    if on() {
        LIVE.add_at(bank(), Kind::FillsOnCard, src, 1);
    }
}

/// A frame was presented.
pub(crate) fn frame_ends() {
    if on() {
        LIVE.frame_ends();
    }
}

/// A `watch::guard` call of `[from, to)`, timed until dropped.
pub(crate) struct GuardCall {
    started: Instant,
    from: usize,
    to: usize,
}

pub(crate) fn guard_call(from: usize, to: usize) -> Option<GuardCall> {
    on().then(|| GuardCall {
        started: Instant::now(),
        from,
        to,
    })
}

impl Drop for GuardCall {
    fn drop(&mut self) {
        let ns = self.started.elapsed().as_nanos() as u64;
        LIVE.guard_call(bank(), self.from, self.to, ns);
        let _ = HERE.try_with(|h| h.guard_ns.set(h.guard_ns.get() + ns));
    }
}

/// A timed `Shadow::nothing_new` (not one inside another).
pub(crate) struct Probe {
    started: Instant,
}

pub(crate) fn probe() -> Option<Probe> {
    if !on() {
        return None;
    }
    HERE.try_with(|h| {
        (!h.probing.replace(true)).then(|| Probe {
            started: Instant::now(),
        })
    })
    .ok()
    .flatten()
}

impl Probe {
    /// It answered `same` for `[from, to)`: a step known to copy nothing if
    /// so.
    pub(crate) fn nothing_new(self, from: usize, to: usize, same: bool) {
        if same {
            LIVE.nothing_new(bank(), from, to, self.started.elapsed().as_nanos() as u64);
        }
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        let _ = HERE.try_with(|h| h.probing.set(false));
    }
}

/// A refresh step of `[from, to)` (`Batch::update`), timed.
pub(crate) struct Step {
    started: Instant,
    from: usize,
    to: usize,
}

pub(crate) fn step(from: usize, to: usize) -> Option<Step> {
    if !on() {
        return None;
    }
    let _ = HERE.try_with(|h| {
        h.guard_ns.set(0);
        h.step_bytes.set([0; ROWS]);
        h.stepping.set(true);
    });
    Some(Step {
        started: Instant::now(),
        from,
        to,
    })
}

impl Step {
    pub(crate) fn done(self, copied: usize) {
        let ns = self.started.elapsed().as_nanos() as u64;
        let (guard_ns, bytes) = HERE
            .try_with(|h| (h.guard_ns.replace(0), h.step_bytes.replace([0; ROWS])))
            .unwrap_or((0, [0; ROWS]));
        LIVE.step(bank(), (self.from, self.to), copied, ns, guard_ns, &bytes);
    }
}

impl Drop for Step {
    fn drop(&mut self) {
        let _ = HERE.try_with(|h| h.stepping.set(false));
    }
}

/// A stretch of the submitting thread's work whose wall time is shared out
/// by what its threads counted of `from` per region into `into`.
pub(crate) struct Window {
    started: Instant,
    from: Kind,
    into: Kind,
    before: Weights,
}

fn window(from: Kind, into: Kind) -> Option<Window> {
    on().then(|| Window {
        started: Instant::now(),
        from,
        into,
        before: LIVE.rows(from),
    })
}

/// A flush of refreshes (the frame line's "refreshes"): its wall time by
/// the steps' time.
pub(crate) fn refreshes() -> Option<Window> {
    window(Kind::StepNs, Kind::StepWallNs)
}

/// The submission's asking (the frame line's "asking the write watch"): its
/// wall time by the kernel askings' time.
pub(crate) fn asking() -> Option<Window> {
    window(Kind::AskNs, Kind::AskNsSubmit)
}

impl Drop for Window {
    fn drop(&mut self) {
        let wall = self.started.elapsed().as_nanos() as u64;
        let after = LIVE.rows(self.from);
        let delta: Weights = std::array::from_fn(|i| after[i].saturating_sub(self.before[i]));
        LIVE.share_into(bank(), self.into, wall, &delta);
    }
}

/// Timed work of the card's copies (sends, passes): what it does is only
/// noted as it goes (the ranges are borrowed, not looked at); its time is
/// read first at [`Timed::stop`] or [`Timed::end`], and only then is
/// anything counted, so the census's own work is not in the time it
/// shares. Inert with the census off.
pub(crate) struct Timed<'a> {
    started: Option<Instant>,
    stopped: Option<u64>,
    /// Copies' runs: the copy's start, the runs (offsets), counted as sent
    /// (else only weighed).
    copies: Vec<(usize, &'a [(usize, usize)], bool)>,
    /// Passes: kind, `[from, to)`.
    passes: Vec<(Kind, usize, usize)>,
}

impl<'a> Timed<'a> {
    pub(crate) fn begin() -> Timed<'a> {
        Timed {
            started: on().then(Instant::now),
            stopped: None,
            copies: Vec::new(),
            passes: Vec::new(),
        }
    }

    /// Runs `ranges` (offsets) of a copy from `base` sent up: counted, and
    /// weighed by bytes.
    pub(crate) fn sent(&mut self, base: usize, ranges: &'a [(usize, usize)]) {
        if self.started.is_some() {
            self.copies.push((base, ranges, true));
        }
    }

    /// Weighed by the bytes of `ranges` of a copy from `base`, not counted.
    pub(crate) fn weigh(&mut self, base: usize, ranges: &'a [(usize, usize)]) {
        if self.started.is_some() {
            self.copies.push((base, ranges, false));
        }
    }

    /// A hash pass over `pieces` 64 KiB pieces from piece `first` of a copy
    /// of `len` bytes from `start`.
    pub(crate) fn hash(&mut self, start: usize, len: usize, first: u32, pieces: u32) {
        if self.started.is_some() {
            let lo = (start / PIECE + first as usize) * PIECE;
            let from = lo.max(start);
            let to = (lo + pieces as usize * PIECE).min(start + len).max(from);
            self.passes.push((Kind::HashPasses, from, to));
        }
    }

    /// A compare pass over the declared `[from, to)`.
    pub(crate) fn compare(&mut self, from: usize, to: usize) {
        if self.started.is_some() {
            self.passes.push((Kind::ComparePasses, from, to.max(from)));
        }
    }

    /// The time read now: what is weighed after is not in it.
    pub(crate) fn stop(&mut self) {
        if let Some(started) = self.started {
            self.stopped.get_or_insert(started.elapsed().as_nanos() as u64);
        }
    }

    /// Its time (read first, unless stopped before) shared into `kind`, then
    /// what it noted counted.
    pub(crate) fn end(mut self, kind: Kind) {
        self.stop();
        if let Some(ns) = self.stopped {
            LIVE.recorded(bank(), &self.copies, &self.passes, kind, ns);
        }
    }
}

// ---------------------------------------------------------------- lines

/// One row's counters per frame as `key=value`s.
fn keys(row: &[u64; KINDS], frames: f64, s: &mut String) {
    for (i, &(key, unit)) in KEYS.iter().enumerate() {
        let v = row[i] as f64 / frames;
        let _ = match unit {
            Unit::Count => write!(s, " {key}={v:.1}"),
            Unit::Ms => write!(s, " {key}={:.3}", v / 1e6),
            Unit::Kb => write!(s, " {key}={:.1}", v / 1024.0),
            Unit::Mb => write!(s, " {key}={:.3}", v / 1e6),
        };
    }
}

/// Line 1: every region, every key, per frame.
fn regions_text(t: &Totals, frames: f64) -> String {
    let mut s = String::from("region census (VICTORY_REGION_CENSUS=1), per frame:");
    for (i, region) in Region::ALL.iter().enumerate() {
        if i > 0 {
            s.push(';');
        }
        let _ = write!(s, " {}", region.name());
        keys(&t[i], frames, &mut s);
    }
    s
}

/// Line 2: the reservation's parts as told.
fn parts_text(t: &Totals, parts: &[(usize, usize, u32, usize)], wc_end: usize, frames: f64) -> String {
    let mut s = String::from("region census, the reservation's parts, per frame:");
    for (i, &(offset, bytes, asked, row)) in parts.iter().enumerate() {
        if i > 0 {
            s.push(';');
        }
        let name = match part_name(asked, offset >= wc_end) {
            "ro" => "gpu read-only",
            name => name,
        };
        let _ = write!(s, " +{offset:#x} {} ({name})", mib(bytes));
        keys(&t[row], frames, &mut s);
    }
    s
}

/// Line 3: the heaviest frame's bytes refreshed per region.
fn heaviest_text(frames: u64, split: &[u64; REGIONS]) -> String {
    let mb = |b: u64| b as f64 / 1e6;
    let mut s = format!(
        "region census, heaviest frame of {frames}: {:.2} MB refreshed:",
        mb(split.iter().sum())
    );
    for (i, region) in Region::ALL.iter().enumerate() {
        let name = match region {
            Region::ReservationLead => "lead",
            Region::OtherView => "views",
            r => r.name(),
        };
        let _ = write!(s, " {name} {:.2}", mb(split[i]));
    }
    s
}

/// Line 4: the largest buckets of other memory by time; `allocation(first)`
/// says what holds a bucket's first address.
fn elsewhere_text(buckets: BTreeMap<usize, Bucket>, frames: f64, mut allocation: impl FnMut(usize) -> Option<String>) -> Option<String> {
    if buckets.is_empty() {
        return None;
    }
    let mut all: Vec<Bucket> = buckets.into_values().collect();
    all.sort_unstable_by_key(|b| std::cmp::Reverse(b.ns));
    let mut s = String::from("region census, elsewhere (other views and other memory, steps that copied, by 64 MiB):");
    for (i, b) in all.iter().take(8).enumerate() {
        if i > 0 {
            s.push(';');
        }
        let _ = write!(
            s,
            " {:#x}: {:.1} steps, {:.3} MB, {:.3} ms",
            b.first,
            b.steps as f64 / frames,
            b.bytes as f64 / 1e6 / frames,
            b.ns as f64 / 1e6 / frames
        );
        if let Some(what) = allocation(b.first) {
            let _ = write!(s, " ({what})");
        }
    }
    Some(s)
}

/// What Windows says holds `at` (its allocation, as first asked).
fn allocation_of(at: usize) -> Option<String> {
    use windows_sys::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};
    // SAFETY: plain data, zero is a valid value; a query of our own
    // process's address space.
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    let ok = unsafe { VirtualQuery(at as *const _, &mut info, std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) } != 0;
    ok.then(|| {
        format!(
            "allocation {:#x}, region {}, type {:#x}, protection {:#x}, as first asked",
            info.AllocationBase as usize,
            mib(info.RegionSize),
            info.Type,
            info.Protect
        )
    })
}

/// Buckets whose allocation Windows was asked about, with the answer: each
/// 64 MiB once a run (a question can take milliseconds on a long run of
/// pages alike), at most this many.
const ASKED_MOST: usize = 256;

/// The census lines for `frames` frames (with the frame-rate line), every
/// counter back to 0.
pub(crate) fn line(frames: f64) {
    if !on() || frames <= 0.0 {
        return;
    }
    static LAYOUT_SAID: Mutex<Option<Instant>> = Mutex::new(None);
    {
        let mut said = LAYOUT_SAID.lock().unwrap_or_else(|e| e.into_inner());
        if said.is_none_or(|at| at.elapsed().as_secs() >= 30) && (said.is_none() || LIVE.layout.changed.load(Relaxed)) {
            LIVE.layout.changed.store(false, Relaxed);
            *said = Some(Instant::now());
            tracing::info!("{}", LIVE.layout.text());
        }
    }
    let t = LIVE.take();
    tracing::info!("{}", regions_text(&t, frames));
    let parts = LIVE.layout.parts();
    if !parts.is_empty() {
        let r = &LIVE.layout.reservations[0];
        let wc_end = r.wc.get().1.saturating_sub(r.span.get().0);
        tracing::info!("{}", parts_text(&t, &parts, wc_end, frames));
    }
    let (n, split) = LIVE.heaviest();
    if n > 0 {
        tracing::info!("{}", heaviest_text(n, &split));
    }
    let buckets = std::mem::take(&mut *LIVE.elsewhere.lock().unwrap_or_else(|e| e.into_inner()));
    static ASKED: Mutex<BTreeMap<usize, Option<String>>> = Mutex::new(BTreeMap::new());
    let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    let text = elsewhere_text(buckets, frames, |first| {
        let key = first / (64 * MIB);
        if let Some(known) = asked.get(&key) {
            return known.clone();
        }
        if asked.len() >= ASKED_MOST {
            return None;
        }
        let what = allocation_of(first);
        asked.insert(key, what.clone());
        what
    });
    if let Some(s) = text {
        tracing::info!("{s}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: usize = 0x3_3c00_0000;

    /// Heap inside the lead, a reservation of 10 / 1 / 27 / 47 / 100 MiB as
    /// the title tells it, a pool, an arena, one other placeholder.
    fn game(l: &Layout) {
        l.reserved(BASE, 185 * MIB, 4, true, false, false);
        for (from, size, asked) in [(0, 10, 0x8004), (10, 1, 0x404), (11, 27, 0x404), (38, 47, 0x404), (85, 100, 0x4)] {
            l.part_told(BASE + from * MIB, size * MIB, asked);
        }
        l.heap_made(BASE + 2 * MIB, BASE + 3 * MIB);
        l.reserved(0x100_0000_0000, 2199 * MIB, 0x404, false, true, false);
        l.reserved(0x200_0000_0000, 16 * GIB, 0x801, false, false, true);
        l.reserved(0x300_0000_0000, 64 * MIB, 0x4, false, false, true);
    }

    #[test]
    fn an_address_is_in_the_region_that_holds_it() {
        let l = Layout::new();
        game(&l);
        let cases = [
            (BASE - 1, Region::OtherWatched),
            (BASE, Region::ReservationLead),
            (BASE + 2 * MIB - 1, Region::ReservationLead),
            (BASE + 2 * MIB, Region::Heap),
            (BASE + 3 * MIB - 1, Region::Heap),
            (BASE + 3 * MIB, Region::ReservationLead),
            (BASE + 38 * MIB - 1, Region::ReservationLead),
            (BASE + 38 * MIB, Region::ReservationWc),
            (BASE + 85 * MIB - 1, Region::ReservationWc),
            (BASE + 85 * MIB, Region::ReservationCached),
            (BASE + 185 * MIB - 1, Region::ReservationCached),
            (BASE + 185 * MIB, Region::OtherWatched),
            (0x100_0000_0000 - 1, Region::OtherWatched),
            (0x100_0000_0000, Region::Pool),
            (0x100_0000_0000 + 2199 * MIB - 1, Region::Pool),
            (0x100_0000_0000 + 2199 * MIB, Region::OtherWatched),
            (0x200_0000_0000, Region::Arena),
            (0x200_0000_0000 + 16 * GIB - 1, Region::Arena),
            (0x200_0000_0000 + 16 * GIB, Region::OtherWatched),
            (0x300_0000_0000, Region::OtherView),
            (0x300_0000_0000 + 64 * MIB, Region::OtherWatched),
            (0x1234, Region::OtherWatched),
        ];
        for (at, region) in cases {
            assert_eq!(l.of(at), region, "{at:#x}");
        }
        assert_eq!(l.part(BASE + 10 * MIB), Some(1));
        assert_eq!(l.part(BASE + 85 * MIB), Some(4));
        assert_eq!(l.part(BASE - 1), None);
    }

    #[test]
    fn the_reservations_parts_follow_the_titles_split() {
        let l = Layout::new();
        game(&l);
        assert_eq!(l.cut(BASE), Some(([38 * MIB, 47 * MIB, 100 * MIB], TOLD)));
        assert!(l.text().contains("parts 10 ro / 1 wc / 27 wc / 47 wc / 100 cached (as the title asked)"), "{}", l.text());
        // Another split: the sizes told, not the constants.
        let other = 0x4000_0000;
        l.reserved(other, 112 * MIB, 4, true, false, false);
        l.part_told(other, 16 * MIB, 0x4);
        l.part_told(other + 16 * MIB, 32 * MIB, 0x404);
        l.part_told(other + 48 * MIB, 64 * MIB, 0x4);
        assert_eq!(l.cut(other), Some(([16 * MIB, 32 * MIB, 64 * MIB], TOLD)));
        // Nothing told: 185 MiB is assumed 38 / 47 / 100, another size all lead.
        let l = Layout::new();
        l.reserved(BASE, 185 * MIB, 4, true, false, false);
        assert_eq!(l.cut(BASE), Some(([38 * MIB, 47 * MIB, 100 * MIB], ASSUMED)));
        assert!(l.text().contains("(split assumed)"));
        l.reserved(0x4000_0000, 100 * MIB, 4, true, false, false);
        assert_eq!(l.cut(0x4000_0000), Some(([100 * MIB, 0, 0], NOTHING_TOLD)));
        assert_eq!(l.of(0x4000_0000 + 99 * MIB), Region::ReservationLead);
    }

    #[test]
    fn the_largest_write_combined_allocation_is_the_pool_and_the_4_gib_placeholder_the_arena() {
        let l = Layout::new();
        let at = |i: usize| 0x100_0000_0000 * i;
        l.reserved(at(1), 256 * MIB, 0x404, false, true, false);
        l.reserved(at(2), 1277 * MIB, 0x404, false, true, false);
        l.reserved(at(3), 2199 * MIB, 0x404, false, true, false);
        l.reserved(at(4), 1795 * MIB, 0x404, false, false, true);
        assert_eq!(l.pool.get(), (at(3), at(3) + 2199 * MIB));
        assert_eq!(l.of(at(2)), Region::OtherWatched);
        assert_eq!(l.of(at(4)), Region::OtherView, "a write-combined placeholder is a view");
        l.reserved(at(5), 16 * GIB, 0x1, false, false, true);
        l.reserved(at(6), 16 * GIB, 0x801, false, false, true);
        l.reserved(at(7), 16 * GIB, 0x801, false, false, true);
        assert_eq!(l.of(at(5)), Region::OtherView, "no GPU bit: not the arena");
        assert_eq!(l.of(at(6)), Region::Arena);
        assert_eq!(l.of(at(7)), Region::OtherView, "only the first is the arena");
        assert!(l.text().contains("pool 0x30000000000 2199 MiB"), "{}", l.text());
        assert!(l.text().contains("arena 0x60000000000 16 GiB"), "{}", l.text());
        let empty = Layout::new();
        empty.reserved(at(1), 256 * MIB, 0x404, false, true, false);
        assert!(empty.text().contains("pool none, largest write-combined allocation 256 MiB"), "{}", empty.text());
    }

    #[test]
    fn a_range_across_parts_is_cut_at_their_edges() {
        let l = Layout::new();
        l.reserved(BASE, 185 * MIB, 4, true, false, false);
        for (from, size, asked) in [(0, 10, 0x8004), (10, 1, 0x404), (11, 27, 0x404), (38, 47, 0x404), (85, 100, 0x4)] {
            l.part_told(BASE + from * MIB, size * MIB, asked);
        }
        let mut pieces = Vec::new();
        l.split(BASE + 11 * MIB, BASE + 185 * MIB, |r, p, n| pieces.push((r, p, n)));
        assert_eq!(
            pieces,
            [
                (Region::ReservationLead, Some(2), 27 * MIB),
                (Region::ReservationWc, Some(3), 47 * MIB),
                (Region::ReservationCached, Some(4), 100 * MIB)
            ]
        );
        assert_eq!(pieces.iter().map(|p| p.2).sum::<usize>(), 174 * MIB);
    }

    /// A small deterministic generator.
    fn next(state: &mut u64) -> u64 {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        *state
    }

    #[test]
    fn per_region_counts_sum_to_the_totals() {
        let c = Box::new(Census::new());
        game(&c.layout);
        let anchors = [BASE, BASE + 2 * MIB, BASE + 38 * MIB, BASE + 85 * MIB, 0x100_0000_0000, 0x200_0000_0000, 0x300_0000_0000, 0x5000];
        let mut s = 0x1234_5678_9abc_def0u64;
        let (mut faults, mut blocks, mut bytes) = (0u64, 0u64, 0u64);
        let pick = |s: &mut u64| {
            let a = anchors[(next(s) % anchors.len() as u64) as usize];
            // Up to 4 MiB either side of an edge, on a block.
            (a + (next(s) % (8 * MIB as u64)) as usize).saturating_sub(4 * MIB) / BLOCK * BLOCK
        };
        for i in 0..3000 {
            let at = pick(&mut s);
            c.fault_opened(i % 7, at, 10);
            faults += 1;
            let n = (next(&mut s) % 40 + 1) as usize;
            c.protected(i % 5, at, at + n * BLOCK, 1000);
            blocks += n as u64;
            let len = (next(&mut s) % (3 * MIB as u64) + 1) as usize;
            c.refreshed(i % 3, std::iter::once((at, at + len)));
            bytes += len as u64;
        }
        let t = c.take();
        let sum = |k: Kind, rows: std::ops::Range<usize>| rows.map(|r| t[r][k as usize]).sum::<u64>();
        assert_eq!(sum(Kind::FaultsOpened, 0..REGIONS), faults);
        assert_eq!(sum(Kind::GuardBlocks, 0..REGIONS), blocks);
        assert_eq!(sum(Kind::RefreshBytes, 0..REGIONS), bytes);
        assert_eq!(sum(Kind::FaultNs, 0..REGIONS), faults * 10);
        assert_eq!(sum(Kind::ProtectNs, 0..REGIONS), 3000 * 1000);
        // The parts cover the reservation: they add up to its three regions
        // (the heap's share of the lead is in its part, not in the lead).
        // (The heap lies all inside the reservation here: rows 0 to 3.)
        for k in [Kind::FaultsOpened, Kind::GuardBlocks, Kind::RefreshBytes] {
            assert_eq!(sum(k, REGIONS..ROWS), sum(k, 0..4), "{k:?}");
        }
        // Taken: from now on 0.
        assert_eq!(c.take(), [[0; KINDS]; ROWS]);
    }

    #[test]
    fn a_flushs_wall_time_is_shared_by_the_threads_time() {
        let mut w = [0; ROWS];
        w[Region::ReservationWc as usize] = 3;
        w[Region::Pool as usize] = 1;
        let s = share(4_000_000, &w);
        assert_eq!(s[Region::ReservationWc as usize], 3_000_000);
        assert_eq!(s[Region::Pool as usize], 1_000_000);
        assert_eq!(s.iter().take(REGIONS).sum::<u64>(), 4_000_000);
        assert_eq!(share(4_000_000, &[0; ROWS]), [0; ROWS]);
        // Rounding: the shares still add up.
        let mut w = [0; ROWS];
        w[0] = 1;
        w[3] = 1;
        w[6] = 1;
        assert_eq!(share(1000, &w).iter().take(REGIONS).sum::<u64>(), 1000);
    }

    #[test]
    fn the_switch_is_on_for_1_only_and_0_wins_over_experimental() {
        assert!(switch_on(Some("1"), None));
        assert!(switch_on(Some(" 1 "), Some("0")));
        assert!(!switch_on(Some("0"), Some("1")));
        assert!(!switch_on(Some("yes"), None));
        assert!(!switch_on(None, None));
        assert!(switch_on(None, Some("1")));
        assert!(!switch_on(None, Some("0")));
    }

    /// As `censum.py` reads it: `; `-separated regions, a name, then
    /// `key=value`s in a fixed order.
    fn parse(line: &str) -> Vec<(String, Vec<(String, f64)>)> {
        let body = line.split_once(':').unwrap().1;
        body.split(';')
            .map(|part| {
                let words: Vec<&str> = part.split_whitespace().collect();
                let first = words.iter().position(|w| w.contains('=')).unwrap();
                let name = words[..first].join(" ");
                let kv = words[first..]
                    .iter()
                    .map(|w| {
                        let (k, v) = w.split_once('=').unwrap();
                        (k.to_string(), v.parse().unwrap())
                    })
                    .collect();
                (name, kv)
            })
            .collect()
    }

    #[test]
    fn the_line_has_every_region_and_every_key_once() {
        let mut t = [[0u64; KINDS]; ROWS];
        for (r, row) in t.iter_mut().enumerate() {
            for (k, v) in row.iter_mut().enumerate() {
                *v = ((r + 1) * 1_000_000 + k) as u64 * 2;
            }
        }
        let text = regions_text(&t, 2.0);
        let parsed = parse(&text);
        let names: Vec<&str> = parsed.iter().map(|p| p.0.as_str()).collect();
        assert_eq!(names, Region::ALL.map(Region::name));
        for (r, (_, kv)) in parsed.iter().enumerate() {
            let keys: Vec<&str> = kv.iter().map(|p| p.0.as_str()).collect();
            assert_eq!(keys, KEYS.map(|k| k.0));
            assert_eq!(kv[Kind::Steps as usize].1, ((r + 1) * 1_000_000 + Kind::Steps as usize) as f64);
            let ms = ((r + 1) * 1_000_000 + Kind::StepNs as usize) as f64 / 1e6;
            assert!((kv[Kind::StepNs as usize].1 - ms).abs() < 1e-3);
        }
        let l = Layout::new();
        game(&l);
        let parts = parts_text(&t, &l.parts(), 85 * MIB, 1.0);
        let parsed = parse(&parts);
        let names: Vec<&str> = parsed.iter().map(|p| p.0.as_str()).collect();
        assert_eq!(
            names,
            [
                "+0x0 10 MiB (gpu read-only)",
                "+0xa00000 1 MiB (wc)",
                "+0xb00000 27 MiB (wc)",
                "+0x2600000 47 MiB (wc)",
                "+0x5500000 100 MiB (cached)"
            ]
        );
    }

    #[test]
    fn the_heaviest_frame_is_kept_with_its_split() {
        let c = Box::new(Census::new());
        game(&c.layout);
        let frames = [
            [(BASE + 40 * MIB, 3 * MIB), (0x100_0000_0000, MIB)],
            [(BASE + 40 * MIB, 5 * MIB), (0x300_0000_0000, 2 * MIB)],
            [(BASE + 90 * MIB, MIB), (0x5000, MIB)],
        ];
        for frame in frames {
            for (at, len) in frame {
                c.refreshed(0, std::iter::once((at, at + len)));
            }
            c.frame_ends();
        }
        let (n, split) = c.heaviest();
        assert_eq!(n, 3);
        assert_eq!(split[Region::ReservationWc as usize], 5 * MIB as u64);
        assert_eq!(split[Region::OtherView as usize], 2 * MIB as u64);
        assert_eq!(split.iter().sum::<u64>(), 7 * MIB as u64);
        assert!(heaviest_text(n, &split).starts_with("region census, heaviest frame of 3: 7.34 MB refreshed: heap 0.00 lead 0.00 wc 5.24"));
        assert_eq!(c.heaviest().0, 0);
    }

    #[test]
    fn a_freed_or_dropped_range_leaves_the_layout() {
        let l = Layout::new();
        game(&l);
        l.heap_gone(BASE + 2 * MIB);
        assert_eq!(l.of(BASE + 2 * MIB), Region::ReservationLead);
        // A decommit changes nothing; a release does.
        l.freed(BASE, false);
        l.freed(0x100_0000_0000, false);
        assert_eq!(l.of(BASE + 40 * MIB), Region::ReservationWc);
        assert_eq!(l.of(0x100_0000_0000), Region::Pool, "a decommit at the pool's start leaves the pool");
        l.freed(BASE, true);
        assert_eq!(l.of(BASE + 40 * MIB), Region::OtherWatched);
        assert_eq!(l.part(BASE), None);
        assert_eq!(l.cut(BASE), None);
        l.freed(0x100_0000_0000, true);
        l.freed(0x200_0000_0000, true);
        l.freed(0x300_0000_0000, true);
        for at in [0x100_0000_0000, 0x200_0000_0000, 0x300_0000_0000] {
            assert_eq!(l.of(at), Region::OtherWatched);
        }
        // A freed slot is taken again.
        l.reserved(BASE, 185 * MIB, 4, true, false, false);
        assert_eq!(l.cut(BASE), Some(([38 * MIB, 47 * MIB, 100 * MIB], ASSUMED)));
    }

    #[test]
    fn askings_and_steps_are_counted_where_they_lie() {
        let c = Box::new(Census::new());
        game(&c.layout);
        let found = [BASE + 37 * MIB, BASE + 37 * MIB + 4096, BASE + 38 * MIB, BASE + 90 * MIB];
        c.kernel_asked(0, BASE + 36 * MIB, BASE + 92 * MIB, &found, 56_000);
        // Across the wc / cached edge, nothing refreshed: shared by the
        // range's bytes, 1 MiB either side.
        c.step(1, (BASE + 84 * MIB, BASE + 86 * MIB), 4096, 500, 100, &[0; ROWS]);
        c.nothing_new(2, 0x5000, 0x6000, 70);
        let t = c.take();
        let row = |r: Region| t[r as usize];
        assert_eq!(row(Region::ReservationLead)[Kind::Askings as usize], 1);
        assert_eq!(row(Region::ReservationLead)[Kind::AskPages as usize], 2);
        assert_eq!(row(Region::ReservationWc)[Kind::AskPages as usize], 1);
        assert_eq!(row(Region::ReservationCached)[Kind::AskPages as usize], 1);
        assert_eq!(row(Region::ReservationLead)[Kind::AskBytes as usize], 2 * MIB as u64);
        assert_eq!(row(Region::ReservationWc)[Kind::AskBytes as usize], 47 * MIB as u64);
        assert_eq!(row(Region::ReservationCached)[Kind::AskBytes as usize], 7 * MIB as u64);
        assert_eq!(Region::ALL.iter().map(|&r| row(r)[Kind::AskNs as usize]).sum::<u64>(), 56_000);
        assert_eq!(row(Region::ReservationWc)[Kind::AskNs as usize], 47_000);
        assert_eq!(row(Region::ReservationWc)[Kind::StepsAcross as usize], 1);
        assert_eq!(row(Region::ReservationWc)[Kind::StepsCopied as usize], 1);
        assert_eq!(row(Region::ReservationWc)[Kind::StepGuardNs as usize], 50);
        assert_eq!(row(Region::ReservationCached)[Kind::StepGuardNs as usize], 50);
        assert_eq!(row(Region::ReservationWc)[Kind::StepNs as usize], 250);
        assert_eq!(row(Region::ReservationCached)[Kind::StepNs as usize], 250);
        // Counted where it begins.
        assert_eq!(row(Region::ReservationWc)[Kind::Steps as usize], 1);
        assert_eq!(row(Region::ReservationCached)[Kind::Steps as usize], 0);
        assert_eq!(row(Region::OtherWatched)[Kind::StepsNothing as usize], 1);
        assert_eq!(row(Region::OtherWatched)[Kind::StepNs as usize], 70);
    }

    /// The game's own case: the title's buffer from +11 MiB to the
    /// reservation's end, refreshed in its wc and cached parts.
    #[test]
    fn a_step_across_parts_shares_its_time_by_the_bytes_it_refreshed() {
        let c = Box::new(Census::new());
        game(&c.layout);
        let bytes = c.refreshed(0, [(BASE + 40 * MIB, BASE + 43 * MIB), (BASE + 90 * MIB, BASE + 91 * MIB)].into_iter());
        c.step(0, (BASE + 11 * MIB, BASE + 185 * MIB), 4 * MIB, 1000, 400, &bytes);
        let t = c.take();
        let at = |row: usize, k: Kind| t[row][k as usize];
        let (wc, cached, lead) = (Region::ReservationWc as usize, Region::ReservationCached as usize, Region::ReservationLead as usize);
        assert_eq!((at(wc, Kind::StepNs), at(cached, Kind::StepNs), at(lead, Kind::StepNs)), (750, 250, 0));
        assert_eq!((at(wc, Kind::StepGuardNs), at(cached, Kind::StepGuardNs)), (300, 100));
        // The parts: the 47 MiB part (row 3) and the 100 MiB part (row 4).
        assert_eq!((at(REGIONS + 3, Kind::StepNs), at(REGIONS + 4, Kind::StepNs), at(REGIONS + 2, Kind::StepNs)), (750, 250, 0));
        // Counted once, where it begins, and across.
        assert_eq!((at(lead, Kind::Steps), at(lead, Kind::StepsAcross), at(wc, Kind::Steps)), (1, 1, 0));
        // Nothing refreshed: by the range's bytes, 27 / 47 / 100.
        c.step(0, (BASE + 11 * MIB, BASE + 185 * MIB), 0, 174_000, 0, &[0; ROWS]);
        let t = c.take();
        assert_eq!(
            [lead, wc, cached].map(|r| t[r][Kind::StepNs as usize]),
            [27_000, 47_000, 100_000]
        );
        // A guard call over the same range: the same.
        c.guard_call(0, BASE + 11 * MIB, BASE + 185 * MIB, 174_000);
        let t = c.take();
        assert_eq!([lead, wc, cached].map(|r| t[r][Kind::GuardNs as usize]), [27_000, 47_000, 100_000]);
        assert_eq!(t[lead][Kind::GuardCalls as usize], 1);
        // One inside a part: all of it there.
        c.step(0, (BASE + 40 * MIB, BASE + 41 * MIB), 0, 900, 0, &[0; ROWS]);
        assert_eq!(c.take()[wc][Kind::StepNs as usize], 900);
    }

    #[test]
    fn ranges_looked_at_once_match_ranges_cut_one_by_one() {
        let c = Box::new(Census::new());
        game(&c.layout);
        let mut s = 0x9e37_79b9_7f4a_7c15u64;
        for round in 0..200 {
            // A copy from near an edge, with sorted and unsorted runs.
            let anchors = [BASE, BASE + 3 * MIB, BASE + 38 * MIB, BASE + 85 * MIB, 0x100_0000_0000];
            let base = anchors[round % anchors.len()].saturating_sub(2 * MIB);
            let span = if round % 3 == 0 { 64 << 10 } else { 4 * MIB };
            let mut runs: Vec<(usize, usize)> = (0..(next(&mut s) % 20 + 1))
                .map(|_| {
                    let a = (next(&mut s) % span as u64) as usize;
                    (a, a + (next(&mut s) % (512 << 10) as u64) as usize)
                })
                .collect();
            if round % 2 == 0 {
                runs.sort_unstable();
            }
            let (mut n, mut b) = ([0; ROWS], [0; ROWS]);
            c.ranges(base, runs.iter().copied(), &mut n, &mut b);
            let (mut n2, mut b2) = ([0u64; ROWS], [0u64; ROWS]);
            for &(x, y) in runs.iter().filter(|r| r.0 < r.1) {
                let first = c.layout.of(base + x) as usize;
                n2[first] += 1;
                if let Some(p) = c.layout.part(base + x) {
                    n2[REGIONS + p] += 1;
                }
                let w = c.range_weights(base + x, base + y);
                for row in 0..ROWS {
                    b2[row] += w[row];
                }
            }
            assert_eq!((n, b), (n2, b2), "round {round}: {runs:?}");
        }
    }

    #[test]
    fn sends_and_passes_are_counted_where_they_lie() {
        let c = Box::new(Census::new());
        game(&c.layout);
        let inside = [(40 * MIB, 41 * MIB), (42 * MIB, 43 * MIB)];
        let across = [(84 * MIB, 86 * MIB), (90 * MIB, 91 * MIB)];
        let weighed = [(0x10_0000, 0x20_0000)];
        let copies: [(usize, &[(usize, usize)], bool); 3] = [(BASE, &inside, true), (BASE, &across, true), (0x100_0000_0000, &weighed, false)];
        let passes = [
            (Kind::HashPasses, BASE + 84 * MIB, BASE + 86 * MIB),
            (Kind::ComparePasses, BASE + 40 * MIB, BASE + 41 * MIB),
        ];
        c.recorded(0, &copies, &passes, Kind::SendNs, 1_000_000);
        let t = c.take();
        let at = |r: Region, k: Kind| t[r as usize][k as usize];
        use Region::{Pool, ReservationCached as Cached, ReservationWc as Wc};
        assert_eq!((at(Wc, Kind::SendRuns), at(Cached, Kind::SendRuns), at(Pool, Kind::SendRuns)), (3, 1, 0));
        assert_eq!((at(Wc, Kind::SendBytes), at(Cached, Kind::SendBytes)), (3 * MIB as u64, 2 * MIB as u64));
        assert_eq!((at(Wc, Kind::HashPieces), at(Cached, Kind::HashPieces)), (16, 16));
        assert_eq!((at(Wc, Kind::HashPasses), at(Cached, Kind::HashPasses)), (1, 0));
        assert_eq!(at(Wc, Kind::ComparePasses), 1);
        assert_eq!(Region::ALL.iter().map(|&r| at(r, Kind::SendNs)).sum::<u64>(), 1_000_000);
        // The pool's weighed bytes take a share, uncounted.
        assert!(at(Pool, Kind::SendNs) > 0 && at(Cached, Kind::SendNs) > 0);
        // A hash pass from a copy that does not begin on a piece: its pieces
        // as the card cuts them (pieces 0 to 2 of a copy 100 bytes before
        // the wc part: one before the edge, two after).
        let start = BASE + 85 * MIB - 100;
        let mut timed = Timed {
            started: Some(Instant::now()),
            stopped: None,
            copies: Vec::new(),
            passes: Vec::new(),
        };
        timed.hash(start, 4 * MIB, 0, 3);
        c.recorded(0, &[], &timed.passes, Kind::PassNs, 10);
        let t = c.take();
        assert_eq!((t[Wc as usize][Kind::HashPieces as usize], t[Cached as usize][Kind::HashPieces as usize]), (1, 2));
    }

    #[test]
    fn slots_that_cannot_be_kept_are_counted() {
        let l = Layout::new();
        for i in 0..HEAPS + 2 {
            l.heap_made(0x1000_0000 + i * MIB, 0x1000_0000 + i * MIB + 4096);
        }
        for i in 0..VIEWS + 1 {
            l.reserved(0x100_0000_0000 + i * GIB, MIB, 4, false, false, true);
        }
        assert!(l.text().contains("not kept: 2 heaps, 0 reservations, 1 placeholders, 0 parts"), "{}", l.text());
        // A freed slot is used again, and looked at.
        l.heap_gone(0x1000_0000);
        l.heap_made(0x2000_0000, 0x2000_1000);
        assert_eq!(l.of(0x2000_0000), Region::Heap);
        assert_eq!(l.of(0x1000_0000 + (HEAPS + 1) * MIB), Region::OtherWatched, "not kept");
    }
}
