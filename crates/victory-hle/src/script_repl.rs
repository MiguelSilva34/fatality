//! Research aid: calls of the title's natives typed into a file while it runs
//! (`FATALITY_NATIVE_REPL=<file>`; the answers go to `<file>.out`). Lines appended to the file
//! after the start are read every 100 ms; each runs on a script thread between two natives.
//!
//! ```text
//! call <hash> <arg> ...            the four result slots, as hex and as float pairs
//! <name> = call <hash> <arg> ...   the same, kept as $<name>
//! each <hash>,<hash>,... : <arg> ...   each in turn, then the player's position
//! pos                              the player's position
//! wait <ms>                        the next lines wait that long
//! count on|off|dump [<script>]     each script's calls of each native (last arguments, result)
//! car [any]                        the nearest car (a parked one first), kept as $car
//! behind [<m>]                     the player put that far behind $car, facing it
//! trunk                            the trunk of the car the player stands behind, opened or shut
//! menu <key> ...                   keys for the F2 mod menu, as if pressed: F2 Up Down Left
//!                                  Right Enter Back (`FATALITY_MOD_MENU=1`)
//! ```
//! Arguments: `ped` (the player's ped, two slots), `$name` (two slots), `$name.<k>` (one),
//! hex `0x...`, decimal, `1.5f`, `v(x,y,z)` (two slots), `h(text)` (its joaat hash).

use std::collections::HashMap;
use std::io::Write;
use std::sync::Mutex;

use crate::script_hook::{call, pack};

/// The native that gives the player's ped (two slots), build 1.0.2.1.
pub const PLAYER_PED: u64 = 0x6471f11ff69d8a77;
/// The entity's position (entity, alive flag) as a vector, build 1.0.2.1.
pub const ENTITY_COORDS: u64 = 0x6c660bb25792a0f9;

