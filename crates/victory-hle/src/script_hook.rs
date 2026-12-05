//! A hook into the title's script natives, for the free roam mode (`FATALITY_FREEROAM=1`), the
//! F2 mod menu (`FATALITY_MOD_MENU=1`) and for finding out which native does what
//! (`FATALITY_NATIVE_TRACE=<file>`).
//!
//! Every script native of the title (build 1.0.2.1: 6,8xx of them) is a small handler
//! `fn(ctx)` with `ctx = { args: *mut u64, ret: *mut u64, mode: i32 }`. The handler of each
//! carries its own 64-bit hash (it writes it into `args[0]` when `mode < 0`), so the handlers
//! and their hashes are found by scanning the code; nothing in the image points at them. Most
//! handlers take one recursive lock (the same lock object for all) around their work: the
//! lock's entry and exit are hooked here, which gives
//! - a place on a script thread, between two natives, to run our own native calls
//!   (`run_on_script_thread`), and
//! - the handler being called (the lock's return address) and its context (in `rsi` for most
//!   handlers), for the trace.
//!
//! Nothing here touches the network or the save; it only calls the title's own natives.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

/// A native's handler: its code range and hash.
#[derive(Clone, Copy, Debug)]
pub struct Native {
    pub begin: usize,
    pub end: usize,
    pub hash: u64,
    /// The handler keeps its context in `rsi` across the lock call (`mov rsi, rcx` first).
    pub ctx_in_rsi: bool,
}

/// The natives found in the image, sorted by `begin`.
pub struct Natives {
    pub list: Vec<Native>,
    pub by_hash: HashMap<u64, usize>,
    pub base: usize,
    pub text: (usize, usize),
    /// The lock object, the lock and the unlock function, as most handlers use them.
    pub lock: Option<(usize, usize, usize)>,
}

impl Natives {
    /// The native whose handler holds `at`.
    pub fn at(&self, at: usize) -> Option<usize> {
        let i = self.list.partition_point(|n| n.begin <= at);
        (i > 0 && at < self.list[i - 1].end).then(|| i - 1)
    }
    pub fn handler(&self, hash: u64) -> Option<usize> {
        self.by_hash.get(&hash).map(|&i| self.list[i].begin)
    }
}

static NATIVES: OnceLock<Natives> = OnceLock::new();

pub fn natives() -> Option<&'static Natives> {
    NATIVES.get()
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

/// The sections and the function table of the image at `base`.
///
/// # Safety
/// `base` is a mapped PE image.
unsafe fn scan(base: usize) -> Option<Natives> {
    // SAFETY: the headers of a mapped image.
    let head = unsafe { std::slice::from_raw_parts(base as *const u8, 0x1000) };
    let pe = u32_at(head, 0x3c) as usize;
    let sections = u16::from_le_bytes([head[pe + 6], head[pe + 7]]) as usize;
    let opt = pe + 24;
    let opt_size = u16::from_le_bytes([head[pe + 20], head[pe + 21]]) as usize;
    // PE32+: data directories at +112; the exception directory is the fourth.
    let (pdata_rva, pdata_size) = (u32_at(head, opt + 112 + 3 * 8) as usize, u32_at(head, opt + 112 + 3 * 8 + 4) as usize);
    let mut text = None;
    for s in 0..sections {
        let o = opt + opt_size + s * 40;
        if &head[o..o + 5] == b".text" {
            text = Some((base + u32_at(head, o + 12) as usize, u32_at(head, o + 8) as usize));
        }
    }
    let (text_at, text_len) = text?;
    // SAFETY: the image's code and function table, mapped.
    let code = unsafe { std::slice::from_raw_parts(text_at as *const u8, text_len) };
    let pdata = unsafe { std::slice::from_raw_parts((base + pdata_rva) as *const u8, pdata_size) };
    let mut funcs: Vec<(usize, usize)> = pdata
        .chunks_exact(12)
        .map(|c| (base + u32_at(c, 0) as usize, base + u32_at(c, 4) as usize))
        .filter(|(b, e)| b < e)
        .collect();
    funcs.sort_unstable();
    let func_of = |at: usize| {
        let i = funcs.partition_point(|f| f.0 <= at);
        (i > 0 && at < funcs[i - 1].1).then(|| funcs[i - 1])
    };
    let mut list = Vec::new();
    // `mov rax, [r]` (r = rsi, rcx, rdi, rbx, rax, rdx, rbp), `mov r64, imm64`, `mov [rax], r64`.
    let mut i = 0;
    while i + 16 <= code.len() {
        if code[i] == 0x48
            && code[i + 1] == 0x8b
            && matches!(code[i + 2], 0x06 | 0x01 | 0x07 | 0x03 | 0x00 | 0x02)
            && code[i + 3] == 0x48
            && (0xb8..=0xbf).contains(&code[i + 4])
            && code[i + 13] == 0x48
            && code[i + 14] == 0x89
            && code[i + 15] >> 6 == 0
            && (code[i + 15] >> 3) & 7 == code[i + 4] & 7
            && code[i + 15] & 7 == 0
        {
            let hash = u64::from_le_bytes(code[i + 5..i + 13].try_into().unwrap());
            if let Some((b, e)) = func_of(text_at + i) {
                list.push(Native { begin: b, end: e, hash, ctx_in_rsi: false });
            }
            i += 16;
            continue;
        }
        i += 1;
    }
    list.sort_unstable_by_key(|n| n.begin);
    list.dedup_by_key(|n| n.begin);
    // The lock: `lea rdi, [lock]; mov rcx, rdi; call lock_fn` near a handler's start, and
    // `mov rcx, rdi; ... jmp/call unlock_fn` after it.
    let mut votes: HashMap<(usize, usize), usize> = HashMap::new();
    let mut unlock_votes: HashMap<usize, usize> = HashMap::new();
    for n in &mut list {
        let body = &code[n.begin - text_at..(n.end - text_at).min(code.len())];
        let lea = (0..body.len().saturating_sub(15).min(48)).find(|&k| body[k..k + 3] == [0x48, 0x8d, 0x3d] && body[k + 7..k + 11] == [0x48, 0x89, 0xf9, 0xe8]);
        if let Some(k) = lea {
            let lock = (n.begin + k + 7).wrapping_add_signed(i32::from_le_bytes(body[k + 3..k + 7].try_into().unwrap()) as isize);
            let call_end = n.begin + k + 15;
            let lock_fn = call_end.wrapping_add_signed(i32::from_le_bytes(body[k + 11..k + 15].try_into().unwrap()) as isize);
            *votes.entry((lock, lock_fn)).or_default() += 1;
            n.ctx_in_rsi = body[..k].windows(3).any(|w| w == [0x48, 0x89, 0xce]);
            // The unlock: the first `mov rcx, rdi` after the call, then within 12 bytes a call/jmp rel32.
            if let Some(m) = (k + 15..body.len().saturating_sub(8)).find(|&m| body[m..m + 3] == [0x48, 0x89, 0xf9]) {
                if let Some(j) = (m + 3..(m + 15).min(body.len() - 5)).find(|&j| matches!(body[j], 0xe8 | 0xe9)) {
                    let to = (n.begin + j + 5).wrapping_add_signed(i32::from_le_bytes(body[j + 1..j + 5].try_into().unwrap()) as isize);
                    *unlock_votes.entry(to).or_default() += 1;
                }
            }
        }
    }
    let lock = votes.iter().max_by_key(|(_, v)| **v).map(|(k, _)| *k);
    let unlock = unlock_votes.iter().max_by_key(|(_, v)| **v).map(|(k, _)| *k);
    let by_hash = list.iter().enumerate().map(|(i, n)| (n.hash, i)).collect();
    Some(Natives { list, by_hash, base, text: (text_at, text_at + text_len), lock: lock.zip(unlock).map(|((o, l), u)| (o, l, u)) })
}

// ---------------------------------------------------------------------------------------------
// Calling a native.

/// The context a handler takes.
#[repr(C)]
struct Ctx {
    args: *mut u64,
    ret: *mut u64,
    mode: i32,
    _rest: [u32; 29],
}

