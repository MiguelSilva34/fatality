//! Free roam (`FATALITY_FREEROAM=1`): nothing of the story plays (no recap, chapter card,
//! intro or mission); the player starts on foot in town. The mission's
//! thread is held from its creation (see [`HOLD`] and `early_tick`), and what it would have done
//! to start the game (end the loading screen, fade in) is done instead (`start_tick`).
//!
//! Every save we have resumes inside a mission (the prison, INT_CHASE « Partie de pêche »), and
//! editing the save did not stop the flow from starting it again (notes 45-saves §14). Here the
//! game is left to load as it does; then the threads are listed with the title's own natives
//! (SCRIPT_THREAD_ITERATOR_RESET / _GET_NEXT_THREAD_ID, _GET_HASH_OF_THREAD) and those named in
//! the plan are held or ended.
//!
//! Ending the mission is not enough: the story flow (0x5b5eeffe) starts it again within
//! seconds, and ending the flow leaves the game on a loading screen. So the mission's thread is
//! *held* instead (see [`hold`]): alive for the flow, never run again.
//!
//! `FATALITY_FREEROAM_PLAN=<seconds>:<what>,...`, the seconds counted from when the player is
//! in the world (its ped there, the screen faded in): `hold:<script hash>` holds the threads of
//! that script from then on, `exit:<hash>` asks them to end (REQUEST_THREAD_EXIT), `kill:<hash>`
//! ends them from themselves (TERMINATE_THREAD), `log` only lists the threads. The default plan
//! is [`PLAN`].
//!
//! The natives are known by their handler's hash in build 1.0.2.1 (NativeDB of
//! github.com/modpapi/scripthook-vi, CC BY 4.0).

use std::sync::Mutex;
use std::sync::atomic::Ordering as O;

use crate::script_hook::{call, now_ms_pub as now_ms, pack};

mod n {
    /// ()
    pub const SCRIPT_THREAD_ITERATOR_RESET: u64 = 0x232797b2c6c7d147;
    /// () -> thread id (0: no more)
    pub const SCRIPT_THREAD_ITERATOR_GET_NEXT_THREAD_ID: u64 = 0x817c8283c31c04e9;
    /// (thread id) -> script hash
    pub const GET_HASH_OF_THREAD: u64 = 0xca4d7c2f8db34762;
    /// (thread id)
    pub const TERMINATE_THREAD: u64 = 0xbf15e5ad7812ad51;
    /// (thread id): the thread is asked to end (it ends at its next wait, its own way)
    pub const REQUEST_THREAD_EXIT: u64 = 0xa8529b93821b9bce;
    /// () -> thread id
    pub const GET_ID_OF_THIS_THREAD: u64 = 0x9410969faaada3cb;
    /// (thread id, ignore killed state) -> bool
    pub const IS_THREAD_ACTIVE: u64 = 0x27059be8b91651c9;
    /// () -> ped
    pub const PLAYER_PED_ID: u64 = 0x6471f11ff69d8a77;
    /// () -> bool
    pub const IS_SCREEN_FADED_IN: u64 = 0x0430b50dc8065bd9;
    /// (bool): the "a mission is on" flag (a byte at RVA 0x98F84A8)
    pub const SET_MISSION_FLAG: u64 = 0xa57d0a7c46c570f5;
}

/// The story flow's script (story000): it starts the missions, and the game does not load
/// without it.
const STORY_FLOW: u32 = 0x5b5e_effe;

/// The plan when none is given: list the threads. (The mission is held from its creation, see
/// [`HOLD`]; `hold:others` here would also hold the ambient scripts the story flow starts once
/// the player is in the world.)
pub const PLAN: &str = "0:log";

/// Free roam is asked for.
pub fn wanted() -> bool {
    victory_gpu::flag("FREEROAM").as_deref() == Some("1")
}

#[derive(Debug, Clone)]
enum Step {
    Log,
    /// Ended by TERMINATE_THREAD, called from the thread itself (called from another thread,
    /// it faulted inside and the game ended 30 s later: run f1).
    Kill(u32),
    /// Asked to end (REQUEST_THREAD_EXIT).
    Exit(u32),
    /// Held: alive, in the list, but never run again (see [`hold`]).
    Hold(u32),
    /// Holds the scripts running then, but the story flow.
    HoldOthers,
    /// SET_MISSION_FLAG(false).
    NoMissionFlag,
}

struct State {
    plan: Vec<(u64, Step)>,
    /// When the player was first seen in the world.
    ready_at: Option<u64>,
    last: u64,
    /// Script hashes ended so far (ended again when they come back), and how.
    killed: Vec<(u32, bool)>,
    /// Script hashes held, and the thread ids held so far.
    held: Vec<u32>,
    held_ids: Vec<u32>,
    /// When the threads were last listed (the iterator is the game's too: not too often).
    listed: u64,
    list: Vec<(u32, u32)>,
    /// The threads seen last, to log changes only.
    seen: Vec<(u32, u32)>,
    /// The threads our tick ran on in the last 30 s (a held thread is never among them), and
    /// when they were last told.
    ran_on: Vec<u32>,
    ran_told: u64,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn parse(plan: &str) -> Vec<(u64, Step)> {
    plan.split(',')
        .filter_map(|e| {
            let (t, what) = e.trim().split_once(':')?;
            let t: u64 = t.trim().parse().ok()?;
            let step = match what.trim() {
                "log" => Step::Log,
                "hold:others" => Step::HoldOthers,
                "nomissionflag" => Step::NoMissionFlag,
                w => {
                    let (how, h) = w.split_once(':')?;
                    let h = u32::from_str_radix(h.trim().trim_start_matches("0x"), 16).ok()?;
                    match how {
                        "kill" => Step::Kill(h),
                        "exit" => Step::Exit(h),
                        "hold" => Step::Hold(h),
                        _ => return None,
                    }
                }
            };
            Some((t * 1000, step))
        })
        .collect()
}

/// The hook is in: the plan from now on.
pub fn hooked() {
    let plan = victory_gpu::flag("FREEROAM_PLAN").unwrap_or_else(|| PLAN.to_owned());
    if crate::script_hook::natives().is_some() && threads_table_code().is_none() {
        tracing::warn!("free roam: the script threads' table is not where it is known; no thread can be held");
    }
    let steps = parse(&plan);
    println!("free roam     plan {plan}");
    tracing::info!(%plan, "free roam: on");
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = Some(State { plan: steps, ready_at: None, last: 0, killed: Vec::new(), held: Vec::new(), held_ids: Vec::new(), seen: Vec::new(), listed: 0, list: Vec::new(), ran_on: Vec::new(), ran_told: 0 });
    let hidden = hidden_start();
    tracing::info!(hidden, "free roam: start mode (FATALITY_FREEROAM_START: hidden plays the story's start behind a black screen)");
    // Hidden: the mission runs its start (and sets up the game's interface), held only at the
    // hand-over; direct: held from its creation.
    let early = victory_gpu::flag("FREEROAM_HOLD").unwrap_or_else(|| if hidden { "none".to_owned() } else { HOLD.to_owned() });
    early_setup(&early);
    tracing::info!(hold = %early, "free roam: threads held from their creation");
    crate::script_hook::set_every_native(early_tick);
    start_setup();
    crate::script_hook::set_frame_tick(tick);
}

/// The script threads: (id, script hash).
///
/// # Safety
/// On a script thread between natives.
unsafe fn threads() -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    // SAFETY: as the caller promises.
    unsafe {
        if call(n::SCRIPT_THREAD_ITERATOR_RESET, &[]).is_none() {
            return out;
        }
        for _ in 0..512 {
            let id = call(n::SCRIPT_THREAD_ITERATOR_GET_NEXT_THREAD_ID, &[]).unwrap_or_default()[0] as u32;
            if id == 0 {
                break;
            }
            let hash = call(n::GET_HASH_OF_THREAD, &[u64::from(id)]).unwrap_or_default()[0] as u32;
            out.push((id, hash));
        }
    }
    out
}

