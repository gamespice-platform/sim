//! One arm of `GSPlayerViewArms._reach`: the shoulder stretch (`_extend`), the support hand's slide
//! toward the firing hand (`_slide_to_reach`), the elbow pole kept off the reach line
//! (`_steady_pole`), turned clear of the weapon (`_clear_pole`) or unwound (the support hand letting
//! go), slewed (`_slew_pole`), the two-bone solve and the hand's gap. Spelled in the script's order
//! and precision, so the pose it leaves is the script's to the bit.

use crate::{Aabb, EASE, Xform as ArmXform, arm_depth, deg_to_rad, elbow_for, rotated, scan};
use gs_sim_figure::{Pose, global_pose, two_bone_under};
use gs_sim_math::{Vec3, Xform, clampf, maxf, minf};

/// Stretch the shoulder toward the target (`extend_reach`).
pub const EXTEND: u32 = 1;
/// Slide the target toward [`ArmIn::slide_to`] until the arm reaches (the two-hand support hand).
pub const SLIDE: u32 = 2;
/// Turn the pole clear of the weapon (`_clear_pole`).
pub const CLEAR: u32 = 4;
/// Unwind the turn the arm had (the support hand let go), when [`CLEAR`] is off.
pub const UNWIND: u32 = 8;
/// `hold_clear_turn`.
pub const HOLD_CLEAR_TURN: u32 = 16;

/// `POLE_SIDE_MIN`.
const POLE_SIDE_MIN: f64 = 0.6;
/// `MAX_TURN_STEP`.
const MAX_TURN_STEP: f64 = 4.0;
/// `CROSS_STEP`.
const CROSS_STEP: f64 = 40.0;
/// `HOLD_DEPTH`.
const HOLD_DEPTH: f64 = 0.02;
/// `BURIED_DEPTH`.
const BURIED_DEPTH: f64 = 0.03;
/// `MAX_POLE_STEP`.
const MAX_POLE_STEP: f64 = 25.0;
/// `POLE_ACCEL`.
const POLE_ACCEL: f64 = 3.0;

/// What one arm's reach reads.
#[derive(Clone, Copy, Debug)]
pub struct ArmIn {
    /// Upper arm, forearm, hand end (`_right` / `_left`).
    pub bones: [i32; 3],
    /// `skeleton.global_transform`.
    pub skel: Xform,
    /// Its `affine_inverse()`.
    pub to_skel: Xform,
    /// World to the weapon's anchor, from skeleton space (`_grip.anchor...affine_inverse() * skeleton.global_transform`).
    pub to_anchor: Xform,
    /// The weapon's grown box, or an empty one when the arms are not kept clear.
    pub bounds: Aabb,
    /// The hand target (world); with [`SLIDE`], the start of the slide.
    pub target: Vec3,
    /// The slide's end (world), with [`SLIDE`].
    pub slide_to: Vec3,
    /// The elbow pole before it is steadied (skeleton space).
    pub pole: Vec3,
    /// Down and up of the view, skeleton space.
    pub down: Vec3,
    pub up: Vec3,
    pub flags: u32,
    /// `reach_extend_max`.
    pub extend_max: f64,
    /// The turn (degrees) the arm had (`_turn_right` / `_turn_left`).
    pub prev_turn: f64,
    /// `_last_pole_*` and `_pole_speed_*`.
    pub last_pole: Vec3,
    pub speed: f64,
}

/// What one arm's reach leaves besides the pose.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArmOut {
    /// The metres the shoulder moved (`reach_extended_*`); above 0, the upper arm's position changed.
    pub extended: f64,
    /// The arm's turn (degrees) now.
    pub turn: f64,
    /// `arm_depth_*`.
    pub depth: f64,
    /// The pole used (`_last_pole_*`) and the swing it made (`_pole_speed_*`).
    pub pole: Vec3,
    pub speed: f64,
    /// `hand_gap_*`.
    pub gap: f64,
    /// The hand target reached (world).
    pub target: Vec3,
}

/// The engine's `SIGN`: 0 for 0 (and NaN), unlike `f64::signum`.
#[inline]
fn signf(x: f64) -> f64 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        0.0
    }
}

