//! Which ticks a stand-in's motor runs on: a still one sleeps through most of them, and one with nobody near takes every
//! second tick and owes the time of the first.

use crate::Vec3;
use std::collections::HashMap;

/// Ticks a "nobody near" answer is kept for, before the stagger.
const FAR_KEPT: i64 = 8;

/// The engine's `hash()` of an integer.
pub fn hash_int(key: i64) -> u32 {
    let mut v = key as u64;
    v = (!v).wrapping_add(v << 18);
    v ^= v >> 31;
    v = v.wrapping_mul(21);
    v ^= v >> 11;
    v = v.wrapping_add(v << 6);
    v ^= v >> 22;
    v as u32
}

/// True on the ticks a still stand-in's motor may skip: all but one in `every`.
pub fn sleeps(tick: i64, id: i64, every: i64) -> bool {
    every > 1 && (tick + i64::from(hash_int(id))) % every != 0
}

/// What the turns remember of each stand-in between ticks.
#[derive(Default, Debug)]
pub struct Turns {
    /// Stand-in -> (the tick the answer lapses on, nobody near).
    far: HashMap<i64, (i64, bool)>,
    /// Stand-in -> the seconds its skipped tick was.
    owed: HashMap<i64, f64>,
}

impl Turns {
    /// True when none of `humans` is within `stride` metres of `at`; read again every 8 to 11 ticks.
    pub fn far(&mut self, tick: i64, id: i64, at: Vec3, humans: &[Vec3], stride: f64) -> bool {
        if let Some(&(until, clear)) = self.far.get(&id)
            && tick < until
        {
            return clear;
        }
        let clear = humans
            .iter()
            .all(|feet| f64::from((*feet - at).length_squared()) >= stride * stride);
        let stagger = i64::from(hash_int(id) & 3);
        self.far.insert(id, (tick + FAR_KEPT + stagger, clear));
        clear
    }

    /// The seconds a far stand-in's motor owes this tick, or -1 on the ticks it skips.
    pub fn owed(&mut self, tick: i64, id: i64, delta: f64) -> f64 {
        if (tick + i64::from(hash_int(id))) % 2 == 1 {
            self.owed.insert(id, delta);
            return -1.0;
        }
        self.owed.get(&id).copied().unwrap_or(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_far_stand_in_runs_every_second_tick_and_is_owed_the_first() {
        let mut turns = Turns::default();
        let got: Vec<f64> = (0..6).map(|tick| turns.owed(tick, 7, 0.5)).collect();
        assert_eq!(got.iter().filter(|o| **o < 0.0).count(), 3);
        assert_eq!(got[4..].iter().sum::<f64>(), -0.5);
    }

    #[test]
    fn nobody_near_is_kept_for_eight_ticks_at_least() {
        let mut turns = Turns::default();
        let at = Vec3::new(0.0, 0.0, 0.0);
        let near = [Vec3::new(3.0, 0.0, 0.0)];
        assert!(turns.far(0, 7, at, &[], 20.0));
        assert!(turns.far(7, 7, at, &near, 20.0));
        assert!(!turns.far(11, 7, at, &near, 20.0));
    }

    #[test]
    fn a_still_stand_in_wakes_once_in_every() {
        assert_eq!((0..8).filter(|t| !sleeps(*t, 7, 4)).count(), 2);
        assert!(!sleeps(1, 7, 1));
    }
}
