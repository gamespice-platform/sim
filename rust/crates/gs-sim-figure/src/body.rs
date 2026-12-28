//! The arm and wall posing after a figure's clip: `GSHumanoidAim.apply_plan` (the view pitch bent
//! into the waist, chest and gun arm), `GSHumanoidIk.two_bone_under` (the support hand on the
//! foregrip) and `GSHumanoidLegs.on_wall` (the feet against a climbed wall), in the script's order
//! and precision like the rest of the crate.

use crate::{
    Pose, UP, basis_rotation, chain_rotation, global_pose, quat_arc, quat_axis_angle, quat_inverse,
    quat_xform, times, two_bone_to,
};
use gs_sim_math::{
    Quat, Vec3, Xform, basis_from_quat, clampf, determinant, lerp_f32, quat_mul, quat_normalized,
    quat_slerp,
};

/// `GSHumanoidLegs.WALL_LIFT`: how far a raised foot stands off the wall per metre it is raised.
pub const WALL_LIFT: f64 = 0.6;
/// `GSHumanoidLegs.WALL_CONTACT`: a foot within this part of its leg's reach of its rest height
/// is on the wall, not off it by a share of that.
pub const WALL_CONTACT: f64 = 0.01;

const RIGHT: Vec3 = Vec3::new(1.0, 0.0, 0.0);

/// `GSHumanoidAim.apply_plan`. `plan` is the script's plan flat, four per bone: index, parent,
/// share, and 1 for an arm bone; `drop` is the sprint drop an arm bone adds
/// (`-SPRINT_DROP * sprint_blend`). Turns nothing when `to_figure` has no inverse.
pub fn aim<P: Pose>(p: &mut P, plan: &[f64], to_figure: &[Vec3; 3], pitch: f64, drop: f64) {
    // Figure right in skeleton space: the inverse's first column, as `basis.inverse() * RIGHT`.
    let mut axis = Vec3::default();
    if (determinant(to_figure) as f64).abs() > 1e-9 {
        let inv = Xform {
            rows: *to_figure,
            origin: Vec3::default(),
        }
        .affine_inverse();
        axis = inv.basis_xform(RIGHT).normalized();
    }
    let finite = axis.x.is_finite() && axis.y.is_finite() && axis.z.is_finite();
    if !finite || axis.length_squared() < 0.5 {
        return;
    }
    // Parents first, before any bone turns (the script's two loops).
    let (bones, _) = plan.as_chunks::<4>();
    let parents: Vec<Quat> = bones
        .iter()
        .map(|b| chain_rotation(p, b[1] as i32))
        .collect();
    for (b, &pq) in bones.iter().zip(&parents) {
        let bone = b[0] as i32;
        let d = if b[3] != 0.0 { drop } else { 0.0 };
        let turn = quat_axis_angle(axis, (pitch * b[2] + d) as f32);
        let q = quat_mul(quat_mul(quat_mul(quat_inverse(pq), turn), pq), p.rot(bone));
        p.set_rot(bone, quat_normalized(q));
    }
}

/// `GSHumanoidIk.two_bone_under`: turns `bones[0]` and `bones[1]` so `bones[2]` reaches `target`
/// (skeleton space), the elbow toward `pole_dir`, given the upper bone's parent's skeleton-space pose.
pub fn two_bone_under<P: Pose>(
    p: &mut P,
    bones: [i32; 3],
    upper_global_parent: &Xform,
    target: Vec3,
    pole_dir: Vec3,
    weight: f64,
) {
    two_bone_from(
        p,
        bones,
        upper_global_parent,
        None,
        target,
        pole_dir,
        weight,
    );
}

/// The local pose of `bone` with its rotation replaced by `rot`, its scale and origin kept.
fn posed_at<P: Pose>(p: &P, bone: i32, rot: Quat) -> Xform {
    let now = p.pose(bone);
    let delta = Xform {
        rows: basis_from_quat(quat_normalized(quat_mul(rot, quat_inverse(p.rot(bone))))),
        origin: Vec3::default(),
    };
    Xform {
        rows: delta.mul(&now).rows,
        origin: now.origin,
    }
}

/// The `base` of [`two_bone_from`] from the skeleton-space poses of the shoulder and both arm bones
/// at the reference pose: each bone's local rotation against its parent's.
pub fn held_turns(shoulder: &Xform, upper: &Xform, lower: &Xform) -> [Quat; 2] {
    let turn = |under: &Xform, x: &Xform| {
        quat_normalized(quat_mul(
            quat_inverse(basis_rotation(under)),
            basis_rotation(x),
        ))
    };
    [turn(shoulder, upper), turn(upper, lower)]
}

