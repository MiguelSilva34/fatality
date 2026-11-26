//! Where every thread is: `FATALITY_STACKS=<seconds>[,<seconds>...]` prints
//! each thread's unwound stack as `module+rva` that many seconds after
//! [`dump_stacks_on_schedule`], to find what a title waits on.

use std::ffi::c_void;

use windows_sys::Wdk::System::Threading::{
    NtQueryInformationThread, ThreadBasicInformation, ThreadQuerySetWin32StartAddress,
};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, LocalFree};
use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT, CONTEXT_FULL_AMD64, GetThreadContext,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, GetCurrentThreadId, GetThreadDescription, OpenThread, ResumeThread,
    SuspendThread, THREAD_GET_CONTEXT, THREAD_QUERY_INFORMATION, THREAD_SUSPEND_RESUME,
};

use crate::crash::{MAX_FRAMES, locate, unwind_into};

/// Reads `FATALITY_STACKS` and, if set, starts a thread that prints every
/// thread's stack at each listed time (seconds from now).
pub fn dump_stacks_on_schedule() {
    let Ok(list) = std::env::var("FATALITY_STACKS") else {
        return;
    };
    let mut times: Vec<f64> = list
        .split(',')
        .filter_map(|t| t.trim().parse().ok())
        .collect();
    times.sort_by(f64::total_cmp);
    let start = std::time::Instant::now();
    std::thread::spawn(move || {
        for t in times {
            let at = std::time::Duration::from_secs_f64(t.max(0.0));
            std::thread::sleep(at.saturating_sub(start.elapsed()));
            dump_stacks();
        }
    });
}

/// `FATALITY_SAMPLE=<start>,<seconds>[,<every ms>]`: from `start` seconds
/// on, for `seconds`, every thread's stack is read every few milliseconds;
/// then the functions of our own executable that the samples found running
/// (inclusive: anywhere on the stack; exclusive: at the top) are printed,
/// most first, with the part of all samples each holds. A profiler with
/// nothing to install: where the title's recording threads spend their
/// time in our list calls.
pub fn sample_on_schedule() {
    let Ok(spec) = std::env::var("FATALITY_SAMPLE") else {
        return;
    };
    let v: Vec<f64> = spec.split(',').filter_map(|t| t.trim().parse().ok()).collect();
    let (start, seconds) = match v[..] {
        [a, b, ..] => (a, b),
        _ => return,
    };
    let every = v.get(2).copied().unwrap_or(4.0).max(0.5);
    let began = std::time::Instant::now();
    let _ = std::thread::Builder::new().name("fatality-sampler".into()).spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs_f64(start.max(0.0)).saturating_sub(began.elapsed()));
        sample_for(seconds, every);
    });
}

