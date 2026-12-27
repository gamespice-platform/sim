//! [`Batch`]: the one shape for a loop that may run on the pool. The caller gathers plain owned rows, a pure `job`
//! answers each from its row and a shared read-only context, and the results come back in row order. Pooled and
//! inline runs call the same `job`, so they give the same bytes.

use crate::Pool;
use std::time::Instant;

/// What one [`Batch::run`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timing {
    /// Rows run.
    pub items: usize,
    /// Helper threads offered to the batch (0 = it ran inline).
    pub helpers: usize,
    /// Wall time on the caller, waiting for helpers included.
    pub nanos: u64,
}

/// Rows with their results. Keep one per loop and [`Batch::clear`] it each tick: the storage is reused.
pub struct Batch<I, O> {
    slots: Vec<(I, O)>,
}

impl<I, O> Default for Batch<I, O> {
    fn default() -> Self {
        Batch { slots: Vec::new() }
    }
}

impl<I: Send, O: Send + Default> Batch<I, O> {
    pub fn clear(&mut self) {
        self.slots.clear();
    }

    /// Adds a row; its result starts as `O::default()`.
    pub fn push(&mut self, row: I) {
        self.slots.push((row, O::default()));
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// `job` once for every row, on `pool`'s threads and the caller, or inline without one.
    /// `job` must depend on nothing but `ctx` and its row (no shared state, thread id or clock).
    pub fn run<C: Sync>(
        &mut self,
        pool: Option<&Pool>,
        ctx: &C,
        job: fn(&C, &I, &mut O),
    ) -> Timing {
        let start = Instant::now();
        let items = self.slots.len();
        let helpers = pool.map_or(0, |p| p.workers().min(items.saturating_sub(1)));
        let one = |slot: &mut (I, O)| job(ctx, &slot.0, &mut slot.1);
        match pool {
            Some(p) => p.each_with(&mut self.slots, one),
            None => self.slots.iter_mut().for_each(one),
        }
        Timing {
            items,
            helpers,
            nanos: u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX),
        }
    }

    /// The results, in the order the rows were pushed.
    pub fn results(&self) -> impl ExactSizeIterator<Item = &O> {
        self.slots.iter().map(|s| &s.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Float work whose last bits would show any change of order or operands.
    fn job(gain: &f64, row: &u32, out: &mut f64) {
        for k in 0..(row % 5) * 100 + 1 {
            *out += (f64::from(*row) + f64::from(k)).sqrt() * gain;
        }
    }

    fn bits(batch: &Batch<u32, f64>) -> Vec<u64> {
        batch.results().map(|x| x.to_bits()).collect()
    }

    #[test]
    fn pooled_is_inline_to_the_bit_and_the_batch_is_reused() {
        let mut batch = Batch::<u32, f64>::default();
        for n in [0u32, 1, 2, 63, 257] {
            batch.clear();
            (0..n).for_each(|i| batch.push(i));
            let t = batch.run(None, &0.1, job);
            assert_eq!((t.items, t.helpers), (n as usize, 0));
            let want = bits(&batch);
            for workers in [1, 3, 7] {
                let pool = Pool::new(workers, "t", 0);
                batch.clear();
                (0..n).for_each(|i| batch.push(i));
                let t = batch.run(Some(&pool), &0.1, job);
                assert_eq!(t.helpers, workers.min((n as usize).saturating_sub(1)));
                assert_eq!(bits(&batch), want, "rows {n}, workers {workers}");
            }
        }
    }
}
