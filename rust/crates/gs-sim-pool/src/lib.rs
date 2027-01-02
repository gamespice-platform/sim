//! A small fork-join pool for gs-sim's native batches (bot perceive, clip stepping).
//!
//! It replaces rayon there because rayon's idle workers spin with `sched_yield` before they sleep: at 66 ticks a
//! second, with a batch every tick, they never got to sleep, about 0.5 ms of CPU a tick across three threads on an
//! FC dedicated server with 32 bots. Here an idle worker parks on a condvar at once (or after an optional bounded
//! spin of `std::hint::spin_loop`, never a syscall), the caller wakes only as many workers as the batch has items
//! beyond its own, and the caller works its share instead of blocking.
//!
//! Every item is handed out exactly once and `f` sees only its own item, so the result is the same whatever thread
//! ran which item and whatever the thread count: the batches stay deterministic.

mod batch;
pub use batch::{Batch, Timing};

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The job workers run: a borrowed closure, lifetime-erased. [`Pool::run`] does not return before every worker
/// that took it has finished, so the borrow outlives every use.
#[derive(Clone, Copy)]
struct Job(*const (dyn Fn() + Sync + 'static));

// SAFETY: the pointee is `Sync`, and `Pool::run` keeps it alive while any worker holds the pointer.
unsafe impl Send for Job {}

struct State {
    /// Bumped once per published job.
    epoch: u64,
    /// The open job; `None` once the caller finished its share (late wakers then go back to sleep).
    job: Option<Job>,
    /// Workers inside the current job.
    active: usize,
    /// A worker's call of the job panicked.
    panicked: Option<Box<dyn std::any::Any + Send>>,
    quit: bool,
}

struct Shared {
    state: Mutex<State>,
    /// Workers park here between jobs.
    work: Condvar,
    /// The caller waits here for the last active worker.
    done: Condvar,
    /// `State::epoch` mirrored for the lock-free spin.
    epoch: AtomicU64,
    /// Microseconds an idle worker spins (`spin_loop`, no syscall) before it parks; 0 parks at once.
    spin_us: AtomicU64,
    stats: Counters,
}

#[derive(Default)]
struct Counters {
    runs: AtomicU64,
    wakes: AtomicU64,
    parks: AtomicU64,
    joined: AtomicU64,
}

/// What a pool has done since it was built (see [`Pool::stats`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Jobs run with helpers.
    pub runs: u64,
    /// Condvar notifications sent to workers.
    pub wakes: u64,
    /// Times a worker went to sleep on the condvar.
    pub parks: u64,
    /// Times a worker joined a job (woke in time to help).
    pub joined: u64,
}

fn lock(m: &Mutex<State>) -> MutexGuard<'_, State> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A fixed set of `workers` helper threads; the calling thread is one more.
pub struct Pool {
    shared: Arc<Shared>,
    handles: Vec<JoinHandle<()>>,
}

impl Pool {
    /// A pool with `workers` helper threads named `{name}-{i}`, idle workers spinning `spin_us` before they park.
    pub fn new(workers: usize, name: &str, spin_us: u64) -> Pool {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                epoch: 0,
                job: None,
                active: 0,
                panicked: None,
                quit: false,
            }),
            work: Condvar::new(),
            done: Condvar::new(),
            epoch: AtomicU64::new(0),
            spin_us: AtomicU64::new(spin_us),
            stats: Counters::default(),
        });
        let mut handles = Vec::with_capacity(workers);
        for i in 0..workers {
            let s = shared.clone();
            let spawned = std::thread::Builder::new()
                .name(format!("{name}-{i}"))
                .spawn(move || worker(&s));
            match spawned {
                Ok(h) => handles.push(h),
                Err(_) => break,
            }
        }
        Pool { shared, handles }
    }

    /// Helper threads (the caller not counted).
    pub fn workers(&self) -> usize {
        self.handles.len()
    }

    pub fn set_spin_us(&self, us: u64) {
        self.shared.spin_us.store(us, Ordering::Relaxed);
    }

    pub fn stats(&self) -> Stats {
        let c = &self.shared.stats;
        Stats {
            runs: c.runs.load(Ordering::Relaxed),
            wakes: c.wakes.load(Ordering::Relaxed),
            parks: c.parks.load(Ordering::Relaxed),
            joined: c.joined.load(Ordering::Relaxed),
        }
    }

    /// `f` over every item, each item exactly once, on the caller and up to `items.len() - 1` woken workers.
    /// A panic in `f` (on any thread) is re-raised here after every worker has left the job.
    pub fn each<T: Send>(&self, items: &mut [T], f: fn(&mut T)) {
        self.each_with(items, f);
    }

    /// [`Pool::each`] for a closure; [`Batch::run`] uses it to hand every row its shared context.
    fn each_with<T: Send, F: Fn(&mut T) + Sync>(&self, items: &mut [T], f: F) {
        let n = items.len();
        let helpers = self.handles.len().min(n.saturating_sub(1));
        if helpers == 0 {
            items.iter_mut().for_each(f);
            return;
        }
        let base = SendPtr(items.as_mut_ptr());
        let next = AtomicUsize::new(0);
        // Small chunks balance uneven items (bots differ a lot); the claim is one relaxed add.
        let chunk = n.div_ceil((helpers + 1) * 4).max(1);
        let body = || {
            loop {
                let start = next.fetch_add(chunk, Ordering::Relaxed);
                if start >= n {
                    break;
                }
                for i in start..(start + chunk).min(n) {
                    // SAFETY: `fetch_add` hands each index out once, so no two calls alias; `items` outlives the job.
                    f(unsafe { &mut *base.get().add(i) });
                }
            }
        };
        self.run(&body, helpers);
    }

    fn run(&self, body: &(dyn Fn() + Sync), helpers: usize) {
        let s = &*self.shared;
        // SAFETY: lifetime erasure only; the job is withdrawn and every worker that took it has left before return.
        let job = Job(unsafe {
            std::mem::transmute::<*const (dyn Fn() + Sync + '_), *const (dyn Fn() + Sync + 'static)>(
                body,
            )
        });
        {
            let mut st = lock(&s.state);
            st.epoch += 1;
            st.job = Some(job);
            s.epoch.store(st.epoch, Ordering::Release);
        }
        for _ in 0..helpers {
            s.work.notify_one();
        }
        s.stats.runs.fetch_add(1, Ordering::Relaxed);
        s.stats.wakes.fetch_add(helpers as u64, Ordering::Relaxed);
        let mine = catch_unwind(AssertUnwindSafe(body));
        let theirs = {
            let mut st = lock(&s.state);
            st.job = None;
            while st.active > 0 {
                st = s.done.wait(st).unwrap_or_else(|e| e.into_inner());
            }
            st.panicked.take()
        };
        if let Err(p) = mine {
            resume_unwind(p);
        }
        if let Some(p) = theirs {
            resume_unwind(p);
        }
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        lock(&self.shared.state).quit = true;
        self.shared.work.notify_all();
        for h in self.handles.drain(..) {
            let _ = h.join();
        }
    }
}

