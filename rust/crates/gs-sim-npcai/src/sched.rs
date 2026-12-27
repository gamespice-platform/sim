//! `GSNpcAiScheduler`'s per-tick walk over every registered brain, and the nearest-player distance a
//! brain is tiered by.
//!
//! Most brains are asleep or between their ticks, so the walk only names the ones script has work for.

use gs_sim_math::Vec3;

/// The walk over the slots in order: calls `visit(index, retier)` for each one script must look at,
/// and returns how many it skipped (`stats["skipped"]`).
///
/// `mix`, `interval` and `busy` are the slots' columns; a busy slot is owed a turn or holds a grant.
/// A slot due a retier is always visited, since its interval may change there.
pub fn sweep(
    mix: &[i64],
    interval: &[i32],
    busy: &[u8],
    tick: i64,
    retier_every: i64,
    mut visit: impl FnMut(usize, bool),
) -> i64 {
    let mut skipped = 0;
    for (i, ((&mix, &interval), &busy)) in mix.iter().zip(interval).zip(busy).enumerate() {
        let phase = tick.wrapping_add(mix);
        if phase.checked_rem(retier_every) == Some(0) {
            visit(i, true);
        } else if busy == 0 {
            if phase.checked_rem(i64::from(interval)) == Some(0) {
                visit(i, false);
            } else {
                skipped += 1;
            }
        }
    }
    skipped
}

/// The distance from `at` to the nearest of `players`, infinite with none: `minf` over `distance_to`.
pub fn nearest(players: impl IntoIterator<Item = Vec3>, at: Vec3) -> f64 {
    players.into_iter().fold(f64::INFINITY, |near, p| {
        let d = f64::from(at.distance_to(p));
        if near < d { near } else { d }
    })
}

/// The scheduler's distance bands and intervals (`GSNpcAiSchedulerConfig`).
#[derive(Clone, Copy, Default)]
pub struct Bands {
    pub full: f64,
    pub mid: f64,
    pub far: f64,
    pub hysteresis: f64,
    pub unseen_penalty: i32,
    pub engaged_max: i32,
    pub idle: i32,
    pub interval1: i32,
    pub interval2: i32,
    pub interval3: i32,
}

/// The last tier: asleep.
const LAST: i32 = 3;

impl Bands {
    /// The tier for `distance`, calmer than `current` only once clear of its edge by the margin.
    pub fn tier_for(&self, distance: f64, current: i32) -> i32 {
        let raw = if distance < self.full {
            0
        } else if distance < self.mid {
            1
        } else if distance < self.far {
            2
        } else {
            LAST
        };
        let edge = match current {
            0 => self.full,
            1 => self.mid,
            _ => self.far,
        };
        if current >= 0 && raw > current && current < LAST && distance < edge + self.hysteresis {
            current
        } else {
            raw
        }
    }

    /// The new tier and its think interval. `nearest` is None with no players; `unseen` counts only with them.
    pub fn retier(&self, nearest: Option<f64>, current: i32, engaged: bool, unseen: bool) -> (i32, i32) {
        let mut tier = self.idle;
        if let Some(distance) = nearest {
            tier = self.tier_for(distance, current);
            if unseen && self.unseen_penalty > 0 {
                tier = (tier + self.unseen_penalty).min(LAST);
            }
        }
        if engaged {
            tier = tier.min(self.engaged_max);
        }
        let interval = match tier {
            0 => 1,
            1 => self.interval1,
            2 => self.interval2,
            _ => self.interval3,
        };
        (tier, interval)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visits_what_the_script_loop_would_act_on() {
        let mix = [0, 1, 2, 3, 4, 5];
        let interval = [1, 2, 0, 3, 1, 4];
        let busy = [0, 0, 0, 0, 1, 1];
        for tick in 1..200 {
            let mut seen = Vec::new();
            let skipped = sweep(&mix, &interval, &busy, tick, 7, |i, r| seen.push((i, r)));
            let mut want = Vec::new();
            let mut want_skipped = 0;
            for i in 0..mix.len() {
                let phase = tick + mix[i];
                if phase % 7 == 0 {
                    want.push((i, true));
                } else if busy[i] != 0 {
                    continue;
                } else if interval[i] == 0 || phase % i64::from(interval[i]) != 0 {
                    want_skipped += 1;
                } else {
                    want.push((i, false));
                }
            }
            assert_eq!((seen, skipped), (want, want_skipped));
        }
    }

    #[test]
    fn nearest_of_none_is_infinite() {
        let at = Vec3::new(1.0, 0.0, 0.0);
        assert_eq!(nearest([], at), f64::INFINITY);
        let players = [Vec3::new(9.0, 0.0, 0.0), Vec3::new(4.0, 4.0, 0.0)];
        assert_eq!(nearest(players, at), 5.0);
    }
}
