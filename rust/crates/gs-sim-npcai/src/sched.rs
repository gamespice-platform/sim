//! `GSNpcAiScheduler`'s slots, grants and budget, and the nearest-player distance a brain is
//! tiered by.
//!
//! Most brains are asleep or between their ticks, so only the ones whose turn it is are named.

use std::collections::{HashMap, VecDeque};

use gs_sim_math::Vec3;

/// One registered brain's place in the walk.
#[derive(Clone, Copy)]
struct Slot {
    key: u64,
    mix: i64,
    tier: i32,
    interval: i32,
    last_time: f64,
    started_us: i64,
    owed: bool,
    go: bool,
}

/// The slots, the turns owed to deferred brains and the frame's budget. Slots are removed by
/// swapping with the last, as the script's own list is.
#[derive(Default)]
pub struct Gate {
    slots: Vec<Slot>,
    index: HashMap<u64, usize>,
    queue: VecDeque<u64>,
    serial: u64,
    used_us: i64,
    admitted: i64,
    pub est_cost_us: f64,
}

impl Gate {
    pub fn add(&mut self, mix: i64, now: f64) {
        self.serial += 1;
        self.index.insert(self.serial, self.slots.len());
        self.slots.push(Slot {
            key: self.serial,
            mix,
            tier: -1,
            interval: 1,
            last_time: now,
            started_us: -1,
            owed: false,
            go: false,
        });
    }

    pub fn remove(&mut self, i: usize) {
        if i >= self.slots.len() {
            return;
        }
        let gone = self.slots.swap_remove(i);
        self.index.remove(&gone.key);
        if let Some(moved) = self.slots.get(i) {
            self.index.insert(moved.key, i);
        }
        if gone.owed {
            self.queue.retain(|&k| k != gone.key);
        }
    }

    /// Starts a frame: nothing spent, nobody admitted.
    pub fn begin(&mut self) {
        self.used_us = 0;
        self.admitted = 0;
    }

    /// Forgets every grant and owed turn: the scheduler was turned off.
    pub fn forget_owed(&mut self) {
        for slot in &mut self.slots {
            slot.owed = false;
            slot.go = false;
        }
        self.queue.clear();
    }