struct SendPtr<T>(*mut T);
// Manual impls: the derive would demand `T: Copy`.
impl<T> Clone for SendPtr<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for SendPtr<T> {}
impl<T> SendPtr<T> {
    fn get(self) -> *mut T {
        self.0
    }
}
// SAFETY: only used to hand disjoint items of a `T: Send` slice to other threads.
unsafe impl<T: Send> Send for SendPtr<T> {}
unsafe impl<T: Send> Sync for SendPtr<T> {}

fn worker(s: &Shared) {
    let mut seen = 0u64;
    loop {
        let spin = s.spin_us.load(Ordering::Relaxed);
        if spin > 0 && s.epoch.load(Ordering::Acquire) == seen {
            let until = Instant::now() + Duration::from_micros(spin);
            while s.epoch.load(Ordering::Acquire) == seen && Instant::now() < until {
                std::hint::spin_loop();
            }
        }
        let job = {
            let mut st = lock(&s.state);
            loop {
                if st.quit {
                    return;
                }
                if st.epoch != seen {
                    seen = st.epoch;
                    if let Some(job) = st.job {
                        st.active += 1;
                        break job;
                    }
                    // Woke after the caller finished: nothing left, sleep again.
                }
                s.stats.parks.fetch_add(1, Ordering::Relaxed);
                st = s.work.wait(st).unwrap_or_else(|e| e.into_inner());
            }
        };
        s.stats.joined.fetch_add(1, Ordering::Relaxed);
        // SAFETY: `Pool::run` keeps the closure alive until `active` is back to 0.
        let r = catch_unwind(AssertUnwindSafe(|| unsafe { (*job.0)() }));
        let mut st = lock(&s.state);
        if let Err(p) = r {
            st.panicked.get_or_insert(p);
        }
        st.active -= 1;
        if st.active == 0 {
            s.done.notify_one();
        }
    }
}

