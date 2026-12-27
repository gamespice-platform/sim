//! A co-op team against a horde, one tick at a time: the team's feet and what each may be asked for, and the questions
//! a tick asks about them once per puddle, projectile and stand-in.
//!
//! The scripts are the spec (Zombie Zone's `zz_game.gd`, `zz_bots*.gd`, `zz_player.gd`, GameSpice Combat's
//! `GSSentry._pick`) and the answers are theirs to the bit: vectors are `f32` in the engine's order, script floats `f64`.

mod footing;
mod friend;
mod gait;
mod picks;
#[cfg(test)]
mod tests;
mod turns;
mod water;

pub use footing::{Footing, Net, PutBack, Stance, Why};
pub use friend::{Hitbox, Shape};
pub use gait::{Gait, gait};
pub use gs_sim_math::Vec3;
pub use picks::{Areas, Ask, PERSONAL_SPACE, Picks, nearest_first};
pub use turns::{Turns, hash_int, sleeps};
pub use water::{Level, WaterBoxes};

/// Not dead.
pub const ALIVE: u8 = 1;
/// On its feet (alive and not down).
pub const UP: u8 = 2;
/// Held by something.
pub const PINNED: u8 = 4;
/// Out of the map, looking on.
pub const WATCHING: u8 = 8;

/// A friend on the line of fire: certain, whatever else is true.
pub const HIT: i32 = 1;
/// Past the target and inside the far cone: in the way when nothing solid stands between.
pub const FAR: i32 = 2;
/// Near enough the line for a hitbox to be on it: the caller tests theirs.
pub const CLOSE: i32 = 4;

/// Half a survivor's height over the feet, where a line is measured to.
const MIDDLE: Vec3 = Vec3::new(0.0, 0.9, 0.0);

/// `Geometry3D.get_closest_point_to_segment`.
pub fn closest_on_segment(point: Vec3, a: Vec3, b: Vec3) -> Vec3 {
    let p = point - a;
    let n = b - a;
    let l2 = n.length_squared();
    if l2 < 1e-20 {
        return a;
    }
    let d = n.dot(p) / l2;
    if d <= 0.0 {
        a
    } else if d >= 1.0 {
        b
    } else {
        a + Vec3::new(n.x * d, n.y * d, n.z * d)
    }
}

/// `Vector2(x, z).length()`.
pub(crate) fn flat(x: f32, z: f32) -> f32 {
    (x * x + z * z).sqrt()
}

/// A shot some stand-in is about to fire, and the limits its friends are tested against.
#[derive(Clone, Copy, Debug)]
pub struct Line {
    pub eye: Vec3,
    pub at: Vec3,
    /// How near the line, before the target, counts as in the way.
    pub clearance: f64,
    /// How far the round flies.
    pub flies: f64,
    /// Radians off the line that still count past the target.
    pub far_cone: f64,
    /// Spread per metre for the hitbox test.
    pub cone: f64,
}

/// A tick's team, in the caller's player order.
#[derive(Default)]
pub struct Team {
    feet: Vec<Vec3>,
    flags: Vec<u8>,
}

impl Team {
    /// Replaces the team. Rows without a flag byte are dropped.
    pub fn load(&mut self, feet: impl Iterator<Item = Vec3>, flags: &[u8]) {
        self.feet.clear();
        self.flags.clear();
        for (at, flag) in feet.zip(flags) {
            self.feet.push(at);
            self.flags.push(*flag);
        }
    }

    pub fn len(&self) -> usize {
        self.feet.len()
    }

    pub fn is_empty(&self) -> bool {
        self.feet.is_empty()
    }

    fn in_play(&self) -> impl Iterator<Item = (usize, Vec3)> + '_ {
        self.feet
            .iter()
            .zip(&self.flags)
            .enumerate()
            .filter(|(_, (_, f))| *f & (ALIVE | WATCHING) == ALIVE)
            .map(|(i, (at, _))| (i, *at))
    }

    /// `survivors_within`: the rows in play within `radius` across and `vertical` up or down of `at`.
    pub fn within(&self, at: Vec3, radius: f64, vertical: f64) -> Vec<i32> {
        self.in_play()
            .filter(|(_, p)| {
                (f64::from(p.y) - f64::from(at.y)).abs() <= vertical
                    && f64::from(flat(p.x - at.x, p.z - at.z)) <= radius
            })
            .map(|(i, _)| i as i32)
            .collect()
    }

    /// `survivor_near_segment`: every row in play whose middle is within `radius` of the segment, in order.
    pub fn near_segment(&self, from: Vec3, to: Vec3, radius: f64) -> Vec<i32> {
        self.in_play()
            .filter(|(_, p)| {
                let middle = *p + MIDDLE;
                f64::from(closest_on_segment(middle, from, to).distance_to(middle)) <= radius
            })
            .map(|(i, _)| i as i32)
            .collect()
    }

    /// How many on their feet and free, other than rows `skip_a` and `skip_b`, are nearer `at` than `mine`.
    pub fn closer(&self, at: Vec3, mine: f64, skip_a: i64, skip_b: i64) -> i64 {
        let mut n = 0;
        for (i, (p, f)) in self.feet.iter().zip(&self.flags).enumerate() {
            let row = i as i64;
            if row == skip_a || row == skip_b || f & (UP | PINNED) != UP {
                continue;
            }
            n += i64::from(f64::from(p.distance_to(at)) < mine);
        }
        n
    }

    /// The standing row other than `me` with the least health fraction, a metre away weighing 0.002; -1 for none.
    pub fn weakest(&self, feet: Vec3, me: i64, health: &[f64]) -> i64 {
        let mut best = -1;
        let mut least = f64::INFINITY;
        for (i, ((p, f), h)) in self.feet.iter().zip(&self.flags).zip(health).enumerate() {
            if i as i64 == me || f & (UP | WATCHING) != UP {
                continue;
            }
            let score = h + f64::from(p.distance_to(feet)) * 0.002;
            if score < least {
                least = score;
                best = i as i64;
            }
        }
        best
    }

    /// The friends of row `me` a shot may meet, as `row, bits` pairs in order, ending with the first certain [`HIT`].
    pub fn on_line(&self, line: &Line, me: i64) -> Vec<i32> {
        let mut out = Vec::new();
        let aim = line.at - line.eye;
        let reach = f64::from(line.eye.distance_to(line.at));
        for (i, p) in self.in_play() {
            if i as i64 == me {
                continue;
            }
            let middle = p + MIDDLE;
            let to = middle - line.eye;
            let off = f64::from(closest_on_segment(middle, line.eye, line.at).distance_to(middle));
            let away = f64::from(middle.distance_to(line.eye));
            if to.dot(aim) > 0.0 && away <= reach && off < line.clearance {
                out.extend([i as i32, HIT]);
                return out;
            }
            let mut bits = 0;
            if away > reach && away < line.flies && f64::from(to.angle_to(aim)) < line.far_cone {
                bits |= FAR;
            }
            // Spelled as the script's early-out negated, so a NaN keeps going there and here.
            let clear = off > 2.5 + reach * line.cone;
            if !clear {
                bits |= CLOSE;
            }
            if bits != 0 {
                out.extend([i as i32, bits]);
            }
        }
        out
    }
}