/// Calls the native `hash` with `args` (each one 8-byte slot; a vector is two slots, x y then
/// z w as packed floats): the first four slots of its result. `None` if the build has no such
/// native.
///
/// # Safety
/// Only on a script thread at a point between natives ([`run_on_script_thread`]), with the
/// arguments the native expects.
pub unsafe fn call(hash: u64, args: &[u64]) -> Option<[u64; 4]> {
    let handler = natives()?.handler(hash)?;
    let mut a = [0u64; 32];
    a[..args.len().min(32)].copy_from_slice(&args[..args.len().min(32)]);
    let mut r = [0u64; 8];
    let mut ctx = Ctx { args: a.as_mut_ptr(), ret: r.as_mut_ptr(), mode: args.len() as i32, _rest: [0; 29] };
    // SAFETY: the title's handler with a context of its kind, behind the guard.
    let faulted = unsafe { guarded(handler, (&mut ctx as *mut Ctx).cast()) };
    if faulted {
        FAULTS.fetch_add(1, Ordering::Relaxed);
        tracing::warn!(hash = format_args!("{hash:016x}"), "script hook: a native faulted; the call was abandoned");
        return None;
    }
    Some([r[0], r[1], r[2], r[3]])
}

/// The last fault of one of our calls, as text.
pub static LAST_FAULT: Mutex<Option<String>> = Mutex::new(None);

/// Natives of ours that faulted and were abandoned.
pub static FAULTS: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// The slot the guard code writes its stack frame into while one of our calls runs (0: none).
    static ARMED_SLOT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The guard's code: `run(f, ctx, slot)` calls `f(ctx)` with the callee-saved registers
/// (and xmm6-15) kept, after writing its frame's stack pointer to `*slot`; returns 0. A fault
/// sent to `recover` (the second value: its offset) comes back from `run` with 1.
fn guard_code() -> (Vec<u8>, usize) {
    let mut c: Vec<u8> = vec![0x53, 0x55, 0x56, 0x57, 0x41, 0x54, 0x41, 0x55, 0x41, 0x56, 0x41, 0x57];
    c.extend([0x48, 0x81, 0xec, 0xc8, 0, 0, 0]); // sub rsp, 0xc8
    // movups [rsp+0x20+16k], xmm(6+k) (op 0x11) / movups xmm(6+k), [rsp+0x20+16k] (op 0x10)
    let xmm = |op: u8, k: u8| -> Vec<u8> {
        let reg = (6 + k) & 7;
        let disp = 0x20 + 16 * u32::from(k);
        let mut v = Vec::new();
        if 6 + k >= 8 {
            v.push(0x44);
        }
        v.extend([0x0f, op]);
        if disp < 0x80 {
            v.extend([0x44 | reg << 3, 0x24, disp as u8]);
        } else {
            v.extend([0x84 | reg << 3, 0x24]);
            v.extend(disp.to_le_bytes());
        }
        v
    };
    for k in 0..10 {
        c.extend(xmm(0x11, k));
    }
    c.extend([0x49, 0x89, 0x20]); // mov [r8], rsp
    c.extend([0x48, 0x89, 0xc8, 0x48, 0x89, 0xd1, 0xff, 0xd0]); // mov rax, rcx; mov rcx, rdx; call rax
    c.extend([0x31, 0xc0]); // xor eax, eax
    let done = c.len();
    for k in 0..10 {
        c.extend(xmm(0x10, k));
    }
    c.extend([0x48, 0x81, 0xc4, 0xc8, 0, 0, 0]); // add rsp, 0xc8
    c.extend([0x41, 0x5f, 0x41, 0x5e, 0x41, 0x5d, 0x41, 0x5c, 0x5f, 0x5e, 0x5d, 0x5b, 0xc3]);
    let recover = c.len();
    c.extend([0xb8, 1, 0, 0, 0]); // mov eax, 1
    let back = done as i64 - (c.len() as i64 + 5);
    c.push(0xe9);
    c.extend((back as i32).to_le_bytes()); // jmp done
    (c, recover)
}

struct Guard {
    code: usize,
    recover: usize,
}
static GUARD: OnceLock<Option<Guard>> = OnceLock::new();

/// Sends a fault inside one of our calls back to the guard (last in the handlers' list: the
/// layer's own handlers, the write watch among them, see their faults first).
unsafe extern "system" fn on_fault(info: *mut windows_sys::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS) -> i32 {
    // SAFETY: the system passes the exception being dispatched; the slot is our frame's.
    unsafe {
        let slot = ARMED_SLOT.with(|g| g.get());
        if slot == 0 {
            return 0; // EXCEPTION_CONTINUE_SEARCH
        }
        let code = (*(*info).ExceptionRecord).ExceptionCode as u32;
        // Access violation, illegal instruction, division by zero, privileged instruction.
        if !matches!(code, 0xC000_0005 | 0xC000_001D | 0xC000_0094 | 0xC000_0096 | 0xC000_008C) {
            return 0;
        }
        let Some(Some(g)) = GUARD.get() else { return 0 };
        let rsp = (slot as *const u64).read();
        if rsp == 0 {
            return 0;
        }
        ARMED_SLOT.with(|x| x.set(0));
        let rec = &*(*info).ExceptionRecord;
        let base = natives().map_or(0, |n| n.base) as u64;
        LAST_FAULT.lock().unwrap_or_else(|e| e.into_inner()).replace(format!(
            "code {:x} at rva {:x} (abs {:x}) data {:x}",
            code,
            (rec.ExceptionAddress as u64).wrapping_sub(base),
            rec.ExceptionAddress as u64,
            rec.ExceptionInformation[1]
        ));
        let ctx = &mut *(*info).ContextRecord;
        ctx.Rsp = rsp;
        ctx.Rip = (g.code + g.recover) as u64;
        -1 // EXCEPTION_CONTINUE_EXECUTION
    }
}

/// Calls `f(ctx)`; a fault inside it abandons the call (true) instead of ending the game. The
/// natives' lock is given back as often as the abandoned call took it.
///
/// # Safety
/// `f` is a native's handler and `ctx` its context.
unsafe fn guarded(f: usize, ctx: *mut u8) -> bool {
    let g = GUARD.get_or_init(|| {
        use windows_sys::Win32::System::Diagnostics::Debug::AddVectoredExceptionHandler;
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};
        let (code, recover) = guard_code();
        // SAFETY: fresh memory for our code; the handler only redirects faults of our calls.
        unsafe {
            let at = VirtualAlloc(std::ptr::null(), 0x1000, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as usize;
            if at == 0 {
                return None;
            }
            std::ptr::copy_nonoverlapping(code.as_ptr(), at as *mut u8, code.len());
            AddVectoredExceptionHandler(0, Some(on_fault));
            Some(Guard { code: at, recover })
        }
    });
    let Some(g) = g else {
        // SAFETY: as the caller promises (no guard could be made).
        unsafe { std::mem::transmute::<usize, extern "C" fn(*mut u8)>(f)(ctx) };
        return false;
    };
    let lock = natives().and_then(|n| n.lock);
    // SAFETY: the lock object's recursion count (dword at +0x10).
    let depth = lock.map(|(o, _, _)| unsafe { ((o + 0x10) as *const i32).read_volatile() });
    let mut slot: u64 = 0;
    let outer = ARMED_SLOT.with(|x| x.replace(&mut slot as *mut u64 as u64));
    // SAFETY: our guard code with a handler and its context.
    let faulted = unsafe {
        let run: extern "C" fn(usize, *mut u8, *mut u64) -> u32 = std::mem::transmute(g.code);
        run(f, ctx, &mut slot) != 0
    };
    ARMED_SLOT.with(|x| x.set(outer));
    if faulted
        && let (Some((obj, _, unlock_fn)), Some(before)) = (lock, depth)
    {
        // SAFETY: the lock this thread took more often than it gave back in the abandoned call.
        unsafe {
            let unlock: extern "C" fn(usize) = std::mem::transmute(unlock_fn);
            for _ in 0..16 {
                if ((obj + 0x10) as *const i32).read_volatile() <= before {
                    break;
                }
                unlock(obj);
            }
        }
    }
    faulted
}

/// Two floats packed into one slot (a vector's x y or z w).
pub fn pack(a: f32, b: f32) -> u64 {
    u64::from(a.to_bits()) | (u64::from(b.to_bits()) << 32)
}
pub fn unpack(v: u64) -> (f32, f32) {
    (f32::from_bits(v as u32), f32::from_bits((v >> 32) as u32))
}
pub fn f(v: f32) -> u64 {
    u64::from(v.to_bits())
}

