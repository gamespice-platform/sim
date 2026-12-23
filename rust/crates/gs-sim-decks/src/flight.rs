//! The helicopter's five forces, one tick of one machine: `sc_copter.gd` `_drive` with its `_apply_*`.

use crate::Vec2;
use gs_sim_math::{Vec3, Xform, clampf, maxf, minf};

/// `ScCopter`'s constants.
const LEVEL_GAIN: f64 = 26.0;
const LEVEL_DAMPING: f64 = 7.5;
const CYCLIC_TIP: f64 = 0.34;
const LATERAL_DAMPING: f64 = 1.15;

const UP: Vec3 = Vec3::new(0.0, 1.0, 0.0);

/// What [`fly`] answers: over its ceiling, on its back.
pub const OVER_CEILING: i32 = 1;
pub const INVERTED: i32 = 2;

/// One call on the body, in the script's order. They are never summed here: the engine rounds after each.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Force(Vec3),
    Torque(Vec3),
}

/// A machine and what its pilot asks of it.
#[derive(Clone, Copy, Debug)]
pub struct Flight {
    pub at: Xform,
    pub velocity: Vec3,
    pub spin: Vec3,
    /// The body's own mass, before the script's floor of one.
    pub mass: f64,
    pub throttle: f64,
    pub brake: f64,
    pub cyclic: Vec2,
    pub steering: f64,
    pub lift_ratio: f64,
    pub gravity: f64,
    pub top_speed: f64,
    /// Metres; zero for none.
    pub ceiling: f64,
    pub engine_force: f64,
    pub delta: f64,
}

/// A column of the basis: `basis.x`, `basis.y`, `basis.z`.
fn column(at: &Xform, axis: usize) -> Vec3 {
    let pick = |r: Vec3| match axis {
        0 => r.x,
        1 => r.y,
        _ => r.z,
    };
    Vec3::new(pick(at.rows[0]), pick(at.rows[1]), pick(at.rows[2]))
}