fn sample_for(seconds: f64, every_ms: f64) {
    use std::collections::HashMap;
    // SAFETY: plain query.
    let me = unsafe { GetCurrentThreadId() };
    let ours = module_range();
    let mut inclusive: HashMap<u64, u64> = HashMap::new();
    let mut exclusive: HashMap<u64, u64> = HashMap::new();
    // The top frame of every sample, ours or not (the title's code, the
    // system's, the driver's).
    let mut tops: HashMap<u64, u64> = HashMap::new();
    // Samples of threads running (their top frame not in ntdll, where
    // waits sit), and per function of ours how often it is on such a
    // stack (inclusive) or the innermost of ours (exclusive): CPU time.
    let ntdll = module_named("ntdll.dll");
    let mut busy = 0u64;
    let mut busy_incl: HashMap<u64, u64> = HashMap::new();
    let mut busy_excl: HashMap<u64, u64> = HashMap::new();
    let mut samples = 0u64;
    let mut in_ours = 0u64;
    let mut frames = Vec::with_capacity(MAX_FRAMES);
    let mut seen = Vec::with_capacity(MAX_FRAMES);
    let end = std::time::Instant::now() + std::time::Duration::from_secs_f64(seconds);
    let mut threads = Vec::new();
    let mut listed = std::time::Instant::now() - std::time::Duration::from_secs(10);
    while std::time::Instant::now() < end {
        if listed.elapsed().as_secs() >= 2 {
            for &(_, h) in &threads {
                // SAFETY: we opened it.
                unsafe { CloseHandle(h) };
            }
            threads = open_threads(me);
            listed = std::time::Instant::now();
        }
        for &(_, thread) in &threads {
            frames.clear();
            sample_thread(thread, &mut frames);
            if frames.is_empty() {
                continue;
            }
            samples += 1;
            *tops.entry(frames[0]).or_default() += 1;
            let in_range = |pc: &u64| ours.0 <= *pc && *pc < ours.1;
            if !(ntdll.0 <= frames[0] && frames[0] < ntdll.1) {
                busy += 1;
                if let Some(top) = frames.iter().copied().find(in_range) {
                    *busy_excl.entry(top).or_default() += 1;
                }
                let mut once: Vec<u64> = Vec::new();
                for pc in frames.iter().copied().filter(in_range) {
                    if !once.contains(&pc) {
                        once.push(pc);
                        *busy_incl.entry(pc).or_default() += 1;
                    }
                }
            }
            if let Some(top) = frames.iter().copied().find(in_range) {
                in_ours += 1;
                // Exclusive: the innermost frame of ours (time in system
                // calls is counted to the function of ours that made them).
                *exclusive.entry(top).or_default() += 1;
            }
            seen.clear();
            for pc in frames.iter().copied().filter(in_range) {
                if !seen.contains(&pc) {
                    seen.push(pc);
                    *inclusive.entry(pc).or_default() += 1;
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_secs_f64(every_ms / 1000.0));
    }
    for &(_, h) in &threads {
        // SAFETY: we opened it.
        unsafe { CloseHandle(h) };
    }
    let names = Symbols::new();
    let by_name = |counts: &HashMap<u64, u64>, dedupe: bool| {
        let mut out: HashMap<String, u64> = HashMap::new();
        // Inclusive counts per address: one sample may hold several
        // addresses of one function (recursion, inlining); counted once
        // per address, an upper bound.
        let _ = dedupe;
        for (&pc, &n) in counts {
            *out.entry(names.name(pc)).or_default() += n;
        }
        let mut v: Vec<(String, u64)> = out.into_iter().collect();
        v.sort_by_key(|e| std::cmp::Reverse(e.1));
        v
    };
    let pct = |n: u64| 100.0 * n as f64 / samples.max(1) as f64;
    eprintln!(
        "Fatality: sampled {samples} thread stacks over {seconds} s ({in_ours} in our code, {:.1} %)",
        pct(in_ours)
    );
    // The top frames by module, then the busiest top addresses.
    let mut modules: HashMap<String, u64> = HashMap::new();
    let mut named: Vec<(String, u64)> = Vec::new();
    for (&pc, &n) in &tops {
        let place = if ours.0 <= pc && pc < ours.1 { format!("fatality.exe:{}", names.name(pc)) } else { locate(pc as usize) };
        let module = place.split(['+', ':']).next().unwrap_or("?").to_owned();
        *modules.entry(module).or_default() += n;
        named.push((place, n));
    }
    let mut modules: Vec<(String, u64)> = modules.into_iter().collect();
    modules.sort_by_key(|e| std::cmp::Reverse(e.1));
    eprintln!("  top frames by module (% of all samples):");
    for (m, n) in modules.iter().take(15) {
        eprintln!("    {:5.2} %  {m}", pct(*n));
    }
    named.sort_by_key(|e| std::cmp::Reverse(e.1));
    eprintln!("  busiest top frames:");
    for (place, n) in named.iter().take(60) {
        eprintln!("    {:5.2} %  {place}", pct(*n));
    }
    let bpct = |n: u64| 100.0 * n as f64 / busy.max(1) as f64;
    eprintln!("  running samples: {busy} ({:.1} % of all); of them, our code innermost (exclusive, % of running):", pct(busy));
    let mut v: Vec<(u64, u64)> = busy_excl.into_iter().collect();
    v.sort_by_key(|e| std::cmp::Reverse(e.1));
    for (pc, n) in v.into_iter().take(120) {
        eprintln!("    {:5.2} %  {}", bpct(n), locate(pc as usize));
    }
    eprintln!("  running samples, our code on the stack (inclusive, % of running):");
    let mut v: Vec<(u64, u64)> = busy_incl.into_iter().collect();
    v.sort_by_key(|e| std::cmp::Reverse(e.1));
    for (pc, n) in v.into_iter().take(400) {
        eprintln!("    {:5.2} %  {}", bpct(n), locate(pc as usize));
    }
    eprintln!("  where our code was innermost (exclusive, % of all samples):");
    for (name, n) in by_name(&exclusive, false).into_iter().take(45) {
        eprintln!("    {:5.2} %  {name}", pct(n));
    }
    eprintln!("  on the stack (inclusive, % of all samples):");
    for (name, n) in by_name(&inclusive, true).into_iter().take(70) {
        eprintln!("    {:5.2} %  {name}", pct(n));
    }
}

/// Every other thread of the process, opened for sampling.
fn open_threads(me: u32) -> Vec<(u32, HANDLE)> {
    // SAFETY: a snapshot of this process's threads.
    let (process, snapshot) = unsafe { (GetCurrentProcessId(), CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0)) };
    let mut out = Vec::new();
    if snapshot == INVALID_HANDLE_VALUE {
        return out;
    }
    // SAFETY: zeroed is a valid THREADENTRY32; its size is set before use.
    let mut entry: THREADENTRY32 = unsafe { std::mem::zeroed() };
    entry.dwSize = size_of::<THREADENTRY32>() as u32;
    // SAFETY: `snapshot` is open; `entry` is sized.
    let mut more = unsafe { Thread32First(snapshot, &mut entry) } != 0;
    while more {
        if entry.th32OwnerProcessID == process && entry.th32ThreadID != me {
            // SAFETY: opens a thread of our own process.
            let h = unsafe {
                OpenThread(THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION, 0, entry.th32ThreadID)
            };
            if !h.is_null() {
                out.push((entry.th32ThreadID, h));
            }
        }
        // SAFETY: as above.
        more = unsafe { Thread32Next(snapshot, &mut entry) } != 0;
    }
    // SAFETY: we opened it.
    unsafe { CloseHandle(snapshot) };
    out
}

/// One thread's frames into `frames` (allocated beforehand).
fn sample_thread(thread: HANDLE, frames: &mut Vec<u64>) {
    let mut info = BasicInfo {
        exit_status: 0,
        teb: std::ptr::null(),
        client_id: [0; 2],
        affinity: 0,
        priority: 0,
        base_priority: 0,
    };
    // SAFETY: writes `info`, whose layout and size are the system's.
    let status = unsafe {
        NtQueryInformationThread(
            thread,
            ThreadBasicInformation,
            (&raw mut info).cast(),
            size_of::<BasicInfo>() as u32,
            std::ptr::null_mut(),
        )
    };
    if status != 0 || info.teb.is_null() {
        return;
    }
    // SAFETY: the TEB's NT_TIB: stack base at +8, limit at +0x10.
    let (high, low) = unsafe { (info.teb.add(1).read(), info.teb.add(2).read()) };
    // SAFETY: zeroed is a valid CONTEXT.
    let mut context = Aligned(unsafe { std::mem::zeroed() });
    context.0.ContextFlags = CONTEXT_FULL_AMD64;
    // SAFETY: as in `frames_of`: nothing between suspend and resume
    // allocates (the buffer has its capacity).
    unsafe {
        if SuspendThread(thread) == u32::MAX {
            return;
        }
        if GetThreadContext(thread, &mut context.0) != 0 {
            // The title's threads run on stacks of the title's own (not
            // the ones the TEB names): their bounds from the region the
            // stack pointer lies in, or the unwind stops at the first frame.
            let (low, high) = stack_region(context.0.Rsp as usize).unwrap_or((low, high));
            unwind_into(context.0, low, high, frames);
        }
        ResumeThread(thread);
    }
}

/// The committed region holding `rsp`: from its allocation's base to the
/// region's end.
fn stack_region(rsp: usize) -> Option<(usize, usize)> {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, VirtualQuery};
    // SAFETY: plain data filled in by the query.
    let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a valid out pointer of the right size.
    let n = unsafe { VirtualQuery(rsp as *const _, &mut m, size_of_val(&m)) };
    (n != 0 && m.State == MEM_COMMIT)
        .then(|| (m.AllocationBase as usize, (m.BaseAddress as usize).saturating_add(m.RegionSize)))
}