// ---------------------------------------------------------------------------------------------
// Work for a script thread.

type Job = (usize, Box<dyn FnOnce() + Send>);
static JOBS: Mutex<Vec<Job>> = Mutex::new(Vec::new());
static PENDING: AtomicUsize = AtomicUsize::new(0);
static RUNNING: AtomicBool = AtomicBool::new(false);
/// The mod menu's tick (god mode, never wanted, noclip): about every 50 ms on a script thread,
/// while [`TICK_ON`].
static TICK: Mutex<Option<Box<dyn FnMut() + Send>>> = Mutex::new(None);
static LAST_TICK: AtomicU64 = AtomicU64::new(0);
/// The mod menu's tick runs ([`set_tick`]); the menu turns it on and off.
pub static TICK_ON: AtomicBool = AtomicBool::new(false);
/// Runs about every 15 ms on a script thread (the free roam mode).
static FRAME_TICK: Mutex<Vec<Box<dyn FnMut() + Send>>> = Mutex::new(Vec::new());
static LAST_FRAME_TICK: AtomicU64 = AtomicU64::new(0);
/// A frame tick is set ([`set_frame_tick`]).
pub static FRAME_TICK_ON: AtomicBool = AtomicBool::new(false);

/// `job` runs on the next script thread that finishes a native.
pub fn run_on_script_thread(job: impl FnOnce() + Send + 'static) {
    JOBS.lock().unwrap_or_else(|e| e.into_inner()).push((0, Box::new(job)));
    PENDING.fetch_add(1, Ordering::Release);
}

/// `job` runs on the next script thread that finishes a native while running a script of type
/// space `space` ([`script_space`]); 0: any.
pub fn run_in_space(space: usize, job: impl FnOnce() + Send + 'static) {
    JOBS.lock().unwrap_or_else(|e| e.into_inner()).push((space, Box::new(job)));
    PENDING.fetch_add(1, Ordering::Release);
}

/// `tick` runs about every 50 ms on a script thread while [`TICK_ON`] (the mod menu; replaces
/// the one before).
pub fn set_tick(tick: impl FnMut() + Send + 'static) {
    *TICK.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(tick));
}

/// `tick` runs about every 15 ms on a script thread, after those added before (the free roam
/// mode).
pub fn set_frame_tick(tick: impl FnMut() + Send + 'static) {
    FRAME_TICK.lock().unwrap_or_else(|e| e.into_inner()).push(Box::new(tick));
    FRAME_TICK_ON.store(true, Ordering::Relaxed);
}

/// Runs after every native a script thread finishes (outermost level), without the frame
/// tick's 15 ms spacing: for cheap work that must not miss a pass of the script scheduler
/// (the free roam mode holds a new thread before its first run).
static EVERY_NATIVE: AtomicUsize = AtomicUsize::new(0);

/// `f` runs after every native a script thread finishes (see [`EVERY_NATIVE`]).
pub fn set_every_native(f: fn()) {
    EVERY_NATIVE.store(f as usize, Ordering::Release);
    FRAME_TICK_ON.store(true, Ordering::Relaxed);
}

/// Natives whose first result is replaced as they return: (handler index, value); u32::MAX:
/// a free slot. For the free roam mode, which answers "yes" to the scripts' "has the player
/// held the skip prompt" while the story's start plays hidden.
static OVERRIDES: [(AtomicU64, AtomicU64); 4] = [const { (AtomicU64::new(u64::MAX), AtomicU64::new(0)) }; 4];
static OVERRIDES_ON: AtomicBool = AtomicBool::new(false);
/// Only on threads of this script (its hash at +0x2B8 of the thread object; 0: any).
static OVERRIDE_SCRIPT: AtomicU64 = AtomicU64::new(0);

/// The overrides apply only on threads of script `hash` (0: on all).
pub fn set_override_script(hash: u32) {
    OVERRIDE_SCRIPT.store(u64::from(hash), Ordering::Relaxed);
}
/// How many results were replaced.
pub static OVERRIDDEN: AtomicU64 = AtomicU64::new(0);

/// From now on, native `hash` returns `value` (its first result cell); `None` takes it away.
pub fn set_return_override(hash: u64, value: Option<u64>) -> bool {
    let Some(i) = natives().and_then(|n| n.by_hash.get(&hash).copied()) else { return false };
    let i = i as u64;
    for (slot, v) in &OVERRIDES {
        if slot.load(Ordering::Relaxed) == i {
            match value {
                Some(x) => v.store(x, Ordering::Relaxed),
                None => slot.store(u64::MAX, Ordering::Relaxed),
            }
            OVERRIDES_ON.store(OVERRIDES.iter().any(|(s, _)| s.load(Ordering::Relaxed) != u64::MAX), Ordering::Relaxed);
            return true;
        }
    }
    let Some(x) = value else { return true };
    for (slot, v) in &OVERRIDES {
        if slot.compare_exchange(u64::MAX, i, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
            v.store(x, Ordering::Relaxed);
            OVERRIDES_ON.store(true, Ordering::Relaxed);
            return true;
        }
    }
    false
}

