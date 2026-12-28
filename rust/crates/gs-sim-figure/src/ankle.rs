//! A shoe's turn off its shin, held within what an ankle bends: the shoes' bones hang off the root,
//! so any pose that turns a shin without its shoe shears the ankle's skin into a spike.

use crate::{FloorLeg, Legs, Pose, basis_rotation, chain_pose, quat_inverse};
use gs_sim_math::{Quat, clampf, quat_mul, quat_normalized, quat_slerp};

/// Degrees a shoe turns off its shin before the kit's ankle skin starts to shear.
pub const ANKLE_DEG: f64 = 42.0;
/// Seconds the hold eases in as the legs leave the ground.
const EASE: f64 = 0.1;
/// And out as they come back: a landing's clip and floor IK fold the ankle most in its first 0.3 s.
const EASE_OUT: f64 = 0.4;

/// Degrees a second a shoe turns off its shin at most while held: a clip whose shoe is near half a turn off
/// flips the side it is held on from one frame to the next.
const RATE_DEG: f64 = 600.0;

const NO_TURN: Quat = [0.0, 0.0, 0.0, 1.0];

/// `turn` held to `limit` radians about its own axis; a `limit` of 0 or less holds nothing.
pub fn held(turn: Quat, limit: f64) -> Quat {
    let turn = quat_normalized(turn);
    let turn = if turn[3] < 0.0 {
        turn.map(|c| -c)
    } else {
        turn
    };
    let angle = 2.0 * clampf(f64::from(turn[3]), -1.0, 1.0).acos();
    if limit <= 0.0 || angle <= limit {
        return turn;
    }
    quat_slerp(NO_TURN, turn, (limit / angle) as f32)
}

/// [`held`], but a turn nearly half way round is held on the side `from` is on.
fn held_near(turn: Quat, limit: f64, from: Quat) -> Quat {
    let short = held(turn, limit);
    if degrees(turn) < 130.0 || limit <= 0.0 {
        return short;
    }
    let other = quat_inverse(short);
    let off = |q: Quat| degrees(quat_mul(quat_inverse(from), q));
    if off(other) < off(short) {
        other
    } else {
        short
    }
}

/// `from` turned toward `to`, `most` radians at most.
fn toward(from: Quat, to: Quat, most: f64) -> Quat {
    let step = held(quat_mul(quat_inverse(from), to), most.max(1e-6));
    quat_normalized(quat_mul(from, step))
}

/// The degrees `turn` is.
fn degrees(turn: Quat) -> f64 {
    2.0 * clampf(f64::from(turn[3].abs()), 0.0, 1.0)
        .acos()
        .to_degrees()
}

/// The hold's ease and each shoe's turn off its shin as held.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ankles {
    weight: f64,
    turns: [Quat; 2],
}

impl Legs {
    /// Before the wall IK and the turn limits: eases the hold (`free`: the legs are on a wall or in
    /// the air) and turns each shoe toward the pose's turn off its shin, held to `limit` radians.
    pub fn read_ankles<P: Pose>(&mut self, p: &P, free: bool, limit: f64, dt: f64) {
        let to = if free && limit > 0.0 { 1.0 } else { 0.0 };
        let a = &mut self.ankles;
        let fresh = a.weight <= 0.0;
        a.weight = clampf(
            a.weight + clampf(to - a.weight, -dt / EASE_OUT, dt / EASE),
            0.0,
            1.0,
        );
        if a.weight <= 0.0 {
            return;
        }
        let limit = if to > 0.0 { limit } else { 0.0 };
        // Let go faster as the hold eases out, so it ends on the pose.
        let most = RATE_DEG.to_radians() * dt / if to > 0.0 { 1.0 } else { a.weight };
        for (leg, turn) in self.floor_legs.iter().zip(&mut a.turns) {
            let shin = basis_rotation(&chain_pose(p, &leg.chain_lower));
            let posed = turn_off(p, leg, shin);
            if fresh {
                *turn = posed;
            }
            *turn = toward(*turn, held_near(posed, limit, *turn), most);
        }
    }