/// The address range of a loaded module, by name.
fn module_named(name: &str) -> (u64, u64) {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::ProcessStatus::{GetModuleInformation, MODULEINFO};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: a loaded module's handle; plain queries.
    unsafe {
        let module = GetModuleHandleW(wide.as_ptr());
        if module.is_null() {
            return (0, 0);
        }
        let mut info: MODULEINFO = std::mem::zeroed();
        if GetModuleInformation(GetCurrentProcess(), module, &mut info, size_of::<MODULEINFO>() as u32) == 0 {
            return (0, 0);
        }
        let base = info.lpBaseOfDll as u64;
        (base, base + u64::from(info.SizeOfImage))
    }
}

/// The address range of our own executable.
fn module_range() -> (u64, u64) {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::ProcessStatus::{GetModuleInformation, MODULEINFO};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: our own module; plain queries.
    unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        let mut info: MODULEINFO = std::mem::zeroed();
        if GetModuleInformation(GetCurrentProcess(), module, &mut info, size_of::<MODULEINFO>() as u32) == 0 {
            return (0, 0);
        }
        let base = info.lpBaseOfDll as u64;
        (base, base + u64::from(info.SizeOfImage))
    }
}

/// Function names from our executable's debug information (dbghelp).
struct Symbols(bool);