static VARS: Mutex<Option<HashMap<String, [u64; 4]>>> = Mutex::new(None);
static GETTERS: Mutex<Vec<u64>> = Mutex::new(Vec::new());
thread_local! {
    /// What `out` arguments point at (cleared before each call, printed after).
    static OUT: [std::cell::Cell<u64>; 16] = const { [const { std::cell::Cell::new(0) }; 16] };
}
type Snap = Vec<(u64, [u64; 4])>;
static SNAPS: std::sync::LazyLock<Mutex<HashMap<String, Snap>>> = std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn joaat(s: &str) -> u32 {
    let mut h: u32 = 0;
    for c in s.to_ascii_lowercase().bytes() {
        h = h.wrapping_add(u32::from(c));
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

fn hex(v: u64) -> String {
    let (a, b) = (f32::from_bits(v as u32), f32::from_bits((v >> 32) as u32));
    format!("{v:x} ({a:.3},{b:.3})")
}

/// The player's ped (two slots), from the title.
///
/// # Safety
/// On a script thread between natives.
pub unsafe fn ped() -> [u64; 2] {
    // SAFETY: as the caller promises; the native takes nothing.
    let r = unsafe { call(PLAYER_PED, &[]) }.unwrap_or_default();
    [r[0], r[1]]
}

/// The player's position.
///
/// # Safety
/// On a script thread between natives.
pub unsafe fn position() -> (f32, f32, f32) {
    // SAFETY: as the caller promises.
    unsafe {
        let p = ped();
        let r = call(ENTITY_COORDS, &[p[0], p[1], 0]).unwrap_or_default();
        (f32::from_bits(r[0] as u32), f32::from_bits((r[0] >> 32) as u32), f32::from_bits(r[1] as u32))
    }
}

/// The slots of one argument word.
///
/// # Safety
/// On a script thread between natives (`ped` calls the title).
unsafe fn arg(word: &str, vars: &HashMap<String, [u64; 4]>) -> Result<Vec<u64>, String> {
    let w = word.trim();
    if w == "out" {
        // A pointer to the out buffer, printed after the call.
        return Ok(vec![OUT.with(|o| o.as_ptr() as u64)]);
    }
    if w == "ped" {
        // SAFETY: as the caller promises.
        return Ok(unsafe { ped() }.to_vec());
    }
    if let Some(name) = w.strip_prefix('$') {
        if let Some((name, k)) = name.split_once('.') {
            let v = vars.get(name).ok_or(format!("no ${name}"))?;
            let k: usize = k.parse().map_err(|_| format!("bad slot {w}"))?;
            return Ok(vec![*v.get(k).ok_or("slot past 3")?]);
        }
        let v = vars.get(name).ok_or(format!("no ${name}"))?;
        return Ok(vec![v[0], v[1]]);
    }
    if let Some(inner) = w.strip_prefix("v(").and_then(|s| s.strip_suffix(')')) {
        let n: Vec<f32> = inner.split(',').map(|x| x.trim().parse::<f32>()).collect::<Result<_, _>>().map_err(|_| format!("bad vector {w}"))?;
        let g = |i: usize| n.get(i).copied().unwrap_or(0.0);
        return Ok(vec![pack(g(0), g(1)), pack(g(2), 0.0)]);
    }
    if let Some(inner) = w.strip_prefix("here(").and_then(|s| s.strip_suffix(')')) {
        // The player's position plus an offset, as a vector.
        let n: Vec<f32> = inner.split(',').map(|x| x.trim().parse::<f32>()).collect::<Result<_, _>>().map_err(|_| format!("bad offset {w}"))?;
        let g = |i: usize| n.get(i).copied().unwrap_or(0.0);
        // SAFETY: as the caller promises.
        let p = unsafe { position() };
        return Ok(vec![pack(p.0 + g(0), p.1 + g(1)), pack(p.2 + g(2), 0.0)]);
    }
    if let Some(inner) = w.strip_prefix("h(").and_then(|s| s.strip_suffix(')')) {
        return Ok(vec![u64::from(joaat(inner))]);
    }
    if let Some(f) = w.strip_suffix('f') {
        if let Ok(x) = f.parse::<f32>() {
            return Ok(vec![u64::from(x.to_bits())]);
        }
    }
    if let Some(h) = w.strip_prefix("0x") {
        return u64::from_str_radix(h, 16).map(|v| vec![v]).map_err(|_| format!("bad hex {w}"));
    }
    if let Ok(v) = w.parse::<i64>() {
        return Ok(vec![v as u64]);
    }
    Err(format!("bad argument {w}"))
}

fn parse_hash(w: &str) -> Result<u64, String> {
    u64::from_str_radix(w.trim().trim_start_matches("0x"), 16).map_err(|_| format!("bad hash {w}"))
}

/// Runs one line on this script thread; the lines it answers.
///
/// # Safety
/// On a script thread between natives.
unsafe fn run(line: &str) -> Vec<String> {
    let mut out = vec![format!("> {line}")];
    let mut vars = VARS.lock().unwrap_or_else(|e| e.into_inner());
    let vars = vars.get_or_insert_with(HashMap::new);
    let (name, rest) = match line.split_once(" = ") {
        Some((n, r)) if r.trim_start().starts_with("call") => (Some(n.trim().to_owned()), r.trim()),
        _ => (None, line.trim()),
    };
    let mut words = rest.split_whitespace();
    let result: Result<(), String> = (|| {
        match words.next() {
            Some("call") => {
                let h = parse_hash(words.next().ok_or("no hash")?)?;
                let mut args = Vec::new();
                for w in words {
                    // SAFETY: as the caller promises.
                    args.extend(unsafe { arg(w, vars) }?);
                }
                OUT.with(|o| o.iter().for_each(|c| c.set(0)));
                // SAFETY: as the caller promises; what the native does with them is the test.
                let r = unsafe { call(h, &args) }.ok_or("no such native, or it faulted")?;
                out.push(format!("= {}", r.iter().map(|v| hex(*v)).collect::<Vec<_>>().join("  ")));
                if rest.contains(" out") {
                    out.push(format!("= out {}", OUT.with(|o| o.iter().map(|c| format!("{:x}", c.get())).collect::<Vec<_>>().join(" "))));
                }
                if let Some(n) = name {
                    vars.insert(n, r);
                }
            }
            Some("each") => {
                let list = words.next().ok_or("no hashes")?;
                let rest: Vec<&str> = words.collect();
                let args_words: Vec<&str> = rest.into_iter().skip_while(|w| *w == ":").collect();
                for h in list.split(',') {
                    let h = parse_hash(h)?;
                    let mut args = Vec::new();
                    for w in &args_words {
                        // SAFETY: as the caller promises.
                        args.extend(unsafe { arg(w, vars) }?);
                    }
                    // SAFETY: as above.
                    let Some(r) = (unsafe { call(h, &args) }) else {
                        out.push(format!("= {h:016x}: FAULT"));
                        continue;
                    };
                    // SAFETY: as above.
                    let p = unsafe { position() };
                    out.push(format!("= {h:016x}: {}  pos {:.2} {:.2} {:.2}", r.iter().map(|v| format!("{v:x}")).collect::<Vec<_>>().join(" "), p.0, p.1, p.2));
                }
            }
            Some("getters") => {
                // The getters a snapshot calls (each with the words after ':' as arguments).
                let list: Vec<u64> = words.next().ok_or("no hashes")?.split(',').map(parse_hash).collect::<Result<_, _>>()?;
                let n = list.len();
                *GETTERS.lock().unwrap_or_else(|e| e.into_inner()) = list;
                out.push(format!("= {n} getters"));
            }
            Some("snap") => {
                let name = words.next().ok_or("no name")?.to_owned();
                let rest: Vec<&str> = words.skip_while(|w| *w == ":").collect();
                let mut args = Vec::new();
                for w in &rest {
                    // SAFETY: as the caller promises.
                    args.extend(unsafe { arg(w, vars) }?);
                }
                let getters = GETTERS.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let snap: Vec<(u64, [u64; 4])> = getters
                    .iter()
                    // SAFETY: as the caller promises; getters only read.
                    .map(|&h| (h, unsafe { call(h, &args) }.unwrap_or([u64::MAX; 4])))
                    .collect();
                out.push(format!("= snap {name}: {} values", snap.len()));
                SNAPS.lock().unwrap_or_else(|e| e.into_inner()).insert(name, snap);
            }
            Some("diff") => {
                let (a, b) = (words.next().ok_or("no first")?, words.next().ok_or("no second")?);
                let snaps = SNAPS.lock().unwrap_or_else(|e| e.into_inner());
                let (Some(x), Some(y)) = (snaps.get(a), snaps.get(b)) else { return Err("no such snapshot".into()) };
                let mut n = 0;
                for ((h, r1), (_, r2)) in x.iter().zip(y) {
                    if r1[0] != r2[0] || r1[1] != r2[1] {
                        n += 1;
                        out.push(format!("= {h:016x}: {} -> {}", hex(r1[0]), hex(r2[0])));
                    }
                }
                out.push(format!("= {n} differ"));
            }
            Some("dump") => {
                let name = words.next().ok_or("no name")?;
                let snaps = SNAPS.lock().unwrap_or_else(|e| e.into_inner());
                for (h, r) in snaps.get(name).ok_or("no such snapshot")? {
                    out.push(format!("= {h:016x}: {} {}", hex(r[0]), hex(r[1])));
                }
            }
            Some("menu") => {
                // Keys for the F2 mod menu, as if pressed (read at the next presented frame).
                let keys: Vec<String> = words.map(str::to_owned).collect();
                out.push(format!("= menu keys {}", keys.join(" ")));
                victory_gpu::modmenu_api::INJECTED.lock().unwrap_or_else(|e| e.into_inner()).extend(keys);
            }
            Some("space") => {
                let sp = crate::script_hook::script_space();
                out.push(format!("= script ctx/space {:x?}", sp));
            }
            Some("fault") => {
                out.push(format!("= last fault {:?}", crate::script_hook::LAST_FAULT.lock().unwrap_or_else(|e| e.into_inner()).clone()));
            }
            Some("peek") => {
                let a = u64::from_str_radix(words.next().ok_or("no address")?.trim_start_matches("0x"), 16).map_err(|_| "bad address")?;
                let n: usize = words.next().and_then(|w| w.parse().ok()).unwrap_or(64);
                out.push(format!("= {a:x}: {}", crate::script_hook::peek_text(a, n)));
            }
            Some("tok") => {
                let t = u32::from_str_radix(words.next().ok_or("no token")?.trim_start_matches("0x"), 16).map_err(|_| "bad token")?;
                let sp = crate::script_hook::script_space();
                let d = sp.and_then(|(_, s)| crate::script_hook::token_type(s, t));
                out.push(format!("= space {:x?} token {t:x} -> type {:x?}", sp, d));
                if let Some(d) = d {
                    out.push(format!("= {d:x}: {}", crate::script_hook::peek_text(d as u64, 0x88)));
                }
            }
            Some("models") => {
                // The archetype table the vehicle maker looks hashes up in (title RVA 0xA922F18 or,
                // with an argument, another RVA): each entry's id hash (+0x20) and 64-bit key (+0x28),
                // the vehicles among them (IS_MODEL_A_VEHICLE).
                let rva = words.next().and_then(|w| usize::from_str_radix(w.trim_start_matches("0x"), 16).ok()).unwrap_or(0xA922F18);
                let n = crate::script_hook::natives().ok_or("no natives")?;
                // SAFETY: the title's globals and its archetype table, read as the title reads them.
                unsafe {
                    let t = ((n.base + rva) as *const usize).read();
                    let count = ((t + 0x14) as *const u32).read() as usize;
                    let offs = ((t + 0x18) as *const usize).read();
                    let heap = ((n.base + 0xAB83EC0) as *const usize).read();
                    let mut hits = 0;
                    for k in 0..count.min(20000) {
                        let off = ((offs + k * 4) as *const u32).read() as usize;
                        if off == 0 {
                            continue;
                        }
                        let e = heap + off;
                        let id = ((e + 0x20) as *const u32).read();
                        let key = ((e + 0x28) as *const u64).read();
                        let veh = call(0xd21824f5cab09d98, &[key]).map_or(0, |r| r[0] & 0xff);
                        if veh != 0 {
                            hits += 1;
                            out.push(format!("= veh id {id:08x} key {key:016x}"));
                        }
                    }
                    out.push(format!("= {count} entries, {hits} vehicles"));
                }
            }
            Some("count") => {
                use std::sync::atomic::Ordering;
                match words.next() {
                    Some("on") => {
                        *crate::script_hook::COUNTS.lock().unwrap_or_else(|e| e.into_inner()) = None;
                        crate::script_hook::COUNT_ON.store(true, Ordering::Relaxed);
                        out.push("= counting".to_owned());
                    }
                    Some("off") => {
                        crate::script_hook::COUNT_ON.store(false, Ordering::Relaxed);
                        out.push("= not counting".to_owned());
                    }
                    Some("dump") => {
                        let only = words.next().and_then(|w| u32::from_str_radix(w.trim_start_matches("0x"), 16).ok());
                        let n = crate::script_hook::natives().ok_or("no natives")?;
                        let taken = crate::script_hook::COUNTS.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default();
                        let mut list: Vec<_> = taken.into_iter().filter(|((sc, _), _)| only.is_none_or(|o| o == *sc)).collect();
                        list.sort_by_key(|((sc, i), _)| (*sc, *i));
                        for ((sc, i), c) in &list {
                            let h = n.list.get(*i as usize).map_or(0, |x| x.hash);
                            let a: Vec<String> = c.args.iter().take(c.argc.clamp(0, 6) as usize).map(|v| format!("{v:x}")).collect();
                            out.push(format!("= {sc:08x} {h:016x} n {} argc {} a {} r {:x},{:x}", c.calls, c.argc, a.join(","), c.ret[0], c.ret[1]));
                        }
                        out.push(format!("= {} pairs", list.len()));
                    }
                    _ => return Err("count on|off|dump".into()),
                }
            }
            Some("car") => {
                let parked = words.next() != Some("any");
                // SAFETY: as the caller promises.
                let p = unsafe { ped() };
                // SAFETY: as the caller promises.
                for c in unsafe { crate::freeroam::nearby_vehicles(p) } {
                    out.push(format!("= vehicle {:x} {:x} model {:08x} doors {} lock {} boat {}", c.handle[0], c.handle[1], c.model, c.doors, c.lock, c.boat));
                }
                // SAFETY: as the caller promises.
                let c = unsafe { crate::freeroam::nearest_car(p, parked) }.ok_or("no car nearby")?;
                vars.insert("car".to_owned(), [c.handle[0], c.handle[1], 0, 0]);
                out.push(format!("= $car {:x} {:x} model {:08x} doors {} lock {}", c.handle[0], c.handle[1], c.model, c.doors, c.lock));
            }
            Some("behind") => {
                let d = words.next().and_then(|w| w.parse::<f32>().ok()).unwrap_or(2.5);
                let v = vars.get("car").ok_or("no $car (car first)")?;
                // SAFETY: as the caller promises.
                let r = unsafe { crate::freeroam::put_behind(ped(), [v[0], v[1]], d) }.ok_or("not placed")?;
                out.push(format!("= behind at {:.2} {:.2} {:.2} heading {:.3}", r.0, r.1, r.2, r.3));
            }
            Some("trunk") => {
                // SAFETY: as the caller promises.
                out.push(format!("= {}", unsafe { crate::freeroam::toggle_trunk() }));
            }
            Some("pos") => {
                // SAFETY: as the caller promises.
                let p = unsafe { position() };
                let ped = unsafe { ped() };
                out.push(format!("= pos {:.3} {:.3} {:.3} ped {:x} {:x}", p.0, p.1, p.2, ped[0], ped[1]));
            }
            Some(w) => return Err(format!("unknown command {w}")),
            None => {}
        }
        Ok(())
    })();
    if let Err(e) = result {
        out.push(format!("! {e}"));
    }
    out
}

/// Starts reading the file, if asked for.
pub fn start() {
    let Some(path) = victory_gpu::flag("NATIVE_REPL") else { return };
    let path = std::path::PathBuf::from(path);
    let out = path.with_extension("out");
    let _ = std::thread::Builder::new().name("fatality-native-repl".into()).spawn(move || {
        use std::io::{Read, Seek, SeekFrom};
        let mut at = std::fs::metadata(&path).map_or(0, |m| m.len());
        let mut rest = String::new();
        let write = |lines: &[String]| {
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&out) {
                for l in lines {
                    let _ = writeln!(f, "{l}");
                }
            }
        };
        write(&["# native repl ready".to_owned()]);
        loop {
            std::thread::sleep(std::time::Duration::from_millis(100));
            let Ok(mut file) = std::fs::File::open(&path) else { continue };
            let len = file.metadata().map_or(0, |m| m.len());
            if len < at {
                at = 0;
            }
            if len == at || file.seek(SeekFrom::Start(at)).is_err() {
                continue;
            }
            let mut bytes = Vec::new();
            let Ok(n) = file.read_to_end(&mut bytes) else { continue };
            at += n as u64;
            rest.push_str(&String::from_utf8_lossy(&bytes));
            let Some(end) = rest.rfind('\n') else { continue };
            let lines: String = rest.drain(..=end).collect();
            for line in lines.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
                if let Some(ms) = line.strip_prefix("wait ").and_then(|m| m.trim().parse::<u64>().ok()) {
                    std::thread::sleep(std::time::Duration::from_millis(ms));
                    continue;
                }
                let (tx, rx) = std::sync::mpsc::channel();
                // `in <space> <line>`: only on a script of that type space.
                let (space, line) = match line.strip_prefix("in ").and_then(|r| r.split_once(' ')) {
                    Some((sp, rest)) => (usize::from_str_radix(sp.trim_start_matches("0x"), 16).unwrap_or(0), rest.to_owned()),
                    None => (0, line.to_owned()),
                };
                crate::script_hook::run_in_space(space, move || {
                    // SAFETY: run by the hook on a script thread between natives.
                    let _ = tx.send(unsafe { run(&line) });
                });
                match rx.recv_timeout(std::time::Duration::from_secs(if space != 0 { 60 } else { 10 })) {
                    Ok(lines) => write(&lines),
                    Err(_) => write(&["! no script thread ran it within 10 s".to_owned()]),
                }
            }
        }
    });
}