/// Threads to use for a request of `asked` on a machine with `cores` hardware threads under a cap of `cap`
/// (0 = no cap but the cores): never more than the cores, never less than 1.
pub fn sized(asked: usize, cores: usize, cap: usize) -> usize {
    let mut t = asked.min(cores.max(1));
    if cap > 0 {
        t = t.min(cap);
    }
    t.max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x: &mut (u64, u64)) {
        // Uneven work so items finish out of order.
        let mut acc = x.0;
        for _ in 0..(x.0 % 7) * 200 {
            acc = acc
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
        }
        std::hint::black_box(acc);
        x.1 = x.0 * x.0;
    }

    #[test]
    fn every_item_once_same_answer_any_thread_count() {
        let want: Vec<(u64, u64)> = (0..257u64).map(|i| (i, i * i)).collect();
        for workers in [0, 1, 2, 3, 7, 15] {
            let pool = Pool::new(workers, "t", 0);
            for _round in 0..50 {
                let mut items: Vec<(u64, u64)> = (0..257u64).map(|i| (i, u64::MAX)).collect();
                pool.each(&mut items, square);
                assert_eq!(items, want, "workers {workers}");
            }
        }
    }

    #[test]
    fn small_batches_and_spin() {
        let pool = Pool::new(3, "t", 50);
        for n in 0..10u64 {
            let mut items: Vec<(u64, u64)> = (0..n).map(|i| (i, 0)).collect();
            pool.each(&mut items, square);
            assert!(items.iter().all(|x| x.1 == x.0 * x.0));
        }
        let st = pool.stats();
        assert!(st.wakes <= st.runs * 3);
    }

    #[test]
    fn idle_workers_park() {
        let pool = Pool::new(3, "t", 0);
        let mut items: Vec<(u64, u64)> = (0..64u64).map(|i| (i, 0)).collect();
        pool.each(&mut items, square);
        // A worker that started late parks after `each` has returned: wait for a quiet stretch before measuring
        // (bounded; a pool that keeps waking never gets one and fails below).
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut before = pool.stats();
        while Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
            let now = pool.stats();
            let quiet = now.parks == before.parks;
            before = now;
            if quiet {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
        // Parked workers do not wake on their own (a spurious wakeup is allowed but rare).
        assert!(pool.stats().parks - before.parks <= 3);
    }

    fn boom(x: &mut (u64, u64)) {
        if x.0 == 40 {
            panic!("item 40");
        }
        x.1 = 1;
    }

    #[test]
    fn panic_reaches_caller_and_pool_survives() {
        let pool = Pool::new(3, "t", 0);
        let mut items: Vec<(u64, u64)> = (0..64u64).map(|i| (i, 0)).collect();
        let r = catch_unwind(AssertUnwindSafe(|| pool.each(&mut items, boom)));
        assert!(r.is_err());
        let mut items: Vec<(u64, u64)> = (0..64u64).map(|i| (i, 0)).collect();
        pool.each(&mut items, square);
        assert!(items.iter().all(|x| x.1 == x.0 * x.0));
    }

    #[test]
    fn sizing() {
        assert_eq!(sized(3, 12, 0), 3);
        assert_eq!(sized(16, 4, 0), 4);
        assert_eq!(sized(8, 12, 2), 2);
        assert_eq!(sized(0, 12, 0), 1);
        assert_eq!(sized(5, 0, 0), 1);
    }
}