fn override_return(i: u32, ctx: usize) {
    if !OVERRIDES_ON.load(Ordering::Relaxed) || ctx == 0 {
        return;
    }
    let only = OVERRIDE_SCRIPT.load(Ordering::Relaxed);
    if only != 0 {
        // SAFETY: the running thread's object, as the title's own code reads it.
        let script = current_thread_object().map_or(0, |t| unsafe { ((t + 0x2B8) as *const u32).read() });
        if u64::from(script) != only {
            return;
        }
    }
    for (slot, v) in &OVERRIDES {
        if slot.load(Ordering::Relaxed) == u64::from(i) {
            // SAFETY: the handler's context, as at the lock: its result slots (`ret` at +8).
            unsafe {
                let ret = ((ctx + 8) as *const usize).read();
                if readable(ret) {
                    (ret as *mut u64).write(v.load(Ordering::Relaxed));
                    OVERRIDDEN.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    }
}

/// Research aid (the REPL's `count on|off|dump`): how often each script calls each native, with
/// the argument cells of its last call (read at the lock, before the result overwrites them) and
/// its result.
pub static COUNT_ON: AtomicBool = AtomicBool::new(false);

/// One script's calls of one native (see [`COUNT_ON`]).
#[derive(Clone, Copy, Default)]
pub struct Counted {
    pub calls: u64,
    pub argc: i32,
    pub args: [u64; 6],
    pub ret: [u64; 2],
}

/// (script hash, native's handler index) -> its calls.
pub static COUNTS: Mutex<Option<HashMap<(u32, u32), Counted>>> = Mutex::new(None);

fn running_script() -> u32 {
    // SAFETY: the running thread's object, as the title's own code reads it.
    current_thread_object().map_or(0, |t| unsafe { ((t + 0x2B8) as *const u32).read() })
}

fn count_enter(i: u32, ctx: usize) {
    let mut c = Counted::default();
    if readable(ctx) {
        // SAFETY: a handler's context (it keeps it in rsi): args, ret, mode.
        unsafe {
            let a = (ctx as *const usize).read();
            c.argc = ((ctx + 16) as *const i32).read();
            if readable(a) {
                for (k, v) in c.args.iter_mut().enumerate().take(c.argc.clamp(0, 6) as usize) {
                    *v = ((a + 8 * k) as *const u64).read();
                }
            }
        }
    }
    let key = (running_script(), i);
    let Ok(mut g) = COUNTS.try_lock() else { return };
    let e = g.get_or_insert_with(HashMap::new).entry(key).or_default();
    e.calls += 1;
    e.argc = c.argc;
    e.args = c.args;
}

fn count_leave(i: u32, ctx: usize) {
    if !readable(ctx) {
        return;
    }
    // SAFETY: the same context as at the lock: its result slots.
    let ret = unsafe {
        let r = ((ctx + 8) as *const usize).read();
        if !readable(r) {
            return;
        }
        [(r as *const u64).read(), ((r + 8) as *const u64).read()]
    };
    let key = (running_script(), i);
    let Ok(mut g) = COUNTS.try_lock() else { return };
    if let Some(e) = g.as_mut().and_then(|m| m.get_mut(&key)) {
        e.ret = ret;
    }
}

/// The every-native hook is taken away (the frame tick keeps running).
pub fn clear_every_native() {
    EVERY_NATIVE.store(0, Ordering::Release);
}

/// Whether the hook is in and has seen script threads run natives.
pub fn live() -> bool {
    SEEN.load(Ordering::Relaxed) > 0
}
static SEEN: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// The natives this thread is inside (handler index, context or 0), and whether the thread is
    /// running our own calls.
    static STACK: RefCell<Vec<(u32, usize, bool)>> = const { RefCell::new(Vec::new()) };
    static OURS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The handler index of the native this thread finished last.
    static LAST_NATIVE: std::cell::Cell<u32> = const { std::cell::Cell::new(u32::MAX) };
}

/// The hash of the native this thread finished last (for the every-native hook).
pub fn last_native() -> Option<u64> {
    let i = LAST_NATIVE.with(|l| l.get());
    natives()?.list.get(i as usize).map(|n| n.hash)
}

/// The script thread running on this OS thread: its object in the title's threads' table
/// (the title's TLS +0x1478 is the machine's context; its +8 is the thread, RVA 0x4F61F00).
pub fn current_thread_object() -> Option<usize> {
    let (ctx, _) = script_space()?;
    // SAFETY: the context the title keeps there; +8 as the title's own function reads it.
    let t = unsafe { ((ctx + 8) as *const usize).read() };
    readable(t).then_some(t)
}

/// Milliseconds since the hook started.
pub fn now_ms_pub() -> u64 {
    now_ms()
}

fn now_ms() -> u64 {
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

fn run_ours() {
    if RUNNING.swap(true, Ordering::Acquire) {
        return;
    }
    OURS.with(|o| o.set(true));
    let every = EVERY_NATIVE.load(Ordering::Acquire);
    if every != 0 {
        // SAFETY: a `fn()` stored by `set_every_native`.
        let f: fn() = unsafe { std::mem::transmute(every) };
        if std::panic::catch_unwind(f).is_err() {
            tracing::warn!("the every-native hook panicked");
        }
    }
    if PENDING.load(Ordering::Acquire) > 0 {
        let here = script_space().map_or(0, |s| s.1);
        let jobs: Vec<Job> = {
            let mut all = JOBS.lock().unwrap_or_else(|e| e.into_inner());
            let (now, later): (Vec<Job>, Vec<Job>) = std::mem::take(&mut *all).into_iter().partition(|(sp, _)| {
                *sp == 0 || *sp == here || (*sp == VEHICLE_SPACE_ANY && vehicle_space_ok(here)) || (*sp == PED_SPACE_ANY && ped_space_ok(here))
            });
            *all = later;
            now
        };
        PENDING.fetch_sub(jobs.len(), Ordering::Release);
        for (_, job) in jobs {
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).is_err() {
                tracing::warn!("script hook: a job panicked");
            }
        }
    }
    let t = now_ms();
    if FRAME_TICK_ON.load(Ordering::Relaxed) && t.saturating_sub(LAST_FRAME_TICK.load(Ordering::Relaxed)) >= 15 {
        LAST_FRAME_TICK.store(t, Ordering::Relaxed);
        if let Ok(mut ticks) = FRAME_TICK.try_lock() {
            for tick in ticks.iter_mut() {
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(tick)).is_err() {
                    tracing::warn!("a frame tick panicked");
                }
            }
        }
    }
    if TICK_ON.load(Ordering::Relaxed) && t.saturating_sub(LAST_TICK.load(Ordering::Relaxed)) >= 50 {
        LAST_TICK.store(t, Ordering::Relaxed);
        if let Ok(mut tick) = TICK.try_lock()
            && let Some(tick) = tick.as_mut()
            && std::panic::catch_unwind(std::panic::AssertUnwindSafe(tick)).is_err()
        {
            tracing::warn!("the mod menu's tick panicked");
        }
    }
    OURS.with(|o| o.set(false));
    RUNNING.store(false, Ordering::Release);
}

// ---------------------------------------------------------------------------------------------
// The trace (`FATALITY_NATIVE_TRACE=<file>`).

struct Trace {
    counts: Vec<AtomicU64>,
    samples: Mutex<Vec<Sample>>,
    callers: Mutex<HashMap<usize, u64>>,
    path: std::path::PathBuf,
}

#[derive(Clone)]
struct Sample {
    idx: u32,
    t: u64,
    mode: i32,
    args: [u64; 10],
    ret: [u64; 3],
    caller: usize,
}

static TRACE: OnceLock<Trace> = OnceLock::new();
static TRACING: AtomicBool = AtomicBool::new(false);

thread_local! {
    static PENDING_SAMPLE: RefCell<Vec<Option<Sample>>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn readable(p: usize) -> bool {
    p >= 0x10000 && p < 0x7fff_ffff_0000 && p % 8 == 0
}

/// Copies `out.len()` bytes from `from` into `out` behind the guard: a place that is not
/// mapped gives `false` instead of ending the game (and a lazy view is mapped by the layer's
/// own handlers, which see the fault first).
///
/// # Safety
/// Only reads `from`.
pub(crate) unsafe fn read_guarded(from: usize, out: &mut [u8]) -> bool {
    if from < 0x10000 || from.checked_add(out.len()).is_none_or(|end| end > 0x7fff_ffff_0000) {
        return false;
    }
    #[repr(C)]
    struct Job {
        from: usize,
        to: *mut u8,
        len: usize,
    }
    extern "C" fn copy(job: *mut u8) {
        // SAFETY: the job below; a fault here is the guard's (nothing to drop is held).
        unsafe {
            let j = &*(job as *const Job);
            for k in 0..j.len {
                j.to.add(k).write(((j.from + k) as *const u8).read_volatile());
            }
        }
    }
    let mut job = Job { from, to: out.as_mut_ptr(), len: out.len() };
    // SAFETY: our own function with its job.
    !unsafe { guarded(copy as *const () as usize, (&raw mut job).cast()) }
}

/// A `u32` read behind the guard ([`read_guarded`]).
///
/// # Safety
/// Only reads `at`.
pub(crate) unsafe fn peek_u32(at: usize) -> Option<u32> {
    let mut b = [0u8; 4];
    // SAFETY: as the caller promises.
    unsafe { read_guarded(at, &mut b) }.then(|| u32::from_le_bytes(b))
}

/// A `u64` read behind the guard ([`read_guarded`]).
///
/// # Safety
/// Only reads `at`.
pub(crate) unsafe fn peek_u64(at: usize) -> Option<u64> {
    let mut b = [0u8; 8];
    // SAFETY: as the caller promises.
    unsafe { read_guarded(at, &mut b) }.then(|| u64::from_le_bytes(b))
}

/// The title's build that the fixed addresses and layouts read here were found in (1.0.2.1:
/// the time stamp of its PE header).
pub const KNOWN_BUILD: u32 = 1_794_606_036;

/// Whether the title is the build of [`KNOWN_BUILD`]: what reads fixed places of its image
/// (the collector's handle function, the vehicle table) or the layout of the arrays some
/// natives fill runs only then. Looked at once the natives are found.
pub fn known_build() -> bool {
    // 0: not looked at yet; 1: the known build; 2: another one.
    static SEEN: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
    match SEEN.load(Ordering::Relaxed) {
        1 => true,
        2 => false,
        _ => {
            let Some(n) = natives() else { return false };
            // SAFETY: the image's headers: the DOS header's offset of the PE header, its
            // signature and its time stamp; only read, behind the guard.
            let stamp = unsafe {
                peek_u32(n.base + 0x3c).and_then(|pe| {
                    let pe = n.base + pe as usize;
                    if peek_u32(pe) == Some(0x4550) { peek_u32(pe + 8) } else { None }
                })
            };
            let known = stamp == Some(KNOWN_BUILD);
            if !known {
                tracing::warn!(?stamp, expected = KNOWN_BUILD, "mod menu: another build of the title; what reads its fixed addresses is turned off");
            }
            SEEN.store(if known { 1 } else { 2 }, Ordering::Relaxed);
            known
        }
    }
}

/// The first return address above `slot` into the image's code outside the natives: the
/// script machine's call of the handler.
///
/// # Safety
/// `slot` is a stack address of this thread.
unsafe fn caller(n: &Natives, slot: usize) -> usize {
    for k in 1..48 {
        // SAFETY: the thread's own stack, above the hook's frame.
        let v = unsafe { ((slot + k * 8) as *const usize).read() };
        if v > n.text.0 + 8 && v < n.text.1 && n.at(v).is_none() {
            // SAFETY: inside the image's code.
            let b = unsafe { std::slice::from_raw_parts((v - 6) as *const u8, 6) };
            if b[1] == 0xe8 || b[4] == 0xff || b[3] == 0xff || b[2] == 0xff || (b[0] == 0xff) {
                return v;
            }
        }
    }
    0
}

extern "C" fn on_lock(ret: usize, rsi: usize, _rbx: usize, slot: usize) {
    let Some(n) = natives() else { return };
    SEEN.fetch_add(1, Ordering::Relaxed);
    if OURS.with(|o| o.get()) {
        return;
    }
    let idx = n.at(ret);
    let ctx = idx.filter(|&i| n.list[i].ctx_in_rsi).map_or(0, |_| rsi);
    STACK.with(|s| {
        let mut s = s.borrow_mut();
        // A lock left without its unlock (another way out of it) must not stop our work for good.
        if s.len() > 64 {
            s.clear();
        }
        s.push((idx.map_or(u32::MAX, |i| i as u32), ctx, false))
    });
    if let Some(i) = idx {
        if COUNT_ON.load(Ordering::Relaxed) {
            count_enter(i as u32, ctx);
        }
        watch_enter(n, i, ctx, slot);
        if n.list[i].hash == ASYNC_VEHICLE {
            learn_space(ctx, 13, &VEHICLE_SPACE);
        } else if n.list[i].hash == ASYNC_PED {
            learn_space(ctx, 13, &PED_SPACE);
        }
    }
    if !TRACING.load(Ordering::Relaxed) {
        return;
    }
    let Some(tr) = TRACE.get() else { return };
    let mut sample = None;
    if let Some(i) = idx {
        let c = tr.counts[i].fetch_add(1, Ordering::Relaxed);
        if (c < 6 || c % 4096 == 0) && readable(ctx) {
            // SAFETY: a handler's context (it keeps it in rsi): args, ret, mode.
            unsafe {
                let args = (ctx as *const usize).read();
                let mode = ((ctx + 16) as *const i32).read();
                let mut a = [0u64; 10];
                if readable(args) {
                    for (k, v) in a.iter_mut().enumerate() {
                        *v = ((args + k * 8) as *const u64).read();
                    }
                }
                sample = Some(Sample { idx: i as u32, t: now_ms(), mode, args: a, ret: [0; 3], caller: caller(n, slot) });
            }
        }
    }
    PENDING_SAMPLE.with(|p| p.borrow_mut().push(sample));
}

extern "C" fn on_unlock() {
    if natives().is_none() || OURS.with(|o| o.get()) {
        return;
    }
    let top = STACK.with(|s| s.borrow_mut().pop());
    if let Some((i, ctx, _)) = top {
        watch_leave(i, ctx);
        LAST_NATIVE.with(|l| l.set(i));
        if COUNT_ON.load(Ordering::Relaxed) {
            count_leave(i, ctx);
        }
        override_return(i, ctx);
    }
    if TRACING.load(Ordering::Relaxed) {
        if let Some(Some(mut sample)) = PENDING_SAMPLE.with(|p| p.borrow_mut().pop()) {
            if let Some((_, ctx, _)) = top {
                // SAFETY: the same context as at the lock: its result slots.
                unsafe {
                    let ret = ((ctx + 8) as *const usize).read();
                    if readable(ret) {
                        for k in 0..3 {
                            sample.ret[k] = ((ret + k * 8) as *const u64).read();
                        }
                    }
                }
            }
            if let Some(tr) = TRACE.get() {
                if sample.caller != 0 {
                    *tr.callers.lock().unwrap_or_else(|e| e.into_inner()).entry(sample.caller).or_default() += 1;
                }
                tr.samples.lock().unwrap_or_else(|e| e.into_inner()).push(sample);
            }
        }
    }
    // Between natives, at the outermost level: our own work.
    if STACK.with(|s| s.borrow().is_empty())
        && (PENDING.load(Ordering::Relaxed) > 0 || FRAME_TICK_ON.load(Ordering::Relaxed) || TICK_ON.load(Ordering::Relaxed))
    {
        run_ours();
    }
}

// ---------------------------------------------------------------------------------------------
// Research aid: every call of some natives in full (`FATALITY_NATIVE_WATCH=<hash>,...`, written
// to `FATALITY_NATIVE_WATCH_OUT`): all argument cells, the memory the pointer-like ones point
// at, the script machine's return addresses, and the result.

struct Watch {
    idx: std::collections::HashSet<u32>,
    out: Mutex<Option<std::fs::File>>,
}
static WATCH: OnceLock<Option<Watch>> = OnceLock::new();

fn watch() -> Option<&'static Watch> {
    WATCH
        .get_or_init(|| {
            let list = victory_gpu::flag("NATIVE_WATCH")?;
            let n = natives()?;
            let idx = list
                .split(',')
                .filter_map(|h| u64::from_str_radix(h.trim().trim_start_matches("0x"), 16).ok())
                .filter_map(|h| n.by_hash.get(&h).map(|&i| i as u32))
                .collect();
            let path = victory_gpu::flag("NATIVE_WATCH_OUT").unwrap_or_else(|| "native-watch.txt".into());
            let out = std::fs::OpenOptions::new().create(true).append(true).open(path).ok();
            Some(Watch { idx, out: Mutex::new(out) })
        })
        .as_ref()
}

/// `len` bytes at `at` as hex, or `-` where unreadable.
/// `len` bytes at `at` as hex words (research REPL).
pub fn peek_text(at: u64, len: usize) -> String {
    peek(at, len)
}

fn peek(at: u64, len: usize) -> String {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    if !(0x10000..0x7fff_ffff_0000).contains(&at) {
        return "-".into();
    }
    let mut b = vec![0u8; len];
    let mut got = 0;
    // SAFETY: copies out of our own memory; fails on pages that are not there.
    let ok = unsafe { ReadProcessMemory(GetCurrentProcess(), at as _, b.as_mut_ptr() as _, len, &mut got) } != 0;
    if !ok {
        return "-".into();
    }
    b.chunks(8).map(|c| format!("{:016x}", u64::from_le_bytes(c.try_into().unwrap_or([0; 8])))).collect::<Vec<_>>().join(" ")
}

fn watch_write(text: String) {
    use std::io::Write;
    if let Some(w) = watch() {
        if let Some(f) = w.out.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            let _ = f.write_all(text.as_bytes());
            let _ = f.flush();
        }
    }
}

