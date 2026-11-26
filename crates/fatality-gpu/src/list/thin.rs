//! List calls that only write down their arguments (`FATALITY_THIN=1`; off
//! by default); threads of ours carry them out, beside the title's.
//!
//! From avatarmanz/VIctory-7900XTX (GPL-3.0), its `list/thin.rs`, adapted.
//! Why: the title's six recording threads spend about 37 ms a frame each
//! inside our list calls (binding draws, `State::bind`, about a quarter of
//! the running time, and making views, `descriptor::host::make` and its
//! kin, about a sixth); the title's own code between the calls is a small
//! part of that, and nothing else of its frame goes on meanwhile. On the
//! console such a call writes a few words into the list's memory and the
//! card reads them when the list runs. So it is here with the switch: a call
//! appends its arguments (and copies of what they point at) to a stream of
//! words, and threads of ours run the stream, call by call and in order,
//! through the list methods there were before. They begin while the title
//! still records: every [`CHUNK`] words are handed over.
//!
//! What is not as theirs: without the line of submissions
//! (`crate::queue::behind`, `FATALITY_ASYNC_SUBMIT=1`) a submission waits
//! until its lists are translated (the submitting thread translates what no
//! thread of ours has begun) and then goes on as before; with it the
//! submission goes into the line untranslated ([`submitted`]) and the line's
//! thread translates what is left. And the calls are carried out on the title's list
//! itself (its host list, draw state, parts cut at waits, upload memory),
//! not on a list of ours, so that everything from the submission on (cuts,
//! held submissions, recycling, late runs) sees what it saw before. A reset
//! and the last release wait for the list's translation too.
//!
//! What is looked at later than before, and why that is all right: what the
//! console's card reads when the list runs (descriptor heaps, constants,
//! upload memory, indirect arguments, title textures and buffers) must stay
//! as it is until the list has run, and the list has not run before it is
//! submitted. What D3D12 reads at the call is copied at the call: the arrays
//! and structures passed, and the render target and depth views, whose slots
//! the title may write again right after. Objects named (pipelines,
//! resources) must live until the list has run. Upload memory is handed out
//! at the call, as before.

use super::*;
use std::cell::UnsafeCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering::*};
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};

use crate::descriptor::RtvRecord;
use crate::draw::{IndexView, VertexView};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D12::D3D12_VIEWPORT;

/// Words after which a stream is handed to the translating threads.
const CHUNK: usize = 1024;

/// Whether new lists write their calls down (`FATALITY_THIN=1`; off by
/// default: every call is carried out inside it, as before). The threads
/// that translate start with the first such list.
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("FATALITY_THIN").is_some_and(|v| v == "1"))
}

/// The writing down of one title list: the words not handed over yet, and
/// those handed over and not translated.
pub(super) struct Lane {
    /// The title's list (ours, boxed: it does not move).
    list: usize,
    /// Touched only by the thread that records the list, or by the one that
    /// submits, resets or releases it once nobody records into it.
    words: UnsafeCell<Vec<u64>>,
    inner: Mutex<Inner>,
    /// `Inner::running` was let go of.
    moved: Condvar,
    /// Submissions of the list in the line of submissions whose host sides
    /// may not be taken yet, oldest first ([`submitted`]).
    takers: Mutex<Vec<Weak<dyn Taken>>>,
}

/// A submission in the line of submissions (`crate::queue::behind`) whose
/// lists' host sides are taken once they are translated: by the line's
/// thread when its turn comes, or before a reset or the last release of one
/// of its lists, whichever is first. The host side is the recording: the
/// reset would throw it away. Taking it twice does nothing.
pub(crate) trait Taken: Send + Sync {
    fn take(&self);
}

// SAFETY: `words` is used by one thread at a time (D3D12's rule for a list,
// which the title keeps); the rest is behind the mutex.
unsafe impl Send for Lane {}
// SAFETY: as above.
unsafe impl Sync for Lane {}

#[derive(Default)]
struct Inner {
    chunks: VecDeque<Vec<u64>>,
    /// Streams translated: what was set from them may point into them (the
    /// copies of render target views stand for their handles, and a cut at
    /// a wait sets the targets again), so they are kept until the reset.
    kept: Vec<Vec<u64>>,
    /// It is among [`READY`].
    queued: bool,
    /// A thread translates it now.
    running: bool,
}

impl Lane {
    pub(super) fn new(list: This) -> Arc<Lane> {
        start();
        Arc::new(Lane {
            list: list as usize,
            words: UnsafeCell::new(Vec::new()),
            inner: Mutex::default(),
            moved: Condvar::new(),
            takers: Mutex::new(Vec::new()),
        })
    }

    #[inline]
    #[allow(clippy::mut_from_ref)] // one thread at a time: see the field
    fn words(&self) -> &mut Vec<u64> {
        // SAFETY: see the field.
        unsafe { &mut *self.words.get() }
    }

    #[inline]
    fn put(self: &Arc<Self>, op: u64, args: &[u64]) {
        let words = self.words();
        words.push(op | (args.len() as u64) << 16);
        words.extend_from_slice(args);
        if words.len() >= CHUNK {
            self.hand_over(true);
        }
    }