fn tick() {
    trunk_key();
    env_log();
    hud_snap();
    start_tick();
    late_teleport();
    hud_dump();
    let now = now_ms();
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(st) = guard.as_mut() else { return };
    if let Some(ready) = st.ready_at {
        // SAFETY: on a script thread between natives.
        let me = unsafe { call(n::GET_ID_OF_THIS_THREAD, &[]) }.unwrap_or_default()[0] as u32;
        if !st.ran_on.contains(&me) {
            st.ran_on.push(me);
        }
        if now - st.ran_told >= 30_000 {
            st.ran_on.sort_unstable();
            tracing::info!(after_s = (now - ready) / 1000, threads = ?st.ran_on, held = ?st.held_ids, "free roam: threads that ran natives in the last 30 s");
            st.ran_on.clear();
            st.ran_told = now;
        }
    }
    if now.saturating_sub(st.last) < 500 {
        return;
    }
    st.last = now;
    // SAFETY: the tick runs on a script thread between natives.
    unsafe {
        if st.ready_at.is_none() {
            let ped = call(n::PLAYER_PED_ID, &[]).unwrap_or_default();
            let faded_in = call(n::IS_SCREEN_FADED_IN, &[]).is_some_and(|r| r[0] & 0xff != 0);
            if (ped[0] != 0 || ped[1] != 0) && faded_in {
                st.ready_at = Some(now);
                tracing::info!("free roam: the player is in the world");
            } else {
                return;
            }
        }
        let since = now - st.ready_at.unwrap_or(now);
        // The steps now due.
        let due: Vec<Step> = st.plan.iter().filter(|(t, _)| *t <= since).map(|(_, s)| s.clone()).collect();
        st.plan.retain(|(t, _)| *t > since);
        let mut log = false;
        if due.iter().any(|s| matches!(s, Step::HoldOthers)) {
            st.list = threads();
            st.listed = now;
        }
        for s in &due {
            match *s {
                Step::Log => log = true,
                Step::HoldOthers => {
                    for &(_, h) in &st.list {
                        if h != STORY_FLOW && h != 0 && !st.held.contains(&h) {
                            st.held.push(h);
                            tracing::info!(script = format_args!("{h:#010x}"), after_s = since / 1000, "free roam: holding the threads of this script from now on");
                        }
                    }
                }
                Step::NoMissionFlag => {
                    let done = call(n::SET_MISSION_FLAG, &[0]).is_some();
                    tracing::info!(done, after_s = since / 1000, "free roam: mission flag cleared");
                }
                Step::Hold(h) => {
                    if !st.held.contains(&h) {
                        st.held.push(h);
                    }
                    tracing::info!(script = format_args!("{h:#010x}"), after_s = since / 1000, "free roam: holding the threads of this script from now on");
                }
                Step::Kill(h) | Step::Exit(h) => {
                    let kill = matches!(s, Step::Kill(_));
                    st.killed.retain(|(x, _)| *x != h);
                    st.killed.push((h, kill));
                    tracing::info!(script = format_args!("{h:#010x}"), kill, after_s = since / 1000, "free roam: ending the threads of this script from now on");
                }
            }
        }
        if !due.is_empty() || now - st.listed >= 5000 {
            st.listed = now;
            st.list = threads();
        }
        let list = st.list.clone();
        log |= list != st.seen;
        if log {
            let text: Vec<String> = list.iter().map(|(id, h)| format!("{id}:{h:#010x}")).collect();
            tracing::info!(after_s = since / 1000, threads = %text.join(" "), "free roam: script threads");
            st.seen = list.clone();
        }
        for &(id, h) in &list {
            if st.held.contains(&h) && (!st.held_ids.contains(&id) || !is_held(id)) {
                match hold(id) {
                    Some(was) => {
                        if !st.held_ids.contains(&id) {
                            st.held_ids.push(id);
                        }
                        tracing::info!(thread = id, script = format_args!("{h:#010x}"), priority_was = was, "free roam: thread held (alive, no longer run)");
                    }
                    None => tracing::warn!(thread = id, "free roam: thread not found in the threads' table"),
                }
            }
        }
        let me = call(n::GET_ID_OF_THIS_THREAD, &[]).unwrap_or_default()[0] as u32;
        for &(id, h) in &list {
            let Some(&(_, kill)) = st.killed.iter().find(|(x, _)| *x == h) else { continue };
            if !call(n::IS_THREAD_ACTIVE, &[u64::from(id), 0]).is_some_and(|r| r[0] & 0xff != 0) {
                continue;
            }
            if kill {
                // Only from the thread itself, as a script ends itself.
                if id == me {
                    let done = call(n::TERMINATE_THREAD, &[u64::from(id)]).is_some();
                    tracing::info!(thread = id, script = format_args!("{h:#010x}"), done, "free roam: thread ended (from itself)");
                    st.listed = 0;
                }
            } else if now - st.listed < 600 {
                let done = call(n::REQUEST_THREAD_EXIT, &[u64::from(id)]).is_some();
                tracing::info!(thread = id, script = format_args!("{h:#010x}"), done, "free roam: thread asked to end");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans_are_read() {
        let p = parse("0:log, 30:kill:0x72e73a29,90:kill:5b5eeffe,x:y,5:exit:12,7:hold:0x72e73a29,1:hold:others,2:nomissionflag");
        assert_eq!(p.len(), 7);
        assert!(matches!(p[5], (1_000, Step::HoldOthers)));
        assert!(matches!(p[6], (2_000, Step::NoMissionFlag)));
        assert!(matches!(p[4], (7_000, Step::Hold(0x72e7_3a29))));
        assert!(matches!(p[3], (5_000, Step::Exit(0x12))));
        assert!(matches!(p[1], (30_000, Step::Kill(0x72e7_3a29))));
        assert!(matches!(p[2], (90_000, Step::Kill(0x5b5e_effe))));
    }
}

// ---------------------------------------------------------------------------------------------
// Holding a thread. The script scheduler (RVA 0x3DEC110) walks the threads' table (a pointer
// at RVA 0x9DF7858, its count a u16 at RVA 0x9DF7860) and runs each one, except a thread whose
// priority (+0x34C, what SET_THIS_THREAD_PRIORITY sets, RVA 0x1564B60) is 100: that one it
// skips. Such a thread stays alive (id +0x348 kept, state +0x344 kept), so IS_THREAD_ACTIVE
// still says yes and the story flow does not start the mission again; its program just never
// moves on. A change of priority sets the scheduler's "sort again" flag (RVA 0x98C1851), as the
// title's setter does.
//
// (Ending the run function early for a thread was tried first: its context is the machine's,
// shared by every thread, and script calls made from natives push frames on it that were then
// never taken off: int3 at RVA 0x3DE1FF3, the frame stack's overflow check, runs f5 and f6.)

const THREADS_AT: usize = 0x9DF7858;
const THREADS_COUNT_AT: usize = 0x9DF7860;
const RESORT_AT: usize = 0x98C1851;
const OFF_ID: usize = 0x348;
const OFF_PRIORITY: usize = 0x34C;
/// The priority the scheduler skips.
const PRIORITY_HELD: u32 = 100;

/// The threads' table (address of its first entry, count), checked against the code that
/// reads it (the iterator's `mov rdx, [table]` at RVA 0x1CD35C3).
fn threads_table() -> Option<(usize, usize)> {
    let base = threads_table_code()?;
    // SAFETY: the title's data, at the place its code reads.
    unsafe {
        let table = ((base + THREADS_AT) as *const usize).read();
        let count = ((base + THREADS_COUNT_AT) as *const u16).read() as usize;
        crate::script_hook::readable(table).then_some((table, count))
    }
}

/// The image base, when the code reading the threads' table is as known.
fn threads_table_code() -> Option<usize> {
    let nat = crate::script_hook::natives()?;
    let base = nat.base;
    let read_at = base + 0x1CD35C3;
    if read_at < nat.text.0 || read_at + 7 > nat.text.1 {
        return None;
    }
    // SAFETY: the title's code.
    let code = unsafe { *(read_at as *const [u8; 7]) };
    if code[..3] != [0x48, 0x8b, 0x15] || read_at + 7 + i32::from_le_bytes([code[3], code[4], code[5], code[6]]) as isize as usize != base + THREADS_AT {
        return None;
    }
    Some(base)
}

/// Thread `id` has the priority the scheduler skips.
fn is_held(id: u32) -> bool {
    thread_object(id).is_some_and(|t| {
        // SAFETY: a thread object of the title's table.
        unsafe { ((t + OFF_PRIORITY) as *const u32).read() == PRIORITY_HELD }
    })
}

/// Thread `id`'s object in the threads' table.
fn thread_object(id: u32) -> Option<usize> {
    let (table, count) = threads_table()?;
    (0..count.min(1024)).find_map(|i| {
        // SAFETY: an entry of the title's table (count from the title).
        let t = unsafe { ((table + 8 * i) as *const usize).read() };
        // SAFETY: a thread object of the title's table.
        (crate::script_hook::readable(t) && unsafe { ((t + OFF_ID) as *const u32).read() } == id).then_some(t)
    })
}

/// Sets the priority the scheduler skips on thread `id`: its priority before, if found.
fn hold(id: u32) -> Option<u32> {
    let base = crate::script_hook::natives()?.base;
    let t = thread_object(id)?;
    // SAFETY: a thread object of the title's table; the flag the title's setter sets.
    unsafe {
        let p = (t + OFF_PRIORITY) as *mut u32;
        let was = p.read();
        p.write_volatile(PRIORITY_HELD);
        ((base + RESORT_AT) as *mut u8).write_volatile(1);
        Some(was)
    }
}

// ---------------------------------------------------------------------------------------------
// Holding threads from their creation (`FATALITY_FREEROAM_HOLD=<hash>,...` or `all`: every
// script but the story flow). The threads' table is looked at after every native a script
// thread finishes, so a thread started by a native (START_NEW_SCRIPT...) is held before the
// scheduler first runs it; each new thread and each one that ends is logged.

/// Held when nothing is given.
pub const HOLD: &str = "0x72e73a29";
/// Held once they have called this native (`FATALITY_FREEROAM_HOLD_AFTER=<hash>`; 0, the
/// default: from their creation, before they first run). Held only after their
/// SHUTDOWN_LOADING_SCREEN (0x7779252003e86281), the mission has registered its callbacks, which
/// the engine calls whatever the thread's priority (the dispatcher at RVA 0x29D1230): the recap
/// and the chapter card still came (run g4).
pub const HOLD_AFTER: u64 = 0;
const OFF_STATE: usize = 0x344;
const OFF_HASH: usize = 0x2B8;

struct Early {
    /// A thread has been held.
    held: bool,
    all: bool,
    hashes: Vec<u32>,
    /// Held only once they have called this native (`FATALITY_FREEROAM_HOLD_AFTER`; 0: from
    /// their creation), and the scripts that have.
    after: u64,
    armed: Vec<u32>,
    /// Threads never held (the mission's thread asked to end at the hand-over: held, it would
    /// never end).
    spare: Vec<u32>,
    /// Threads alive at the last look: (id, hash).
    known: Vec<(u32, u32)>,
}
static EARLY: Mutex<Option<Early>> = Mutex::new(None);

fn early_setup(list: &str) {
    let all = list.split(',').any(|h| h.trim() == "all");
    let hashes = list.split(',').filter_map(|h| u32::from_str_radix(h.trim().trim_start_matches("0x"), 16).ok()).collect();
    let after = victory_gpu::flag("FREEROAM_HOLD_AFTER")
        .map_or(Some(HOLD_AFTER), |h| u64::from_str_radix(h.trim().trim_start_matches("0x"), 16).ok())
        .unwrap_or(0);
    *EARLY.lock().unwrap_or_else(|e| e.into_inner()) = Some(Early { held: false, all, hashes, after, armed: Vec::new(), spare: Vec::new(), known: Vec::new() });
}

/// Printable runs of 6+ bytes in a thread object's first 0x400 bytes (its script's name, for
/// the log).
fn names_in(t: usize) -> String {
    let mut out = Vec::new();
    let mut run = Vec::new();
    for off in 0..0x400usize {
        // SAFETY: a thread object of the title's table (objects are larger than 0x400 bytes:
        // fields up to +0x34C are read by the title).
        let b = unsafe { ((t + off) as *const u8).read() };
        if (0x20..0x7f).contains(&b) {
            run.push(b);
        } else {
            if run.len() >= 6 {
                out.push(format!("+{:#x}:{}", off - run.len(), String::from_utf8_lossy(&run)));
            }
            run.clear();
        }
    }
    out.join(" ")
}

/// Research aid (`FATALITY_FREEROAM_NATIVES=1`): each native a script calls, logged the first
/// time that script calls it.
fn natives_seen() {
    // `1`, or the milliseconds after which natives are logged (a fresh set from then on).
    static FROM: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    let Some(from) = *FROM.get_or_init(|| victory_gpu::flag("FREEROAM_NATIVES").and_then(|v| v.parse::<u64>().ok()).map(|v| if v == 1 { 0 } else { v })) else {
        return;
    };
    if now_ms() < from {
        return;
    }
    static SEEN: Mutex<Option<std::collections::HashSet<(u32, u64)>>> = Mutex::new(None);
    let Some(native) = crate::script_hook::last_native() else { return };
    let Some(t) = crate::script_hook::current_thread_object() else { return };
    // SAFETY: a thread object of the title's.
    let (script, id) = unsafe { (((t + OFF_HASH) as *const u32).read(), ((t + OFF_ID) as *const u32).read()) };
    let Ok(mut seen) = SEEN.try_lock() else { return };
    if seen.get_or_insert_with(Default::default).insert((script, native)) {
        tracing::info!(script = format_args!("{script:#010x}"), thread = id, native = format_args!("{native:#018x}"), at_ms = now_ms(), "free roam: native first called by script");
    }
}

/// Research aid (`FATALITY_FREEROAM_HELD_TRACE=1`): a held thread that still runs natives;
/// where from (the stack's return addresses into the title, once per burst).
fn held_running() {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ON.get_or_init(|| victory_gpu::flag("FREEROAM_HELD_TRACE").as_deref() == Some("1")) {
        return;
    }
    static SEEN: Mutex<Vec<Vec<usize>>> = Mutex::new(Vec::new());
    let Some(t) = crate::script_hook::current_thread_object() else { return };
    // SAFETY: a thread object of the title's.
    let prio = unsafe { ((t + OFF_PRIORITY) as *const u32).read() };
    if prio != PRIORITY_HELD {
        return;
    }
    let Some(nat) = crate::script_hook::natives() else { return };
    // The stack read upward for values that are return addresses into the title's code (after a
    // call), as the script hook finds the machine's caller.
    let here = 0usize;
    let mut slot = std::ptr::addr_of!(here) as usize & !7;
    let mut rvas: Vec<usize> = Vec::new();
    let base: usize;
    // SAFETY: the TEB's StackBase of this thread.
    unsafe { std::arch::asm!("mov {}, gs:[0x08]", out(reg) base) };
    for _ in 0..0x1000 {
        slot += 8;
        if slot + 8 > base {
            break;
        }
        // SAFETY: this thread's own stack, above our frame (0x4000 bytes: well inside it).
        let v = unsafe { (slot as *const usize).read() };
        if v > nat.text.0 + 8 && v < nat.text.1 {
            // SAFETY: inside the title's code.
            let b = unsafe { std::slice::from_raw_parts((v - 6) as *const u8, 6) };
            if b[1] == 0xe8 || (b[4] == 0xff && b[5] & 0xf8 == 0xd0) || (b[3] == 0xff && (b[4] & 0x38) == 0x10) || (b[2] == 0xff && (b[3] & 0x38) == 0x10) {
                rvas.push(v - nat.base);
                if rvas.len() >= 48 {
                    break;
                }
            }
        }
    }
    let key: Vec<usize> = rvas.iter().take(8).copied().collect();
    let Ok(mut seen) = SEEN.try_lock() else { return };
    static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let now = now_ms();
    if now.saturating_sub(LAST.load(O::Relaxed)) < 1500 {
        return;
    }
    LAST.store(now, O::Relaxed);
    if seen.len() < 30 {
        // SAFETY: as above.
        let (id, script) = unsafe { (((t + OFF_ID) as *const u32).read(), ((t + OFF_HASH) as *const u32).read()) };
        let text: Vec<String> = rvas.iter().map(|r| format!("{r:#x}")).collect();
        tracing::info!(thread = id, script = format_args!("{script:#010x}"), native = ?crate::script_hook::last_native().map(|h| format!("{h:#x}")), at_ms = now_ms(), path = %text.join(" "), "free roam: a held thread ran a native");
        seen.push(key);
    }
}

/// Research aid (`FATALITY_FREEROAM_FADES=1`): the natives just before the screen starts to
/// fade in for the first time.
fn fade_watch() {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    static RING: Mutex<Vec<String>> = Mutex::new(Vec::new());
    if !*ON.get_or_init(|| victory_gpu::flag("FREEROAM_FADES").as_deref() == Some("1")) || DONE.load(O::Relaxed) {
        return;
    }
    let Some(native) = crate::script_hook::last_native() else { return };
    let script = crate::script_hook::current_thread_object().map_or(0, |t| {
        // SAFETY: a thread object of the title's.
        unsafe { ((t + OFF_HASH) as *const u32).read() }
    });
    let Ok(mut ring) = RING.try_lock() else { return };
    ring.push(format!("{script:#x}:{native:#x}"));
    if ring.len() > 24 {
        ring.remove(0);
    }
    // SAFETY: between natives on a script thread (the every-native hook).
    let fading = unsafe { call(0x005d_10db_f313_339c, &[]).is_some_and(|r| r[0] & 0xff != 0) || call(n::IS_SCREEN_FADED_IN, &[]).is_some_and(|r| r[0] & 0xff != 0) };
    if fading {
        DONE.store(true, O::Relaxed);
        tracing::info!(at_ms = now_ms(), last = %ring.join(" "), "free roam: the screen fades in; the natives before");
    }
}

fn early_tick() {
    if KILL_MISSION.load(O::Relaxed) {
        if let Some(t) = crate::script_hook::current_thread_object() {
            // SAFETY: a thread object of the title's.
            let (hash, id) = unsafe { (((t + OFF_HASH) as *const u32).read(), ((t + OFF_ID) as *const u32).read()) };
            if hash == 0x72e7_3a29 {
                KILL_MISSION.store(false, O::Relaxed);
                // SAFETY: on the mission's own thread, between natives (as a script ends itself).
                let done = unsafe { call(n::TERMINATE_THREAD, &[u64::from(id)]) }.is_some();
                tracing::info!(thread = id, done, at_ms = now_ms(), "free roam: the mission ended from itself at the hand-over");
            }
        }
    }
    if crate::script_hook::last_native() == Some(HANDOVER_NATIVE) && HANDOVER_AT.load(O::Relaxed) == 0 {
        HANDOVER_AT.store(now_ms().max(1), O::Relaxed);
        tracing::info!(at_ms = now_ms(), "free roam: the story hands over (its HUD request)");
    }
    native_counts();
    fade_watch();
    natives_seen();
    held_running();
    let Some(base) = threads_table_code() else { return };
    let Some((table, count)) = threads_table() else { return };
    let Ok(mut guard) = EARLY.try_lock() else { return };
    let Some(e) = guard.as_mut() else { return };
    if e.after != 0 && crate::script_hook::last_native() == Some(e.after) {
        if let Some(t) = crate::script_hook::current_thread_object() {
            // SAFETY: a thread object of the title's.
            let h = unsafe { ((t + OFF_HASH) as *const u32).read() };
            if !e.armed.contains(&h) {
                e.armed.push(h);
                tracing::info!(script = format_args!("{h:#010x}"), native = format_args!("{:#x}", e.after), at_ms = now_ms(), "free roam: script called the native it is held after");
            }
        }
    }
    let mut alive: Vec<(u32, u32)> = Vec::with_capacity(count);
    for i in 0..count.min(1024) {
        // SAFETY: an entry of the title's table (count from the title).
        let t = unsafe { ((table + 8 * i) as *const usize).read() };
        if !crate::script_hook::readable(t) {
            continue;
        }
        // SAFETY: a thread object of the title's table.
        let (id, state, hash, prio) = unsafe {
            (((t + OFF_ID) as *const u32).read(), ((t + OFF_STATE) as *const u8).read(), ((t + OFF_HASH) as *const u32).read(), ((t + OFF_PRIORITY) as *const u32).read())
        };
        if id == 0 || (4..=7).contains(&state) {
            continue;
        }
        alive.push((id, hash));
        let wanted = hash != 0 && ((e.all && hash != STORY_FLOW) || e.hashes.contains(&hash)) && (e.after == 0 || e.armed.contains(&hash)) && !e.spare.contains(&id);
        let new = !e.known.iter().any(|&(k, _)| k == id);
        if new {
            tracing::info!(thread = id, script = format_args!("{hash:#010x}"), state, priority = prio, at_ms = now_ms(), names = %names_in(t), "free roam: new script thread");
        }
        if wanted && prio != PRIORITY_HELD {
            // SAFETY: the thread object's priority, and the scheduler's "sort again" flag, as
            // the title's setter writes them.
            unsafe {
                ((t + OFF_PRIORITY) as *mut u32).write_volatile(PRIORITY_HELD);
                ((base + RESORT_AT) as *mut u8).write_volatile(1);
            }
            e.held = true;
            tracing::info!(thread = id, script = format_args!("{hash:#010x}"), priority_was = prio, new, "free roam: thread held from its creation");
        }
    }
    for &(id, hash) in &e.known {
        if !alive.iter().any(|&(k, _)| k == id) {
            tracing::info!(thread = id, script = format_args!("{hash:#010x}"), at_ms = now_ms(), "free roam: script thread ended");
        }
    }
    e.known = alive;
}

// ---------------------------------------------------------------------------------------------
// The start without the story. The mission thread is held from its creation (above), before it
// runs: it is the one that would end the loading screen (SHUTDOWN_LOADING_SCREEN 2.6 s after
// it starts, run g2), play the "previously" recap, the chapter card and the intro, and put
// the player on the boat. So that is done here instead, from the story flow's thread: the
// loading screen ended, the screen faded in, the player put on foot at the spawn point
// (`FATALITY_FREEROAM_SPAWN=x,y,z,heading in degrees`; z 0: the ground there).

mod s {
    /// ()
    pub const SHUTDOWN_LOADING_SCREEN: u64 = 0x7779252003e86281;
    /// () -> bool
    pub const GET_IS_LOADING_SCREEN_ACTIVE: u64 = 0x6f9a64f38e2b40a7;
    /// () -> bool
    pub const IS_SCREEN_FADED_OUT: u64 = 0x20d007b80ab8d37f;
    /// (entity, heading)
    pub const SET_ENTITY_HEADING: u64 = 0xba3b9ae430d463f9;
    /// (ped, b1, reset crouch)
    pub const CLEAR_PED_TASKS_IMMEDIATELY: u64 = 0x834cdf67555cb075;
    /// (ped, b1, b2, at get in) -> bool
    pub const IS_PED_IN_ANY_VEHICLE: u64 = 0xe2da35f466854298;
    /// (entity, toggle)
    pub const FREEZE_ENTITY_POSITION: u64 = 0x294e68ab82610485;
}

/// The title's screen fade-in (RVA 0x1D87EB0): `(ms, &colour, slot, curve)`. The loading
/// screen's fade-out sits in slot 2 (the loading transition, RVA 0x2B1CBB0, fades in with slot 2);
/// natives use slot 1. It requests the fade from the fade stack (RVA 0x3238BB0) as the natives do.
const FADE_IN_AT: usize = 0x1D87EB0;
const FADE_IN_HEAD: [u8; 8] = [0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x38];

/// Fades the screen in from fade slot `slot`; `false` where the code is not the one known.
///
/// # Safety
/// On a script thread between natives (as the natives that call it).
unsafe fn fade_in(ms: u32, slot: u32) -> bool {
    let Some(nat) = crate::script_hook::natives() else { return false };
    let at = nat.base + FADE_IN_AT;
    if at + 8 > nat.text.1 {
        return false;
    }
    // SAFETY: the title's code.
    if unsafe { *(at as *const [u8; 8]) } != FADE_IN_HEAD {
        return false;
    }
    let colour: u32 = 0xff00_0000;
    // SAFETY: the title's function with the arguments its callers give it.
    unsafe {
        let f: extern "win64" fn(u32, *const u32, u32, u32) = std::mem::transmute(at);
        f(ms, &colour, slot, 0);
    }
    true
}

/// Where the player starts when no spawn point is given.
pub const SPAWN: &str = "-1271.0,313.0,0,0";

struct Start {
    spawn: (f32, f32, f32, f32),
    phase: u8,
    /// When the next phase is due.
    at: u64,
    /// When the player was put at the spawn point (waiting for the ground there).
    placed: u64,
    told: u64,
}
static START: Mutex<Option<Start>> = Mutex::new(None);

fn parse_spawn(text: &str) -> Option<(f32, f32, f32, f32)> {
    let v: Vec<f32> = text.split(',').map(|x| x.trim().parse::<f32>()).collect::<Result<_, _>>().ok()?;
    match v[..] {
        [x, y, z] => Some((x, y, z, 0.0)),
        [x, y, z, h] => Some((x, y, z, h)),
        _ => None,
    }
}

fn start_setup() {
    let text = victory_gpu::flag("FREEROAM_SPAWN").unwrap_or_else(|| SPAWN.to_owned());
    let spawn = parse_spawn(&text).or_else(|| parse_spawn(SPAWN)).unwrap_or_default();
    tracing::info!(?spawn, "free roam: start without the story");
    *START.lock().unwrap_or_else(|e| e.into_inner()) = Some(Start { spawn, phase: 0, at: 0, placed: 0, told: 0 });
}

/// A thread is held (the story will not start the game by itself).
fn any_held() -> bool {
    EARLY.try_lock().ok().and_then(|g| g.as_ref().map(|e| e.held)).unwrap_or(false)
}

/// Research aid (`FATALITY_FREEROAM_CALLS=<hash>:<arg>,<arg>;...` or `/` between them, hex):
/// natives called once
/// when the player is on the ground at the spawn point.
///
/// # Safety
/// On a script thread between natives.
unsafe fn extra_calls() {
    let Some(list) = victory_gpu::flag("FREEROAM_CALLS") else { return };
    for item in list.split([';', '/']) {
        let (h, args) = item.split_once(':').unwrap_or((item, ""));
        let Ok(h) = u64::from_str_radix(h.trim().trim_start_matches("0x"), 16) else { continue };
        let args: Vec<u64> = args.split(',').filter(|a| !a.trim().is_empty()).filter_map(|a| u64::from_str_radix(a.trim().trim_start_matches("0x"), 16).ok()).collect();
        // SAFETY: as the caller promises (the native and its arguments are the tester's).
        let r = unsafe { call(h, &args) };
        tracing::info!(native = format_args!("{h:#x}"), ?args, ret = ?r, "free roam: extra native called");
    }
}

fn start_tick() {
    if hidden_start() {
        hidden_tick();
        return;
    }
    let now = now_ms();
    let Ok(mut guard) = START.try_lock() else { return };
    let Some(st) = guard.as_mut() else { return };
    if st.phase >= 4 || now < st.at {
        return;
    }
    // SAFETY: the frame tick runs on a script thread between natives.
    unsafe {
        let flag = |h: u64| call(h, &[]).is_some_and(|r| r[0] & 0xff != 0);
        let ped = crate::player::ped();
        match st.phase {
            0 => {
                if any_held() && (ped[0] != 0 || ped[1] != 0) {
                    st.phase = 1;
                    st.at = now + 1500;
                    tracing::info!(at_ms = now, loading = flag(s::GET_IS_LOADING_SCREEN_ACTIVE), "free roam: the story is held; starting without it");
                }
            }
            1 => {
                call(s::SHUTDOWN_LOADING_SCREEN, &[]);
                let faded = fade_in(500, 2);
                tracing::info!(faded, "free roam: screen fade-in asked (slot 2)");
                let (x, y, z, h) = st.spawn;
                call(s::CLEAR_PED_TASKS_IMMEDIATELY, &[ped[0], ped[1], 0, 0]);
                let z0 = if z != 0.0 { z } else { 120.0 };
                call(crate::player::n::SET_ENTITY_COORDS, &[ped[0], ped[1], pack(x, y), pack(z0, 0.0), 0, 0, 0, 1, 0]);
                call(s::SET_ENTITY_HEADING, &[ped[0], ped[1], u64::from(h.to_radians().to_bits())]);
                if z == 0.0 {
                    // Kept up there until the ground under it is known.
                    call(s::FREEZE_ENTITY_POSITION, &[ped[0], ped[1], 1]);
                }
                st.placed = now;
                st.phase = if z == 0.0 { 2 } else { 3 };
                st.at = now + 500;
                tracing::info!(at_ms = now, x, y, z = z0, heading = h, "free roam: loading screen ended, player put at the spawn point");
            }
            2 => {
                let (x, y, _, _) = st.spawn;
                let g = crate::player::ground(x, y);
                if g.is_some() || now - st.placed > 15_000 {
                    let z = g.map_or(120.0, |g| g + 1.0);
                    call(crate::player::n::SET_ENTITY_COORDS, &[ped[0], ped[1], pack(x, y), pack(z, 0.0), 0, 0, 0, 1, 0]);
                    call(s::FREEZE_ENTITY_POSITION, &[ped[0], ped[1], 0]);
                    tracing::info!(at_ms = now, ground = ?g, z, "free roam: player on the ground at the spawn point");
                    extra_calls();
                    hud_poke();
                    set_time_and_weather();
                    st.phase = 3;
                    st.told = now;
                }
                st.at = now + 500;
            }
            _ => {
                // A while of looking at how things stand, then nothing more.
                if now - st.told >= 3000 {
                    st.told = now;
                    let (px, py, pz) = crate::player::position();
                    let in_vehicle = call(s::IS_PED_IN_ANY_VEHICLE, &[ped[0], ped[1], 0, 0, 0]).is_some_and(|r| r[0] & 0xff != 0);
                    tracing::info!(at_ms = now, x = px, y = py, z = pz, in_vehicle, loading = flag(s::GET_IS_LOADING_SCREEN_ACTIVE), faded_in = flag(n::IS_SCREEN_FADED_IN), faded_out = flag(s::IS_SCREEN_FADED_OUT), "free roam: state");
                    if in_vehicle && now - st.placed < 10_000 {
                        // Still in the save's boat (or a seat the story put it in): on foot.
                        call(s::CLEAR_PED_TASKS_IMMEDIATELY, &[ped[0], ped[1], 0, 0]);
                    }
                    if now - st.placed > 20_000 && !in_vehicle && victory_gpu::flag("FREEROAM_DRIVE").as_deref() == Some("1") && !DROVE.swap(true, O::Relaxed) {
                        seat_in_nearby_vehicle(ped);
                    }
                    if victory_gpu::flag("FREEROAM_CALLS_EVERY").as_deref() == Some("1") {
                        extra_calls();
                    }
                    if flag(s::IS_SCREEN_FADED_OUT) {
                        // Still dark: the other slots, one per look.
                        let slot = ((now - st.placed) / 3000 % 4) as u32;
                        let faded = fade_in(500, slot);
                        tracing::info!(slot, faded, "free roam: screen still dark; fade-in asked again");
                    }
                    if now - st.placed > 60_000 {
                        st.phase = 4;
                    }
                    if now - st.placed > 5_000 && !SCAN_STOPPED.swap(true, O::Relaxed) {
                        stop_scan();
                    }
                }
            }
        }
    }
}

/// Research aid (`FATALITY_FREEROAM_HUD_DUMP=1`): the HUD object (pointer at RVA 0x74FC260) and
/// the minimap object (RVA 0x74F8B28), 0x800 bytes each, looked at every second: the bytes that
/// changed are logged, to find what turns the HUD on when the story hands over.
fn hud_dump() {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    static PREV: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());
    if !*ON.get_or_init(|| victory_gpu::flag("FREEROAM_HUD_DUMP").as_deref() == Some("1")) {
        return;
    }
    let now = now_ms();
    if now.saturating_sub(LAST.load(O::Relaxed)) < 1000 {
        return;
    }
    LAST.store(now, O::Relaxed);
    let Some(nat) = crate::script_hook::natives() else { return };
    let Ok(mut prev) = PREV.try_lock() else { return };
    for (k, at) in [0x74F_C260usize, 0x74F_8B28].into_iter().enumerate() {
        // SAFETY: a pointer the title keeps in its data.
        let obj = unsafe { ((nat.base + at) as *const usize).read() };
        if !crate::script_hook::readable(obj) {
            continue;
        }
        let text = crate::script_hook::peek_text(obj as u64, 0x800);
        let bytes: Vec<u8> = text.split(' ').flat_map(|w| u64::from_str_radix(w, 16).unwrap_or(0).to_le_bytes()).collect();
        if prev.len() <= k {
            prev.push(Vec::new());
        }
        if prev[k].len() == bytes.len() {
            let mut diffs = Vec::new();
            for (i, (a, b)) in prev[k].iter().zip(&bytes).enumerate() {
                if a != b && diffs.len() < 48 {
                    diffs.push(format!("+{i:#x}:{a:02x}>{b:02x}"));
                }
            }
            if !diffs.is_empty() {
                tracing::info!(object = k, at_ms = now, diffs = %diffs.join(" "), "free roam: HUD object bytes changed");
            }
        } else {
            tracing::info!(object = k, at_ms = now, obj = format_args!("{obj:#x}"), "free roam: HUD object first look");
        }
        prev[k] = bytes;
    }
}

/// Research aid (`FATALITY_FREEROAM_POKE=<off>=<byte hex>,...`): bytes of the HUD object (pointer
/// at RVA 0x74FC260) written once when the player is on the ground at the spawn point; the
/// bytes there before are logged.
fn hud_poke() {
    let Some(list) = victory_gpu::flag("FREEROAM_POKE") else { return };
    let Some(nat) = crate::script_hook::natives() else { return };
    for item in list.split(',') {
        // `<object>:<off>=<byte>`, object 0 (HUD, the default), 1 (minimap), 2 (HUD contexts).
        let (which, item) = item.split_once(':').map_or((0usize, item), |(o, rest)| (o.trim().parse().unwrap_or(0), rest));
        let at = [0x74F_C260usize, 0x74F_8B28, 0x9E2_4DA0][which.min(2)];
        // SAFETY: a pointer the title keeps in its data.
        let obj = unsafe { ((nat.base + at) as *const usize).read() };
        if !crate::script_hook::readable(obj) {
            continue;
        }
        let Some((off, val)) = item.split_once('=') else { continue };
        let (Ok(off), Ok(val)) = (usize::from_str_radix(off.trim().trim_start_matches("0x"), 16), u8::from_str_radix(val.trim().trim_start_matches("0x"), 16)) else { continue };
        if off >= 0x2000 {
            continue;
        }
        // SAFETY: inside the object (0x2000 bytes of each are read by the snapshot above).
        let was = unsafe {
            let p = (obj + off) as *mut u8;
            let was = p.read();
            p.write_volatile(val);
            was
        };
        tracing::info!(object = which, off = format_args!("{off:#x}"), was, now = val, "free roam: HUD object byte written");
    }
}

/// Research aid (`FATALITY_FREEROAM_COUNTS=1`): how many times each script calls each native,
/// logged every 20 s (then counted afresh), to find what a script calls every frame.
fn native_counts() {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    static COUNTS: Mutex<Option<(u64, std::collections::HashMap<(u32, u64), u32>)>> = Mutex::new(None);
    if !*ON.get_or_init(|| victory_gpu::flag("FREEROAM_COUNTS").as_deref() == Some("1")) {
        return;
    }
    let Some(native) = crate::script_hook::last_native() else { return };
    let Some(t) = crate::script_hook::current_thread_object() else { return };
    // SAFETY: a thread object of the title's.
    let script = unsafe { ((t + OFF_HASH) as *const u32).read() };
    let Ok(mut guard) = COUNTS.try_lock() else { return };
    let now = now_ms();
    let (since, map) = guard.get_or_insert_with(|| (now, Default::default()));
    *map.entry((script, native)).or_default() += 1;
    if now - *since >= 20_000 {
        let mut all: Vec<_> = map.iter().map(|(&(s, n), &c)| (c, s, n)).collect();
        all.sort_unstable_by(|a, b| b.cmp(a));
        let text: Vec<String> = all.iter().take(120).map(|(c, s, n)| format!("{s:x}:{n:x}={c}")).collect();
        tracing::info!(at_ms = now, counts = %text.join(" "), "free roam: native counts over 20 s");
        map.clear();
        *since = now;
    }
}

static DROVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Research aid (`FATALITY_FREEROAM_DRIVE=1`): the player is seated at the wheel of the nearest
/// vehicle (GET_PED_NEARBY_VEHICLES, SET_PED_INTO_VEHICLE seat -1), once, 20 s after the start.
///
/// # Safety
/// On a script thread between natives.
unsafe fn seat_in_nearby_vehicle(ped: [u64; 2]) {
    const GET_PED_NEARBY_VEHICLES: u64 = 0x05de_f27d_3007_9634;
    const SET_PED_INTO_VEHICLE: u64 = 0x61e3_f9c2_08a4_f29d;
    let mut out = [0u64; 2];
    // SAFETY: as the caller promises; the native writes the array object's pointer.
    if unsafe { call(GET_PED_NEARBY_VEHICLES, &[ped[0], ped[1], out.as_mut_ptr() as u64]) }.is_none() {
        return;
    }
    let arr = out[0] as usize;
    if !crate::script_hook::readable(arr) {
        tracing::info!("free roam: no vehicle nearby");
        return;
    }
    // SAFETY: the array object the native just made (count +8, element size +0x10, data +0x28).
    let first = unsafe {
        let count = ((arr + 8) as *const u32).read() as usize;
        let size = ((arr + 0x10) as *const u32).read() as usize;
        (size == 16 && count > 0 && count <= 64).then(|| [((arr + 0x28) as *const u64).read(), ((arr + 0x30) as *const u64).read()])
    };
    let Some(v) = first else {
        tracing::info!("free roam: no vehicle nearby");
        return;
    };
    // SAFETY: as the caller promises.
    let done = unsafe { call(SET_PED_INTO_VEHICLE, &[ped[0], ped[1], v[0], v[1], (-1i64) as u64]) }.is_some();
    tracing::info!(done, "free roam: player seated at the wheel of the nearest vehicle");
}

/// Research aid (`FATALITY_FREEROAM_TELEPORT_AT=<ms>,x,y`): the player is put at (x, y) on the
/// ground there once, that many milliseconds after the hook started (to compare a place with
/// and without the story, the mission let run with `FATALITY_FREEROAM_HOLD=none`).
fn late_teleport() {
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if DONE.load(O::Relaxed) {
        return;
    }
    let Some(v) = victory_gpu::flag("FREEROAM_TELEPORT_AT") else {
        DONE.store(true, O::Relaxed);
        return;
    };
    let v: Vec<f32> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    let [at, x, y] = v[..] else {
        DONE.store(true, O::Relaxed);
        return;
    };
    if (now_ms() as f32) < at {
        return;
    }
    // SAFETY: the frame tick runs on a script thread between natives.
    unsafe {
        let ped = crate::player::ped();
        call(s::CLEAR_PED_TASKS_IMMEDIATELY, &[ped[0], ped[1], 0, 0]);
        call(crate::player::n::SET_ENTITY_COORDS, &[ped[0], ped[1], pack(x, y), pack(120.0, 0.0), 0, 0, 0, 1, 0]);
        if let Some(g) = crate::player::ground(x, y) {
            call(crate::player::n::SET_ENTITY_COORDS, &[ped[0], ped[1], pack(x, y), pack(g + 1.0, 0.0), 0, 0, 0, 1, 0]);
            DONE.store(true, O::Relaxed);
            tracing::info!(x, y, z = g + 1.0, "free roam: player teleported (research)");
        }
    }
}

/// Research aid (`FATALITY_FREEROAM_ENV_LOG=1`): the clock, the weather and the timecycle
/// modifier every 10 s, to compare how the world is lit with and without the story.
fn env_log() {
    static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ON.get_or_init(|| victory_gpu::flag("FREEROAM_ENV_LOG").as_deref() == Some("1")) {
        return;
    }
    let now = now_ms();
    if now.saturating_sub(LAST.load(O::Relaxed)) < 10_000 {
        return;
    }
    LAST.store(now, O::Relaxed);
    // SAFETY: the frame tick runs on a script thread between natives.
    unsafe {
        let one = |h: u64| call(h, &[]).map_or(-1i64, |r| r[0] as u32 as i32 as i64);
        let hours = one(0x3d4e_6e66_37d3_0df7);
        let minutes = one(0x47dc_2440_b1e9_ddce);
        let prev = one(0x4358cd16b414bd51) as u32;
        let next = one(0x09d5557caefde2c9) as u32;
        let tc = one(0x6c1d4c2c58fac6bd);
        let (x, y, z) = crate::player::position();
        tracing::info!(at_ms = now, hours, minutes, weather_prev = format_args!("{prev:#x}"), weather_next = format_args!("{next:#x}"), timecycle_modifier = tc, x, y, z, "free roam: world");
    }
}

/// The hour and the weather the story sets when its play starts (run gfxN2: the boat mission
/// hands over at 14:00 under weather 0xe606165b; the save alone left 8:06 and a change from
/// 0x84afb8dc to 0x065b91ae, a low morning sun and a duller light, which the user saw as the
/// game looking worse). `FATALITY_FREEROAM_TIME=<h>[:<m>]` or `save`,
/// `FATALITY_FREEROAM_WEATHER=<hash>` or `save`.
pub const TIME: &str = "14:00";
pub const WEATHER: &str = "0xe606165b";

/// # Safety
/// On a script thread between natives.
unsafe fn set_time_and_weather() {
    let time = victory_gpu::flag("FREEROAM_TIME").unwrap_or_else(|| TIME.to_owned());
    if time != "save" {
        let (h, m) = time.split_once(':').unwrap_or((time.as_str(), "0"));
        if let (Ok(h), Ok(m)) = (h.trim().parse::<u64>(), m.trim().parse::<u64>()) {
            // SAFETY: as the caller promises (hour, minute, second).
            let done = unsafe { call(crate::player::n::SET_CLOCK_TIME, &[h % 24, m % 60, 0, 0]) }.is_some();
            tracing::info!(h, m, done, "free roam: clock set");
        }
    }
    let weather = victory_gpu::flag("FREEROAM_WEATHER").unwrap_or_else(|| WEATHER.to_owned());
    if weather != "save" {
        if let Ok(w) = u32::from_str_radix(weather.trim().trim_start_matches("0x"), 16) {
            // SAFETY: as the caller promises (hash, then the change at once).
            let done = unsafe { call(crate::player::n::SET_WEATHER_TYPE, &[u64::from(w), 1, 0, 1, u64::from(2.0f32.to_bits()), 0, 0]) }.is_some();
            tracing::info!(weather = format_args!("{w:#x}"), done, "free roam: weather set");
        }
    }
}

/// Research aid (`FATALITY_FREEROAM_HUD_SNAP=<ms>`): the HUD object's first 0x2000 bytes and the
/// minimap object's, logged once that many milliseconds after the hook started, to compare the
/// HUD's state with and without the story.
fn hud_snap() {
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if DONE.load(O::Relaxed) {
        return;
    }
    let Some(at) = victory_gpu::flag("FREEROAM_HUD_SNAP").and_then(|v| v.parse::<u64>().ok()) else {
        DONE.store(true, O::Relaxed);
        return;
    };
    if now_ms() < at {
        return;
    }
    DONE.store(true, O::Relaxed);
    let Some(nat) = crate::script_hook::natives() else { return };
    for (k, off) in [0x74F_C260usize, 0x74F_8B28, 0x9E2_4DA0].into_iter().enumerate() {
        // SAFETY: a pointer the title keeps in its data.
        let obj = unsafe { ((nat.base + off) as *const usize).read() };
        if crate::script_hook::readable(obj) {
            for part in 0..4 {
                let text = crate::script_hook::peek_text((obj + part * 0x800) as u64, 0x800);
                tracing::info!(object = k, part, obj = format_args!("{obj:#x}"), bytes = %text, "free roam: HUD snapshot");
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The hidden start (`FATALITY_FREEROAM_START=hidden`, the default). Held from its creation, the
// mission never sets up the game's interface (HUD, radar, weapon wheel, pause map, reticle,
// wanted stars, prompts: none showed, the user's test of 12-02); held after its hand-over they
// all stay (run f9). So the story's start is played as it is, behind a black screen (a fade-out
// of the highest fade slot, asked again every quarter second) and faster (the simulation's
// shortest step raised to its longest, 1/15 s), and at the hand-over (story000 asks for the
// HUD's context, 0x9477CE7F7543E254) the mission is held, the clock and weather set, the player
// put at the spawn point and the screen faded in.

/// The native story000 calls once when the boat mission hands over (with the HUD context
/// 0x10c4eb6e; run h18: 10 s after the mission's own hand-over natives).
const HANDOVER_NATIVE: u64 = 0x9477_ce7f_7543_e254;
/// (prompt) -> bool: the prompt held long enough (the story's "hold to skip").
const UI_PROMPT_HAS_HOLD_MODE_COMPLETED: u64 = 0xbf10_f9e8_1f09_a0f9;
static HANDOVER_AT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static KILL_MISSION: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static SCAN_STOPPED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The story's start played hidden (the default), or the mission held from its creation.
fn hidden_start() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| victory_gpu::flag("FREEROAM_START").as_deref() != Some("direct"))
}

/// The every-native look at the threads' table is stopped (it ran after every native a script
/// finished: a cost on every frame).
fn stop_scan() {
    crate::script_hook::clear_every_native();
    tracing::info!(at_ms = now_ms(), "free roam: the look at the threads' table after every native is stopped");
}

/// The title's fade-out request (RVA 0x3DDC2B0): `(ms, flag, &colour, slot, curve)`; slot 3 is
/// above the ones the game uses (2 for the loading transition, 1 for scripts), and the highest
/// slot asked wins (the fade stack, RVA 0x3238BB0).
const FADE_OUT_AT: usize = 0x3DD_C2B0;
const BLACKOUT_SLOT: u32 = 3;

/// # Safety
/// On a script thread between natives.
unsafe fn fade_out(ms: u32, slot: u32) -> bool {
    let Some(nat) = crate::script_hook::natives() else { return false };
    let at = nat.base + FADE_OUT_AT;
    if at + 8 > nat.text.1 {
        return false;
    }
    // SAFETY: the title's code.
    if unsafe { *(at as *const [u8; 8]) } != FADE_IN_HEAD {
        return false;
    }
    let colour: u32 = 0xff00_0000;
    // SAFETY: the title's function with the arguments its callers give it.
    unsafe {
        let f: extern "win64" fn(u32, u32, *const u32, u32, u32) = std::mem::transmute(at);
        f(ms, 0, &colour, slot, 0);
    }
    true
}

/// The simulation's shortest step (a float at RVA 0x6849844, `1 / rate`) and its longest (RVA
/// 0x6159EC0, read only): the step of a frame is the real time since the last one, kept between
/// them (RVA 0x2226040).
const MIN_STEP_AT: usize = 0x684_9844;
const MAX_STEP_AT: usize = 0x615_9EC0;
static MIN_STEP_WAS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Game time runs faster (each frame steps the longest step) or as before.
fn fast_forward(on: bool) {
    let Some(nat) = crate::script_hook::natives() else { return };
    // SAFETY: two floats of the title's data, read by its simulation every frame.
    unsafe {
        let min = (nat.base + MIN_STEP_AT) as *mut u32;
        let max = f32::from_bits(((nat.base + MAX_STEP_AT) as *const u32).read());
        if on {
            let was = min.read();
            if MIN_STEP_WAS.load(O::Relaxed) == 0 {
                MIN_STEP_WAS.store(was, O::Relaxed);
                tracing::info!(min = f32::from_bits(was), max, "free roam: game time faster (shortest step = longest)");
            }
            if max.is_finite() && max > 0.0 && max <= 0.2 {
                min.write_volatile(max.to_bits());
            }
        } else if MIN_STEP_WAS.load(O::Relaxed) != 0 {
            min.write_volatile(MIN_STEP_WAS.load(O::Relaxed));
            tracing::info!(min = f32::from_bits(MIN_STEP_WAS.load(O::Relaxed)), "free roam: game time as before");
        }
    }
}

struct Hidden {
    phase: u8,
    skipping: bool,
    muted_at: u64,
    at: u64,
    placed: u64,
    told: u64,
}
static HIDDEN: Mutex<Hidden> = Mutex::new(Hidden { phase: 0, skipping: false, muted_at: 0, at: 0, placed: 0, told: 0 });

fn hidden_tick() {
    let now = now_ms();
    let Ok(mut h) = HIDDEN.try_lock() else { return };
    if h.phase >= 5 || now < h.at {
        return;
    }
    let spawn = START.try_lock().ok().and_then(|g| g.as_ref().map(|s| s.spawn)).unwrap_or_default();
    // SAFETY: the frame tick runs on a script thread between natives.
    unsafe {
        let ped = crate::player::ped();
        match h.phase {
            // Black from the first frames until the hand-over, and the story played fast.
            0 => {
                victory_gpu::CURTAIN.store(true, O::Relaxed);
                if victory_gpu::flag("FREEROAM_FAST").as_deref() == Some("1") {
                    fast_forward(true);
                }
                if !h.skipping {
                    // The skip prompts the story's start offers (hold to skip the recap and the
                    // scenes) read as held: the scripts skip them as if the player had.
                    crate::script_hook::set_override_script(0x72e7_3a29);
                    h.skipping = crate::script_hook::set_return_override(UI_PROMPT_HAS_HOLD_MODE_COMPLETED, Some(1));
                    // Research (`FATALITY_FREEROAM_SKIP_WAIT=<native hash>`): a wait of the
                    // mission's answered "done" too.
                    // `<hash>[=<value>]`, hex.
                    if let Some(spec) = victory_gpu::flag("FREEROAM_SKIP_WAIT") {
                        let (h, v) = spec.split_once('=').unwrap_or((spec.as_str(), "1"));
                        if let (Ok(w), Ok(v)) = (u64::from_str_radix(h.trim().trim_start_matches("0x"), 16), u64::from_str_radix(v.trim().trim_start_matches("0x"), 16)) {
                            let ok = crate::script_hook::set_return_override(w, Some(v));
                            tracing::info!(native = format_args!("{w:#x}"), value = format_args!("{v:#x}"), ok, "free roam: the mission's wait answered done");
                        }
                    }
                    tracing::info!(skipping = h.skipping, at_ms = now, "free roam: the story's skip prompts answered as held");
                }
                if now - h.muted_at >= 2000 {
                    h.muted_at = now;
                    mute(true);
                }
                let handover = HANDOVER_AT.load(O::Relaxed);
                if now - h.told >= 10_000 {
                    h.told = now;
                    tracing::info!(at_ms = now, handover, "free roam: the story's start plays hidden");
                }
                if now - h.told >= 10_000 || h.told == 0 {
                    tracing::info!(at_ms = now, answered = crate::script_hook::OVERRIDDEN.load(O::Relaxed), "free roam: skip prompts answered so far");
                }
                // Research (`FATALITY_FREEROAM_HANDOVER_AT=<ms>`): the hand-over done that long
                // after the start, without waiting for the story's.
                let early = victory_gpu::flag("FREEROAM_HANDOVER_AT").and_then(|v| v.trim().parse::<u64>().ok());
                if (handover != 0 && now >= handover + 1500) || early.is_some_and(|ms| now >= ms) {
                    h.phase = 1;
                    tracing::info!(at_ms = now, early = ?early, "free roam: hand-over seen; the mission is held");
                }
                h.at = now + 250;
            }
            // The mission held, the player taken out of the boat and put at the spawn point.
            1 => {
                fast_forward(false);
                crate::script_hook::set_return_override(UI_PROMPT_HAS_HOLD_MODE_COMPLETED, None);
                if let Some(w) = victory_gpu::flag("FREEROAM_SKIP_WAIT").and_then(|v| u64::from_str_radix(v.split('=').next().unwrap_or("").trim().trim_start_matches("0x"), 16).ok()) {
                    crate::script_hook::set_return_override(w, None);
                }
                tracing::info!(answered = crate::script_hook::OVERRIDDEN.load(O::Relaxed), "free roam: skip prompts answered so far; no more");
                let how = victory_gpu::flag("FREEROAM_HANDOVER").unwrap_or_else(|| "kill".to_owned());
                let exit = how == "exit";
                if how == "kill" {
                    // Ended from itself on its next native (TERMINATE_THREAD: no clean-up of its
                    // own, so what it set up for the play stays), then held when started again.
                    KILL_MISSION.store(true, O::Relaxed);
                }
                let mut done = 0;
                let mut ended = Vec::new();
                if let Some((table, count)) = threads_table() {
                    for i in 0..count.min(1024) {
                        let t = ((table + 8 * i) as *const usize).read();
                        if crate::script_hook::readable(t) && ((t + OFF_HASH) as *const u32).read() == 0x72e7_3a29 {
                            let id = ((t + OFF_ID) as *const u32).read();
                            if how == "kill" {
                                done += 1;
                                ended.push(id);
                            } else if exit {
                                // Ended its own way (its clean-up leaves the game as a mission's end
                                // does); the story flow starts it again, held from its creation.
                                if call(n::REQUEST_THREAD_EXIT, &[u64::from(id)]).is_some() {
                                    done += 1;
                                    ended.push(id);
                                }
                            } else if hold(id).is_some() {
                                done += 1;
                            }
                        }
                    }
                }
                if exit || how == "kill" {
                    if let Ok(mut g) = EARLY.lock() {
                        if let Some(e) = g.as_mut() {
                            e.hashes = vec![0x72e7_3a29];
                            e.after = 0;
                            e.spare = ended.clone();
                        }
                    }
                }
                tracing::info!(done, exit, "free roam: the mission ended (or held) at the hand-over");
                let (x, y, _, hd) = spawn;
                call(s::CLEAR_PED_TASKS_IMMEDIATELY, &[ped[0], ped[1], 0, 0]);
                call(crate::player::n::SET_ENTITY_COORDS, &[ped[0], ped[1], pack(x, y), pack(120.0, 0.0), 0, 0, 0, 1, 0]);
                call(s::SET_ENTITY_HEADING, &[ped[0], ped[1], u64::from(hd.to_radians().to_bits())]);
                call(s::FREEZE_ENTITY_POSITION, &[ped[0], ped[1], 1]);
                h.placed = now;
                h.phase = 2;
                h.at = now + 500;
            }
            // On the ground there (the player stays black-screened until then).
            2 => {
                let (x, y, z, _) = spawn;
                let g = if z != 0.0 { Some(z - 1.0) } else { crate::player::ground(x, y) };
                if g.is_some() || now - h.placed > 15_000 {
                    let z = g.map_or(120.0, |g| g + 1.0);
                    call(crate::player::n::SET_ENTITY_COORDS, &[ped[0], ped[1], pack(x, y), pack(z, 0.0), 0, 0, 0, 1, 0]);
                    call(s::FREEZE_ENTITY_POSITION, &[ped[0], ped[1], 0]);
                    set_time_and_weather();
                    extra_calls();
                    tracing::info!(at_ms = now, ground = ?g, z, "free roam: player on the ground at the spawn point");
                    h.phase = 3;
                    h.at = now + 1500;
                } else {
                    h.at = now + 250;
                }
            }
            // The screen faded in; the threads' look stopped.
            3 => {
                victory_gpu::CURTAIN.store(false, O::Relaxed);
                mute(false);
                // The mission ended without its clean-up: its "a mission is on" flag stays up,
                // and what is not allowed during a mission with it (RVA 0x98F84A8).
                let flag = call(n::SET_MISSION_FLAG, &[0]).is_some();
                tracing::info!(at_ms = now, mission_flag_cleared = flag, "free roam: curtain up; free roam");
                h.phase = 4;
                h.told = now;
                h.at = now + 3000;
            }
            _ => {
                let (px, py, pz) = crate::player::position();
                let in_vehicle = call(s::IS_PED_IN_ANY_VEHICLE, &[ped[0], ped[1], 0, 0, 0]).is_some_and(|r| r[0] & 0xff != 0);
                tracing::info!(at_ms = now, x = px, y = py, z = pz, in_vehicle, held = any_held(), "free roam: state");
                if victory_gpu::flag("FREEROAM_TRUNK_TEST").as_deref() == Some("1") && !TRUNK_DONE.swap(true, O::Relaxed) {
                    behind_nearest_vehicle(ped);
                }
                if (any_held() || now - h.told > 20_000) && !SCAN_STOPPED.swap(true, O::Relaxed) {
                    stop_scan();
                }
                if victory_gpu::flag("FREEROAM_CALLS_EVERY").as_deref() == Some("1") {
                    extra_calls();
                }
                h.at = now + 10_000;
                if now - h.told > 60_000 {
                    h.phase = 5;
                }
            }
        }
    }
}

static TRUNK_DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The process's sound muted or not (`victory_gpu::audio_api`), logged.
fn mute(on: bool) {
    match victory_gpu::audio_api::set_muted(on) {
        Ok(r) => tracing::info!(mute = on, sessions = r.ours, muted = r.muted, peak = r.peak, "free roam: sound"),
        Err(e) => tracing::warn!(mute = on, error = %e, "free roam: sound not reached"),
    }
}

/// A vehicle near the player (research aids: the trunk test, the REPL's `car`).
#[derive(Clone, Copy, Debug)]
pub struct Car {
    pub handle: [u64; 2],
    pub model: u32,
    pub doors: i32,
    pub lock: i32,
    pub boat: bool,
}

/// The vehicles near `ped` (GET_PED_NEARBY_VEHICLES), with their model, door count and lock.
///
/// # Safety
/// On a script thread between natives.
pub unsafe fn nearby_vehicles(ped: [u64; 2]) -> Vec<Car> {
    const GET_PED_NEARBY_VEHICLES: u64 = 0x05de_f27d_3007_9634;
    const GET_ENTITY_MODEL: u64 = 0x6def_2c9a_2589_560c;
    const IS_THIS_MODEL_A_BOAT: u64 = 0xa48b_c4ea_8663_0383;
    const DOORS: u64 = 0x187c_6817_1888_220c;
    const LOCK: u64 = 0xb0db_962c_3798_02eb;
    let mut out = [0u64; 2];
    // SAFETY: as the caller promises; the native writes the array object's pointer.
    if unsafe { call(GET_PED_NEARBY_VEHICLES, &[ped[0], ped[1], out.as_mut_ptr() as u64]) }.is_none() || !crate::script_hook::readable(out[0] as usize) {
        return Vec::new();
    }
    let arr = out[0] as usize;
    // SAFETY: the array object the native just made (count +8, element size +0x10, data +0x28).
    let all: Vec<[u64; 2]> = unsafe {
        let count = ((arr + 8) as *const u32).read() as usize;
        let size = ((arr + 0x10) as *const u32).read() as usize;
        if size == 16 && count <= 64 { (0..count).map(|k| [((arr + 0x28 + 16 * k) as *const u64).read(), ((arr + 0x30 + 16 * k) as *const u64).read()]).collect() } else { Vec::new() }
    };
    all.into_iter()
        .map(|v| {
            // SAFETY: as the caller promises.
            unsafe {
                let model = call(GET_ENTITY_MODEL, &[v[0], v[1]]).unwrap_or_default()[0] as u32;
                Car {
                    handle: v,
                    model,
                    doors: call(DOORS, &[v[0], v[1]]).unwrap_or_default()[0] as i32,
                    lock: call(LOCK, &[v[0], v[1]]).unwrap_or_default()[0] as i32,
                    boat: call(IS_THIS_MODEL_A_BOAT, &[u64::from(model)]).is_some_and(|r| r[0] & 0xff != 0),
                }
            }
        })
        .collect()
}

/// The nearest car (5 or 6 doors: the bonnet and the boot count; not a boat), a parked one
/// (lock 7) first when `parked`.
///
/// # Safety
/// On a script thread between natives.
pub unsafe fn nearest_car(ped: [u64; 2], parked: bool) -> Option<Car> {
    // SAFETY: as the caller promises.
    let cars: Vec<Car> = unsafe { nearby_vehicles(ped) }.into_iter().filter(|c| !c.boat && (5..=6).contains(&c.doors)).collect();
    (if parked { cars.iter().find(|c| c.lock == 7) } else { None }).or(cars.first()).copied()
}

/// The player put `dist` m behind vehicle `v`, facing it (the vehicle's own heading: from behind,
/// it looks where the vehicle looks). The heading is in radians, as the title's natives take it.
///
/// # Safety
/// On a script thread between natives.
pub unsafe fn put_behind(ped: [u64; 2], v: [u64; 2], dist: f32) -> Option<(f32, f32, f32, f32)> {
    const GET_OFFSET_FROM_ENTITY_IN_WORLD_COORDS: u64 = 0x4f1e_d7b7_e766_0cd7;
    const GET_ENTITY_HEADING: u64 = 0x91d0_aaf8_3dcf_226a;
    // SAFETY: as the caller promises.
    unsafe {
        let r = call(GET_OFFSET_FROM_ENTITY_IN_WORLD_COORDS, &[v[0], v[1], pack(0.0, -dist), pack(0.0, 0.0)])?;
        let (x, y, z) = crate::player::unpack3(r);
        let h = f32::from_bits(call(GET_ENTITY_HEADING, &[v[0], v[1]])?[0] as u32);
        if !(x.is_finite() && y.is_finite() && z.is_finite() && (x != 0.0 || y != 0.0)) {
            return None;
        }
        call(crate::player::n::SET_ENTITY_COORDS, &[ped[0], ped[1], pack(x, y), pack(z, 0.0), 0, 0, 0, 1, 0]);
        call(s::SET_ENTITY_HEADING, &[ped[0], ped[1], u64::from(h.to_bits())]);
        Some((x, y, z, h))
    }
}

/// Research aid (`FATALITY_FREEROAM_TRUNK_TEST=1`): the player put 3 m behind the nearest
/// parked car, facing it, once (to see the trunk's prompt).
///
/// # Safety
/// On a script thread between natives.
unsafe fn behind_nearest_vehicle(ped: [u64; 2]) {
    // SAFETY: as the caller promises.
    unsafe {
        for c in nearby_vehicles(ped) {
            tracing::info!(model = format_args!("{:#x}", c.model), doors = c.doors, lock = c.lock, boat = c.boat, "free roam: a vehicle nearby");
        }
        let Some(car) = nearest_car(ped, true) else {
            tracing::info!("free roam: no car nearby");
            TRUNK_DONE.store(false, O::Relaxed);
            return;
        };
        if let Some((x, y, z, heading)) = put_behind(ped, car.handle, 3.2) {
            tracing::info!(x, y, z, heading, model = format_args!("{:#x}", car.model), lock = car.lock, "free roam: player put behind the nearest parked car, facing it (trunk test)");
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Trunks. Parked cars are locked by the script that places them (0x71bd9cf7 calls
// SET_VEHICLE_DOORS_LOCKED(car, 7) on each one) and the game offers no prompt to open a trunk
// there, even unlocked (1), marked the player's (SET_VEHICLE_HAS_BEEN_OWNED_BY_PLAYER) or after
// getting in and out (runs k1, 12-02). Once a trunk is open, the game itself shows what is in
// it ("Y <item>" to take one, "VIDER LE COFFRE (X)" held to take all). So the trunk of the car
// the player stands behind is opened or shut here: a key (`FATALITY_FREEROAM_TRUNK_KEY`, default
// G; 0: none) or the REPL's `trunk`.

mod t {
    /// (entity, pos) -> the position in the entity's own frame (x right, y ahead, z up)
    pub const GET_OFFSET_FROM_ENTITY_GIVEN_WORLD_COORDS: u64 = 0xd365_1963_b683_94e5;
    /// (vehicle, door, loose, instantly)
    pub const SET_VEHICLE_DOOR_OPEN: u64 = 0x5b98_dbed_aaf3_1c6d;
    /// (vehicle, door, instantly)
    pub const SET_VEHICLE_DOOR_SHUT: u64 = 0xe02f_15f6_95c3_db46;
    /// (vehicle, door) -> bool
    pub const IS_VEHICLE_DOOR_FULLY_OPEN: u64 = 0xc385_6ef8_851e_6eeb;
    /// (vehicle, lock status)
    pub const SET_VEHICLE_DOORS_LOCKED: u64 = 0xf8a2_aa26_6908_7595;
}

/// The trunk's door (the game's door ids: 0-3 the side doors, 4 the bonnet, 5 the boot).
pub const TRUNK_DOOR: u64 = 5;

/// The trunks opened here (to shut them the next time).
static OPENED: Mutex<Vec<[u64; 2]>> = Mutex::new(Vec::new());

/// The car the player stands behind (within 5 m of its middle, behind it, not more than 1.6 m
/// to a side), the nearest first.
///
/// # Safety
/// On a script thread between natives.
pub unsafe fn car_behind(ped: [u64; 2]) -> Option<Car> {
    // SAFETY: as the caller promises.
    unsafe {
        let (px, py, pz) = crate::player::position();
        let mut best: Option<(f32, Car)> = None;
        for c in nearby_vehicles(ped) {
            if c.boat || c.doors < 4 {
                continue;
            }
            let r = call(t::GET_OFFSET_FROM_ENTITY_GIVEN_WORLD_COORDS, &[c.handle[0], c.handle[1], pack(px, py), pack(pz, 0.0)]).unwrap_or_default();
            let (x, y, z) = crate::player::unpack3(r);
            if y < -0.8 && y > -5.0 && x.abs() < 1.6 && z.abs() < 2.5 {
                let d = x * x + y * y;
                if best.as_ref().is_none_or(|(b, _)| d < *b) {
                    best = Some((d, c));
                }
            }
        }
        best.map(|(_, c)| c)
    }
}

/// Opens the trunk of the car the player stands behind, or shuts it if it was opened here or
/// is open. A note for the player.
///
/// # Safety
/// On a script thread between natives.
pub unsafe fn toggle_trunk() -> String {
    // SAFETY: as the caller promises.
    unsafe {
        let ped = crate::player::ped();
        if call(s::IS_PED_IN_ANY_VEHICLE, &[ped[0], ped[1], 0, 0, 0]).is_some_and(|r| r[0] & 0xff != 0) {
            return "SORTEZ DU VEHICULE".into();
        }
        let Some(car) = car_behind(ped) else { return "AUCUN COFFRE DERRIERE VOUS".into() };
        let v = car.handle;
        let mut opened = OPENED.lock().unwrap_or_else(|e| e.into_inner());
        let open = opened.contains(&v) || call(t::IS_VEHICLE_DOOR_FULLY_OPEN, &[v[0], v[1], TRUNK_DOOR]).is_some_and(|r| r[0] & 0xff != 0);
        if open {
            call(t::SET_VEHICLE_DOOR_SHUT, &[v[0], v[1], TRUNK_DOOR, 0]);
            opened.retain(|x| *x != v);
            tracing::info!(model = format_args!("{:#x}", car.model), lock = car.lock, "free roam: trunk shut");
            "COFFRE FERME".into()
        } else {
            if victory_gpu::flag("FREEROAM_TRUNK_UNLOCK").as_deref() == Some("1") {
                call(t::SET_VEHICLE_DOORS_LOCKED, &[v[0], v[1], 1]);
            }
            call(t::SET_VEHICLE_DOOR_OPEN, &[v[0], v[1], TRUNK_DOOR, 0, 0]);
            opened.push(v);
            if opened.len() > 32 {
                opened.remove(0);
            }
            tracing::info!(model = format_args!("{:#x}", car.model), lock = car.lock, doors = car.doors, "free roam: trunk opened");
            "COFFRE OUVERT".into()
        }
    }
}

/// The trunk key (`FATALITY_FREEROAM_TRUNK_KEY=<letter>`, default G; `0`: none), read while the
/// game's window is in front, the curtain up and the F1 menu shut.
fn trunk_key() {
    static KEY: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    static WAS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let key = *KEY.get_or_init(|| {
        let v = victory_gpu::flag("FREEROAM_TRUNK_KEY").unwrap_or_else(|| "G".into());
        let b = v.trim().to_ascii_uppercase().into_bytes();
        if b.len() == 1 && b[0].is_ascii_alphanumeric() && b[0] != b'0' { b[0] } else { 0 }
    });
    if key == 0 || victory_gpu::CURTAIN.load(O::Relaxed) || victory_gpu::SETTINGS_MENU_OPEN.load(O::Relaxed) {
        return;
    }
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    // SAFETY: plain queries.
    let down = unsafe { GetAsyncKeyState(i32::from(key)) } < 0;
    if WAS.swap(down, O::Relaxed) || !down {
        return;
    }
    // Only for this game's window (a key typed elsewhere is not the player's).
    let mut pid = 0u32;
    // SAFETY: plain queries.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut pid) };
    if pid != std::process::id() {
        return;
    }
    // SAFETY: the frame tick runs on a script thread between natives.
    let note = unsafe { toggle_trunk() };
    tracing::info!(%note, "free roam: trunk key");
}
