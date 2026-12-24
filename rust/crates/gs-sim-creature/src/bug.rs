//! The insects' pivots (`bug_view.gd`): a tripod walk, feelers, wings and an attack, in radians.

use std::f64::consts::PI;

use gs_sim_hold::{Basis, basis_mul, euler_yxz};
use gs_sim_math::{Vec3, clampf, maxf};

use crate::turn;

/// The script's `Anim`, by number.
pub const WALK: i64 = 1;
pub const RUN: i64 = 2;
pub const ATTACK: i64 = 3;
pub const DEAD: i64 = 4;

/// Per side (left first): three legs, three shins, the feeler, the mandible, the wing.
pub const PER_SIDE: usize = 9;
pub const ABDOMEN: usize = 18;
pub const STINGER: usize = 19;
pub const HEAD: usize = 20;
pub const BODY: usize = 21;
/// How many pivots a pose turns.
pub const PIVOTS: usize = 22;

/// What a bug is doing: the action, seconds into it, the gait's phase and the clock its idle
/// movement runs on.
#[derive(Clone, Copy, Debug)]
pub struct Act {
    pub anim: i64,
    pub t: f64,
    pub phase: f64,
    pub clock: f64,
}

/// Radians per pivot, and what the body moves from its rest.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    pub turns: [Vec3; PIVOTS],
    pub body: Vec3,
}

fn step_fall(fall: f64, to: f64) -> f64 {
    const STEP: f64 = 0.04;
    if (to - fall).abs() <= STEP {
        to
    } else {
        fall + (to - fall).signum() * STEP
    }
}

/// The script's `apply`. [param fall] is how far over a dead bug has gone, and moves a step a call.
#[must_use]
pub fn pose(act: &Act, fall: &mut f64) -> Pose {
    let mut p = Pose::default();
    let moving = matches!(act.anim, WALK | RUN);
    let dead = act.anim == DEAD;
    let amp = if act.anim == WALK { 0.35 } else { 0.5 };
    let attack = if act.anim == ATTACK {
        (clampf(act.t / 0.7, 0.0, 1.0) * PI).sin()
    } else {
        0.0
    };
    *fall = step_fall(*fall, if dead { 1.0 } else { 0.0 });
    let fall = *fall;
    for (side, turns) in p.turns[..ABDOMEN]
        .as_chunks_mut::<PER_SIDE>()
        .0
        .iter_mut()
        .enumerate()
    {
        let left = side == 0;
        let out = if left { -1.0 } else { 1.0 };
        for k in 0..3 {
            if dead {
                turns[k] = turn(0.0, 0.0, out * fall * 0.9);
                turns[3 + k] = turn(fall * 1.2, 0.0, 0.0);
                continue;
            }
            // Alternating tripod: legs 1 and 3 on one side move with leg 2 on the other.
            let tri = if (k % 2 == 0) == left { 0.0 } else { PI };
            let (swing, lift) = if moving {
                (
                    (act.phase + tri).sin() * amp,
                    maxf(0.0, (act.phase + tri).cos()) * amp * 0.8,
                )
            } else {
                (0.0, 0.0)
            };
            turns[k] = turn(swing * 0.6, 0.0, out * lift * 0.5);
            turns[3 + k] = turn(lift * 0.4, 0.0, 0.0);
        }
        let lag = if left { 1.0 } else { 0.0 };
        turns[6] = turn(
            (act.clock * 3.0 + lag).sin() * 0.12 + attack * 0.4,
            0.0,
            0.0,
        );
        turns[7] = turn(0.0, out * (0.15 - attack * 0.6), 0.0);
        let beat = if dead { 0.0 } else { 0.55 };
        turns[8] = turn(0.0, 0.0, -out * (act.clock * 48.0).sin() * beat);
    }
    p.turns[ABDOMEN] = turn(0.12 * (act.clock * 1.5).sin() - attack * 0.5, 0.0, 0.0);
    p.turns[STINGER] = turn(-attack * 0.5, 0.0, 0.0);
    p.turns[HEAD] = turn(attack * 0.5 + (act.clock * 1.2).sin() * 0.04, 0.0, 0.0);
    p.turns[BODY] = turn(-attack * 0.35, 0.0, fall * PI);
    let bob = if moving {
        act.phase.sin().abs() * 0.04
    } else {
        (act.clock * 2.0).sin() * 0.01
    };
    p.body = turn(0.0, bob - fall * 0.3, 0.0);
    p
}

/// A pivot's basis: its rest, turned.
#[must_use]
pub fn turned(rest: &Basis, by: Vec3) -> Basis {
    basis_mul(rest, &euler_yxz(by))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn act(anim: i64) -> Act {
        Act {
            anim,
            t: 0.35,
            phase: 0.5,
            clock: 0.0,
        }
    }

    #[test]
    fn legs_walk_as_two_tripods() {
        let p = pose(&act(WALK), &mut 0.0);
        let right = PER_SIDE;
        assert_eq!(p.turns[0].x, p.turns[2].x);
        assert_eq!(p.turns[0].x, p.turns[right + 1].x);
        assert!(p.turns[0].x > 0.0 && p.turns[right].x < 0.0);
    }

    #[test]
    fn an_attack_closes_the_mandibles_and_curls_the_sting() {
        let p = pose(&act(ATTACK), &mut 0.0);
        assert_eq!(p.turns[STINGER].x, -0.5);
        assert!(p.turns[7].y > 0.4);
        assert_eq!(p.turns[7].y, -p.turns[PER_SIDE + 7].y);
    }

    #[test]
    fn a_dead_bug_rolls_over_a_step_at_a_time() {
        let mut fall = 0.0;
        let _ = pose(&act(DEAD), &mut fall);
        assert_eq!(fall, 0.04);
        for _ in 0..30 {
            let _ = pose(&act(DEAD), &mut fall);
        }
        let p = pose(&act(DEAD), &mut fall);
        assert_eq!(fall, 1.0);
        assert_eq!(p.turns[BODY].z, std::f32::consts::PI);
        assert_eq!(p.turns[8].z, 0.0);
    }
}