    /// [`Self::put`] of some words and then the bytes of some things.
    fn put_with(self: &Arc<Self>, op: u64, args: &[u64], blobs: &[&[u8]]) {
        let words = self.words();
        let at = words.len();
        words.push(0);
        words.extend_from_slice(args);
        for blob in blobs {
            let from = words.len();
            words.resize(from + blob.len().div_ceil(8), 0);
            // SAFETY: the words just made hold the bytes; plain data.
            unsafe { std::ptr::copy_nonoverlapping(blob.as_ptr(), words.as_mut_ptr().add(from).cast(), blob.len()) };
        }
        let len = (words.len() - at - 1) as u64;
        words[at] = op | len << 16;
        if words.len() >= CHUNK {
            self.hand_over(true);
        }
    }

    /// Hands the words there are over; `schedule`: to the threads of ours
    /// (otherwise the caller translates them itself, [`Self::settle`]).
    fn hand_over(self: &Arc<Self>, schedule: bool) {
        let words = self.words();
        if words.is_empty() {
            return;
        }
        let fresh = held(&WORDS).pop().unwrap_or_else(|| Vec::with_capacity(CHUNK + 256));
        let chunk = std::mem::replace(words, fresh);
        STATS[2].fetch_add(1, Relaxed);
        let schedule = {
            let mut inner = held(&self.inner);
            inner.chunks.push_back(chunk);
            let now = schedule && !inner.queued && !inner.running;
            inner.queued |= now;
            now
        };
        if schedule {
            held(&READY).push_back(self.clone());
            WORK.notify_one();
        }
    }

    /// Translates what was handed over, unless a thread does already;
    /// `picked`: the caller took it from [`READY`].
    fn run(&self, picked: bool) {
        {
            let mut inner = held(&self.inner);
            if picked {
                inner.queued = false;
            }
            if inner.running || inner.chunks.is_empty() {
                return;
            }
            inner.running = true;
        }
        loop {
            let chunk = {
                let mut inner = held(&self.inner);
                match inner.chunks.pop_front() {
                    Some(chunk) => chunk,
                    None => {
                        inner.running = false;
                        self.moved.notify_all();
                        return;
                    }
                }
            };
            let began = std::time::Instant::now();
            let list = self.list as This;
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| translate(list, &chunk))) {
                Ok(calls) => {
                    STATS[0].fetch_add(calls, Relaxed);
                }
                Err(_) => {
                    // The rest of that piece is lost; the list goes on.
                    static ONCE: std::sync::Once = std::sync::Once::new();
                    ONCE.call_once(|| tracing::error!("translating written-down list calls panicked (FATALITY_THIN)"));
                }
            }
            STATS[1].fetch_add(began.elapsed().as_micros() as u64, Relaxed);
            held(&self.inner).kept.push(chunk);
        }
    }

    /// Returns once everything written down is translated: the calling
    /// thread translates what no thread of ours has begun. For a submission,
    /// a reset and the last release: nobody records into the list then.
    pub(super) fn settle(self: &Arc<Self>) {
        self.hand_over(false);
        loop {
            self.run(false);
            let mut inner = held(&self.inner);
            while inner.running {
                inner = self.moved.wait(inner).unwrap_or_else(|e| e.into_inner());
            }
            if inner.chunks.is_empty() {
                return;
            }
        }
    }

    /// [`Self::settle`] of what was handed over already: for a submission in
    /// the line ([`finish`]), on whichever thread takes it. Nobody records
    /// into the list then, and everything was handed over at the submission:
    /// the words not handed over are not touched here.
    fn finish(&self) {
        loop {
            self.run(false);
            let mut inner = held(&self.inner);
            while inner.running {
                inner = self.moved.wait(inner).unwrap_or_else(|e| e.into_inner());
            }
            if inner.chunks.is_empty() {
                return;
            }
        }
    }

    /// A submission of the list goes into the line of submissions
    /// ([`submitted`]): `taker` takes it.
    fn taken_by(&self, taker: &Arc<dyn Taken>) {
        let mut takers = held(&self.takers);
        // (Those the line has done with are gone.)
        takers.retain(|t| t.strong_count() > 0);
        takers.push(Arc::downgrade(taker));
    }

    /// Takes the submissions of the list older than `me` ([`take_before`]).
    fn take_older(&self, me: *const ()) {
        let older: Vec<Weak<dyn Taken>> = {
            let mut takers = held(&self.takers);
            match takers.iter().position(|t| t.as_ptr().cast::<()>() == me) {
                Some(at) => takers.drain(..at).collect(),
                None => Vec::new(),
            }
        };
        for taker in older {
            if let Some(taker) = taker.upgrade() {
                taker.take();
            }
        }
    }

    /// Takes the submissions of the list that the line has not taken yet,
    /// oldest first: before a reset or the last release.
    fn take_submitted(&self) {
        let takers = std::mem::take(&mut *held(&self.takers));
        for taker in takers {
            if let Some(taker) = taker.upgrade() {
                taker.take();
            }
        }
    }

    /// The streams of the recording before are not needed any more (after
    /// [`Self::settle`], at a reset).
    fn forget(&self) {
        let kept = std::mem::take(&mut held(&self.inner).kept);
        give_back(kept);
    }
}

impl Drop for Lane {
    fn drop(&mut self) {
        let inner = self.inner.get_mut().unwrap_or_else(|e| e.into_inner());
        let mut streams: Vec<Vec<u64>> = inner.chunks.drain(..).collect();
        streams.append(&mut inner.kept);
        give_back(streams);
    }
}