fn flat(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

/// Every force and torque of the tick, handed to `act` one by one; answers [`OVER_CEILING`] and [`INVERTED`].
pub fn fly(f: &Flight, mut act: impl FnMut(Act)) -> i32 {
    let mass = maxf(f.mass, 1.0);
    let over = lift(f, mass * f.gravity, &mut act);
    cyclic(f, mass, &mut act);
    yaw(f, &mut act);
    let inverted = level(f, &mut act);
    damp(f, mass, &mut act);
    i32::from(over) * OVER_CEILING + i32::from(inverted) * INVERTED
}

fn lift(f: &Flight, weight: f64, act: &mut impl FnMut(Act)) -> bool {
    let collective = clampf(f.throttle, -1.0, 1.0);
    let mut factor = 1.0 + collective * (maxf(f.lift_ratio, 1.01) - 1.0);
    if f.brake > 0.0 {
        factor *= clampf(1.0 - f.brake, 0.0, 1.0);
    }
    factor = maxf(factor, 0.0);
    let over = f.ceiling > 0.0 && f64::from(f.at.origin.y) > f.ceiling;
    if over {
        factor = minf(factor, 1.0);
        if f.velocity.y > 0.0 {
            factor = minf(factor, 0.55);
        }
    }
    act(Act::Force(UP.scale(weight).scale(factor)));
    over
}

fn cyclic(f: &Flight, mass: f64, act: &mut impl FnMut(Act)) {
    if f64::from(f.cyclic.length()) < 0.01 {
        return;
    }
    let ahead = flat(-column(&f.at, 2));
    if f64::from(ahead.length()) < 0.001 {
        return;
    }
    let ahead = ahead.normalized();
    let push = f64::from(f.cyclic.y);
    if f64::from(flat(f.velocity).dot(ahead)) < f.top_speed || push < 0.0 {
        act(Act::Force(ahead.scale(push).scale(f.engine_force)));
    }
    act(Act::Torque(
        column(&f.at, 0)
            .scale(push)
            .scale(CYCLIC_TIP)
            .scale(mass)
            .scale(3.2),
    ));
}

fn yaw(f: &Flight, act: &mut impl FnMut(Act)) {
    if f.steering.abs() < 0.0001 {
        return;
    }
    let wanted = -f.steering / maxf(f.delta, 0.0001);
    let change = wanted - f64::from(f.spin.y);
    act(Act::Torque(
        UP.scale(clampf(change, -6.0, 6.0))
            .scale(f.mass)
            .scale(0.45),
    ));
}

fn level(f: &Flight, act: &mut impl FnMut(Act)) -> bool {
    let up = column(&f.at, 1);
    let axis = up.cross(UP);
    let inverted = up.dot(UP) < 0.0;
    if f64::from(axis.length()) < 0.0001 {
        if inverted {
            act(Act::Torque(
                column(&f.at, 0).scale(LEVEL_GAIN).scale(f.mass).scale(0.4),
            ));
        }
        return inverted;
    }
    let angle = f64::from(up.angle_to(UP));
    act(Act::Torque(
        axis.normalized()
            .scale(angle)
            .scale(LEVEL_GAIN)
            .scale(f.mass)
            .scale(0.4),
    ));
    act(Act::Torque(
        (-flat(f.spin))
            .scale(LEVEL_DAMPING)
            .scale(f.mass)
            .scale(0.4),
    ));
    inverted
}

fn damp(f: &Flight, mass: f64, act: &mut impl FnMut(Act)) {
    let right = flat(column(&f.at, 0));
    if f64::from(right.length()) < 0.001 {
        return;
    }
    let right = right.normalized();
    let sideways = f64::from(f.velocity.dot(right));
    act(Act::Force(
        (-right)
            .scale(sideways)
            .scale(LATERAL_DAMPING)
            .scale(mass)
            .scale(f.delta)
            .scale(60.0),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hover() -> Flight {
        let x = Vec3::new(1.0, 0.0, 0.0);
        let z = Vec3::new(0.0, 0.0, 1.0);
        Flight {
            at: Xform {
                rows: [x, UP, z],
                origin: Vec3::new(0.0, 10.0, 0.0),
            },
            velocity: Vec3::new(0.0, 0.0, 0.0),
            spin: Vec3::new(0.0, 0.0, 0.0),
            mass: 100.0,
            throttle: 0.0,
            brake: 0.0,
            cyclic: Vec2::default(),
            steering: 0.0,
            lift_ratio: 1.5,
            gravity: 10.0,
            top_speed: 20.0,
            ceiling: 0.0,
            engine_force: 500.0,
            delta: 1.0 / 60.0,
        }
    }

    fn acts(f: &Flight) -> (Vec<Act>, i32) {
        let mut all = Vec::new();
        let flags = fly(f, |a| all.push(a));
        (all, flags)
    }

    #[test]
    fn a_level_hover_carries_its_weight() {
        let (all, flags) = acts(&hover());
        assert_eq!(all[0], Act::Force(Vec3::new(0.0, 1000.0, 0.0)));
        assert_eq!(flags, 0);
        // Upright: no levelling, only the damping's zero.
        assert_eq!(all.len(), 2);
    }

    #[test]
    fn over_the_ceiling_a_climb_is_cut() {
        let mut f = hover();
        f.ceiling = 5.0;
        f.throttle = 1.0;
        f.velocity.y = 2.0;
        let (all, flags) = acts(&f);
        assert_eq!(flags, OVER_CEILING);
        assert_eq!(all[0], Act::Force(UP.scale(1000.0).scale(0.55)));
    }

    #[test]
    fn on_its_back_it_is_tipped_over_its_side() {
        let mut f = hover();
        f.at.rows[1] = Vec3::new(0.0, -1.0, 0.0);
        let (all, flags) = acts(&f);
        assert_eq!(flags, INVERTED);
        assert!(matches!(all[1], Act::Torque(t) if t.x > 0.0));
    }

    #[test]
    fn at_top_speed_only_the_tip_is_left() {
        let mut f = hover();
        f.cyclic = Vec2::new(0.0, 1.0);
        let (slow, _) = acts(&f);
        assert_eq!(slow[1], Act::Force(Vec3::new(0.0, 0.0, -500.0)));
        f.velocity.z = -30.0;
        let (fast, _) = acts(&f);
        assert_eq!(fast.len(), slow.len() - 1);
    }
}
