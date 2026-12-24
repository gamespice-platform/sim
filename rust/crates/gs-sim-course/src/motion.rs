//! The parts of a course that hang from a piece and move by themselves, to the bit of the script (mg-wipeout's
//! `spinner_angle`, `pendulum_angle`, `pusher_transform` and a belt's slats): each a pure function of the seconds.

use gs_sim_math::{Vec3, Xform, clampf};
use std::f64::consts::TAU;

use crate::add;
use crate::deck::{UP, deg_to_rad, fposmod};

/// The share of a cycle a ram takes to come out, and the most it takes to go back.
const RAM_OUT: f64 = 0.08;
const RAM_BACK: f64 = 0.2;

/// What a part does with the time. Angles are degrees, a phase is a share of the period (a spinner's is degrees).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Motion {
    /// Turns round its own up.
    Spinner { speed: f64, phase: f64 },
    /// Swings round its own Z.
    Pendulum { swing: f64, period: f64, phase: f64 },
    /// Comes out along -Z of its yaw, holds, and goes back.
    Pusher {
        at: Vec3,
        yaw: f64,
        reach: f64,
        period: f64,
        phase: f64,
        duty: f64,
    },
}

/// The engine's `smoothstep(0.0, 1.0, s)`.
#[inline]
fn ease(s: f64) -> f64 {
    let s = clampf(s, 0.0, 1.0);
    s * s * (3.0 - 2.0 * s)
}

/// How far out a ram is, 0 at rest and 1 at full reach.
fn extension(t: f64, period: f64, phase: f64, duty: f64) -> f64 {
    let u = fposmod(t / period + phase, 1.0);
    let duty = clampf(duty, 0.1, 0.8);
    if u < RAM_OUT {
        return ease(u / RAM_OUT);
    }
    if u < duty {
        return 1.0;
    }
    let back = RAM_BACK.min(1.0 - duty);
    if u < duty + back {
        return 1.0 - ease((u - duty) / back);
    }
    0.0
}

/// Where a part is: turned by Euler angles, or placed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pose {
    Turned(Vec3),
    Placed(Xform),
}

impl Motion {
    pub fn at(&self, t: f64) -> Pose {
        match *self {
            Self::Spinner { speed, phase } => {
                Pose::Turned(Vec3::new(0.0, deg_to_rad(phase + speed * t) as f32, 0.0))
            }
            Self::Pendulum {
                swing,
                period,
                phase,
            } => {
                let angle = deg_to_rad(swing) * (TAU * (t / period + phase)).sin();
                Pose::Turned(Vec3::new(0.0, 0.0, angle as f32))
            }
            Self::Pusher {
                at,
                yaw,
                reach,
                period,
                phase,
                duty,
            } => {
                let turn = Xform::from_axis_angle(UP, deg_to_rad(yaw) as f32);
                let out = extension(t, period, phase, duty) * reach;
                let origin = add(at, turn.basis_xform(Vec3::new(0.0, 0.0, -out as f32)));
                Pose::Placed(Xform {
                    rows: turn.rows,
                    origin,
                })
            }
        }
    }
}

/// The slats of a belt `length` long and `height` high that runs at `speed`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slats {
    pub height: f64,
    pub length: f64,
    pub speed: f64,
    pub count: usize,
}

impl Slats {
    pub fn at(&self, t: f64) -> impl Iterator<Item = Vec3> + use<> {
        let Self {
            height,
            length,
            speed,
            count,
        } = *self;
        let spacing = length / count.max(1) as f64;
        let run = fposmod(speed * t, spacing);
        (0..count).map(move |i| {
            let along = -length * 0.5 + i as f64 * spacing - run + length * 0.5;
            let z = fposmod(along, length) - length * 0.5;
            Vec3::new(0.0, (height * 0.5 + 0.03) as f32, z as f32)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ram_comes_out_holds_and_goes_home() {
        let out = |t| extension(t, 1.0, 0.0, 0.35);
        assert_eq!(out(0.0), 0.0);
        assert_eq!(out(0.04), 0.5);
        assert_eq!(out(0.2), 1.0);
        assert!(out(0.5) > 0.0 && out(0.5) < 1.0);
        assert_eq!(out(0.9), 0.0);
    }

    #[test]
    fn a_ram_reaches_along_its_own_forward() {
        let ram = Motion::Pusher {
            at: Vec3::new(1.0, 2.0, 3.0),
            yaw: 0.0,
            reach: 4.0,
            period: 1.0,
            phase: 0.0,
            duty: 0.35,
        };
        let Pose::Placed(at) = ram.at(0.2) else {
            panic!("a ram is placed");
        };
        assert_eq!(at.origin, Vec3::new(1.0, 2.0, -1.0));
    }

    #[test]
    fn a_pendulum_hangs_straight_at_the_start_of_its_swing() {
        let arm = Motion::Pendulum {
            swing: 60.0,
            period: 2.0,
            phase: 0.0,
        };
        assert_eq!(arm.at(0.0), Pose::Turned(Vec3::default()));
    }

    #[test]
    fn slats_stay_on_the_belt_and_apart() {
        let belt = Slats {
            height: 1.0,
            length: 6.0,
            speed: 2.5,
            count: 4,
        };
        let at: Vec<Vec3> = belt.at(1.3).collect();
        assert_eq!(at.len(), 4);
        assert!(at.iter().all(|p| p.z >= -3.0 && p.z <= 3.0));
        assert!((at[0].z - at[1].z).abs() > 1.0);
        let none = Slats { count: 0, ..belt };
        assert_eq!(none.at(1.0).count(), 0);
    }
}
