//! A submission's one asking by allocation ([`ask_reservations`]) against
//! the asking by distance it replaces with `FATALITY_WATCH_RESERVATION=1`.
//! Ported from Kelvaroq 0045 (GPL-3.0), `watch/submission_tests.rs`; the
//! test of writes through another view of the same pages is one of a write
//! at the guarded view itself here, as Fatality does not guard aliases.
//! Each test asks with a journal of its own, not the shared one.

use super::*;
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree,
};

/// Write-watched address space of ours, committed a kernel page at a time.
struct Reservation(usize);

impl Reservation {
    fn new(bytes: usize) -> Self {
        const MEM_WRITE_WATCH: u32 = 0x20_0000;
        // SAFETY: fresh address space; each test commits only the pages it needs.
        let at = unsafe {
            VirtualAlloc(
                std::ptr::null(),
                bytes,
                MEM_RESERVE | MEM_WRITE_WATCH,
                PAGE_READWRITE,
            )
        };
        assert!(!at.is_null());
        Self(at as usize)
    }

    fn commit(&self, offset: usize) -> usize {
        let at = self.0 + offset;
        // SAFETY: the offset is a kernel page inside the live reservation.
        assert_eq!(
            unsafe { VirtualAlloc(at as *const _, KERNEL_PAGE, MEM_COMMIT, PAGE_READWRITE) }
                as usize,
            at
        );
        at
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        // SAFETY: this test owns the whole reservation.
        unsafe { VirtualFree(self.0 as *mut _, 0, MEM_RELEASE) };
    }
}

/// Two runs farther apart than [`AHEAD_GAP`] in one reservation: the old
/// asking takes one call for the pair of copies and another for the one
/// left alone; by allocation they are one call over the whole reservation.
#[test]
fn calls_and_coverage_for_two_runs_in_one_reservation() {
    let width = (AHEAD_GAP + 1) * PAGE;
    let memory = Reservation::new(3 * width);
    let left = memory.commit(0);
    let right = memory.commit(2 * width);
    let ranges = [
        (right, right + width),
        (left, left + width),
        (left, left + width),
    ];
    let pieces = sorted_pages(&ranges);
    let mut old = Journal::default();
    ask_nearby(&mut old, &pieces);
    ask_remaining(&mut old, &ranges);
    assert_eq!(old.stats.calls, [1, 1, 0, 0]);
    assert_eq!(
        old.stats.pages.iter().sum::<u64>(),
        (2 * width / KERNEL_PAGE) as u64
    );
    let mut new = Journal::default();
    ask_reservations(&mut new, &pieces);
    assert!(new.kept);
    assert_eq!(new.ahead.len(), 2);
    assert_eq!(new.stats.calls, [1, 0, 0, 0]);
    assert_eq!(new.stats.pages[0], (3 * width / KERNEL_PAGE) as u64);
    assert_eq!(new.stats.regions, 1);
}

/// Pages written in the gap between two pieces are reset by the joined
/// asking and journalled, but only the pieces asked for are answered from
/// the journal; a later store, and a page committed later, are found by the
/// next submission's asking.
#[test]
fn a_submission_journals_writes_in_holes_and_only_caches_requested_pieces() {
    let memory = Reservation::new(5 * PAGE);
    let left = memory.commit(0);
    let right = memory.commit(4 * PAGE);
    let gap = memory.commit(2 * PAGE);
    let first = left / PAGE;
    let pieces = [(first, first + 1), (first + 4, first + 5)];
    let mut j = Journal::default();
    // SAFETY: ordinary title stores to the committed islands.
    unsafe {
        (left as *mut u8).write_volatile(1);
        (gap as *mut u8).write_volatile(1)
    };
    ask_reservations(&mut j, &pieces);
    let before = j.asked;
    for _ in 0..2 {
        assert_eq!(
            cached(&j, first, first + 1),
            Some((before, vec![(first, before)]))
        );
    }
    assert!(cached(&j, first + 2, first + 3).is_none());
    assert_eq!(
        j.written[&(gap / PAGE)],
        before,
        "the reset in the gap was journalled"
    );
    assert_eq!(
        kernel_pages(&mut j, first, first + 5, Caller::Other),
        Some(0)
    );

    // A store between submissions needs no mapping notification. Commit a
    // reserved kernel page inside the first piece as well.
    let late = memory.commit(KERNEL_PAGE);
    // SAFETY: both addresses are now committed and writable.
    unsafe {
        (late as *mut u8).write_volatile(2);
        (right as *mut u8).write_volatile(2)
    };
    ask_reservations(&mut j, &pieces);
    assert!(j.asked > before);
    for p in [first, right / PAGE] {
        assert_eq!(cached(&j, p, p + 1), Some((j.asked, vec![(p, j.asked)])));
    }
    assert_eq!(
        j.written[&(gap / PAGE)],
        before,
        "no repeated report after the reset"
    );
    assert_eq!(
        kernel_pages(&mut j, first, first + 5, Caller::Other),
        Some(0)
    );
}

/// Stores racing the read-and-reset are reported by this asking or by the
/// next one, never lost.
#[test]
fn writes_racing_the_reset_are_in_this_submission_or_the_next() {
    let memory = Reservation::new(3 * PAGE);
    let addresses = [memory.commit(0), memory.commit(2 * PAGE)];
    let pieces = addresses.map(|at| (at / PAGE, at / PAGE + 1));
    let mut j = Journal::default();
    for byte in 1..=16 {
        let start = std::sync::Barrier::new(3);
        std::thread::scope(|threads| {
            for at in addresses {
                let start = &start;
                threads.spawn(move || {
                    start.wait();
                    // SAFETY: each writer has a distinct committed page.
                    unsafe { (at as *mut u8).write_volatile(byte) };
                });
            }
            start.wait();
            ask_reservations(&mut j, &pieces);
        });
        let racing = j.asked;
        ask_reservations(&mut j, &pieces);
        for (page, end) in pieces {
            let (_, seen) = cached(&j, page, end).unwrap();
            assert_eq!(seen.len(), 1);
            assert!(seen[0].1 >= racing, "the store escaped both resets");
        }
        assert_eq!(
            kernel_pages(&mut j, pieces[0].0, pieces[1].1, Caller::Other),
            Some(0)
        );
    }
}