/// The title's TLS slot offset (index * 8), read from the thunk Neo put in place of the
/// `mov rax, gs:[0x58]` of the title's "current script thread id" function (RVA 0x4F61F00).
fn tls_offset() -> Option<usize> {
    static OFF: OnceLock<Option<usize>> = OnceLock::new();
    *OFF.get_or_init(|| {
        let n = natives()?;
        let at = n.base + 0x4F61F00;
        // SAFETY: the title's code: `call thunk` (E8 rel32) where the load was.
        unsafe {
            if *(at as *const u8) != 0xE8 {
                return None;
            }
            let thunk = (at + 5).wrapping_add_signed(((at + 1) as *const i32).read_unaligned() as isize);
            // thunk: 65 48 8B 04 25 58 00 00 00 | 48 8D 80 disp32 | C3
            let b = std::slice::from_raw_parts(thunk as *const u8, 17);
            (b[0] == 0x65 && b[9] == 0x48 && b[10] == 0x8D).then(|| u32::from_le_bytes(b[12..16].try_into().unwrap()) as usize)
        }
    })
}

/// The running script's context (the title's TLS +0x1478) and its type space (the context's
/// virtual function at +0x20, which async natives look their task type token up in).
pub fn script_space() -> Option<(usize, usize)> {
    let off = tls_offset()?;
    let array: usize;
    // SAFETY: reads TEB.ThreadLocalStoragePointer of this (title) thread.
    unsafe { std::arch::asm!("mov {}, gs:[0x58]", out(reg) array) };
    // SAFETY: the title's TLS block of this thread and its script context, as the title reads them.
    unsafe {
        let block = ((array + off) as *const usize).read();
        if block == 0 {
            return None;
        }
        let ctx = ((block + 0x1478) as *const usize).read();
        if !readable(ctx) {
            return None;
        }
        let vt = (ctx as *const usize).read();
        let f: extern "C" fn(usize) -> usize = std::mem::transmute(((vt + 0x20) as *const usize).read());
        Some((ctx, f(ctx)))
    }
}