#[inline]
fn is_finite(v: Vec3) -> bool {
    v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
}

/// `GSHumanoidIk.global_pose_below`: `bone`'s pose walked down from `from`'s, or from the root when `from` is not above it.
pub(crate) fn below<P: Pose>(p: &P, from: i32, from_pose: &Xform, bone: i32) -> Option<Xform> {
    if bone == from {
        return Some(*from_pose);
    }
    if bone < 0 {
        return None;
    }
    below(p, from, from_pose, p.parent(bone)).map(|x| x.mul(&p.pose(bone)))
}

/// The upper arm's, the forearm's and the hand end's poses, one walk down the chain.
fn chain<P: Pose>(p: &P, bones: [i32; 3]) -> (Xform, Xform, Xform) {
    let upper = global_pose(p, bones[0]);
    let lower = below(p, bones[0], &upper, bones[1]).unwrap_or_else(|| global_pose(p, bones[1]));
    let wrist = below(p, bones[1], &lower, bones[2]).unwrap_or_else(|| global_pose(p, bones[2]));
    (upper, lower, wrist)
}

/// `_reach_local`: the arm's length less a centimetre.
pub(crate) fn reach_local<P: Pose>(p: &P, bones: [i32; 3]) -> f64 {
    let (upper, lower, wrist) = chain(p, bones);
    (lower.origin - upper.origin).length() as f64 + (wrist.origin - lower.origin).length() as f64
        - 0.01
}

/// `_extend`.
fn extend<P: Pose>(p: &mut P, a: &ArmIn, target: Vec3) -> f64 {
    if !is_finite(target) {
        return 0.0;
    }
    let to = a.to_skel.xform(target) - global_pose(p, a.bones[0]).origin;
    let mut short = to.length() as f64 - reach_local(p, a.bones);
    // NaN fails too, as the script's `not (short > 0.0)`.
    if short.is_nan() || short <= 0.0 {
        return 0.0;
    }
    if a.extend_max > 0.0 {
        short = minf(short, a.extend_max);
    }
    let parent = p.parent(a.bones[0]);
    let basis = if parent >= 0 {
        global_pose(p, parent)
    } else {
        Xform::IDENTITY
    };
    let at = p.pose(a.bones[0]).origin;
    let moved = basis
        .affine_inverse()
        .basis_xform(to.normalized().scale(short));
    p.set_pos(a.bones[0], at + moved);
    short
}

/// `_slide_to_reach`.
fn slide<P: Pose>(p: &P, a: &ArmIn, from: Vec3, to: Vec3) -> Vec3 {
    let shoulder = global_pose(p, a.bones[0]).origin;
    let radius = reach_local(p, a.bones);
    let d = a.to_skel.xform(to) - a.to_skel.xform(from);
    let f = a.to_skel.xform(from) - shoulder;
    if f.length() as f64 <= radius || (d.length_squared() as f64) < 0.000001 {
        return from;
    }
    let qa = d.length_squared() as f64;
    let qb = 2.0 * f.dot(d) as f64;
    let disc = qb * qb - 4.0 * qa * (f.length_squared() as f64 - radius * radius);
    if disc < 0.0 {
        return from + (to - from).scale(clampf(-qb / (2.0 * qa), 0.0, 1.0));
    }
    from + (to - from).scale(clampf((-qb - disc.sqrt()) / (2.0 * qa), 0.0, 1.0))
}

/// `_steady_pole`.
fn steady(shoulder: Vec3, target: Vec3, pole: Vec3, down: Vec3) -> Vec3 {
    let line = target - shoulder;
    if (line.length() as f64) < 0.0001 {
        return pole;
    }
    let dir = line.normalized();
    let unit = pole.normalized();
    let along = unit.dot(dir) as f64;
    let side = maxf(1.0 - along * along, 0.0).sqrt();
    if side >= POLE_SIDE_MIN {
        return pole;
    }
    unit + down
        .normalized()
        .scale(2.0 * (POLE_SIDE_MIN - side) / POLE_SIDE_MIN)
}

