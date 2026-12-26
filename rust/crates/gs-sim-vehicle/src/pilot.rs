//! A bot pilot (`GSVehiclePilot`): where it looks and the stick that flies its aircraft somewhere without flying into
//! anything. The script is the spec; the arithmetic is rounded as it rounds it.

use std::f64::consts::{FRAC_PI_2, TAU};

use gs_sim_math::{Vec3, Xform, clampf, maxf, minf};

pub const GOAL: i64 = 1;
pub const ENEMY: i64 = 2;

pub const CRUISE: f64 = 90.0;
pub const HOVER: f64 = 45.0;
const ORBIT: f64 = 70.0;
const HELI_AHEAD: f64 = 4.0;
const HELI_LEAST: f64 = 25.0;
const HELI_MOST: f64 = 90.0;
const JET_AHEAD: f64 = 3.0;
const JET_LEAST: f64 = 60.0;
const JET_MOST: f64 = 300.0;
const BELOW: f32 = 60.0;
const ABOVE: f32 = 25.0;
const LIFT: f64 = 15.0;
const SINK: f64 = 3.0;
const HOLD_FOR: f64 = 6.0;
const BRAKE: f64 = 0.06;
const BRAKE_MOST: f64 = 0.3;
const BACK: f64 = 2.0;
const NEAR: f64 = 20.0;
const OVER: f64 = 15.0;
const ROOF: f64 = 8.0;
const PULL: f64 = 0.7;
const PULL_FOR: f64 = 1.0;
const LOW: f64 = 40.0;
const AIRBORNE: f64 = 6.0;
const BEARS: f64 = 0.9928086358538663;
const SIDE_COS: f64 = 0.766044443118978;
const SIDE_SIN: f64 = 0.6427876096865393;

/// The metres clear along each look, infinite where nothing was met.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clear {
    pub ahead: f64,
    pub left: f64,
    pub right: f64,
    pub down: f64,
    pub up: f64,
}

impl Default for Clear {
    fn default() -> Self {
        Self {
            ahead: f64::INFINITY,
            left: f64::INFINITY,
            right: f64::INFINITY,
            down: f64::INFINITY,
            up: f64::INFINITY,
        }
    }
}

/// Throttle, pitch, roll and yaw, and whether a gun along the nose bears on the enemy.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stick {
    pub throttle: f64,
    pub pitch: f64,
    pub roll: f64,
    pub yaw: f64,
    pub bears: bool,
}

/// One pilot's flight so far.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pilot {
    heli: bool,
    ground: f64,
    last: Option<f64>,
    lift: f64,
    pull: f64,
    /// The side being passed on: -1 left, 1 right, 0 none.
    side: f64,
    reach: f64,
    /// Metres a second along the nose and to the right, as last looked.
    along: f64,
    across: f64,
    pub clear: Clear,
}

/// The engine's `angle_difference`.
fn angle_difference(from: f64, to: f64) -> f64 {
    let difference = (to - from) % TAU;
    (2.0 * difference) % TAU - difference
}

fn wide(v: Vec3) -> (f64, f64, f64) {
    (f64::from(v.x), f64::from(v.y), f64::from(v.z))
}

fn unit(v: f64) -> f64 {
    clampf(v, -1.0, 1.0)
}

impl Pilot {
    pub fn new(heli: bool, ground: f64) -> Self {
        Self {
            heli,
            ground,
            ..Self::default()
        }
    }

