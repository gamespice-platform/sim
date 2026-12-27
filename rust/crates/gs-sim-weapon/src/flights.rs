//! One projectile's tick before and after its sweep, as Fatal Contact's `fc_projectiles.gd` flies it: age, fuse,
//! gravity, damping and the step. Vectors are f32 and factors f64, in the script's order, so both land on the same bits.

use crate::bullet::{V3, add, dot, length, neg, normalized, scale, sub};

/// A rocket or a grenade in flight.
#[derive(Clone, Copy, Debug, Default)]
pub struct Flight {
    pub position: V3,
    pub velocity: V3,
    pub age: i64,
    /// Ticks until it goes off by itself; 0 for one that goes off on contact.
    pub fuse: i64,
    pub life: i64,
    pub gravity_scale: f64,
    pub resting: bool,
    pub bounces: i64,
}

/// What a projectile does this tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Move {
    /// Goes off where it is.
    Due,
    /// Lies still, or rides on a body.
    Rest,
    /// Has no speed: nothing to sweep.
    Still,
    /// Sweeps `distance` along `direction` and, clear, moves by `step`.
    Fly {
        step: V3,
        direction: V3,
        distance: f64,
    },
}

/// How a fused projectile bounces and stops: `sv_grenade_*`, or the script's constants without them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounce {
    /// Speed kept into the surface.
    pub bounce: f64,
    /// Speed kept along it.
    pub friction: f64,
    /// Below this after a bounce off a floor, it stops.
    pub rest_speed: f64,
    /// Bounces before it stops anywhere; 0 for no limit.
    pub max_bounces: i64,
    /// Meeting a floor slower than this into it, it rolls instead of bouncing; 0 for never.
    pub roll_impact: f64,
    /// Speed a rolling contact keeps along the floor.
    pub roll_keep: f64,
}

impl Default for Bounce {
    fn default() -> Self {
        Bounce {
            bounce: 0.35,
            friction: 0.7,
            rest_speed: 1.2,
            max_bounces: 12,
            roll_impact: 0.0,
            roll_keep: 0.93,
        }
    }
}

/// Up enough to be a floor.
const FLOOR: f64 = 0.7;
/// A rolling one slower than this stops.
const ROLL_STOP: f64 = 0.5;
/// How far off the floor a rolling one is left: small, so it does not visibly hop.
const ROLL_LIFT: f64 = 0.04;

impl Flight {
    /// The world is in its way at `point`: it stops there with `sticks`, else bounces off, and stops on a floor once it is
    /// slow or anywhere once it has bounced enough. It is left just off the surface, so its next sweep starts outside.
    pub fn touch(&mut self, point: V3, normal: V3, radius: f64, sticks: bool, rules: &Bounce) {
        let normal = if f64::from(dot(normal, normal)) < 0.0001 {
            neg(normalized(self.velocity))
        } else {
            normal
        };
        self.position = add(point, scale(normal, radius.max(0.02)));
        let closing = -f64::from(dot(self.velocity, normal));
        if !sticks && f64::from(normal[1]) > FLOOR && closing >= 0.0 && closing < rules.roll_impact
        {
            self.position = add(point, scale(normal, ROLL_LIFT));
            let into = scale(normal, f64::from(dot(self.velocity, normal)));
            self.velocity = scale(sub(self.velocity, into), rules.roll_keep);
            if f64::from(length(self.velocity)) >= ROLL_STOP {
                return;
            }
        } else if !sticks {
            self.bounces += 1;
            let into = scale(normal, f64::from(dot(self.velocity, normal)));
            self.velocity = sub(
                scale(sub(self.velocity, into), rules.friction),
                scale(into, rules.bounce),
            );
            let slow =
                f64::from(normal[1]) > FLOOR && f64::from(length(self.velocity)) < rules.rest_speed;
            if !slow && (rules.max_bounces < 1 || self.bounces < rules.max_bounces) {
                return;
            }
        }
        self.velocity = [0.0; 3];
        self.resting = true;
    }

    /// Ages it and brings its velocity up to this tick. `damp` is the factor a fused one keeps.
    pub fn begin(&mut self, delta: f64, gravity: f64, damp: f64) -> Move {
        self.age += 1;
        if self.due() {
            return Move::Due;
        }
        if self.resting {
            return Move::Rest;
        }
        if self.gravity_scale > 0.0 {
            let fall = gravity * self.gravity_scale * delta;
            self.velocity[1] = (f64::from(self.velocity[1]) - fall) as f32;
        }
        if self.fuse > 0 {
            self.velocity = self.velocity.map(|v| v * damp as f32);
        }
        let step = self.velocity.map(|v| v * delta as f32);
        let distance = length(step);
        if distance <= 0.0 {
            return Move::Still;
        }
        Move::Fly {
            step,
            direction: step.map(|v| v / distance),
            distance: f64::from(distance),
        }
    }

    /// The step of a sweep that met nothing.
    pub fn advance(&mut self, step: V3) {
        self.position = add(self.position, step);
    }

    pub fn life_over(&self) -> bool {
        self.age >= self.life
    }