impl Symbols {
    fn new() -> Self {
        use windows_sys::Win32::System::Diagnostics::Debug::{SYMOPT_UNDNAME, SymInitializeW, SymSetOptions};
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        // SAFETY: initialises dbghelp for this process once, loading its
        // modules' symbols.
        let ok = unsafe {
            SymSetOptions(SYMOPT_UNDNAME);
            SymInitializeW(GetCurrentProcess(), std::ptr::null(), 1) != 0
        };
        Symbols(ok)
    }

    fn name(&self, pc: u64) -> String {
        use windows_sys::Win32::System::Diagnostics::Debug::{SYMBOL_INFO, SymFromAddr};
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        if !self.0 {
            return locate(pc as usize);
        }
        #[repr(C)]
        struct Named {
            info: SYMBOL_INFO,
            rest: [u8; 512],
        }
        // SAFETY: zeroed is valid for both; the sizes are set as dbghelp wants.
        let mut s: Named = unsafe { std::mem::zeroed() };
        s.info.SizeOfStruct = size_of::<SYMBOL_INFO>() as u32;
        s.info.MaxNameLen = 512;
        let mut displacement = 0u64;
        // SAFETY: room for `MaxNameLen` name bytes after the struct.
        let ok = unsafe { SymFromAddr(GetCurrentProcess(), pc, &mut displacement, &mut s.info) } != 0;
        if !ok {
            return locate(pc as usize);
        }
        let len = (s.info.NameLen as usize).min(511);
        // SAFETY: dbghelp wrote `NameLen` bytes from `Name`.
        let bytes = unsafe { std::slice::from_raw_parts(s.info.Name.as_ptr().cast::<u8>(), len) };
        String::from_utf8_lossy(bytes).into_owned()
    }
}

/// `THREAD_BASIC_INFORMATION` (ntddk).
#[repr(C)]
struct BasicInfo {
    exit_status: i32,
    teb: *const usize,
    client_id: [usize; 2],
    affinity: usize,
    priority: i32,
    base_priority: i32,
}

/// `GetThreadContext` wants a 16-byte aligned context.
#[repr(C, align(16))]
struct Aligned(CONTEXT);

/// Prints every other thread's stack to stderr. Each thread is suspended
/// only while its context is read and unwound into a buffer allocated
/// beforehand (it may hold the heap lock).
pub fn dump_stacks() {
    // SAFETY: plain queries and a snapshot of this process's threads.
    let (me, process, snapshot) = unsafe {
        (
            GetCurrentThreadId(),
            GetCurrentProcessId(),
            CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0),
        )
    };
    if snapshot == INVALID_HANDLE_VALUE {
        return;
    }
    let mut ids = Vec::new();
    // SAFETY: zeroed is a valid THREADENTRY32; its size is set before use.
    let mut entry: THREADENTRY32 = unsafe { std::mem::zeroed() };
    entry.dwSize = size_of::<THREADENTRY32>() as u32;
    // SAFETY: `snapshot` is open; `entry` is sized.
    let mut more = unsafe { Thread32First(snapshot, &mut entry) } != 0;
    while more {
        if entry.th32OwnerProcessID == process && entry.th32ThreadID != me {
            ids.push(entry.th32ThreadID);
        }
        // SAFETY: as above.
        more = unsafe { Thread32Next(snapshot, &mut entry) } != 0;
    }
    // SAFETY: we opened it.
    unsafe { CloseHandle(snapshot) };
    eprintln!("Fatality: stacks of {} threads", ids.len());
    for id in ids {
        // SAFETY: opens a thread of our own process.
        let thread = unsafe {
            OpenThread(
                THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION,
                0,
                id,
            )
        };
        if thread.is_null() {
            continue;
        }
        let (frames, (priority, base)) = frames_of(thread);
        eprintln!(
            "  thread {id} \"{}\" start {} priority {priority} (base {base})",
            name_of(thread),
            locate(start_of(thread))
        );
        for (i, pc) in frames.into_iter().enumerate() {
            eprintln!("    #{i:<2} {}", locate(pc as usize));
        }
        // SAFETY: we opened it.
        unsafe { CloseHandle(thread) };
    }
}