/// Streams' memory to use again.
static WORDS: Mutex<Vec<Vec<u64>>> = Mutex::new(Vec::new());
/// Lists with words to translate.
static READY: Mutex<VecDeque<Arc<Lane>>> = Mutex::new(VecDeque::new());
static WORK: Condvar = Condvar::new();
/// Since the last frame line: calls translated, the microseconds that took
/// (all threads), pieces handed over, and the microseconds submissions,
/// resets and releases waited for translations (the title's threads).
static STATS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

fn held<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn give_back(streams: Vec<Vec<u64>>) {
    let mut words = held(&WORDS);
    for mut s in streams {
        if words.len() < 1024 && s.capacity() <= 16 * CHUNK {
            s.clear();
            words.push(s);
        }
    }
}

/// The threads that translate (`FATALITY_THIN_THREADS`, 8 by default, as
/// theirs).
fn start() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let threads = std::env::var("FATALITY_THIN_THREADS")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(8usize)
            .clamp(1, 32);
        for i in 0..threads {
            let worker = || loop {
                // What it translates may be what the line of submissions
                // waits for: it never waits for the line.
                crate::queue::no_drain_here();
                let lane = {
                    let mut ready = held(&READY);
                    loop {
                        match ready.pop_front() {
                            Some(lane) => break lane,
                            None => ready = WORK.wait(ready).unwrap_or_else(|e| e.into_inner()),
                        }
                    }
                };
                lane.run(true);
            };
            if let Err(e) = std::thread::Builder::new().name(format!("fatality-list-{i}")).spawn(worker) {
                tracing::warn!(error = %e, "a thread less to translate list calls");
            }
        }
        tracing::info!(threads, "list calls are written down and translated by threads of ours (FATALITY_THIN=1)");
    });
}

/// Waits until the `lists` are translated (null and lists that carry their
/// calls out are left alone).
pub(super) fn settle(lists: &[This]) {
    let began = std::time::Instant::now();
    let mut any = false;
    for &l in lists {
        if let Some(lane) = lane(l) {
            lane.settle();
            any = true;
        }
    }
    if any {
        STATS[3].fetch_add(began.elapsed().as_micros() as u64, Relaxed);
    }
}

/// A submission of `lists` goes into the line of submissions untranslated
/// (`crate::queue::behind`): what was written down and not handed over yet
/// goes to the threads that translate (on the title's thread that submits:
/// nobody records into the lists now), and `taker` is what a reset or the
/// last release of one of them takes first.
pub(super) fn submitted(lists: &[This], taker: &Arc<dyn Taken>) {
    for &l in lists {
        if let Some(lane) = lane(l) {
            lane.hand_over(true);
            lane.taken_by(taker);
        }
    }
}

/// Returns once the `lists` of a submission in the line are translated, the
/// calling thread translating what no thread of ours has begun.
pub(super) fn finish(lists: &[This]) {
    for &l in lists {
        if let Some(lane) = lane(l) {
            lane.finish();
        }
    }
}

/// Takes the submissions of `lists` that are older than `me`, the one about
/// to be taken: a list submitted twice before its reset gives its host side
/// to the first.
pub(super) fn take_before(lists: &[This], me: *const ()) {
    for &l in lists {
        if let Some(lane) = lane(l) {
            lane.take_older(me);
        }
    }
}

/// For the frame line.
pub(super) fn line(frames: f64) {
    if !on() {
        return;
    }
    let [calls, us, pieces, waited] = [0, 1, 2, 3].map(|i| STATS[i].swap(0, Relaxed) as f64 / frames);
    tracing::info!(
        "list calls written down and translated by threads of ours per frame (FATALITY_THIN): {calls:.0} in {:.1} ms \
         (all threads), {pieces:.1} pieces; the title's threads waited {:.1} ms for them",
        us / 1000.0,
        waited / 1000.0
    );
}

/// The lane of a list whose calls are written down.
#[inline]
fn lane<'a>(this: This) -> Option<&'a Arc<Lane>> {
    if this.is_null() {
        return None;
    }
    // SAFETY: the title passes one of our lists.
    unsafe { (*this.cast::<List>()).thin.as_ref() }
}

/// An argument as a word.
trait Word: Copy {
    fn word(self) -> u64;
    fn unword(w: u64) -> Self;
}
macro_rules! words {
    ($($t:ty),*) => { $(impl Word for $t {
        #[inline]
        fn word(self) -> u64 { self as u64 }
        #[inline]
        fn unword(w: u64) -> Self { w as $t }
    })* };
}
words!(u8, u32, i32, u64, This);
impl Word for f32 {
    #[inline]
    fn word(self) -> u64 {
        u64::from(self.to_bits())
    }
    #[inline]
    fn unword(w: u64) -> Self {
        f32::from_bits(w as u32)
    }
}

/// The methods whose arguments are all plain values: the one the title calls,
/// and the call made of it later.
macro_rules! plain {
    ($($op:ident $name:ident = $was:path, ($($a:ident: $t:ty),*);)*) => {
        #[allow(clippy::upper_case_acronyms, non_camel_case_types)]
        #[repr(u64)]
        enum Plain { $($op),* , END }
        $(extern "system" fn $name(this: This $(, $a: $t)*) {
            if let Some(lane) = lane(this) {
                lane.put(Plain::$op as u64, &[$(Word::word($a)),*]);
            }
        })*
        /// Whether `op` was one of them; done on `list`.
        #[inline]
        fn run_plain(op: u64, list: This, w: &[u64]) -> bool {
            match op {
                $(n if n == Plain::$op as u64 => {
                    let mut words = w.iter();
                    $(let $a: $t = Word::unword(words.next().copied().unwrap_or(0));)*
                    let _ = words;
                    $was(list $(, $a)*);
                })*
                _ => return false,
            }
            true
        }
    };
}

