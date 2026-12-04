//! The thread pool native batches run plain data on (bot thinking, clip stepping).

use std::sync::Arc;

/// `f` over every item, on a pool of `threads` threads (kept between calls) when that is two or
/// more; on this thread otherwise, and always on the web, whose build is single-threaded.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn each<T: Send>(items: &mut [T], threads: usize, f: fn(&mut T)) {
    use rayon::prelude::*;
    use std::sync::Mutex;
    static POOL: Mutex<Option<(usize, Arc<rayon::ThreadPool>)>> = Mutex::new(None);
    if threads < 2 || items.len() < 2 {
        items.iter_mut().for_each(f);
        return;
    }
    let pool = {
        let mut kept = POOL.lock().unwrap_or_else(|e| e.into_inner());
        match &*kept {
            Some((count, pool)) if *count == threads => Some(pool.clone()),
            _ => rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .thread_name(|i| format!("gs-sim-pool-{i}"))
                .build()
                .ok()
                .map(|pool| {
                    let pool = Arc::new(pool);
                    *kept = Some((threads, pool.clone()));
                    pool
                }),
        }
    };
    match pool {
        Some(pool) => pool.install(|| items.par_iter_mut().for_each(f)),
        None => items.iter_mut().for_each(f),
    }
}

#[cfg(target_family = "wasm")]
pub(crate) fn each<T: Send>(items: &mut [T], _threads: usize, f: fn(&mut T)) {
    items.iter_mut().for_each(f);
}
