//! The thread pool native batches run plain data on (bot thinking, clip stepping), and `GSSimPool`, its settings.
//!
//! The pool is gs-sim-pool's park/wake pool (it replaced rayon, whose idle spin cost FC's dedicated server about
//! 0.5 ms of CPU a tick in `sched_yield`). A batch asks for `threads`; the pool runs it on at most the machine's
//! hardware threads and at most [`GSSimPool::set_max_threads`] (0 = the cores), the calling thread being one of them.

use godot::prelude::*;
#[cfg(not(target_family = "wasm"))]
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

#[cfg(not(target_family = "wasm"))]
static CAP: AtomicUsize = AtomicUsize::new(0);
#[cfg(not(target_family = "wasm"))]
static SPIN_US: AtomicU64 = AtomicU64::new(0);

#[cfg(not(target_family = "wasm"))]
mod native {
    use std::sync::Mutex;
    use std::sync::OnceLock;

    pub(super) static POOL: Mutex<Option<gs_sim_pool::Pool>> = Mutex::new(None);

    pub(super) fn cores() -> usize {
        static CORES: OnceLock<usize> = OnceLock::new();
        *CORES.get_or_init(|| std::thread::available_parallelism().map_or(1, |n| n.get()))
    }
}

/// `f` over every item, on up to `threads` threads (the caller one of them; the helpers kept between calls) when
/// that is two or more; on this thread otherwise, while another batch holds the pool, and always on the web, whose
/// build is single-threaded. The same answers whatever ran where.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn each<T: Send>(items: &mut [T], threads: usize, f: fn(&mut T)) {
    use std::sync::TryLockError;
    if threads < 2 || items.len() < 2 {
        items.iter_mut().for_each(f);
        return;
    }
    let workers = gs_sim_pool::sized(threads, native::cores(), CAP.load(Ordering::Relaxed)) - 1;
    if workers == 0 {
        items.iter_mut().for_each(f);
        return;
    }
    let mut kept = match native::POOL.try_lock() {
        Ok(g) => g,
        Err(TryLockError::Poisoned(e)) => e.into_inner(),
        // A batch from inside a batch, or another thread's: run it here rather than wait.
        Err(TryLockError::WouldBlock) => {
            items.iter_mut().for_each(f);
            return;
        }
    };
    let spin = SPIN_US.load(Ordering::Relaxed);
    if kept.as_ref().is_none_or(|p| p.workers() != workers) {
        *kept = None;
        *kept = Some(gs_sim_pool::Pool::new(workers, "gs-sim-pool", spin));
    }
    match kept.as_ref() {
        Some(pool) if pool.workers() > 0 => {
            pool.set_spin_us(spin);
            pool.each(items, f);
        }
        _ => items.iter_mut().for_each(f),
    }
}

#[cfg(target_family = "wasm")]
pub(crate) fn each<T: Send>(items: &mut [T], _threads: usize, f: fn(&mut T)) {
    items.iter_mut().for_each(f);
}

/// The native batch pool's settings, all static (`ClassDB.class_call_static(&"GSSimPool", ...)`): a game binds them to
/// cvars. The thread count itself is each batch's own argument (FC `bot_threads`); these only bound and tune it.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPool {}

#[godot_api]
impl GSSimPool {
    /// Caps every batch at [param threads] threads, the calling one included (0 = the machine's hardware threads,
    /// the default; 1 = every batch on its caller). Takes effect on the next batch.
    #[func]
    fn set_max_threads(threads: i64) {
        crate::calls::hit("GSSimPool.set_max_threads");
        #[cfg(not(target_family = "wasm"))]
        CAP.store(threads.max(0) as usize, Ordering::Relaxed);
        #[cfg(target_family = "wasm")]
        let _ = threads;
    }

    /// The cap [method set_max_threads] set (0 = the cores).
    #[func]
    fn max_threads() -> i64 {
        crate::calls::hit("GSSimPool.max_threads");
        #[cfg(not(target_family = "wasm"))]
        return CAP.load(Ordering::Relaxed) as i64;
        #[cfg(target_family = "wasm")]
        return 1;
    }

    /// Microseconds an idle helper spins (a CPU pause loop, no syscall) before it sleeps, so a batch soon after the
    /// last one finds it awake; 0 (the default) sleeps at once.
    #[func]
    fn set_spin_usec(usec: i64) {
        crate::calls::hit("GSSimPool.set_spin_usec");
        #[cfg(not(target_family = "wasm"))]
        SPIN_US.store(usec.clamp(0, 1_000_000) as u64, Ordering::Relaxed);
        #[cfg(target_family = "wasm")]
        let _ = usec;
    }

    /// The machine's hardware threads as the pool sees them (1 on the web).
    #[func]
    fn cores() -> i64 {
        crate::calls::hit("GSSimPool.cores");
        #[cfg(not(target_family = "wasm"))]
        return native::cores() as i64;
        #[cfg(target_family = "wasm")]
        return 1;
    }

    /// The live pool: {workers, runs, wakes, parks, joined} (helpers, batches run with helpers, helper wake-ups sent,
    /// helper sleeps, helper joins); all 0 before the first threaded batch, or while a batch holds the pool.
    #[func]
    fn stats() -> VarDictionary {
        crate::calls::hit("GSSimPool.stats");
        let mut d = VarDictionary::new();
        #[cfg(not(target_family = "wasm"))]
        let (workers, st) = match native::POOL.try_lock() {
            Ok(g) => g
                .as_ref()
                .map_or((0, Default::default()), |p| (p.workers(), p.stats())),
            Err(_) => (0, Default::default()),
        };
        #[cfg(target_family = "wasm")]
        let (workers, st) = (0usize, gs_sim_pool::Stats::default());
        d.set("workers", workers as i64);
        d.set("runs", st.runs as i64);
        d.set("wakes", st.wakes as i64);
        d.set("parks", st.parks as i64);
        d.set("joined", st.joined as i64);
        d
    }
}