/// `Vector3.signed_angle_to`.
fn signed_angle_to(from: Vec3, to: Vec3, axis: Vec3) -> f32 {
    let cross = from.cross(to);
    let unsigned = cross.length().atan2(from.dot(to));
    if cross.dot(axis) < 0.0 {
        -unsigned
    } else {
        unsigned
    }
}

/// `_slew_pole`: the pole and the swing it made.
fn slew(last: Vec3, line: Vec3, pole: Vec3, speed: f64) -> (Vec3, f64) {
    if (line.length() as f64) < 0.0001 || last == Vec3::default() {
        return (pole, 0.0);
    }
    let dir = line.normalized();
    let was = last - dir.scale(last.dot(dir) as f64);
    let now = pole - dir.scale(pole.dot(dir) as f64);
    if (was.length() as f64) < 0.0001 || (now.length() as f64) < 0.0001 {
        return (pole, 0.0);
    }
    let mut swing = signed_angle_to(was, now, dir) as f64;
    if swing.abs() > std::f64::consts::PI * 0.9
        && speed.abs() > 0.0001
        && signf(swing) != signf(speed)
    {
        swing -= signf(swing) * std::f64::consts::TAU;
    }
    let accel = deg_to_rad(POLE_ACCEL);
    let brake = accel * ((1.0 + 8.0 * swing.abs() / accel).sqrt() - 1.0) * 0.5;
    let mut stepped = clampf(
        signf(swing) * minf(deg_to_rad(MAX_POLE_STEP), brake),
        speed - accel,
        speed + accel,
    );
    if swing.abs() <= stepped.abs() || swing.abs() < accel * 0.5 {
        stepped = swing;
    }
    (rotated(was.normalized(), dir, stepped as f32), stepped)
}

#[inline]
fn arm_xform(x: &Xform) -> ArmXform {
    ArmXform {
        rows: x.rows,
        origin: x.origin,
    }
}

#[inline]
fn has_volume(b: &Aabb) -> bool {
    b.size.x > 0.0 && b.size.y > 0.0 && b.size.z > 0.0
}

/// `_clear_pole`: the pole, and the turn and depth when it ran (None when it left the pole alone).
fn clear<P: Pose>(p: &P, a: &ArmIn, target: Vec3, pole: Vec3) -> Option<(Vec3, f64, f64)> {
    let shoulder = global_pose(p, a.bones[0]).origin;
    let dir = (target - shoulder).normalized();
    if !has_volume(&a.bounds) || !dir.is_normalized() {
        return None;
    }
    let (upper, lower, wrist) = chain(p, a.bones);
    let (la, lb) = (
        (lower.origin - upper.origin).length(),
        (wrist.origin - lower.origin).length(),
    );
    let to_anchor = arm_xform(&a.to_anchor);
    let bx = &a.bounds;
    let prev = a.prev_turn;
    let depth_at = |turned: Vec3| {
        arm_depth(
            &to_anchor,
            bx,
            shoulder,
            elbow_for(shoulder, target, la, lb, turned),
            target,
        )
    };
    let c = scan(
        shoulder, target, la, lb, pole, dir, &to_anchor, bx, a.up, prev,
    );
    let (mut turned, mut turn, mut depth) = (c.turned, c.turn, c.depth);
    let mut step = MAX_TURN_STEP;
    let mut want = turn;
    if turn * prev < 0.0 {
        step = CROSS_STEP;
        want = prev + (turn - prev) / EASE;
    } else if (turn - prev).abs() > step && depth < HOLD_DEPTH {
        let buried = depth_at(rotated(pole, dir, deg_to_rad(prev) as f32));
        if buried > BURIED_DEPTH {
            step = CROSS_STEP;
        }
    }
    if (want - prev).abs() > step {
        turn = prev + signf(want - prev) * step;
        turned = rotated(pole, dir, deg_to_rad(turn) as f32);
        depth = depth_at(turned);
    } else if want != turn {
        turn = want;
        turned = rotated(pole, dir, deg_to_rad(turn) as f32);
        depth = depth_at(turned);
    }
    if a.flags & HOLD_CLEAR_TURN != 0 && depth > 0.0 && turn != prev {
        let was_depth = depth_at(rotated(pole, dir, deg_to_rad(prev) as f32));
        if was_depth <= HOLD_DEPTH && depth > was_depth {
            turn = prev;
            turned = rotated(pole, dir, deg_to_rad(turn) as f32);
            depth = was_depth;
        }
    }
    Some((turned, turn, depth))
}

