//! The ramp and the deck as a driver meets them: which way round, when a bus is on the way up, and where to turn.
//!
//! Vectors are `f32`, plain numbers `f64`, as the script worked them.

use crate::roads::Roads;

/// A place: x, y, z.
pub type Spot = [f32; 3];

/// Clear floor a bus wants beside a pillar.
pub const PILLAR_CLEARANCE: f64 = 3.6;
pub const BUS_HALF_WIDTH: f64 = 1.5;
pub const RAMP_WIDTH: f64 = 5.0;
pub const LEDGE_WIDTH: f64 = 22.0;
pub const LEDGE_DEPTH: f64 = 14.0;
const APPROACH: f64 = 8.0;
const LOOKAHEAD: f64 = 6.0;
pub const LINE_UP: f64 = 11.0;
const STRIP_PAST: f64 = 3.0;
const TURN_NEAREST: f64 = 5.0;

/// Half the ramp and half a bus: a bus centre nearer the middle line than this is over the ramp's strip.
const HALF: f64 = RAMP_WIDTH * 0.5 + BUS_HALF_WIDTH;

/// Plain number of a vector's part.
pub(crate) fn wide(part: f32) -> f64 {
    f64::from(part)
}

#[expect(clippy::cast_possible_truncation, reason = "stored to a vector")]
pub(crate) fn near(number: f64) -> f32 {
    number as f32
}

/// The ramp that stands in the bowl.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slab {
    /// The normal of its top.
    pub up: Spot,
    /// A point on its top.
    pub on: Spot,
}

impl Slab {
    fn height(&self, x: f64, z: f64) -> f64 {
        let (n, p) = (self.up, self.on);
        wide(p[1]) - (wide(n[0]) * (x - wide(p[0])) + wide(n[2]) * (z - wide(p[2]))) / wide(n[1])
    }
}

/// The bowl's ramp and deck.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ramp {
    /// None: a bowl with no ramp, which nobody is ever bound for.
    pub slab: Option<Slab>,
    /// Where its foot meets the floor.
    pub foot: Spot,
    /// The bowl's radius.
    pub radius: f64,
}

impl Ramp {
    pub(crate) fn foot_z(&self) -> f64 {
        wide(self.foot[2])
    }

    fn deck_front(&self) -> f64 {
        -(self.radius - LEDGE_DEPTH)
    }

    fn on_deck(&self, at: Spot) -> bool {
        wide(at[0]).abs() < LEDGE_WIDTH * 0.5 && wide(at[2]) < self.deck_front()
    }

    /// Whether `target` is up the ramp or on the deck.
    fn is_up(&self, target: Spot) -> bool {
        (wide(target[0]).abs() < HALF && wide(target[2]) < self.foot_z()) || self.on_deck(target)
    }

    /// Whether the way from `from` to `target` leads up the ramp.
    #[must_use]
    pub fn bound(&self, from: Spot, target: Spot) -> bool {
        self.slab.is_some() && !self.on_deck(from) && self.is_up(target)
    }

    /// Whether a bus at `from` is on the ramp or straight in front of it.
    #[must_use]
    pub fn lining_up(&self, from: Spot) -> bool {
        let Some(slab) = self.slab else {
            return false;
        };
        let (x, y, z) = (wide(from[0]).abs(), wide(from[1]), wide(from[2]));
        let foot_z = self.foot_z();
        let on_ramp = x < RAMP_WIDTH * 0.5 + 0.5
            && z <= foot_z
            && z >= self.deck_front()
            && y > slab.height(0.0, z) + 0.5;
        on_ramp || (x < HALF && z > foot_z && z < foot_z + LINE_UP + STRIP_PAST)
    }

    /// The corner beside the foot, on `side`.
    fn corner(&self, side: f64, y: f32) -> Spot {
        [
            near(side * (HALF + PILLAR_CLEARANCE)),
            y,
            near(self.foot_z() + PILLAR_CLEARANCE),
        ]
    }

    fn up_it(&self, from: Spot, target: Spot) -> Spot {
        if self.lining_up(from) {
            let ahead = wide(from[2]) - LOOKAHEAD;
            if ahead < self.deck_front() {
                return target;
            }
            return [0.0, target[1], near(ahead)];
        }
        let approach = [0.0, target[1], near(self.foot_z() + LINE_UP)];
        if self.crossed(from, approach) {
            let side = if wide(from[0]).abs() > 0.01 {
                sign(from[0])
            } else {
                1.0
            };
            return self.corner(side, target[1]);
        }
        approach
    }