    /// The ends of the looks from `at`: ahead, ahead to the left and right, down and up.
    pub fn looks(&mut self, at: &Xform, velocity: Vec3) -> [Vec3; 5] {
        let level = |y: f64| if self.heli { 0.0 } else { y };
        let (mut x, y, mut z) = wide(velocity);
        let (nose, right) = (crate::forward_of(at), crate::right_of(at));
        self.along = x * f64::from(nose.x) + z * f64::from(nose.z);
        self.across = x * f64::from(right.x) + z * f64::from(right.z);
        let mut y = level(y);
        let speed = (x * x + y * y + z * z).sqrt();
        let mut size = speed;
        if speed < 3.0 {
            let forward = wide(nose);
            (x, y, z) = (forward.0, level(forward.1), forward.2);
            size = maxf((x * x + y * y + z * z).sqrt(), 0.001);
        }
        self.reach = if self.heli {
            clampf(speed * HELI_AHEAD, HELI_LEAST, HELI_MOST)
        } else {
            clampf(speed * JET_AHEAD, JET_LEAST, JET_MOST)
        };
        x = x / size * self.reach;
        y = y / size * self.reach;
        z = z / size * self.reach;
        let to = |x: f64, z: f64| at.origin + Vec3::new(x as f32, y as f32, z as f32);
        [
            to(x, z),
            to(x * SIDE_COS + z * SIDE_SIN, z * SIDE_COS - x * SIDE_SIN),
            to(x * SIDE_COS - z * SIDE_SIN, z * SIDE_COS + x * SIDE_SIN),
            at.origin + Vec3::new(0.0, -BELOW, 0.0),
            at.origin + Vec3::new(0.0, ABOVE, 0.0),
        ]
    }

    /// This tick's stick towards `to`; `mode` is nowhere (0), [`GOAL`] or [`ENEMY`].
    pub fn fly(&mut self, at: &Xform, to: Vec3, mode: i64, delta: f64) -> Stick {
        if !(self.clear.ahead < self.reach && self.clear.down > AIRBORNE) {
            self.side = 0.0;
        } else if self.side == 0.0 {
            self.side = if self.clear.left > self.clear.right {
                -1.0
            } else {
                1.0
            };
        }
        if self.heli {
            self.hover(at, to, mode, delta)
        } else {
            self.cruise(at, to, mode, delta)
        }
    }

    fn hover(&mut self, at: &Xform, to: Vec3, mode: i64, delta: f64) -> Stick {
        let (fx, fy, fz) = wide(crate::forward_of(at));
        let y = f64::from(at.origin.y);
        let height = y - self.ground;
        let rise = self
            .last
            .map_or(0.0, |last| (y - last) / maxf(delta, 0.001));
        self.last = Some(y);
        let roofed = self.clear.up < ROOF;
        if height < HOVER * 0.5 && !roofed {
            return Stick {
                throttle: 1.0,
                ..Stick::default()
            };
        }
        if self.side != 0.0 {
            self.lift = height + LIFT - HOVER;
            self.pull = HOLD_FOR;
        } else {
            self.pull = maxf(self.pull - delta, 0.0);
            if self.pull == 0.0 {
                self.lift = maxf(self.lift - SINK * delta, 0.0);
            }
        }
        let mut wish = maxf(HOVER + self.lift, height - self.clear.down + OVER);
        if roofed {
            wish = minf(wish, height - 1.0);
        }
        let throttle = if self.side != 0.0 && !roofed {
            1.0
        } else {
            unit((wish - height) * 0.08 - rise * 0.25)
        };

        let heading = (-fx).atan2(-fz);
        let mut want = heading;
        let mut nose = 0.0;
        let mut lean = 0.0;
        let (lx, _, lz) = wide(to - at.origin);
        let away = (lx * lx + lz * lz).sqrt();
        if mode != 0 {
            let bearing = (-lx).atan2(-lz);
            if away > ORBIT * 1.3 {
                want = bearing;
                nose = -0.25;
            } else if mode == ENEMY {
                want = bearing - FRAC_PI_2;
                nose = -0.08;
            } else if away > 5.0 {
                want = bearing;
            }
        }
        if self.side != 0.0 {
            let back = if self.clear.ahead < NEAR { BACK } else { 0.0 };
            nose = clampf((self.along + back) * BRAKE, -BRAKE_MOST, BRAKE_MOST);
            lean = clampf(self.across * BRAKE, -BRAKE_MOST, BRAKE_MOST);
            if roofed {
                want = heading - self.side * 0.8;
            }
        }
        let turn = angle_difference(heading, want);
        Stick {
            throttle,
            pitch: unit((nose - unit(fy).asin()) * 2.0),
            roll: unit(f64::from(crate::right_of(at).y) - unit(turn) * 0.25 - lean),
            yaw: unit(-turn),
            bears: false,
        }
    }