    /// After them: each shoe back at its turn off the shin as drawn now.
    pub fn hold_ankles<P: Pose>(&self, p: &mut P) {
        let a = &self.ankles;
        if a.weight <= 0.0 {
            return;
        }
        for (leg, turn) in self.floor_legs.iter().zip(&a.turns) {
            let shin = basis_rotation(&chain_pose(p, &leg.chain_lower));
            let parent = basis_rotation(&chain_pose(p, &leg.chain_foot));
            let want = quat_mul(quat_mul(shin, *turn), leg.end_turn);
            let q = quat_normalized(quat_mul(quat_inverse(parent), want));
            p.set_rot(leg.foot, quat_slerp(p.rot(leg.foot), q, a.weight as f32));
        }
    }
}

fn turn_off<P: Pose>(p: &P, leg: &FloorLeg, shin: Quat) -> Quat {
    let parent = basis_rotation(&chain_pose(p, &leg.chain_foot));
    let shoe = quat_mul(parent, p.rot(leg.foot));
    quat_mul(
        quat_mul(quat_inverse(shin), shoe),
        quat_inverse(leg.end_turn),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Bones;
    use gs_sim_math::Vec3;

    fn about_x(deg: f64) -> Quat {
        let half = (deg.to_radians() * 0.5) as f32;
        [half.sin(), 0.0, 0.0, half.cos()]
    }

    fn shoe_off(p: &Bones, leg: &FloorLeg) -> f64 {
        degrees(turn_off(
            p,
            leg,
            basis_rotation(&chain_pose(p, &leg.chain_lower)),
        ))
    }

    #[test]
    fn a_turn_is_held_to_its_limit() {
        let limit = 40f64.to_radians();
        assert!((degrees(held(about_x(120.0), limit)) - 40.0).abs() < 0.1);
        assert!((degrees(held(about_x(-30.0), limit)) - 30.0).abs() < 0.1);
        assert!((degrees(held(about_x(120.0), 0.0)) - 120.0).abs() < 0.1);
    }

    /// The root (0), a thigh and shin (1, 2) turned 100 degrees after the clip, the shoe (3) on the root.
    #[test]
    fn a_shoe_goes_with_its_shin_off_the_ground_only() {
        let mut p = Bones {
            parent: vec![-1, 0, 1, 0],
            rot: vec![NO_TURN; 4],
            pos: vec![Vec3::default(); 4],
        };
        let mut legs = Legs::default();
        legs.floor_legs.push(FloorLeg {
            upper: 1,
            lower: 2,
            chain_upper: vec![0, 1],
            chain_lower: vec![0, 1, 2],
            foot: 3,
            chain_foot: vec![0],
            end_turn: about_x(90.0),
            ..FloorLeg::default()
        });
        let leg = legs.floor_legs[0].clone();
        let limit = 40f64.to_radians();
        p.rot[3] = about_x(90.0);
        legs.read_ankles(&p, false, limit, 0.2);
        p.rot[2] = about_x(100.0);
        legs.hold_ankles(&mut p);
        assert!((shoe_off(&p, &leg) - 100.0).abs() < 0.1);
        // Already 100 off its shin as the pose came in: held to the limit there too.
        legs.read_ankles(&p, true, limit, 0.2);
        p.rot[2] = about_x(20.0);
        legs.hold_ankles(&mut p);
        assert!((shoe_off(&p, &leg) - 40.0).abs() < 0.1);
    }

    /// A clip's shoe swinging through half a turn: the held shoe never steps past the rate.
    #[test]
    fn a_flipping_shoe_is_held_without_a_pop() {
        let limit = 40f64.to_radians();
        let mut turn = held(about_x(150.0), limit);
        for deg in (150..230).step_by(8) {
            let next = toward(
                turn,
                held_near(about_x(f64::from(deg)), limit, turn),
                RATE_DEG.to_radians() / 60.0,
            );
            assert!(degrees(quat_mul(quat_inverse(turn), next)) < 0.5);
            turn = next;
        }
        let far = toward(turn, about_x(-40.0), 10f64.to_radians());
        assert!((degrees(quat_mul(quat_inverse(turn), far)) - 10.0).abs() < 0.1);
    }
}