/// The type descriptor a task type token stands for in type space `space`, as the title's
/// task maker (RVA 0x192D3C0) finds it: the space's token ranges (24-byte entries at +0x148,
/// count at +0x144: module, ..., first token +0x10, end token +0x14) and the module's type
/// array (+0x30, 0x88 bytes each). `None` where the space has no such token.
pub fn token_type(space: usize, token: u32) -> Option<usize> {
    if !readable(space) {
        return None;
    }
    // SAFETY: the type space's tables, read as the title reads them.
    unsafe {
        let table = ((space + 0x148) as *const usize).read();
        let count = ((space + 0x144) as *const u32).read() as usize;
        if !readable(table) || count == 0 || count > 1 << 20 {
            return None;
        }
        for k in 0..count {
            let e = table + k * 24;
            let first = ((e + 0x10) as *const u32).read();
            let end = ((e + 0x14) as *const u32).read();
            if token >= first && token < end {
                let module = (e as *const usize).read();
                let types = ((module + 0x30) as *const usize).read();
                return readable(types).then(|| types + (token - first) as usize * 0x88);
            }
        }
        None
    }
}

fn watch_enter(n: &Natives, i: usize, ctx: usize, slot: usize) {
    let Some(w) = watch() else { return };
    if !w.idx.contains(&(i as u32)) || !readable(ctx) {
        return;
    }
    // SAFETY: a handler's context: args pointer and mode.
    let (args, mode) = unsafe { ((ctx as *const u64).read(), ((ctx + 16) as *const i32).read()) };
    let cells: Vec<u64> = peek(args, 24 * 8).split(' ').filter_map(|h| u64::from_str_radix(h, 16).ok()).collect();
    let space = script_space().unwrap_or((0, 0));
    let mut t = format!(
        "ENTER {:016x} t{} mode {} thread {:?} script ctx {:x} space {:x}\n  cells",
        n.list[i].hash,
        now_ms(),
        mode,
        std::thread::current().id(),
        space.0,
        space.1
    );
    for c in &cells {
        t.push_str(&format!(" {c:x}"));
    }
    t.push('\n');
    for (k, c) in cells.iter().enumerate().take(16) {
        if (0x1_0000_0000..0x7fff_ffff_0000).contains(c) {
            t.push_str(&format!("  *[{k}] {c:x}: {}\n", peek(*c, 0x60)));
        }
    }
    // The return addresses above the handler: the script machine and its callers.
    let mut ra = Vec::new();
    for k in 1..160 {
        // SAFETY: this thread's own stack, above the hook's frame.
        let v = unsafe { ((slot + k * 8) as *const usize).read() };
        if v > n.text.0 && v < n.text.1 {
            ra.push(format!("{:x}", v - n.base));
            if ra.len() >= 16 {
                break;
            }
        }
    }
    t.push_str(&format!("  stack rvas {}\n", ra.join(" ")));
    watch_write(t);
}

fn watch_leave(i: u32, ctx: usize) {
    let Some(w) = watch() else { return };
    if !w.idx.contains(&i) || !readable(ctx) {
        return;
    }
    let Some(n) = natives() else { return };
    // SAFETY: the same context: its result pointer.
    let ret = unsafe { ((ctx + 8) as *const u64).read() };
    let r: Vec<u64> = peek(ret, 32).split(' ').filter_map(|h| u64::from_str_radix(h, 16).ok()).collect();
    let mut t = format!("LEAVE {:016x} t{} ret", n.list[i as usize].hash, now_ms());
    for v in &r {
        t.push_str(&format!(" {v:x}"));
    }
    t.push('\n');
    if let Some(&p) = r.first() {
        if (0x1_0000_0000..0x7fff_ffff_0000).contains(&p) {
            t.push_str(&format!("  *ret {p:x}: {}\n", peek(p, 0x80)));
        }
    }
    watch_write(t);
}

// ---------------------------------------------------------------------------------------------
// The mod menu's vehicles: the title's asynchronous vehicle maker takes a task type token that
// only resolves in some scripts' type spaces, so the menu's call waits for such a script.

/// VI_CREATE_VEHICLE_ASYNC, build 1.0.2.1.
pub const ASYNC_VEHICLE: u64 = 0xe964952958def7b3;
/// The vehicle task's type token and its type's identity (the type descriptor's qword at +0x10)
/// in build 1.0.2.1: the title's own calls passed 0xb0fd, which resolves to the `Task` type
/// with that identity in the scripts' space.
pub const VEHICLE_TOKEN: u32 = 0xb0fd;
const VEHICLE_TASK_TYPE_ID: u64 = 0xb160_382e_3f59_ff92;
/// For [`run_in_space`]: any script whose type space has the vehicle task type.
pub const VEHICLE_SPACE_ANY: usize = 1;

/// The vehicle task's token resolves, in type space `space`, to the vehicle task type.
pub fn vehicle_space_ok(space: usize) -> bool {
    // The answer per space is kept: a job waiting for such a space asks at every native.
    static SEEN: Mutex<Vec<(usize, bool)>> = Mutex::new(Vec::new());
    if let Some(&(_, ok)) = SEEN.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(s, _)| *s == space) {
        return ok;
    }
    let token = VEHICLE_SPACE.lock().unwrap_or_else(|e| e.into_inner()).map_or(VEHICLE_TOKEN, |(_, t)| t);
    // SAFETY: a type descriptor the title's tables point at.
    let ok = token_type(space, token).is_some_and(|d| unsafe { ((d + 0x10) as *const u64).read() } == VEHICLE_TASK_TYPE_ID);
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if seen.len() < 256 {
        seen.push((space, ok));
    }
    ok
}

/// The type space and token of the title's own last call of [`ASYNC_VEHICLE`].
pub static VEHICLE_SPACE: Mutex<Option<(usize, u32)>> = Mutex::new(None);

/// Notes the running script's type space and the call's token (argument cell `cell`).
fn learn_space(ctx: usize, cell: usize, into: &'static Mutex<Option<(usize, u32)>>) {
    if !readable(ctx) {
        return;
    }
    // SAFETY: a handler's context: its arguments.
    let token = unsafe {
        let args = (ctx as *const usize).read();
        if !readable(args) {
            return;
        }
        ((args + cell * 8) as *const u32).read()
    };
    if let Some((_, space)) = script_space() {
        let mut v = into.lock().unwrap_or_else(|e| e.into_inner());
        if v.is_none() {
            let what = if std::ptr::eq(into, &PED_SPACE) { "a ped" } else { "a vehicle" };
            tracing::info!(space = format_args!("{space:#x}"), token = format_args!("{token:#x}"), "mod menu: the title created {what}; its script space is noted");
        }
        *v = Some((space, token));
    }
}

/// Keeps the object an asynchronous native returned (its `Task`) from the scripts' garbage
/// collector: a strong handle of the title's own (RVA 0x5171EC0, which the task maker itself
/// calls; never let go: one small object per creation).
///
/// The creating natives (VI_CREATE_PED_ASYNC, VI_CREATE_VEHICLE_ASYNC) take a strong handle on
/// the task while they queue the request, give it back before they return, and leave the task
/// to whoever holds the pointer they return: a script keeps it on its stack, which the
/// collector scans. Called from our code, nothing held it: the collector could free it, and the
/// creation, when it finished, wrote into freed memory (games ended on worker threads seconds
/// after a ped was made, 30/11, Fatality-Neo).
///
/// # Safety
/// On a script thread; `obj` is what such a native returned.
pub unsafe fn pin_object(obj: u64) -> bool {
    let Some(n) = natives() else { return false };
    if !readable(obj as usize) || !known_build() {
        return false;
    }
    let at = n.base + 0x5171EC0;
    // The title's code: `mov rdx, rcx` right after the thread's TLS load.
    let mut code = [0u8; 3];
    // SAFETY: only read, behind the guard.
    let known = unsafe { read_guarded(at + 9, &mut code) } && code == [0x48, 0x89, 0xca];
    if !known {
        tracing::warn!("mod menu: the collector's handle function is not the one known; the task is not kept");
        return false;
    }
    // SAFETY: the title's function with the object it takes (in rcx), behind the guard.
    !unsafe { guarded(at, obj as *mut u8) }
}