/// The thread's frames and its current and base scheduling priority (0-31).
fn frames_of(thread: HANDLE) -> (Vec<u64>, (i32, i32)) {
    let mut frames = Vec::with_capacity(MAX_FRAMES);
    let mut info: BasicInfo = BasicInfo {
        exit_status: 0,
        teb: std::ptr::null(),
        client_id: [0; 2],
        affinity: 0,
        priority: 0,
        base_priority: 0,
    };
    // SAFETY: writes `info`, whose layout and size are the system's.
    let status = unsafe {
        NtQueryInformationThread(
            thread,
            ThreadBasicInformation,
            (&raw mut info).cast(),
            size_of::<BasicInfo>() as u32,
            std::ptr::null_mut(),
        )
    };
    if status != 0 || info.teb.is_null() {
        return (frames, (0, 0));
    }
    // SAFETY: the TEB of a live thread of this process: its NT_TIB holds
    // the stack base at +8 and the stack limit at +0x10.
    let (high, low) = unsafe { (info.teb.add(1).read(), info.teb.add(2).read()) };
    // SAFETY: zeroed is a valid CONTEXT.
    let mut context = Aligned(unsafe { std::mem::zeroed() });
    context.0.ContextFlags = CONTEXT_FULL_AMD64;
    // SAFETY: suspends, reads and resumes a thread that is not this one;
    // nothing between suspend and resume allocates or takes a lock the
    // thread could hold besides the unwinder's own.
    unsafe {
        if SuspendThread(thread) == u32::MAX {
            return (frames, (info.priority, info.base_priority));
        }
        if GetThreadContext(thread, &mut context.0) != 0 {
            unwind_into(context.0, low, high, &mut frames);
        }
        ResumeThread(thread);
    }
    (frames, (info.priority, info.base_priority))
}

fn start_of(thread: HANDLE) -> usize {
    let mut start = 0usize;
    // SAFETY: writes one pointer-sized start address.
    unsafe {
        NtQueryInformationThread(
            thread,
            ThreadQuerySetWin32StartAddress,
            (&raw mut start).cast(),
            size_of::<usize>() as u32,
            std::ptr::null_mut(),
        )
    };
    start
}

fn name_of(thread: HANDLE) -> String {
    let mut name = std::ptr::null_mut();
    // SAFETY: the system allocates the string; we free it with LocalFree.
    unsafe {
        if GetThreadDescription(thread, &mut name) < 0 || name.is_null() {
            return String::new();
        }
        let len = (0..).take_while(|&i| *name.add(i) != 0).count();
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(name, len));
        LocalFree(name.cast::<c_void>());
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_threads_stack_unwinds_to_its_start() {
        let (tx, rx) = std::sync::mpsc::channel();
        let (stop_tx, stop_rx) = std::sync::mpsc::channel::<()>();
        let parked = std::thread::spawn(move || {
            // SAFETY: plain query.
            tx.send(unsafe { GetCurrentThreadId() }).unwrap();
            stop_rx.recv().ok();
        });
        let id = rx.recv().unwrap();
        // SAFETY: a thread of this process.
        let thread = unsafe {
            OpenThread(
                THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION,
                0,
                id,
            )
        };
        assert!(!thread.is_null());
        let (frames, _) = frames_of(thread);
        // Waiting in the kernel, several frames down from the thread start.
        assert!(frames.len() >= 3, "{frames:?}");
        assert!(start_of(thread) != 0);
        // SAFETY: opened above.
        unsafe { CloseHandle(thread) };
        dump_stacks();
        stop_tx.send(()).unwrap();
        parked.join().unwrap();
    }
}
