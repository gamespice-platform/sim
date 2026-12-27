//! Which players a map's hurt volumes and resupply lockers pulse this tick: the hull against every box, the volume's side and
//! the ticks each player waits between two pulses.

use std::collections::HashMap;

/// Floats a volume row holds: the box's position, its size, the side it serves (0 = both).
pub const VOLUME: usize = 7;

/// The wait's key of a list that pulses a player once, whichever volume it was.
const ANY: i64 = -1;

/// The hull every player shares: metres.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Hull {
    pub radius: f64,
    /// How far under the feet it reaches.
    pub below: f64,
    pub stand: f64,
    pub crouch: f64,
}

/// One player at the end of the moves.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Stands {
    pub id: i64,
    pub team: i64,
    pub feet: [f64; 3],
    pub crouch: f64,
}

#[derive(Debug, Clone, Copy)]
struct Volume {
    near: [f32; 3],
    size: [f32; 3],
    team: i64,
}

impl Volume {
    /// `AABB.intersects`, in f32 as the engine has it.
    fn meets(&self, near: [f32; 3], size: [f32; 3]) -> bool {
        (0..3).all(|i| self.near[i] < near[i] + size[i] && self.near[i] + self.size[i] > near[i])
    }
}

/// The volumes of one kind, and who waits.
#[derive(Debug, Default)]
pub struct Pulses {
    volumes: Vec<Volume>,
    hull: Hull,
    /// Ticks between two pulses.
    interval: i64,
    /// One wait a player, not one a player and volume.
    shared: bool,
    due: HashMap<(i64, i64), i64>,
}

impl Pulses {
    /// Takes [`VOLUME`] floats a row; an unfinished last one is dropped. The waits stay.
    pub fn set(&mut self, rows: &[f32], shared: bool) {
        self.shared = shared;
        self.volumes = rows
            .as_chunks::<VOLUME>()
            .0
            .iter()
            .map(|r| Volume {
                near: [r[0], r[1], r[2]],
                size: [r[3], r[4], r[5]],
                team: r[6] as i64,
            })
            .collect();
    }

    pub fn set_rules(&mut self, hull: Hull, interval: i64) {
        self.hull = hull;
        self.interval = interval.max(1);
    }

    pub fn is_empty(&self) -> bool {
        self.volumes.is_empty()
    }

    /// Nobody waits any more.
    pub fn reset(&mut self) {
        self.due.clear();
    }

    /// The tick rate changed at tick `now`: every wait keeps its seconds.
    pub fn rescale(&mut self, now: i64, ratio: f64) {
        for due in self.due.values_mut() {
            *due = now + ((*due - now) as f64 * ratio).round() as i64;
        }
    }

    /// Drops the waits that ended by `tick`, so the table holds only who waits.
    pub fn sweep(&mut self, tick: i64) {
        self.due.retain(|_, due| *due > tick);
    }

    /// Hands `each` every volume that pulses `who` at `tick`, and starts its wait.
    pub fn at(&mut self, who: &Stands, tick: i64, mut each: impl FnMut(i64)) {
        let h = &self.hull;
        let height = h.stand + (h.crouch - h.stand) * who.crouch.clamp(0.0, 1.0);
        let wide = (h.radius * 2.0) as f32;
        let size = [wide, (height + h.below) as f32, wide];
        let near = [
            who.feet[0] as f32 - h.radius as f32,
            who.feet[1] as f32 - h.below as f32,
            who.feet[2] as f32 - h.radius as f32,
        ];
        for (i, v) in self.volumes.iter().enumerate() {
            if (v.team != 0 && v.team != who.team) || !v.meets(near, size) {
                continue;
            }
            let key = (who.id, if self.shared { ANY } else { i as i64 });
            if self.due.get(&key).is_some_and(|due| *due > tick) {
                continue;
            }
            self.due.insert(key, tick + self.interval);
            each(i as i64);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HULL: Hull = Hull {
        radius: 0.4,
        below: 0.05,
        stand: 1.8,
        crouch: 1.2,
    };

    fn pulses(shared: bool) -> Pulses {
        let mut p = Pulses::default();
        p.set(
            &[
                0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 0.0, // everybody
                0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, // blue
                0.0, 1.5, 0.0, 1.0, 1.0, 1.0, 0.0, // over a crouched head
                9.0,
            ],
            shared,
        );
        p.set_rules(HULL, 32);
        p
    }

    fn at(p: &mut Pulses, who: Stands, tick: i64) -> Vec<i64> {
        let mut out = Vec::new();
        p.at(&who, tick, |i| out.push(i));
        out
    }

    const RED: Stands = Stands {
        id: 7,
        team: 1,
        feet: [0.5, 0.0, 0.5],
        crouch: 0.0,
    };

    #[test]
    fn each_volume_keeps_its_own_wait() {
        let mut p = pulses(false);
        assert_eq!(at(&mut p, RED, 10), [0, 2]);
        assert!(at(&mut p, RED, 41).is_empty());
        assert_eq!(
            at(
                &mut p,
                Stands {
                    id: 8,
                    team: 2,
                    ..RED
                },
                41
            ),
            [0, 1, 2]
        );
        assert_eq!(at(&mut p, RED, 42), [0, 2]);
    }

    #[test]
    fn a_crouched_hull_is_lower() {
        let mut p = pulses(false);
        assert_eq!(at(&mut p, Stands { crouch: 1.0, ..RED }, 1), [0]);
    }

    #[test]
    fn a_locker_serves_a_player_once_an_interval() {
        let mut p = pulses(true);
        assert_eq!(at(&mut p, RED, 10), [0]);
        assert!(at(&mut p, RED, 20).is_empty());
        assert_eq!(at(&mut p, RED, 42), [0]);
    }

    #[test]
    fn outside_and_grazing_touch_nothing() {
        let mut p = pulses(false);
        for x in [-0.4, 1.4, 5.0] {
            let who = Stands {
                feet: [x, 0.0, 0.5],
                ..RED
            };
            assert!(at(&mut p, who, 1).is_empty(), "{x}");
        }
    }

    #[test]
    fn a_wait_keeps_its_seconds_over_a_new_rate_and_goes_when_done() {
        let mut p = pulses(true);
        at(&mut p, RED, 10);
        p.rescale(10, 0.5);
        assert!(at(&mut p, RED, 25).is_empty());
        p.sweep(26);
        assert!(p.due.is_empty());
        assert_eq!(at(&mut p, RED, 26), [0]);
        p.reset();
        assert_eq!(at(&mut p, RED, 27), [0]);
    }
}