/// VI_CREATE_PED_ASYNC (14 cells: model key, position (2), heading, three flags, one unused,
/// an 8 + 4 byte block, a flag, a list (0: none), a cancellation token, the task type token).
pub const ASYNC_PED: u64 = 0x84fac91ed5fe7b56;
/// The space and token of the title's own VI_CREATE_PED_ASYNC calls, once seen.
pub static PED_SPACE: Mutex<Option<(usize, u32)>> = Mutex::new(None);
/// For [`run_in_space`]: a script whose type space can make the ped task: the space the title
/// made a ped from, or (none seen yet) any space with the vehicle task type, whose `Task`
/// type is not specific to vehicles.
pub const PED_SPACE_ANY: usize = 2;

pub fn ped_space_ok(space: usize) -> bool {
    match *PED_SPACE.lock().unwrap_or_else(|e| e.into_inner()) {
        Some((s, _)) => s == space,
        None => vehicle_space_ok(space),
    }
}

/// The task type token to make a ped with: the title's own, else the vehicle task's.
pub fn ped_token() -> u32 {
    PED_SPACE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .map(|(_, t)| t)
        .unwrap_or_else(|| VEHICLE_SPACE.lock().unwrap_or_else(|e| e.into_inner()).map_or(VEHICLE_TOKEN, |(_, t)| t))
}

fn write_trace() {
    let (Some(n), Some(tr)) = (natives(), TRACE.get()) else { return };
    let mut out = String::new();
    let mut order: Vec<usize> = (0..n.list.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(tr.counts[i].load(Ordering::Relaxed)));
    let samples = tr.samples.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut by: HashMap<u32, Vec<&Sample>> = HashMap::new();
    for s in &samples {
        by.entry(s.idx).or_default().push(s);
    }
    out.push_str(&format!("# natives {} base {:#x}\n", n.list.len(), n.base));
    for (c, k) in tr.callers.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        out.push_str(&format!("caller {:#x} (rva {:#x}) {}\n", c, c - n.base, k));
    }
    for i in order {
        let c = tr.counts[i].load(Ordering::Relaxed);
        if c == 0 {
            break;
        }
        let nat = n.list[i];
        out.push_str(&format!("N {:016x} rva {:#x} calls {}\n", nat.hash, nat.begin - n.base, c));
        for s in by.get(&(i as u32)).map(|v| v.as_slice()).unwrap_or(&[]).iter().take(12) {
            out.push_str(&format!(
                "  t{} m{} a {} r {} c {:#x}\n",
                s.t,
                s.mode,
                s.args.iter().map(|v| format!("{v:x}")).collect::<Vec<_>>().join(","),
                s.ret.iter().map(|v| format!("{v:x}")).collect::<Vec<_>>().join(","),
                s.caller.saturating_sub(n.base)
            ));
        }
    }
    let _ = std::fs::write(&tr.path, out);
}

// ---------------------------------------------------------------------------------------------
// Installing the hook.

/// Memory for code within reach of a `jmp rel32` at `at`.
fn near(at: usize, len: usize) -> Option<usize> {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};
    let at = at & !0xffff;
    (0x10_0000..0x7000_0000).step_by(0x10_0000).flat_map(|d| [at.checked_sub(d), at.checked_add(d)]).flatten().find_map(|place| {
        // SAFETY: reserves free memory at that address or fails.
        let got = unsafe { VirtualAlloc(place as *const _, len, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) } as usize;
        (got != 0).then_some(got)
    })
}

fn rel32(from_end: usize, to: usize) -> Option<[u8; 4]> {
    i32::try_from(to as i64 - from_end as i64).ok().map(i32::to_le_bytes)
}

/// The stub for the lock's entry: `on_lock(ret, rsi, rbx, &ret)` for our lock object, then the
/// lock's first five bytes and a jump back.
fn lock_stub(at: usize, lock_obj: usize, lock_fn: usize, first: &[u8; 5]) -> Option<Vec<u8>> {
    let mut c = vec![0x50, 0x48, 0xb8];
    c.extend((lock_obj as u64).to_le_bytes());
    c.extend([0x48, 0x39, 0xc1, 0x58]); // cmp rcx, rax; pop rax
    let jne = c.len();
    c.extend([0x75, 0x00]);
    let slow = c.len();
    // push rcx, rdx, r8, r9 (rsp 8 mod 16 at entry: after four pushes 8 mod 16, so 0x28 more)
    c.extend([0x51, 0x52, 0x41, 0x50, 0x41, 0x51]);
    c.extend([0x48, 0x83, 0xec, 0x28]); // sub rsp, 0x28
    // the return address is at rsp + 0x28 + 4*8 = rsp + 0x48
    c.extend([0x48, 0x8b, 0x4c, 0x24, 0x48]); // mov rcx, [rsp+0x48]
    c.extend([0x48, 0x89, 0xf2]); // mov rdx, rsi
    c.extend([0x49, 0x89, 0xd8]); // mov r8, rbx
    c.extend([0x4c, 0x8d, 0x4c, 0x24, 0x48]); // lea r9, [rsp+0x48]
    c.extend([0x48, 0xb8]);
    c.extend((on_lock as extern "C" fn(usize, usize, usize, usize) as usize as u64).to_le_bytes());
    c.extend([0xff, 0xd0]); // call rax
    c.extend([0x48, 0x83, 0xc4, 0x28]); // add rsp, 0x28
    c.extend([0x41, 0x59, 0x41, 0x58, 0x5a, 0x59]); // pop r9, r8, rdx, rcx
    let orig = c.len();
    c[jne + 1] = u8::try_from(orig - slow).ok()?;
    c.extend(first);
    c.push(0xe9);
    let end = at + c.len() + 4;
    c.extend(rel32(end, lock_fn + 5)?);
    Some(c)
}

/// The stub for the unlock's entry: `on_unlock()` for our lock object, then the unlock's first
/// six bytes (`mov rax, [rcx]; dec dword [rcx+0x10]`) and a jump back to its seventh.
fn unlock_stub(at: usize, lock_obj: usize, unlock_fn: usize, first: &[u8; 6]) -> Option<Vec<u8>> {
    let mut c = vec![0x50, 0x48, 0xb8];
    c.extend((lock_obj as u64).to_le_bytes());
    c.extend([0x48, 0x39, 0xc1, 0x58]);
    let jne = c.len();
    c.extend([0x75, 0x00]);
    let slow = c.len();
    c.extend([0x51, 0x52, 0x41, 0x50, 0x41, 0x51]);
    c.extend([0x48, 0x83, 0xec, 0x28]);
    c.extend([0x48, 0xb8]);
    c.extend((on_unlock as extern "C" fn() as usize as u64).to_le_bytes());
    c.extend([0xff, 0xd0]);
    c.extend([0x48, 0x83, 0xc4, 0x28]);
    c.extend([0x41, 0x59, 0x41, 0x58, 0x5a, 0x59]);
    let orig = c.len();
    c[jne + 1] = u8::try_from(orig - slow).ok()?;
    c.extend(first);
    c.push(0xe9);
    let end = at + c.len() + 4;
    c.extend(rel32(end, unlock_fn + 6)?);
    Some(c)
}

/// Writes `bytes` over the code at `at`.
///
/// # Safety
/// `at` is in the title's code, which nothing runs yet.
unsafe fn write_code(at: usize, bytes: &[u8]) -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut old = 0;
    // SAFETY: as the caller promises.
    unsafe {
        if VirtualProtect(at as _, bytes.len(), PAGE_EXECUTE_READWRITE, &mut old) == 0 {
            return false;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len());
        VirtualProtect(at as _, bytes.len(), old, &mut old);
        FlushInstructionCache(GetCurrentProcess(), at as _, bytes.len());
    }
    true
}