    /// Where to steer from `from` for `target` so the ramp is not driven into from the side.
    #[must_use]
    pub fn round(&self, from: Spot, target: Spot) -> Spot {
        if self.slab.is_none() || self.on_deck(from) {
            return target;
        }
        if self.is_up(target) {
            return self.up_it(from, target);
        }
        let in_lane =
            wide(from[0]).abs() < RAMP_WIDTH * 0.5 && wide(from[2]) < self.foot_z() + APPROACH;
        if in_lane || !self.crossed(from, target) {
            return target;
        }
        let side = if wide(from[0]).abs() > 0.01 {
            sign(from[0])
        } else {
            sign(target[0])
        };
        self.corner(if side == 0.0 { 1.0 } else { side }, target[1])
    }

    /// Whether the line crosses the ramp's footprint (the slab test, one axis after the other).
    fn crossed(&self, from: Spot, to: Spot) -> bool {
        let d = [to[0] - from[0], to[2] - from[2]];
        let o = [from[0], from[2]];
        let lo = [near(-RAMP_WIDTH * 0.5), near(self.deck_front())];
        let hi = [near(RAMP_WIDTH * 0.5), near(self.foot_z())];
        let (mut t0, mut t1) = (0.0_f64, 1.0_f64);
        for axis in 0..2 {
            let (d, o) = (wide(d[axis]), wide(o[axis]));
            let (lo, hi) = (wide(lo[axis]), wide(hi[axis]));
            if d.abs() < 0.0001 {
                if o < lo || o > hi {
                    return false;
                }
                continue;
            }
            let (a, b) = ((lo - o) / d, (hi - o) / d);
            t0 = t0.max(a.min(b));
            t1 = t1.min(a.max(b));
            if t0 > t1 {
                return false;
            }
        }
        true
    }

    /// Where a bus turns round in front of the ramp: the clearest floor on its middle line.
    #[must_use]
    pub fn turn_point(&self, roads: &Roads) -> Spot {
        let foot_z = self.foot_z();
        let mut best = [0.0, 0.5, near(foot_z + LINE_UP)];
        let mut most = f64::NEG_INFINITY;
        let mut out = TURN_NEAREST;
        while out <= LINE_UP + 0.001 {
            let at = [0.0, 0.5, near(foot_z + out)];
            let clear = roads.clear_at([at[0], at[2]]);
            if clear > most + 0.001 {
                most = clear;
                best = at;
            }
            out += 0.5;
        }
        best
    }

    /// Where to steer from `from` for `target`: round the ramp, then round whatever else stands there.
    #[must_use]
    pub fn steer_around(&self, roads: &Roads, from: Spot, target: Spot, clearance: f64) -> Spot {
        let aim = self.round(from, target);
        let nudged = if roads.discs.is_empty() {
            aim
        } else {
            roads
                .round([from[0], from[2]], [aim[0], aim[2]], clearance)
                .map_or(aim, |at| [at[0], aim[1], at[1]])
        };
        let d = [
            nudged[0] - target[0],
            nudged[1] - target[1],
            nudged[2] - target[2],
        ];
        if wide(d[0] * d[0] + d[1] * d[1] + d[2] * d[2]) > 0.01 {
            return self.round(from, nudged);
        }
        nudged
    }
}

/// The engine's sign: 0 for 0.
fn sign(part: f32) -> f64 {
    if part > 0.0 {
        1.0
    } else if part < 0.0 {
        -1.0
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp() -> Ramp {
        Ramp {
            slab: Some(Slab {
                up: [0.0, 1.0, 0.0],
                on: [0.0, 0.0, -40.0],
            }),
            foot: [0.0, 0.5, -20.0],
            radius: 60.0,
        }
    }

    #[test]
    fn a_bowl_without_a_ramp_bends_nothing() {
        let flat = Ramp {
            slab: None,
            ..ramp()
        };
        let (from, to) = ([10.0, 0.5, 0.0], [0.0, 0.5, -30.0]);
        assert_eq!(flat.round(from, to), to);
        assert!(!flat.bound(from, to));
    }

    #[test]
    fn the_way_up_starts_in_front_of_the_foot() {
        assert!(ramp().bound([20.0, 0.5, 20.0], [0.0, 7.0, -50.0]));
        assert_eq!(
            ramp().round([20.0, 0.5, 20.0], [0.0, 7.0, -50.0]),
            [0.0, 7.0, -9.0]
        );
    }

    #[test]
    fn a_line_through_the_ramp_goes_round_its_foot() {
        let aim = ramp().round([12.0, 0.5, -30.0], [-12.0, 0.5, -30.0]);
        assert_eq!(aim, [7.6, 0.5, -16.4]);
    }
}