/// [`two_bone_under`] solved from `base`, the two bones' local rotations in a fixed reference pose
/// (the held-gun pose), instead of from whatever the clip under it left. The shortest arc onto the
/// target keeps the roll it starts from, so from the current pose a walk and a jump clip solved the
/// same hand target with the upper arm rolled 125 degrees apart. `None` solves from the current
/// pose, and so does a lower bone that does not hang off the upper one.
pub fn two_bone_from<P: Pose>(
    p: &mut P,
    bones: [i32; 3],
    upper_global_parent: &Xform,
    base: Option<&[Quat; 2]>,
    target: Vec3,
    pole_dir: Vec3,
    weight: f64,
) {
    let base = base.filter(|_| p.parent(bones[1]) == bones[0]);
    let upper = match base {
        Some(q) => upper_global_parent.mul(&posed_at(p, bones[0], q[0])),
        None => upper_global_parent.mul(&p.pose(bones[0])),
    };
    let lower = if let Some(q) = base {
        upper.mul(&posed_at(p, bones[1], q[1]))
    } else if p.parent(bones[1]) == bones[0] {
        upper.mul(&p.pose(bones[1]))
    } else {
        global_pose(p, bones[1])
    };
    let wrist = if p.parent(bones[2]) == bones[1] {
        lower.mul(&p.pose(bones[2]))
    } else {
        global_pose(p, bones[2])
    };
    two_bone_reach(
        p,
        [bones[0], bones[1]],
        upper_global_parent,
        &upper,
        &lower,
        wrist.origin,
        target,
        pole_dir,
        weight,
    );
}

/// [`two_bone_from`] for a chain whose end is no bone below `bones[1]` (a foot that hangs off the
/// root): `upper` and `lower` are the two bones in skeleton space and `end` where the chain ends.
#[allow(clippy::too_many_arguments)]
pub(crate) fn two_bone_reach<P: Pose>(
    p: &mut P,
    bones: [i32; 2],
    upper_global_parent: &Xform,
    upper: &Xform,
    lower: &Xform,
    end: Vec3,
    target: Vec3,
    pole_dir: Vec3,
    weight: f64,
) {
    let a = lower.origin - upper.origin;
    let b = end - lower.origin;
    let la = a.length() as f64;
    let lb = b.length() as f64;
    let to_target = target - upper.origin;
    if la < 0.0001 || lb < 0.0001 || (to_target.length() as f64) < 0.0001 {
        return;
    }
    let reach = clampf(
        to_target.length() as f64,
        (la - lb).abs() + 0.001,
        la + lb - 0.001,
    );
    let dir = to_target.normalized();
    let along = (la * la - lb * lb + reach * reach) / (2.0 * reach);
    let height = (la * la - along * along).max(0.0).sqrt();
    let side = pole_dir - dir.scale(pole_dir.dot(dir) as f64);
    let side = if (side.length_squared() as f64) > 0.000001 {
        side.normalized()
    } else {
        UP
    };
    let elbow = upper.origin + dir.scale(along) + side.scale(height);
    let hand_goal = upper.origin + dir.scale(reach);
    let q1 = quat_arc(a.normalized(), (elbow - upper.origin).normalized());
    let q2 = quat_arc(
        quat_xform(q1, b).normalized(),
        (hand_goal - elbow).normalized(),
    );
    let upper_rot = quat_normalized(quat_mul(q1, basis_rotation(upper)));
    let lower_rot = quat_normalized(quat_mul(quat_mul(q2, q1), basis_rotation(lower)));
    let upper_parent = basis_rotation(upper_global_parent);
    let upper_local = quat_normalized(quat_mul(quat_inverse(upper_parent), upper_rot));
    let lower_local = quat_normalized(quat_mul(quat_inverse(upper_rot), lower_rot));
    let w = clampf(weight, 0.0, 1.0) as f32;
    let r = quat_slerp(p.rot(bones[0]), upper_local, w);
    p.set_rot(bones[0], r);
    let r = quat_slerp(p.rot(bones[1]), lower_local, w);
    p.set_rot(bones[1], r);
}

/// How far inside a straight arm [`brace`] stops leaning, metres.
pub const BRACE_SLACK: f64 = 0.005;