    fn cruise(&mut self, at: &Xform, to: Vec3, mode: i64, delta: f64) -> Stick {
        let forward = crate::forward_of(at);
        let (fx, fy, fz) = wide(forward);
        let heading = (-fx).atan2(-fz);
        let height = f64::from(at.origin.y) - self.ground;
        let mut want = heading;
        let mut climb = 0.0;
        let mut bears = false;
        if mode != 0 {
            let eye = if mode == ENEMY {
                at.origin + Vec3::new(0.0, 2.0, 0.0)
            } else {
                at.origin
            };
            let line = to - eye;
            let (lx, ly, lz) = wide(line);
            want = (-lx).atan2(-lz);
            if mode == ENEMY {
                climb = ly.atan2((lx * lx + lz * lz).sqrt());
                let size = maxf(f64::from(line.length()), 0.001);
                bears = f64::from(forward.dot(line)) / size > BEARS;
            }
        }
        if height < CRUISE * 0.5 {
            climb = 0.35;
        } else if mode != ENEMY {
            climb = clampf((CRUISE - height) * 0.005, -0.25, 0.25);
        }

        self.pull = if self.side != 0.0 {
            PULL_FOR
        } else {
            maxf(self.pull - delta, 0.0)
        };
        let mut turn = angle_difference(heading, want);
        if self.pull > 0.0 {
            climb = PULL;
            bears = false;
            turn = if self.side == 0.0 || fy < -0.1 {
                0.0
            } else {
                -self.side * 0.6
            };
        } else if self.clear.down > AIRBORNE && self.clear.down < LOW {
            climb = maxf(climb, 0.15);
        }
        let bank = if height > CRUISE * 0.3 || self.side != 0.0 {
            unit(-turn)
        } else {
            0.0
        };
        Stick {
            throttle: 1.0,
            pitch: unit((climb - unit(fy).asin()) * 2.0),
            roll: unit(bank + f64::from(crate::right_of(at).y)),
            yaw: unit(-turn) * 0.3,
            bears,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(y: f32) -> Xform {
        Xform {
            rows: [
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
            ],
            origin: Vec3::new(0.0, y, 0.0),
        }
    }

    const FAR: Vec3 = Vec3::new(0.0, 0.0, -500.0);

    #[test]
    fn a_helicopter_climbs_over_what_is_ahead_and_not_into_a_roof() {
        let mut pilot = Pilot::new(true, 0.0);
        let at = level(45.0);
        let ends = pilot.looks(&at, Vec3::new(0.0, 0.0, -20.0));
        assert_eq!(ends[0], Vec3::new(0.0, 45.0, -80.0));
        let free = pilot.fly(&at, FAR, GOAL, 0.016);
        assert!(free.throttle.abs() < 1e-9 && free.pitch < 0.0);
        pilot.clear.ahead = 50.0;
        let over = pilot.fly(&at, FAR, GOAL, 0.016);
        assert!(over.throttle > 0.9 && over.pitch > 0.0);
        pilot.clear.up = 5.0;
        assert!(pilot.fly(&at, FAR, GOAL, 0.016).throttle < 0.0);
    }

    #[test]
    fn a_jet_breaks_off_and_turns_to_the_clearer_side() {
        let mut pilot = Pilot::new(false, 0.0);
        let at = level(100.0);
        pilot.looks(&at, Vec3::new(0.0, 0.0, -60.0));
        assert!(
            pilot
                .fly(&at, Vec3::new(0.0, 102.0, -500.0), ENEMY, 0.016)
                .bears
        );
        pilot.clear.ahead = 90.0;
        pilot.clear.right = 120.0;
        let off = pilot.fly(&at, FAR, ENEMY, 0.016);
        assert!(!off.bears && off.pitch > 0.9 && off.roll < 0.0);
        // It holds the climb a second after the way is clear.
        pilot.clear = Clear::default();
        assert!(pilot.fly(&at, FAR, ENEMY, 0.5).pitch > 0.9);
        assert!(pilot.fly(&at, FAR, ENEMY, 0.6).pitch < 0.0);
    }

    #[test]
    fn nothing_is_dodged_on_the_ground() {
        let mut pilot = Pilot::new(false, 0.0);
        let at = level(1.0);
        pilot.looks(&at, Vec3::new(0.0, 0.0, -20.0));
        pilot.clear.ahead = 10.0;
        pilot.clear.down = 1.0;
        assert_eq!(pilot.fly(&at, FAR, GOAL, 0.016).pitch, 0.7);
    }
}