plain! {
    TOPOLOGY topology = state::topology, (v: u32);
    STENCIL_REF stencil_ref = state::stencil_ref, (v: u32);
    DEPTH_BOUNDS depth_bounds = super::depth_bounds, (min: f32, max: f32);
    COMPUTE_TABLE compute_table = state::compute_table, (slot: u32, handle: u64);
    GRAPHICS_TABLE graphics_table = state::graphics_table, (slot: u32, handle: u64);
    COMPUTE_CONSTANT compute_constant = state::compute_constant, (slot: u32, value: u32, offset: u32);
    GRAPHICS_CONSTANT graphics_constant = state::graphics_constant, (slot: u32, value: u32, offset: u32);
    COMPUTE_VIEW compute_view = state::compute_view, (slot: u32, address: u64);
    GRAPHICS_VIEW graphics_view = state::graphics_view, (slot: u32, address: u64);
    SET_PIPELINE set_pipeline = super::set_pipeline, (pipeline: This);
    DRAW draw = state::draw, (vertices: u32, instances: u32, first: u32, first_instance: u32);
    DRAW_INDEXED draw_indexed = state::draw_indexed, (indices: u32, instances: u32, first: u32, base: i32, first_instance: u32);
    DISPATCH dispatch = state::dispatch, (x: u32, y: u32, z: u32);
    DISPATCH_X dispatch_x = super::dispatch_x, (x: u32, y: u32, z: u32, flags: u32);
    DISPATCH_MESH dispatch_mesh = state::dispatch_mesh, (x: u32, y: u32, z: u32);
    DISPATCH_MESH_X dispatch_mesh_x = state::dispatch_mesh_x, (x: u32, flags: u64, indirect: u64, payload: u64);
    COPY_BUFFER copy_buffer_region = super::copy_buffer_region, (dst: This, dst_offset: u64, src: This, src_offset: u64, len: u64);
    COPY_RESOURCE copy_resource = super::copy_resource, (dst: This, src: This);
    COPY_RESOURCE_X copy_resource_x = super::copy_resource_x, (dst: This, src: This, flags: u32);
    COPY_MEMORY copy_memory = super::copy_memory, (dst: u64, src: u64, len: u64, flags: u32);
    RESOLVE resolve = super::resolve, (dst: This, dst_sub: u32, src: This, src_sub: u32, format: u32);
    RESOLVE_QUERIES resolve_queries = super::resolve_queries, (heap: This, kind: u32, first: u32, count: u32, buffer: This, offset: u64);
    EXECUTE_INDIRECT execute_indirect = super::execute_indirect, (signature: This, max: u32, arguments: This, offset: u64, count: This, count_offset: u64);
    WRITE32 write32 = super::write32, (address: u64, value: u32, flush: u32, flags: u32);
    WRITE64 write64 = super::write64, (address: u64, value: u64, flush: u32, flags: u32);
    WAIT_VALUE wait_value = super::wait_value, (address: u64, comparison: u32, reference: u64);
    WAIT_VALUE64 wait_value64 = super::wait_value64, (address: u64, comparison: u32, reference: u64);
    SYNC sync = super::sync, (flags: u32, control: u32, address: u64, size: u64);
}

const fn after(n: u64) -> u64 {
    Plain::END as u64 + n
}
const CLOSE: u64 = after(0);
const BARRIER: u64 = after(1);
const BARRIER_GROUPS: u64 = after(2);
const VIEWPORTS: u64 = after(3);
const SCISSORS: u64 = after(4);
const BLEND_FACTOR: u64 = after(5);
const HEAPS: u64 = after(6);
const COMPUTE_CONSTANTS: u64 = after(7);
const GRAPHICS_CONSTANTS: u64 = after(8);
const INDEX_BUFFER: u64 = after(9);
const VERTEX_BUFFERS: u64 = after(10);
const TARGETS: u64 = after(11);
const CLEAR_RTV: u64 = after(12);
const CLEAR_DSV: u64 = after(13);
const COPY_TEXTURE: u64 = after(14);
/// Tests only: the word is noted for the list ([`tests::PROBED`]).
#[cfg(test)]
const PROBE: u64 = after(15);

/// The bytes of `count` things at `items` (none if null).
fn bytes_of<'a, T>(items: *const T, count: usize) -> &'a [u8] {
    if items.is_null() || count == 0 {
        return &[];
    }
    // SAFETY: the title passes `count` items.
    unsafe { std::slice::from_raw_parts(items.cast(), count * size_of::<T>()) }
}

/// Where the things are in a stream (null for none).
fn at<T>(w: &[u64], from: usize, count: usize) -> *const T {
    if count == 0 || from >= w.len() { std::ptr::null() } else { w[from..].as_ptr().cast() }
}

/// [`at`] where an empty array is not null.
fn at_or<T>(w: &[u64], from: usize) -> *const T {
    // SAFETY: at most one past the end.
    unsafe { w.as_ptr().add(from.min(w.len())).cast() }
}