/// Many small copies of a guarded view: the old asking failed in the kernel
/// for each, by halves too; by allocation the guards keep it with no kernel
/// call (unless `FATALITY_VIEW_ASK=1`), and a write to the view is still
/// reported by the guard.
#[test]
fn overlapping_copies_of_a_guarded_view_still_observe_writes() {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Memory::{
        CreateFileMappingW, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
        UnmapViewOfFile,
    };
    // SAFETY: a pagefile section of one block, mapped read-write; the view
    // holds its own reference after the handle is closed.
    let view = unsafe {
        let section = CreateFileMappingW(
            INVALID_HANDLE_VALUE,
            std::ptr::null(),
            PAGE_READWRITE,
            0,
            PAGE as u32,
            std::ptr::null(),
        );
        assert!(!section.is_null());
        let view = MapViewOfFile(section, FILE_MAP_WRITE, 0, 0, PAGE).Value as usize;
        CloseHandle(section);
        view
    };
    assert_ne!(view, 0);
    let ranges: Vec<_> = (0..32)
        .map(|i| (view + i * 64, view + i * 64 + 64))
        .collect();
    let pieces = sorted_pages(&ranges);
    let mut old = Journal::default();
    ask_nearby(&mut old, &pieces);
    ask_remaining(&mut old, &ranges);
    assert_eq!(old.stats.calls, [32, 1, 30, 0]);
    assert!(old.ahead.is_empty());
    assert!(guard(view, view + PAGE).is_some()); // now read-only
    let mut j = Journal::default();
    ask_reservations(&mut j, &pieces);
    assert!(j.kept && j.ahead.is_empty());
    assert_eq!(j.stats.calls, [u64::from(force_view_ask()), 0, 0, 0]);
    // SAFETY: our view; the write faults into the guards' handler.
    unsafe { ((view + 8) as *mut u8).write_volatile(1) };
    assert_eq!(guard(view, view + PAGE), Some(vec![view / PAGE]));
    // SAFETY: our view.
    unsafe { UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: view as *mut _ }) };
    title_memory_remapped(view, PAGE);
}

/// A piece running past its allocation fails alone; a piece inside it is
/// still asked and answered.
#[test]
fn a_piece_crossing_the_allocation_cannot_hide_a_watched_piece_inside_it() {
    let memory = Reservation::new(2 * PAGE);
    let at = memory.commit(PAGE);
    let first = memory.0 / PAGE;
    let mut j = Journal::default();
    // SAFETY: the write is in the second committed island.
    unsafe { (at as *mut u8).write_volatile(1) };
    ask_reservations(&mut j, &[(first, first + 3), (first + 1, first + 2)]);
    assert!(cached(&j, first, first + 3).is_none());
    assert_eq!(
        cached(&j, first + 1, first + 2),
        Some((j.asked, vec![(first + 1, j.asked)]))
    );
}

#[test]
fn even_a_completely_dirty_answer_fits_in_one_call() {
    let memory = Reservation::new(PAGE);
    let first = memory.0 / PAGE;
    for offset in (0..PAGE).step_by(KERNEL_PAGE) {
        let at = memory.commit(offset);
        // SAFETY: one ordinary store in each committed kernel page.
        unsafe { (at as *mut u8).write_volatile(1) };
    }
    let mut j = Journal::default();
    assert_eq!(
        kernel_pages(&mut j, first, first + 1, Caller::Other),
        Some(PAGE / KERNEL_PAGE)
    );
    assert_eq!(
        kernel_pages(&mut j, first, first + 1, Caller::Other),
        Some(0)
    );
    assert_eq!(j.stats.calls, [0, 0, 0, 2]);
    assert_eq!(j.stats.pages, [0, 0, 0, (2 * PAGE / KERNEL_PAGE) as u64]);
}

#[test]
fn cached_answers_keep_holes_and_reservation_boundaries() {
    let mut j = Journal {
        ordered: true,
        ..Default::default()
    };
    keep_requested(&mut j.ahead, &[(1, 3), (3, 6), (7, 10)]);
    keep_requested(&mut j.ahead, &[(8, 9), (9, 11)]);
    keep_requested(&mut j.ahead, &[(11, 12)]);
    for (first, last) in [(1, 6), (7, 10), (9, 11), (11, 12)] {
        assert!(cached(&j, first, last).is_some());
    }
    for (first, last) in [(5, 8), (6, 7), (10, 12)] {
        assert!(cached(&j, first, last).is_none());
    }
}

#[test]
fn two_tiny_reads_do_not_walk_a_large_unrequested_gap() {
    let memory = Reservation::new(32 << 20);
    let pages = [memory.commit(0) / PAGE, memory.commit(31 << 20) / PAGE];
    let mut j = Journal::default();
    ask_reservations(&mut j, &pages.map(|page| (page, page + 1)));
    assert_eq!(j.ahead.len(), 2);
    assert_eq!(j.stats.calls, [2, 0, 0, 0]);
    assert_eq!(j.stats.pages[0], (2 * PAGE / KERNEL_PAGE) as u64);
    assert_eq!(j.stats.regions, 0);
}