    /// A fuse that ran out, or a grenade cooked past its fuse: no fuse and no speed.
    fn due(&self) -> bool {
        if self.fuse > 0 {
            return self.age >= self.fuse;
        }
        self.age <= 1 && self.velocity == [0.0; 3]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_floor_contact_rolls_without_counting_a_bounce() {
        let rules = Bounce {
            roll_impact: 2.5,
            ..Bounce::default()
        };
        let mut f = Flight {
            velocity: [3.0, -1.0, 0.0],
            ..Flight::default()
        };
        f.touch([0.0; 3], [0.0, 1.0, 0.0], 0.12, false, &rules);
        assert!(!f.resting && f.bounces == 0 && f.velocity[1] == 0.0 && f.velocity[0] > 2.7);
        f.velocity = [0.3, -1.0, 0.0];
        f.touch([0.0; 3], [0.0, 1.0, 0.0], 0.12, false, &rules);
        assert!(f.resting);
    }

    const DT: f64 = 1.0 / 66.0;

    fn rocket() -> Flight {
        Flight {
            velocity: [0.0, 0.0, -44.0],
            life: 100,
            ..Flight::default()
        }
    }

    #[test]
    fn a_rocket_flies_straight() {
        let mut f = rocket();
        let Move::Fly {
            step,
            direction,
            distance,
        } = f.begin(DT, 22.0, 0.5)
        else {
            panic!("it flies");
        };
        assert_eq!(direction, [0.0, 0.0, -1.0]);
        assert!((distance - 44.0 * DT).abs() < 1e-6);
        // Damping is a grenade's.
        assert_eq!(f.velocity, [0.0, 0.0, -44.0]);
        f.advance(step);
        assert_eq!(f.position, step);
    }

    #[test]
    fn a_grenade_falls_and_slows_until_its_fuse() {
        let mut f = Flight {
            fuse: 3,
            gravity_scale: 1.0,
            ..rocket()
        };
        assert!(matches!(f.begin(DT, 22.0, 0.5), Move::Fly { .. }));
        assert_eq!(f.velocity[2], -22.0);
        assert_eq!(f.velocity[1], (0.0 - 22.0 * DT) as f32 * 0.5);
        assert!(matches!(f.begin(DT, 22.0, 1.0), Move::Fly { .. }));
        assert_eq!(f.begin(DT, 22.0, 1.0), Move::Due);
    }

    #[test]
    fn one_cooked_in_the_hand_is_due_at_once() {
        let mut f = Flight {
            life: 100,
            ..Flight::default()
        };
        assert_eq!(f.begin(DT, 22.0, 1.0), Move::Due);
    }

    #[test]
    fn a_floor_takes_speed_until_it_rests() {
        let rules = Bounce::default();
        let mut f = Flight {
            velocity: [4.0, -10.0, 0.0],
            ..rocket()
        };
        f.touch([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], 0.1, false, &rules);
        assert_eq!(f.position, [1.0, 0.1, 0.0]);
        assert_eq!(f.velocity, [4.0 * 0.7, 10.0 * 0.35, 0.0]);
        assert!(!f.resting && f.bounces == 1);
        f.velocity = [0.5, -1.0, 0.0];
        f.touch([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], 0.1, false, &rules);
        assert!(f.resting && f.velocity == [0.0; 3] && f.bounces == 2);
    }

    #[test]
    fn a_wall_stops_only_by_count_and_a_sticky_at_once() {
        let (point, wall) = ([0.0; 3], [0.0, 0.0, 1.0]);
        let mut rules = Bounce {
            max_bounces: 0,
            ..Bounce::default()
        };
        let slow = Flight {
            velocity: [0.0, 0.0, -0.5],
            ..rocket()
        };
        let mut f = slow;
        f.touch(point, wall, 0.0, false, &rules);
        assert!(!f.resting);
        // The least it is held off by, for one with no radius.
        assert_eq!(f.position, [0.0, 0.0, 0.02]);
        rules.max_bounces = 2;
        f.touch(point, wall, 0.0, false, &rules);
        assert!(f.resting);
        let mut f = slow;
        // No normal: it is held off back the way it came.
        f.touch(point, [0.0; 3], 0.5, true, &rules);
        assert!(f.resting && f.bounces == 0 && f.position == [0.0, 0.0, 0.5]);
    }

    #[test]
    fn a_resting_one_only_ages() {
        let mut f = Flight {
            resting: true,
            fuse: 90,
            life: 2,
            gravity_scale: 1.0,
            ..Flight::default()
        };
        assert_eq!(f.begin(DT, 22.0, 1.0), Move::Rest);
        assert_eq!(f.velocity, [0.0; 3]);
        assert!(!f.life_over());
        f.begin(DT, 22.0, 1.0);
        assert!(f.life_over());
    }

    #[test]
    fn one_without_speed_is_not_swept() {
        let mut f = Flight {
            age: 5,
            life: 100,
            ..Flight::default()
        };
        assert_eq!(f.begin(DT, 22.0, 1.0), Move::Still);
    }
}