/// A view's record as it is now (zeros for no view), so that its slot may be
/// written again: the copy stands for the handle
/// (`crate::descriptor::rtv_record` reads the record at the handle).
fn record(handle: u64) -> [u64; RECORD] {
    let mut words = [0u64; RECORD];
    if handle != 0 {
        // SAFETY: a descriptor slot the title passes (they are larger).
        unsafe { std::ptr::copy_nonoverlapping(handle as *const u8, words.as_mut_ptr().cast(), size_of::<RtvRecord>()) };
    }
    words
}
const RECORD: usize = size_of::<RtvRecord>().div_ceil(8);

extern "system" fn list_close(this: This) -> HRESULT {
    if let Some(lane) = lane(this) {
        lane.put(CLOSE, &[]);
        lane.hand_over(true);
    }
    S_OK
}
/// A reset waits for the recording before, then is done at once: upload
/// memory handed out after it must not be let go by it.
extern "system" fn list_reset(this: This, allocator: This, pipeline: This) -> HRESULT {
    if let Some(lane) = lane(this) {
        let began = std::time::Instant::now();
        // A submission of it the line has not taken yet is taken first.
        lane.take_submitted();
        lane.settle();
        lane.forget();
        STATS[3].fetch_add(began.elapsed().as_micros() as u64, Relaxed);
    }
    super::reset(this, allocator, pipeline)
}
extern "system" fn list_reset_x(this: This, allocator: This, pipeline: This, _flags: u32) -> HRESULT {
    list_reset(this, allocator, pipeline)
}
/// The last release waits until the list is translated: threads of ours
/// use it until then. (Any other release may come from a thread other than
/// the one recording.)
extern "system" fn list_release(this: This) -> u32 {
    if let Some(lane) = lane(this)
        && object::last_reference(this)
    {
        lane.take_submitted();
        lane.settle();
    }
    super::list_release(this)
}
extern "system" fn barrier(this: This, count: u32, barriers: *const Barrier) -> u32 {
    if let Some(lane) = lane(this)
        && !barriers.is_null()
    {
        lane.put_with(BARRIER, &[u64::from(count)], &[bytes_of(barriers, count as usize)]);
    }
    0
}
extern "system" fn barrier_groups(this: This, count: u32, _groups: *const u8) {
    // (Only the count is looked at.)
    if let Some(lane) = lane(this) {
        lane.put(BARRIER_GROUPS, &[u64::from(count)]);
    }
}
extern "system" fn viewports(this: This, count: u32, items: *const D3D12_VIEWPORT) {
    let count = if items.is_null() { 0 } else { count };
    if let Some(lane) = lane(this) {
        lane.put_with(VIEWPORTS, &[u64::from(count)], &[bytes_of(items, count as usize)]);
    }
}
extern "system" fn scissors(this: This, count: u32, items: *const RECT) {
    let count = if items.is_null() { 0 } else { count };
    if let Some(lane) = lane(this) {
        lane.put_with(SCISSORS, &[u64::from(count)], &[bytes_of(items, count as usize)]);
    }
}
extern "system" fn blend_factor(this: This, factor: *const [f32; 4]) {
    let given = !factor.is_null();
    if let Some(lane) = lane(this) {
        lane.put_with(BLEND_FACTOR, &[u64::from(given)], &[bytes_of(factor, usize::from(given))]);
    }
}
extern "system" fn heaps(this: This, count: u32, items: *const This) {
    let count = if items.is_null() { 0 } else { count };
    if let Some(lane) = lane(this) {
        lane.put_with(HEAPS, &[u64::from(count)], &[bytes_of(items, count as usize)]);
    }
}
fn constants(this: This, op: u64, slot: u32, count: u32, values: *const u32, offset: u32) {
    let count = if values.is_null() { 0 } else { count };
    if let Some(lane) = lane(this) {
        lane.put_with(
            op,
            &[u64::from(slot) | u64::from(offset) << 32, u64::from(count)],
            &[bytes_of(values, count as usize)],
        );
    }
}
extern "system" fn compute_constants(this: This, slot: u32, count: u32, values: *const u32, offset: u32) {
    constants(this, COMPUTE_CONSTANTS, slot, count, values, offset);
}
extern "system" fn graphics_constants(this: This, slot: u32, count: u32, values: *const u32, offset: u32) {
    constants(this, GRAPHICS_CONSTANTS, slot, count, values, offset);
}
extern "system" fn index_buffer(this: This, view: *const IndexView) {
    let given = !view.is_null();
    if let Some(lane) = lane(this) {
        lane.put_with(INDEX_BUFFER, &[u64::from(given)], &[bytes_of(view, usize::from(given))]);
    }
}
extern "system" fn vertex_buffers(this: This, start: u32, count: u32, views: *const VertexView) {
    let given = !views.is_null();
    if let Some(lane) = lane(this) {
        lane.put_with(
            VERTEX_BUFFERS,
            &[u64::from(start) | u64::from(count) << 32, u64::from(given)],
            &[bytes_of(views, count as usize)],
        );
    }
}
extern "system" fn targets(this: This, count: u32, handles: *const u64, one_range: i32, depth: *const u64) {
    let Some(lane) = lane(this) else { return };
    let count = if handles.is_null() { 0 } else { (count as usize).min(8) };
    // SAFETY: the title passes a handle or null.
    let depth = unsafe { depth.as_ref() }.copied().unwrap_or(0);
    let mut records = [0u64; RECORD * 9];
    let mut present = 0u64;
    for i in 0..count {
        // SAFETY: the title passes `count` handles, or the first of a range
        // of views of 128 bytes.
        let handle = unsafe { if one_range != 0 { *handles + 128 * i as u64 } else { *handles.add(i) } };
        present |= u64::from(handle != 0) << i;
        records[i * RECORD..(i + 1) * RECORD].copy_from_slice(&record(handle));
    }
    records[count * RECORD..(count + 1) * RECORD].copy_from_slice(&record(depth));
    let records = &records[..(count + 1) * RECORD];
    lane.put_with(
        TARGETS,
        &[count as u64, present, u64::from(depth != 0)],
        &[bytes_of(records.as_ptr(), records.len())],
    );
}
extern "system" fn clear_rtv(this: This, handle: u64, color: *const [f32; 4], count: u32, rects: *const Rect) {
    if handle == 0 || color.is_null() {
        return;
    }
    let Some(lane) = lane(this) else { return };
    let count = if rects.is_null() { 0 } else { count };
    let view = record(handle);
    lane.put_with(
        CLEAR_RTV,
        &[u64::from(count)],
        &[bytes_of(view.as_ptr(), RECORD), bytes_of(color, 1), bytes_of(rects, count as usize)],
    );
}
extern "system" fn clear_dsv(this: This, handle: u64, flags: u32, depth: f32, stencil: u8, count: u32, rects: *const Rect) {
    if handle == 0 {
        return;
    }
    let Some(lane) = lane(this) else { return };
    let count = if rects.is_null() { 0 } else { count };
    let view = record(handle);
    lane.put_with(
        CLEAR_DSV,
        &[u64::from(count), u64::from(flags) | u64::from(stencil) << 32, Word::word(depth)],
        &[bytes_of(view.as_ptr(), RECORD), bytes_of(rects, count as usize)],
    );
}
extern "system" fn copy_texture_region(
    this: This,
    dst: *const CopyLocation,
    x: u32,
    y: u32,
    z: u32,
    src: *const CopyLocation,
    source_box: *const [u32; 6],
) {
    if dst.is_null() || src.is_null() {
        return;
    }
    let Some(lane) = lane(this) else { return };
    let boxed = !source_box.is_null();
    lane.put_with(
        COPY_TEXTURE,
        &[u64::from(x) | u64::from(y) << 32, u64::from(z) | u64::from(boxed) << 32],
        &[bytes_of(dst, 1), bytes_of(src, 1), bytes_of(source_box, usize::from(boxed))],
    );
}
#[allow(clippy::too_many_arguments)] // the method's own arguments
extern "system" fn copy_texture_region_x(
    this: This,
    dst: *const CopyLocation,
    x: u32,
    y: u32,
    z: u32,
    src: *const CopyLocation,
    source_box: *const [u32; 6],
    _flags: u32,
) {
    copy_texture_region(this, dst, x, y, z, src, source_box);
}

