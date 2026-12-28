//! Lag compensation's recorded transforms, as gs-net's `GSNetHistory` keeps them: per entity a
//! short run of samples in tick order, read back at a fractional tick.
//!
//! `E` is the extra state a game records beside the transform; it is carried, never read.

pub mod hold;
pub mod stall;

use std::collections::{HashMap, VecDeque};

use gs_sim_math::{Quat, Vec3, lerp_f32, quat_slerp};

/// One recorded moment for one entity.
#[derive(Clone, Debug, PartialEq)]
pub struct Sample<E> {
    pub tick: i64,
    pub position: Vec3,
    pub rotation: Quat,
    pub extra: Option<E>,
}

/// One entity's samples, oldest first.
struct Track<E> {
    samples: VecDeque<Sample<E>>,
    capacity: usize,
}

impl<E: Clone> Track<E> {
    /// A tick at or before the newest one replaces it, so the run stays sorted.
    fn record(&mut self, sample: Sample<E>) {
        if let Some(last) = self.samples.back_mut()
            && last.tick >= sample.tick
        {
            *last = sample;
            return;
        }
        self.samples.push_back(sample);
        while self.samples.len() > self.capacity {
            self.samples.pop_front();
        }
    }

    /// The state at `tick`: clamped to the recorded span, interpolated between two samples inside it.
    fn sample_at(&self, tick: f64) -> Option<Sample<E>> {
        let (first, last) = (self.samples.front()?, self.samples.back()?);
        if tick <= first.tick as f64 {
            return Some(first.clone());
        }
        if tick >= last.tick as f64 {
            return Some(last.clone());
        }
        // The first pair around `tick`: its newer sample is the first one at or past it.
        let at = self.samples.partition_point(|s| (s.tick as f64) < tick);
        let (older, newer) = match (at.checked_sub(1), self.samples.get(at)) {
            (Some(i), Some(newer)) => (&self.samples[i], newer),
            // A tick that is not a number is before nothing and after nothing.
            _ => return Some(last.clone()),
        };
        let span = (newer.tick - older.tick) as f64;
        let alpha = (tick - older.tick as f64) / span;
        let w = alpha as f32;
        let (a, b) = (older.position, newer.position);
        Some(Sample {
            tick: tick as i64,
            position: Vec3::new(
                lerp_f32(a.x, b.x, w),
                lerp_f32(a.y, b.y, w),
                lerp_f32(a.z, b.z, w),
            ),
            rotation: quat_slerp(older.rotation, newer.rotation, w),
            // Extra state is not interpolated: half a crouch flag is neither stance.
            extra: if alpha < 0.5 {
                &older.extra
            } else {
                &newer.extra
            }
            .clone(),
        })
    }
}

/// Every entity's samples.
pub struct History<E> {
    tracks: HashMap<i64, Track<E>>,
}

impl<E> Default for History<E> {
    fn default() -> Self {
        Self {
            tracks: HashMap::new(),
        }
    }
}

impl<E: Clone> History<E> {
    /// Records `sample` for entity `id`; a track started here keeps `capacity` samples (at least 2).
    pub fn record(&mut self, id: i64, sample: Sample<E>, capacity: usize) {
        self.tracks
            .entry(id)
            .or_insert_with(|| Track {
                samples: VecDeque::new(),
                capacity: capacity.max(2),
            })
            .record(sample);
    }

    /// Entity `id` at fractional `tick`; `None` when it was never recorded.
    pub fn sample_at(&self, id: i64, tick: f64) -> Option<Sample<E>> {
        self.tracks.get(&id)?.sample_at(tick)
    }

    /// Drops entity `id`.
    pub fn forget(&mut self, id: i64) {
        self.tracks.remove(&id);
    }

    /// Drops everything.
    pub fn clear(&mut self) {
        self.tracks.clear();
    }

    /// How many entities are recorded.
    pub fn tracks(&self) -> usize {
        self.tracks.len()
    }

    /// How many samples are held over every entity.
    pub fn samples(&self) -> usize {
        self.tracks.values().map(|t| t.samples.len()).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STILL: Quat = [0.0, 0.0, 0.0, 1.0];

    fn at(tick: i64, x: f32) -> Sample<u8> {
        Sample {
            tick,
            position: Vec3::new(x, 0.0, 0.0),
            rotation: STILL,
            extra: Some(tick as u8),
        }
    }

    fn walked(ticks: impl Iterator<Item = i64>, capacity: usize) -> History<u8> {
        let mut h = History::default();
        for t in ticks {
            h.record(7, at(t, t as f32), capacity);
        }
        h
    }

    #[test]
    fn clamps_to_the_recorded_span() {
        let h = walked(0..10, 4);
        assert_eq!(h.samples(), 4);
        assert_eq!(h.sample_at(7, 0.0), Some(at(6, 6.0)));
        assert_eq!(h.sample_at(7, 50.0), Some(at(9, 9.0)));
        assert_eq!(h.sample_at(8, 1.0), None);
    }

    #[test]
    fn interpolates_over_a_gap_and_picks_the_nearer_extra() {
        let h = walked([10, 14].into_iter(), 8);
        let early = h.sample_at(7, 11.0).unwrap();
        assert_eq!(
            (early.position.x, early.tick, early.extra),
            (11.0, 11, Some(10))
        );
        let late = h.sample_at(7, 12.0).unwrap();
        assert_eq!((late.position.x, late.extra), (12.0, Some(14)));
    }

    #[test]
    fn an_exact_tick_is_that_sample() {
        let h = walked(0..5, 8);
        let s = h.sample_at(7, 3.0).unwrap();
        assert_eq!((s.position.x, s.extra), (3.0, Some(3)));
    }

    #[test]
    fn a_repeated_or_older_tick_replaces_the_newest() {
        let mut h = walked(0..3, 8);
        h.record(7, at(2, 9.0), 8);
        assert_eq!(h.samples(), 3);
        assert_eq!(h.sample_at(7, 2.0).unwrap().position.x, 9.0);
        h.record(7, at(1, 4.0), 8);
        assert_eq!(h.samples(), 3);
        assert_eq!(h.sample_at(7, 9.0).unwrap().tick, 1);
    }

    #[test]
    fn keeps_at_least_two_and_forgets() {
        let mut h = walked(0..5, 0);
        assert_eq!((h.tracks(), h.samples()), (1, 2));
        h.forget(7);
        assert_eq!((h.tracks(), h.samples()), (0, 0));
    }
}