/// Finds the natives and hooks their lock, when the free roam mode, the mod menu or the
/// research aids ask for it.
///
/// # Safety
/// `base` is the title's image, mapped, bound and not yet running.
pub unsafe fn install(base: usize) {
    let trace = victory_gpu::flag("NATIVE_TRACE");
    let scan_at = victory_gpu::flag("NATIVE_SCAN");
    let repl = victory_gpu::flag("NATIVE_REPL").is_some() || victory_gpu::flag("NATIVE_WATCH").is_some();
    // Free roam (`FATALITY_FREEROAM=1`): the story's scripts stopped.
    let freeroam = crate::freeroam::wanted();
    // The F2 mod menu (`FATALITY_MOD_MENU=1`).
    let menu = victory_gpu::modmenu_api::wanted();
    if trace.is_none() && scan_at.is_none() && !repl && !freeroam && !menu {
        return;
    }
    // SAFETY: as the caller promises.
    let Some(found) = (unsafe { scan(base) }) else {
        tracing::warn!("script hook: no code section found; natives not hooked");
        return;
    };
    let Some((lock_obj, lock_fn, unlock_fn)) = found.lock else {
        tracing::warn!(natives = found.list.len(), "script hook: the natives' lock was not found; not hooked");
        return;
    };
    let count = found.list.len();
    let in_rsi = found.list.iter().filter(|n| n.ctx_in_rsi).count();
    let _ = NATIVES.set(found);
    // SAFETY: the image's code.
    let (first_lock, first_unlock) = unsafe { (*(lock_fn as *const [u8; 5]), *(unlock_fn as *const [u8; 6])) };
    // The bytes the stubs replay must be the ones expected (position-independent).
    if first_lock != [0x41, 0x57, 0x41, 0x56, 0x56] || first_unlock != [0x48, 0x8b, 0x01, 0xff, 0x49, 0x10] {
        tracing::warn!(?first_lock, ?first_unlock, "script hook: the lock's code is not the one known; not hooked");
        return;
    }
    let Some(stubs) = near(lock_fn, 0x1000) else {
        tracing::warn!("script hook: no memory near the code for the hook");
        return;
    };
    let (Some(ls), Some(us)) = (lock_stub(stubs, lock_obj, lock_fn, &first_lock), unlock_stub(stubs + 0x200, lock_obj, unlock_fn, &first_unlock)) else {
        return;
    };
    let (Some(j1), Some(j2)) = (rel32(lock_fn + 5, stubs), rel32(unlock_fn + 5, stubs + 0x200)) else {
        return;
    };
    if let Some(path) = trace {
        let n = natives().map_or(0, |n| n.list.len());
        let _ = TRACE.set(Trace {
            counts: (0..n).map(|_| AtomicU64::new(0)).collect(),
            samples: Mutex::new(Vec::new()),
            callers: Mutex::new(HashMap::new()),
            path: path.into(),
        });
        TRACING.store(true, Ordering::Relaxed);
        let _ = std::thread::Builder::new().name("fatality-native-trace".into()).spawn(|| loop {
            std::thread::sleep(std::time::Duration::from_secs(10));
            write_trace();
        });
    }
    if let Some(at) = scan_at {
        start_memory_scan(&at);
    }
    crate::script_repl::start();
    // SAFETY: our stub memory, then the title's code before it runs.
    unsafe {
        std::ptr::copy_nonoverlapping(ls.as_ptr(), stubs as *mut u8, ls.len());
        std::ptr::copy_nonoverlapping(us.as_ptr(), (stubs + 0x200) as *mut u8, us.len());
        let mut a = vec![0xe9];
        a.extend(j1);
        let mut b = vec![0xe9];
        b.extend(j2);
        b.push(0x90);
        if !write_code(lock_fn, &a) || !write_code(unlock_fn, &b) {
            tracing::warn!("script hook: the hook could not be written");
            return;
        }
    }
    if menu {
        crate::trainer::start();
    }
    if freeroam {
        crate::freeroam::hooked();
    }
    println!(
        "script hook    {count} natives ({in_rsi} keep their context in rsi); lock {:#x}, hooked at {:#x} / {:#x}",
        lock_obj - base,
        lock_fn - base,
        unlock_fn - base
    );
}

// ---------------------------------------------------------------------------------------------
// Research aid: where the handlers' addresses are held in memory (`FATALITY_NATIVE_SCAN=<s>,...`).

fn start_memory_scan(at: &str) {
    let times: Vec<u64> = at.split(',').filter_map(|s| s.trim().parse().ok()).collect();
    let path = victory_gpu::flag("NATIVE_SCAN_OUT").unwrap_or_else(|| "native-scan.txt".into());
    let _ = std::thread::Builder::new().name("fatality-native-scan".into()).spawn(move || {
        let start = std::time::Instant::now();
        for (k, t) in times.iter().enumerate() {
            let wait = std::time::Duration::from_secs(*t).saturating_sub(start.elapsed());
            std::thread::sleep(wait);
            let text = memory_scan();
            let _ = std::fs::write(format!("{path}.{k}"), text);
        }
    });
}

fn memory_scan() -> String {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, VirtualQuery};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let Some(n) = natives() else { return String::new() };
    let begins: std::collections::HashSet<u64> = n.list.iter().map(|x| x.begin as u64).collect();
    let mut out = String::new();
    let mut at = 0usize;
    let mut buf = vec![0u8; 1 << 20];
    let mut total = 0usize;
    let mut hits = 0usize;
    let mut regions: HashMap<usize, (usize, Vec<usize>)> = HashMap::new();
    loop {
        let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a query of our own address space.
        if unsafe { VirtualQuery(at as _, &mut mbi, std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 {
            break;
        }
        let (b, len) = (mbi.BaseAddress as usize, mbi.RegionSize);
        let usable = mbi.State == MEM_COMMIT && mbi.Protect & (PAGE_GUARD | PAGE_NOACCESS) == 0 && mbi.Protect != 0;
        let in_image = b >= n.base && b < n.text.1 + 0x6000000;
        if usable && !in_image && len < (8 << 30) {
            let mut off = 0;
            while off < len {
                let chunk = (len - off).min(buf.len());
                let mut got = 0;
                // SAFETY: copies out of our own memory; fails on pages gone meanwhile.
                let ok = unsafe { ReadProcessMemory(GetCurrentProcess(), (b + off) as _, buf.as_mut_ptr() as _, chunk, &mut got) } != 0;
                if ok {
                    total += got;
                    for (k, w) in buf[..got].chunks_exact(8).enumerate() {
                        let v = u64::from_le_bytes(w.try_into().unwrap());
                        if begins.contains(&v) {
                            hits += 1;
                            let e = regions.entry(mbi.AllocationBase as usize).or_insert((0, Vec::new()));
                            e.0 += 1;
                            if e.1.len() < 64 {
                                e.1.push(b + off + k * 8);
                            }
                        }
                    }
                }
                off += chunk;
            }
        }
        at = b + len;
        if at == 0 {
            break;
        }
    }
    out.push_str(&format!("scanned {} MB, {hits} hits\n", total >> 20));
    let mut list: Vec<_> = regions.into_iter().collect();
    list.sort_by_key(|(_, (c, _))| std::cmp::Reverse(*c));
    for (alloc, (c, addrs)) in list.iter().take(200) {
        out.push_str(&format!("region {alloc:#x} hits {c}\n"));
        for a in addrs.iter().take(16) {
            // SAFETY: read back through ReadProcessMemory: 8 qwords around the hit.
            let mut q = [0u64; 8];
            let mut got = 0;
            unsafe { ReadProcessMemory(GetCurrentProcess(), (a - 16) as _, q.as_mut_ptr() as _, 64, &mut got) };
            let names: Vec<String> = q
                .iter()
                .map(|v| match n.at(*v as usize).filter(|&i| n.list[i].begin == *v as usize) {
                    Some(i) => format!("[{:016x}]", n.list[i].hash),
                    None => format!("{v:x}"),
                })
                .collect();
            out.push_str(&format!("  {a:#x}: {}\n", names.join(" ")));
        }
    }
    out
}