    /// The slots due a retier at `tick`.
    pub fn due_retier(&self, tick: i64, every: i64) -> impl Iterator<Item = usize> + '_ {
        self.slots
            .iter()
            .enumerate()
            .filter(move |(_, s)| tick.wrapping_add(s.mix).checked_rem(every) == Some(0))
            .map(|(i, _)| i)
    }

    /// Tiers slot `i` by `bands` and returns the new tier.
    pub fn retier(
        &mut self,
        i: usize,
        bands: &Bands,
        nearest: Option<f64>,
        engaged: bool,
        unseen: bool,
    ) -> i32 {
        let Some(slot) = self.slots.get_mut(i) else {
            return bands.idle;
        };
        (slot.tier, slot.interval) = bands.retier(nearest, slot.tier, engaged, unseen);
        slot.tier
    }

    /// The slots the script must ask whether they are alive: the owed ones in queue order, then
    /// the ones whose tick it is. Returns the owed count and how many were skipped.
    pub fn candidates(&self, tick: i64, out: &mut Vec<usize>) -> (usize, i64) {
        out.extend(self.queue.iter().filter_map(|k| self.index.get(k).copied()));
        let owed = out.len();
        let mut skipped = 0;
        for (i, slot) in self.slots.iter().enumerate() {
            // A grant stays until the brain asks, so a host ticking slower starves nobody.
            if slot.owed || slot.go {
                continue;
            }
            if tick
                .wrapping_add(slot.mix)
                .checked_rem(i64::from(slot.interval))
                == Some(0)
            {
                out.push(i);
            } else {
                skipped += 1;
            }
        }
        (owed, skipped)
    }

    /// Grants up to the frame's allowance among [`Gate::candidates`], owed turns first so a
    /// deferred brain cannot starve. Calls `granted(index)` and returns how many were deferred.
    pub fn grant(
        &mut self,
        candidates: &[usize],
        owed: usize,
        alive: &[u8],
        budget_us: f64,
        mut granted: impl FnMut(usize),
    ) -> i64 {
        let mut allowance = ((budget_us / self.est_cost_us.max(1.0)) as i64).max(1);
        let mut deferred = 0;
        for (n, (&i, &alive)) in candidates.iter().zip(alive).enumerate() {
            if i >= self.slots.len() {
                continue;
            }
            if n < owed {
                if allowance <= 0 {
                    continue;
                }
                self.queue.pop_front();
                self.slots[i].owed = false;
            } else if self.slots[i].owed || self.slots[i].go {
                continue;
            }
            if alive == 0 {
                continue;
            }
            if allowance > 0 {
                self.slots[i].go = true;
                granted(i);
                allowance -= 1;
            } else {
                self.defer(i);
                deferred += 1;
            }
        }
        deferred
    }

    fn defer(&mut self, i: usize) {
        self.slots[i].owed = true;
        self.queue.push_back(self.slots[i].key);
    }

    /// Grants slot `i` this tick unless it sleeps or already waits.
    pub fn wake(&mut self, i: usize) -> bool {
        match self.slots.get_mut(i) {
            Some(s) if s.interval != 0 && !s.owed && !s.go => {
                s.go = true;
                true
            }
            _ => false,
        }
    }

    /// Spends slot `i`'s grant. None when it had none or the frame is full (it is then owed one,
    /// and the second value says so); otherwise the time since its last think.
    pub fn admit(
        &mut self,
        i: usize,
        now: f64,
        active_from: f64,
        max_catchup: f64,
        budget_us: f64,
        now_us: i64,
    ) -> (Option<f64>, bool) {
        let Some(slot) = self.slots.get_mut(i) else {
            return (None, false);
        };
        if !slot.go {
            return (None, false);
        }
        slot.go = false;
        if self.used_us as f64 + self.est_cost_us > budget_us && self.admitted > 0 {
            self.defer(i);
            return (None, true);
        }
        let dt = (now - slot.last_time.max(active_from)).min(max_catchup);
        slot.last_time = now;
        slot.started_us = now_us;
        self.admitted += 1;
        (Some(dt), false)
    }

    /// Charges slot `i`'s think to the frame and returns the frame's total; None if it was not admitted.
    pub fn finish(&mut self, i: usize, now_us: i64) -> Option<i64> {
        let slot = self.slots.get_mut(i)?;
        if slot.started_us < 0 {
            return None;
        }
        let cost = now_us - slot.started_us;
        slot.started_us = -1;
        self.used_us += cost;
        self.est_cost_us += (cost as f64 - self.est_cost_us) * 0.1;
        Some(self.used_us)
    }

    pub fn owed(&self) -> usize {
        self.queue.len()
    }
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
    pub fn retier(
        &self,
        nearest: Option<f64>,
        current: i32,
        engaged: bool,
        unseen: bool,
    ) -> (i32, i32) {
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
    fn owed_turns_go_first() {
        let mut gate = Gate {
            est_cost_us: 100.0,
            ..Gate::default()
        };
        for _ in 0..3 {
            gate.add(0, 0.0);
        }
        let mut order = Vec::new();
        for tick in 1..=3 {
            let mut due = Vec::new();
            let (owed, _) = gate.candidates(tick, &mut due);
            gate.grant(&due, owed, &[1; 3], 100.0, |i| order.push(i));
            let at = order[order.len() - 1];
            gate.begin();
            assert!(gate.admit(at, tick as f64, 0.0, 1.0, 100.0, 0).0.is_some());
        }
        assert_eq!(order, [0, 1, 2]);
    }

    #[test]
    fn removal_keeps_the_queue() {
        let mut gate = Gate {
            est_cost_us: 100.0,
            ..Gate::default()
        };
        for _ in 0..3 {
            gate.add(0, 0.0);
        }
        gate.grant(&[0, 1, 2], 0, &[1; 3], 100.0, |_| {});
        assert_eq!(gate.owed(), 2);
        gate.remove(1);
        let mut due = Vec::new();
        let (owed, _) = gate.candidates(1, &mut due);
        assert_eq!((owed, due[0]), (1, 1));
    }

    #[test]
    fn nearest_of_none_is_infinite() {
        let at = Vec3::new(1.0, 0.0, 0.0);
        assert_eq!(nearest([], at), f64::INFINITY);
        let players = [Vec3::new(9.0, 0.0, 0.0), Vec3::new(4.0, 4.0, 0.0)];
        assert_eq!(nearest(players, at), 5.0);
    }
}