/// Both hands on a mounted gun, as fatal-contact's `fc_vehicle_hands.gd` does it: the waist (`hinge`,
/// -1 for none) leans the shoulders toward the grips by what the arms are short, `lean` radians at
/// most, then each arm (upper, lower, hand) reaches its target with [`two_bone_under`]. All in
/// skeleton space.
pub fn brace<P: Pose>(
    p: &mut P,
    hinge: i32,
    arms: &[[i32; 3]; 2],
    targets: &[Vec3; 2],
    poles: &[Vec3; 2],
    lean: f64,
) {
    let mut left = if hinge >= 0 { lean } else { 0.0 };
    for _ in 0..3 {
        if left <= 0.0 {
            break;
        }
        let pivot = global_pose(p, hinge).origin;
        let mut short = 0.0f64;
        let mut middle = Vec3::default();
        for (arm, &target) in arms.iter().zip(targets) {
            let shoulder = global_pose(p, arm[0]).origin;
            let elbow = global_pose(p, arm[1]).origin;
            let hand = global_pose(p, arm[2]).origin;
            let reach = (elbow - shoulder).length() as f64 + (hand - elbow).length() as f64;
            short = short.max((target - shoulder).length() as f64 - (reach - BRACE_SLACK));
            middle = middle + shoulder.scale(0.5);
        }
        let from = middle - pivot;
        let to = (targets[0] + targets[1]).scale(0.5) - pivot;
        let axis = from.cross(to);
        let across = axis.length() as f64;
        let long = from.length() as f64;
        if short <= 0.0 || across < 0.0001 || long < 0.0001 {
            break;
        }
        let angle = across
            .atan2(from.dot(to) as f64)
            .min(left)
            .min(short / long);
        left -= angle;
        let turn = quat_axis_angle(axis.normalized(), angle as f32);
        let above = basis_rotation(&global_pose(p, p.parent(hinge)));
        let q = quat_mul(
            quat_mul(quat_mul(quat_inverse(above), turn), above),
            p.rot(hinge),
        );
        p.set_rot(hinge, quat_normalized(q));
    }
    for i in 0..2 {
        let under = global_pose(p, p.parent(arms[i][0]));
        two_bone_under(p, arms[i], &under, targets[i], poles[i], 1.0);
    }
}

/// One leg [`on_wall`] poses: its upper, lower and foot bones, the foot's rest origin in skeleton
/// space, and that origin in the lower bone's rest frame.
#[derive(Clone, Debug, Default)]
pub struct WallLeg {
    pub upper: i32,
    pub lower: i32,
    pub foot: i32,
    pub foot_rest: Vec3,
    pub end_local: Vec3,
}

/// A wall as the script's `Plane` in skeleton space: its normal and distance from the origin.
#[derive(Clone, Copy, Debug)]
pub struct Wall {
    pub normal: Vec3,
    pub d: f32,
}

impl Wall {
    pub(crate) fn distance_to(&self, v: Vec3) -> f32 {
        self.normal.dot(v) - self.d
    }

    fn project(&self, v: Vec3) -> Vec3 {
        v - times(self.normal, self.distance_to(v))
    }
}

/// `GSHumanoidLegs._within`: `target` on the wall, pulled in to `span` from `hip`.
fn within(wall: &Wall, hip: Vec3, target: Vec3, span: f64) -> Vec3 {
    let off = wall.distance_to(hip).abs() as f64;
    if (hip.distance_to(target) as f64) <= span || off >= span {
        return target;
    }
    let foot = wall.project(hip);
    let along = target - foot;
    if (along.length() as f64) > 0.0001 {
        foot + along.normalized().scale((span * span - off * off).sqrt())
    } else {
        foot
    }
}

/// `GSHumanoidLegs.on_wall`'s bone work: each ankle onto `wall` (skeleton space), raised feet held
/// off it, blended by `weight`; `up` is the figure's up in skeleton space. The script checks the
/// weight and the wall and finds the legs; this poses them.
pub fn on_wall<P: Pose>(p: &mut P, legs: &[WallLeg; 2], wall: &Wall, up: Vec3, weight: f64) {
    let ankles = legs.each_ref().map(|l| global_pose(p, l.foot).origin);
    let heights: [f64; 2] = std::array::from_fn(|k| (ankles[k] - legs[k].foot_rest).dot(up) as f64);
    let pole = wall.normal + times(up, 0.5);
    for (k, leg) in legs.iter().enumerate() {
        let hip = global_pose(p, leg.upper).origin;
        let knee = global_pose(p, leg.lower);
        let span = ((knee.origin - hip).length() as f64
            + knee.basis_xform(leg.end_local).length() as f64)
            * 0.98;
        // Only a figure fully on the wall plants; easing on and off, the band would pop the knee.
        let contact = span * WALL_CONTACT * weight.powi(8);
        let target = within(wall, hip, wall.project(ankles[k]), span)
            + wall
                .normal
                .scale((heights[k] - contact).max(0.0))
                .scale(WALL_LIFT);
        let w = weight as f32;
        let a = ankles[k];
        let goal = Vec3::new(
            lerp_f32(a.x, target.x, w),
            lerp_f32(a.y, target.y, w),
            lerp_f32(a.z, target.z, w),
        );
        let reached = two_bone_to(p, leg.upper, leg.lower, leg.end_local, goal, pole, 1.0);
        let parent = p.parent(leg.foot);
        let at = if parent < 0 {
            reached
        } else {
            global_pose(p, parent).affine_inverse().xform(reached)
        };
        p.set_pos(leg.foot, at);
    }
}
