//! A bounded ring of where everybody was on each tick, for a spectator camera that shows the past.

use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;

/// Never holds more than its capacity: a history that grows with the round is a leak.
pub struct PoseHistory<K, P> {
    frames: BTreeMap<i64, HashMap<K, P>>,
    capacity: usize,
}

impl<K: Eq + Hash, P: Copy> PoseHistory<K, P> {
    /// At least two frames are kept.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            frames: BTreeMap::new(),
            capacity: capacity.max(2),
        }
    }

    pub fn set_capacity(&mut self, capacity: usize) {
        self.capacity = capacity.max(2);
        self.trim();
    }

    #[must_use]
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    pub fn clear(&mut self) {
        self.frames.clear();
    }

    /// Everybody on `tick`; a repeated tick replaces its frame.
    pub fn record(&mut self, tick: i64, poses: impl Iterator<Item = (K, P)>) {
        self.frames.insert(tick, poses.collect());
        self.trim();
    }

    /// Where `key` was in the newest frame at or before `want`. With only newer frames (the first seconds of a round) the
    /// oldest is used. `None` when that frame does not have them.
    #[must_use]
    pub fn sample(&self, want: i64, key: &K) -> Option<P> {
        let (_, frame) = self
            .frames
            .range(..=want)
            .next_back()
            .or_else(|| self.frames.first_key_value())?;
        frame.get(key).copied()
    }

    fn trim(&mut self) {
        while self.frames.len() > self.capacity {
            self.frames.pop_first();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_newest_and_samples_the_past() {
        let mut ring = PoseHistory::new(4);
        for t in 0..10 {
            ring.record(t, [("ada", t)].into_iter());
        }
        assert_eq!(ring.len(), 4);
        assert_eq!(ring.sample(7, &"ada"), Some(7));
        assert_eq!(ring.sample(-90, &"ada"), Some(6));
        assert_eq!(ring.sample(7, &"nobody"), None);
        ring.set_capacity(0);
        assert_eq!((ring.capacity(), ring.len()), (2, 2));
        ring.clear();
        assert_eq!(ring.sample(7, &"ada"), None);
    }
}