/// Makes the calls of a stream on `list`, through the methods that carry
/// them out: how many.
fn translate(list: This, stream: &[u64]) -> u64 {
    let (mut i, mut calls) = (0, 0);
    while i < stream.len() {
        let (op, len) = (stream[i] & 0xffff, (stream[i] >> 16) as usize);
        let w = &stream[i + 1..i + 1 + len];
        i += 1 + len;
        calls += 1;
        if run_plain(op, list, w) {
            continue;
        }
        let n = w.first().map_or(0, |&n| n as usize);
        match op {
            CLOSE => {
                let _ = super::close(list);
            }
            BARRIER => {
                super::barrier(list, n as u32, at_or(w, 1));
            }
            BARRIER_GROUPS => super::barrier_groups(list, n as u32, std::ptr::null()),
            VIEWPORTS => state::viewports(list, n as u32, at(w, 1, n)),
            SCISSORS => state::scissors(list, n as u32, at(w, 1, n)),
            BLEND_FACTOR => state::blend_factor(list, at(w, 1, n)),
            HEAPS => state::heaps(list, n as u32, at(w, 1, n)),
            COMPUTE_CONSTANTS => {
                state::compute_constants(list, w[0] as u32, w[1] as u32, at(w, 2, w[1] as usize), (w[0] >> 32) as u32)
            }
            GRAPHICS_CONSTANTS => {
                state::graphics_constants(list, w[0] as u32, w[1] as u32, at(w, 2, w[1] as usize), (w[0] >> 32) as u32)
            }
            INDEX_BUFFER => state::index_buffer(list, at(w, 1, n)),
            VERTEX_BUFFERS => {
                let views = if w[1] != 0 { at_or(w, 2) } else { std::ptr::null() };
                state::vertex_buffers(list, w[0] as u32, (w[0] >> 32) as u32, views);
            }
            TARGETS => {
                let mut handles = [0u64; 8];
                let place = |k: usize| w[3 + k * RECORD..].as_ptr() as u64;
                for (k, h) in handles.iter_mut().enumerate().take(n) {
                    if w[1] >> k & 1 != 0 {
                        *h = place(k);
                    }
                }
                let depth = if w[2] != 0 { place(n) } else { 0 };
                state::targets(list, n as u32, handles.as_ptr(), 0, &depth);
            }
            CLEAR_RTV => {
                super::clear_rtv(list, w[1..].as_ptr() as u64, at_or(w, 1 + RECORD), n as u32, at(w, 1 + RECORD + 2, n));
            }
            CLEAR_DSV => {
                super::clear_dsv(
                    list,
                    w[3..].as_ptr() as u64,
                    w[1] as u32,
                    Word::unword(w[2]),
                    (w[1] >> 32) as u8,
                    n as u32,
                    at(w, 3 + RECORD, n),
                );
            }
            COPY_TEXTURE => {
                let step = size_of::<CopyLocation>().div_ceil(8);
                let boxed = (w[1] >> 32) as usize;
                super::copy_texture_region(
                    list,
                    at_or(w, 2),
                    w[0] as u32,
                    (w[0] >> 32) as u32,
                    w[1] as u32,
                    at_or(w, 2 + step),
                    at(w, 2 + 2 * step, boxed),
                );
            }
            #[cfg(test)]
            PROBE => tests::probed(list, w[0]),
            _ => {}
        }
    }
    calls
}