/// One arm of `GSPlayerViewArms._reach`, from the shoulder stretch to the hand's gap; poses `bones` on `p`.
pub fn reach_arm<P: Pose>(p: &mut P, a: &ArmIn) -> ArmOut {
    let extended = if a.flags & EXTEND != 0 {
        extend(p, a, a.target)
    } else {
        0.0
    };
    let target = if a.flags & SLIDE != 0 {
        slide(p, a, a.target, a.slide_to)
    } else {
        a.target
    };
    let local = a.to_skel.xform(target);
    let shoulder = global_pose(p, a.bones[0]).origin;
    let mut pole = steady(shoulder, local, a.pole, a.down);
    let mut turn = a.prev_turn;
    let mut depth = 0.0;
    if a.flags & CLEAR != 0 {
        if let Some((turned, t, d)) = clear(p, a, local, pole) {
            pole = turned;
            turn = t;
            depth = d;
        }
    } else if a.flags & UNWIND != 0 && turn.abs() > 0.5 {
        let line = (local - shoulder).normalized();
        turn += (0.0 - turn) * EASE;
        if line.is_normalized() {
            pole = rotated(pole, line, deg_to_rad(turn) as f32);
        }
    }
    let (pole, speed) = slew(a.last_pole, local - shoulder, pole, a.speed);
    let parent = global_pose(p, p.parent(a.bones[0]));
    two_bone_under(p, a.bones, &parent, local, pole, 1.0);
    let gap = a
        .skel
        .xform(global_pose(p, a.bones[2]).origin)
        .distance_to(target) as f64;
    ArmOut {
        extended,
        turn,
        depth,
        pole,
        speed,
        gap,
        target,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gs_sim_math::Quat;

    /// A plain list of bones: parent, rotation, position.
    struct Bones {
        parent: Vec<i32>,
        rot: Vec<Quat>,
        pos: Vec<Vec3>,
    }

    fn basis(q: Quat) -> [Vec3; 3] {
        let [x, y, z, w] = q;
        let (xx, yy, zz) = (x * x * 2.0, y * y * 2.0, z * z * 2.0);
        let (xy, xz, yz) = (x * y * 2.0, x * z * 2.0, y * z * 2.0);
        let (wx, wy, wz) = (w * x * 2.0, w * y * 2.0, w * z * 2.0);
        [
            Vec3::new(1.0 - (yy + zz), xy - wz, xz + wy),
            Vec3::new(xy + wz, 1.0 - (xx + zz), yz - wx),
            Vec3::new(xz - wy, yz + wx, 1.0 - (xx + yy)),
        ]
    }

    impl Pose for Bones {
        fn parent(&self, bone: i32) -> i32 {
            self.parent[bone as usize]
        }
        fn pose(&self, bone: i32) -> Xform {
            Xform {
                rows: basis(self.rot[bone as usize]),
                origin: self.pos[bone as usize],
            }
        }
        fn rot(&self, bone: i32) -> Quat {
            self.rot[bone as usize]
        }
        fn set_rot(&mut self, bone: i32, q: Quat) {
            self.rot[bone as usize] = q;
        }
        fn set_pos(&mut self, bone: i32, v: Vec3) {
            self.pos[bone as usize] = v;
        }
    }

    /// Chest, upper arm, forearm, hand, middle finger: the hand end is a grandchild of the forearm, as on the figure.
    fn arm() -> Bones {
        Bones {
            parent: vec![-1, 0, 1, 2, 3],
            rot: vec![[0.0, 0.0, 0.0, 1.0]; 5],
            pos: vec![
                Vec3::new(0.0, 1.4, 0.0),
                Vec3::new(0.2, 0.0, 0.0),
                Vec3::new(0.3, 0.0, 0.0),
                Vec3::new(0.25, 0.0, 0.0),
                Vec3::new(0.05, 0.0, 0.0),
            ],
        }
    }

    fn input(target: Vec3, flags: u32) -> ArmIn {
        ArmIn {
            bones: [1, 2, 4],
            skel: Xform::IDENTITY,
            to_skel: Xform::IDENTITY,
            to_anchor: Xform::IDENTITY,
            bounds: Aabb::default(),
            target,
            slide_to: target,
            pole: Vec3::new(1.0, -1.0, 0.0),
            down: Vec3::new(0.0, -1.0, 0.0),
            up: Vec3::new(0.0, 1.0, 0.0),
            flags,
            extend_max: 0.1,
            prev_turn: 0.0,
            last_pole: Vec3::default(),
            speed: 0.0,
        }
    }

    #[test]
    fn a_reachable_hand_lands_on_its_target() {
        let mut b = arm();
        let out = reach_arm(&mut b, &input(Vec3::new(0.4, 1.2, -0.3), EXTEND));
        assert_eq!(out.extended, 0.0);
        assert!(out.gap < 0.001, "gap {}", out.gap);
        assert_eq!(b.pos[1], Vec3::new(0.2, 0.0, 0.0));
    }

    #[test]
    fn a_short_arm_stretches_its_shoulder_by_at_most_the_cap() {
        let mut b = arm();
        let out = reach_arm(&mut b, &input(Vec3::new(0.2, 1.4, -1.0), EXTEND));
        assert_eq!(out.extended, 0.1);
        assert!((b.pos[1].z - -0.1).abs() < 1e-6, "{:?}", b.pos[1]);
        let none = reach_arm(&mut arm(), &input(Vec3::new(0.2, 1.4, -1.0), 0));
        assert_eq!(none.extended, 0.0);
    }

    #[test]
    fn the_slide_stops_where_the_arm_reaches() {
        let mut b = arm();
        let mut a = input(Vec3::new(0.2, 1.4, -1.0), SLIDE);
        a.slide_to = Vec3::new(0.2, 1.4, 0.0);
        let out = reach_arm(&mut b, &a);
        let radius = reach_local(&b, a.bones);
        assert!(
            (out.target.z.abs() as f64 - radius).abs() < 1e-5,
            "{:?}",
            out.target
        );
        assert!(out.gap < 0.001);
    }

    #[test]
    fn an_elbow_swing_from_rest_starts_at_the_accel() {
        let (pole, speed) = slew(
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, -1.0),
            Vec3::new(0.0, -1.0, 0.0),
            0.0,
        );
        assert!(
            (speed.abs() - deg_to_rad(POLE_ACCEL)).abs() < 1e-12,
            "{speed}"
        );
        assert!((pole.length() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn the_unwind_eases_the_turn_toward_none() {
        let mut a = input(Vec3::new(0.4, 1.2, -0.3), UNWIND);
        a.prev_turn = 40.0;
        let out = reach_arm(&mut arm(), &a);
        assert_eq!(out.turn, 40.0 + (0.0 - 40.0) * EASE);
        a.flags = 0;
        assert_eq!(reach_arm(&mut arm(), &a).turn, 40.0);
    }

    #[test]
    fn a_weapon_in_the_way_turns_the_elbow_a_capped_step() {
        let mut a = input(Vec3::new(0.3, 1.2, -0.4), CLEAR | HOLD_CLEAR_TURN);
        a.bounds = Aabb {
            position: Vec3::new(0.2, 1.0, -0.6),
            size: Vec3::new(0.4, 0.4, 0.6),
        };
        let out = reach_arm(&mut arm(), &a);
        assert!(
            out.turn.abs() <= MAX_TURN_STEP.max(CROSS_STEP),
            "{}",
            out.turn
        );
        assert!(out.depth >= 0.0);
    }

    #[test]
    fn sign_is_the_engines() {
        assert_eq!(signf(0.0), 0.0);
        assert_eq!(signf(-0.0), 0.0);
        assert_eq!(signf(f64::NAN), 0.0);
        assert_eq!(signf(-2.0), -1.0);
    }
}