/// The table of a list whose calls are written down: that of the others with
/// the methods that record replaced (slots as in [`super::METHODS`]).
pub(super) const fn table(newer: bool) -> [*const (); 160] {
    let mut f = super::list_table(newer);
    let mut i = 0;
    while i < MINE.len() {
        let (slot, method) = MINE[i];
        f[if newer { newer_slot(slot) } else { slot }] = method;
        i += 1;
    }
    if newer {
        // (0x4a0, upload memory, is handed out at the call, as before.)
        f[146] = barrier_groups as *const ();
    }
    f
}

const MINE: [(usize, *const ()); 51] = [
    (2, list_release as *const ()),
    (9, list_close as *const ()),
    (10, list_reset as *const ()),
    (12, draw as *const ()),
    (13, draw_indexed as *const ()),
    (14, dispatch as *const ()),
    (15, copy_buffer_region as *const ()),
    (16, copy_texture_region as *const ()),
    (17, copy_resource as *const ()),
    (19, resolve as *const ()),
    (20, topology as *const ()),
    (21, viewports as *const ()),
    (22, scissors as *const ()),
    (23, blend_factor as *const ()),
    (24, stencil_ref as *const ()),
    (25, set_pipeline as *const ()),
    (26, barrier as *const ()),
    (30, resolve_queries as *const ()),
    (32, heaps as *const ()),
    (35, compute_table as *const ()),
    (36, graphics_table as *const ()),
    (37, compute_constant as *const ()),
    (38, graphics_constant as *const ()),
    (39, compute_constants as *const ()),
    (40, graphics_constants as *const ()),
    (41, compute_view as *const ()),
    (42, graphics_view as *const ()),
    (43, compute_view as *const ()),
    (44, graphics_view as *const ()),
    (45, compute_view as *const ()),
    (46, graphics_view as *const ()),
    (47, index_buffer as *const ()),
    (48, vertex_buffers as *const ()),
    (50, targets as *const ()),
    (51, clear_dsv as *const ()),
    (52, clear_rtv as *const ()),
    (59, execute_indirect as *const ()),
    (60, copy_memory as *const ()),
    (68, depth_bounds as *const ()),
    (69, write32 as *const ()),
    (70, write64 as *const ()),
    (71, wait_value as *const ()),
    (72, wait_value64 as *const ()),
    (78, dispatch_x as *const ()),
    (83, copy_texture_region_x as *const ()),
    (84, copy_resource_x as *const ()),
    (98, dispatch_mesh_x as *const ()),
    (127, dispatch_mesh as *const ()),
    (129, sync as *const ()),
    (130, sync as *const ()),
    (137, list_reset_x as *const ()),
];

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// What [`PROBE`] calls noted, by list, in the order they were carried
    /// out.
    static PROBED: Mutex<Vec<(usize, u64)>> = Mutex::new(Vec::new());

    pub(super) fn probed(list: This, word: u64) {
        held(&PROBED).push((list as usize, word));
    }

    /// Every method of the tables that records is written down too: what is
    /// left as it was records nothing.
    #[test]
    fn every_recording_method_is_written_down() {
        // Query, parent device, type, query marks, root signatures, depth
        // order, driver hint, shading rate.
        const NOTHING: [usize; 10] = [0, 7, 8, 28, 29, 33, 34, 73, 99, 124];
        let mine: Vec<usize> = MINE.iter().map(|m| m.0).collect();
        for (slot, _) in METHODS.iter().chain(MORE_METHODS.iter()) {
            assert!(mine.contains(slot) != NOTHING.contains(slot), "slot {slot}");
        }
        for &slot in &mine {
            assert!(
                METHODS.iter().chain(MORE_METHODS.iter()).any(|m| m.0 == slot),
                "slot {slot} is written down and not there"
            );
        }
        // Of the newer methods only the enhanced barrier records.
        let newer = table(true);
        assert_eq!(newer[146], barrier_groups as *const ());
        assert_eq!(newer[148], super::super::allocate_upload as *const ());
        assert_eq!(newer[newer_slot(59)], execute_indirect as *const ());
    }

    /// Arguments come out of a stream as they went in.
    #[test]
    fn a_stream_gives_back_what_was_written() {
        let lane = Arc::new(Lane {
            list: 0,
            words: UnsafeCell::new(Vec::new()),
            inner: Mutex::default(),
            moved: Condvar::new(),
            takers: Mutex::new(Vec::new()),
        });
        lane.put(Plain::DRAW_INDEXED as u64, &[3, 1, 0, Word::word(-7i32), 5]);
        let viewport = [1.0f32, 2.0, 3.0, 4.0, 0.0, 1.0];
        lane.put_with(VIEWPORTS, &[1], &[bytes_of(viewport.as_ptr(), 6)]);
        lane.put_with(COMPUTE_CONSTANTS, &[4 | 2 << 32, 3], &[bytes_of([7u32, 8, 9].as_ptr(), 3)]);
        let s = std::mem::take(lane.words());
        assert_eq!((s[0] & 0xffff, s[0] >> 16), (Plain::DRAW_INDEXED as u64, 5));
        assert_eq!(<i32 as Word>::unword(s[4]), -7);
        let w = &s[6..];
        assert_eq!((w[0] & 0xffff, w[0] >> 16, w[1]), (VIEWPORTS, 4, 1));
        // SAFETY: what was written just now.
        assert_eq!(unsafe { *at::<[f32; 6]>(&w[1..], 1, 1) }, viewport);
        let w = &w[5..];
        assert_eq!((w[0] & 0xffff, w[0] >> 16), (COMPUTE_CONSTANTS, 4));
        // SAFETY: as above.
        assert_eq!(unsafe { *at::<[u32; 3]>(&w[1..], 2, 3) }, [7, 8, 9]);
        assert!(at::<u32>(&w[1..], 2, 0).is_null());
    }

    /// A view's record is the one at the call, also if its slot is written
    /// again right after.
    #[test]
    fn a_target_is_the_one_at_the_call() {
        let mut slot = [0x5652_5476u64, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
        let kept = record(slot.as_ptr() as u64);
        slot[1] = 99;
        assert_eq!((kept[1], record(slot.as_ptr() as u64)[1]), (2, 99));
        assert_eq!(record(0), [0; RECORD]);
    }

    /// What a submission in the line of submissions takes: before a reset
    /// every one of the list's not taken yet, oldest first; a later one
    /// takes the older ones first; one the line is done with is not taken;
    /// the words handed over at the submission are translated by whoever
    /// takes it.
    #[test]
    fn a_reset_takes_what_the_line_has_not_taken() {
        struct Noted {
            name: &'static str,
            lane: Arc<Lane>,
            log: Arc<Mutex<Vec<&'static str>>>,
            done: Mutex<bool>,
        }
        impl Taken for Noted {
            fn take(&self) {
                self.lane.take_older(std::ptr::from_ref(self).cast());
                let mut done = held(&self.done);
                if !*done {
                    *done = true;
                    self.lane.finish();
                    held(&self.log).push(self.name);
                }
            }
        }
        let name = Box::new(0u64);
        let lane = Lane::new(std::ptr::from_ref(&*name).cast());
        let log: Arc<Mutex<Vec<&'static str>>> = Default::default();
        let noted = |name| -> Arc<dyn Taken> {
            Arc::new(Noted { name, lane: lane.clone(), log: log.clone(), done: Mutex::new(false) })
        };
        let (first, second, third) = (noted("first"), noted("second"), noted("third"));
        for i in 0..10 {
            lane.put(PROBE, &[i]);
        }
        lane.hand_over(true);
        lane.taken_by(&first);
        lane.taken_by(&second);
        // The line is done with this one before it is taken.
        lane.taken_by(&noted("gone"));
        lane.taken_by(&third);
        // The line's thread takes the second: the first goes before it.
        second.take();
        assert_eq!(*held(&log), ["first", "second"]);
        let probed: Vec<u64> = held(&PROBED).iter().filter(|p| p.0 == lane.list).map(|p| p.1).collect();
        assert_eq!(probed, (0..10).collect::<Vec<_>>(), "translated by the time it was taken");
        // The reset takes what is left, once.
        lane.take_submitted();
        lane.take_submitted();
        assert_eq!(*held(&log), ["first", "second", "third"]);
        assert!(held(&lane.takers).is_empty());
    }

    /// Calls written down on several lists at once are carried out, each
    /// list's in the order written, by threads of ours and by the thread
    /// that settles them; nothing is left once a list is settled.
    #[test]
    fn written_down_calls_are_carried_out_in_order() {
        const LISTS: usize = 4;
        const CALLS: u64 = 5000;
        // Stand-ins for lists: the probe only notes their addresses.
        let names: Vec<Box<u64>> = (0..LISTS).map(|_| Box::new(0)).collect();
        let lanes: Vec<Arc<Lane>> = names.iter().map(|n| Lane::new(std::ptr::from_ref(&**n).cast())).collect();
        std::thread::scope(|s| {
            for lane in &lanes {
                s.spawn(move || {
                    for i in 0..CALLS {
                        // Some with bytes after them.
                        if i % 7 == 0 {
                            lane.put_with(PROBE, &[i], &[bytes_of([1u32, 2, 3].as_ptr(), 3)]);
                        } else {
                            lane.put(PROBE, &[i]);
                        }
                    }
                    lane.settle();
                });
            }
        });
        let probed = held(&PROBED);
        for lane in &lanes {
            let words: Vec<u64> = probed.iter().filter(|p| p.0 == lane.list).map(|p| p.1).collect();
            assert_eq!(words, (0..CALLS).collect::<Vec<_>>());
            let inner = held(&lane.inner);
            assert!(inner.chunks.is_empty() && !inner.running && lane.words().is_empty());
            assert!(inner.kept.len() > 1, "handed over in pieces");
        }
    }
}
