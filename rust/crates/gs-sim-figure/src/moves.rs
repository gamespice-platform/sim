//! A dash, a launch and a wall jump as a figure is drawn: hips, chest, head, legs and the free arms
//! laid over the clip at the move's eased weight. Drawn only.

use crate::traverse::Limb;
use crate::{Pose, ankle, basis_rotation, global_pose, quat_inverse, two_bone_to};
use gs_sim_math::{Quat, Vec3, Xform, clampf, quat_mul, quat_normalized, quat_slerp};

pub const DASH: i32 = 0;
pub const LAUNCH: i32 = 1;
pub const WALL_JUMP: i32 = 2;

/// The bones posed; `ankle` are the two feet at rest (skeleton space), the floor the legs reach for.
#[derive(Clone, Debug, Default)]
pub struct Bones {
    /// The bone that carries the hips and both thighs ([`carrier`]).
    pub body: i32,
    pub hips: i32,
    pub torso: i32,
    pub neck: i32,
    pub arms: [Limb; 2],
    pub legs: [Limb; 2],
    pub ankle: [Vec3; 2],
}

/// The nearest bone at or over `hips` that both thighs hang from: moving it moves the pelvis and the
/// legs as one. On some rigs the thighs are the hips' siblings, and moving the hips leaves them behind.
pub fn carrier(parent: impl Fn(i32) -> i32, hips: i32, thighs: [i32; 2]) -> i32 {
    let under = |top: i32, mut bone: i32| {
        while bone >= 0 && bone != top {
            bone = parent(bone);
        }
        bone == top
    };
    let mut at = hips;
    while at >= 0 {
        if thighs.iter().all(|&t| under(at, t)) {
            return at;
        }
        at = parent(at);
    }
    hips
}

#[derive(Clone, Copy, Debug)]
pub struct Move {
    pub kind: i32,
    /// Seconds since the move started.
    pub time: f64,
    pub weight: f64,
    /// The travel in the figure's frame (x right, -z forward), flat, of length 1.
    pub direction: Vec3,
    /// Scales how far the body tips and drops.
    pub strength: f64,
    pub free_right: bool,
    pub free_left: bool,
}

pub(crate) fn v(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x as f32, y as f32, z as f32)
}

fn mix(a: Vec3, b: Vec3, t: f64) -> Vec3 {
    a + (b - a).scale(t)
}

fn smooth(a: f64, b: f64, x: f64) -> f64 {
    let t = clampf((x - a) / (b - a), 0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Turns `bone` by `degrees` about `axis` (skeleton space, of length 1).
pub(crate) fn turn<P: Pose>(p: &mut P, bone: i32, axis: Vec3, degrees: f64) {
    let half = degrees.to_radians() as f32 * 0.5;
    let s = half.sin();
    let by: Quat = [axis.x * s, axis.y * s, axis.z * s, half.cos()];
    let parent = basis_rotation(&global_pose(p, p.parent(bone)));
    let q = quat_mul(
        quat_mul(quat_mul(quat_inverse(parent), by), parent),
        p.rot(bone),
    );
    p.set_rot(bone, quat_normalized(q));
}

pub(crate) struct Frame {
    pub(crate) to_figure: Xform,
    pub(crate) into: Xform,
}

impl Frame {
    /// A figure-frame direction in skeleton space, of length 1.
    pub(crate) fn dir(&self, d: Vec3) -> Vec3 {
        (self.into.xform(d) - self.into.xform(Vec3::default())).normalized()
    }

    /// 0 for the bone list's first limb, 1 for its second: whichever stands further toward
    /// figure x `side`.
    pub(crate) fn limb_toward<P: Pose>(&self, p: &P, limbs: &[Limb; 2], side: f64) -> usize {
        let x = |i: usize| {
            f64::from(
                self.to_figure
                    .xform(global_pose(p, limbs[i].upper).origin)
                    .x,
            )
        };
        usize::from((x(1) - x(0)) * side > 0.0)
    }
}

pub(crate) fn length<P: Pose>(p: &P, limb: &Limb, end: Vec3) -> f64 {
    let upper = global_pose(p, limb.upper);
    let lower = global_pose(p, limb.lower);
    f64::from((lower.origin - upper.origin).length())
        + f64::from((lower.xform(end) - lower.origin).length())
}

/// One ankle to `goal` (skeleton space), the knee forward, and its foot control to where the shin ends.
fn leg<P: Pose>(p: &mut P, f: &Frame, limb: &Limb, goal: Vec3, w: f64) {
    let pole = f.dir(v(0.0, 0.0, -1.0));
    let reached = two_bone_to(p, limb.upper, limb.lower, limb.end_local, goal, pole, w);
    let parent = global_pose(p, p.parent(limb.end));
    let local = parent.affine_inverse().xform(reached);
    let now = p.pose(limb.end).origin;
    p.set_pos(limb.end, mix(now, local, w));
}

/// Each foot as it sits on its shin now. The foot controls hang off the root, so a pose that moves a
/// shin or the hips without them leaves the shoe stretched between the two.
pub(crate) fn feet_on_shins<P: Pose>(p: &P, legs: &[Limb; 2]) -> [Xform; 2] {
    legs.each_ref().map(|l| {
        global_pose(p, l.lower)
            .affine_inverse()
            .mul(&global_pose(p, l.end))
    })
}

/// Puts both feet back on their shins as [`feet_on_shins`] found them, place and turn.
pub(crate) fn keep_feet<P: Pose>(p: &mut P, legs: &[Limb; 2], held: &[Xform; 2]) {
    for (l, hold) in legs.iter().zip(held) {
        let want = global_pose(p, l.lower).mul(hold);
        let parent = global_pose(p, p.parent(l.end));
        let local = parent.affine_inverse().mul(&want);
        p.set_pos(l.end, local.origin);
        p.set_rot(l.end, quat_normalized(basis_rotation(&local)));
    }
}

/// Where an ankle goes, `reach` leg lengths from its hip (figure frame).
fn from_hip<P: Pose>(p: &P, f: &Frame, limb: &Limb, reach: Vec3) -> Vec3 {
    let len = length(p, limb, limb.end_local);
    let short = f64::from(reach.length()).min(0.99);
    global_pose(p, limb.upper).origin + f.dir(reach).scale(len * short)
}

/// One free arm along `along` (figure frame).
fn arm<P: Pose>(p: &mut P, f: &Frame, limb: &Limb, along: Vec3, w: f64) {
    let end = p.pose(limb.end).origin;
    let target =
        global_pose(p, limb.upper).origin + f.dir(along).scale(length(p, limb, end) * 0.92);
    two_bone_to(
        p,
        limb.upper,
        limb.lower,
        end,
        target,
        f.dir(v(0.0, -0.3, 1.0)),
        w,
    );
}

/// Tips the body `hips` + `chest` degrees toward figure direction `toward`, the head held back by
/// `head` and the arms by all of it, and lowers the hips by `drop` leg lengths.
fn body<P: Pose>(
    p: &mut P,
    f: &Frame,
    b: &Bones,
    toward: Vec3,
    [hips, chest, head]: [f64; 3],
    drop: f64,
) {
    let axis = f.dir(v(f64::from(toward.z), 0.0, -f64::from(toward.x)));
    if drop != 0.0 {
        let down = length(p, &b.legs[0], b.legs[0].end_local) * drop;
        let parent = global_pose(p, p.parent(b.hips));
        let at = global_pose(p, b.hips).origin + f.dir(v(0.0, -1.0, 0.0)).scale(down);
        p.set_pos(b.hips, parent.affine_inverse().xform(at));
    }
    turn(p, b.hips, axis, hips);
    turn(p, b.torso, axis, chest);
    turn(p, b.neck, axis, -head);
    // The arms keep the way the clip aims them: tipped with the chest, a two-handed gun points at
    // the floor and the support hand reaches down off it. A free arm is posed after this.
    for limb in &b.arms {
        turn(p, limb.upper, axis, -(hips + chest));
    }
}

/// Poses the figure `to_figure` (skeleton space to the figure's frame) in the move `m`.
pub fn apply<P: Pose>(p: &mut P, b: &Bones, to_figure: &Xform, m: &Move) {
    let w = clampf(m.weight, 0.0, 1.0);
    let k = m.strength.max(0.0) * w;
    if w <= 0.0 || m.strength <= 0.0 {
        return;
    }
    let f = Frame {
        to_figure: *to_figure,
        into: to_figure.affine_inverse(),
    };
    let d = m.direction;
    // The side the travel is on; straight ahead counts as the figure's left.
    let side = if d.x > 0.4 { 1.0 } else { -1.0 };
    let free = |out: f64| if out > 0.0 { m.free_right } else { m.free_left };
    let out = |p: &P, i: usize| {
        if f.limb_toward(p, &b.arms, 1.0) == i {
            1.0
        } else {
            -1.0
        }
    };
    let feet = feet_on_shins(p, &b.legs);
    match m.kind {
        DASH => {
            // A low lunge: hips down, the whole body thrown the way it goes.
            body(p, &f, b, d, [20.0 * k, 14.0 * k, 24.0 * k], 0.2 * k);
            let lead = f.limb_toward(p, &b.legs, side);
            for (i, l) in b.legs.iter().enumerate() {
                // Skeleton units to figure metres.
                let unit =
                    f.to_figure.xform(f.dir(v(0.0, 1.0, 0.0))) - f.to_figure.xform(Vec3::default());
                let len = length(p, l, l.end_local) * f64::from(unit.length());
                let hip = f.to_figure.xform(global_pose(p, l.upper).origin);
                let floor = f.to_figure.xform(b.ankle[i]).y;
                let (along, lift) = if i == lead {
                    (0.62, 0.04)
                } else {
                    (-0.8, 0.12)
                };
                let step = d.scale(along * len);
                let at = v(
                    f64::from(hip.x + step.x),
                    f64::from(floor) + lift * len,
                    f64::from(hip.z + step.z),
                );
                let goal = f.into.xform(at);
                leg(p, &f, l, goal, w);
            }
            for (i, r) in b.arms.iter().enumerate() {
                let o = out(p, i);
                if free(o) {
                    let along = d.scale(-0.75) + v(o * 0.45, -0.55, 0.0);
                    arm(p, &f, r, along, w);
                }
            }
        }
        LAUNCH => {
            // Thrown: the body stretches out and arches back, then the legs tuck up under it.
            let tuck = smooth(0.1, 0.24, m.time);
            body(
                p,
                &f,
                b,
                v(0.0, 0.0, -1.0),
                [-9.0 * k, -13.0 * k, -12.0 * k],
                0.0,
            );
            let first = f.limb_toward(p, &b.legs, -1.0);
            for (i, l) in b.legs.iter().enumerate() {
                let o = if i == first { -1.0 } else { 1.0 };
                let straight = v(o * 0.14, -0.94, 0.25);
                let tucked = if i == first {
                    v(o * 0.2, -0.62, 0.4)
                } else {
                    v(o * 0.2, -0.3, 0.42)
                };
                let goal = from_hip(p, &f, l, mix(straight, tucked, tuck));
                leg(p, &f, l, goal, w);
            }
            for (i, r) in b.arms.iter().enumerate() {
                let o = out(p, i);
                if free(o) {
                    let up = v(o * 0.45, 0.8, -0.25);
                    let wide = v(o * 0.9, 0.05, 0.15);
                    arm(p, &f, r, mix(up, wide, tuck), w);
                }
            }
        }
        WALL_JUMP => {
            // Off the wall: the wall-side leg drives straight out behind, the other knee comes up
            // and the body tips away; then both gather for the flight.
            let gather = smooth(0.14, 0.3, m.time);
            let tip = 1.0 - 0.4 * gather;
            body(
                p,
                &f,
                b,
                d,
                [18.0 * k * tip, 12.0 * k * tip, 22.0 * k * tip],
                0.0,
            );
            let lead = f.limb_toward(p, &b.legs, if d.x > 0.0 { 1.0 } else { -1.0 });
            for (i, l) in b.legs.iter().enumerate() {
                let reach = if i == lead {
                    mix(
                        d.scale(0.2) + v(0.0, -0.3, -0.45),
                        d.scale(0.4) + v(0.0, -0.55, -0.2),
                        gather,
                    )
                } else {
                    mix(
                        d.scale(-0.85) + v(0.0, -0.52, 0.0),
                        d.scale(-0.5) + v(0.0, -0.6, 0.35),
                        gather,
                    )
                };
                let goal = from_hip(p, &f, l, reach);
                leg(p, &f, l, goal, w);
            }
            for (i, r) in b.arms.iter().enumerate() {
                let o = out(p, i);
                if free(o) {
                    let along = if o * f64::from(d.x) >= 0.0 {
                        d.scale(0.75) + v(o * 0.2, 0.25, -0.35)
                    } else {
                        d.scale(-0.5) + v(o * 0.4, -0.2, 0.4)
                    };
                    arm(p, &f, r, along, w);
                }
            }
        }
        _ => {}
    }
    keep_feet(p, &b.legs, &feet);
    // Off the ground a shin trails back and would point its toe at the floor: the ankle gives.
    if m.kind != DASH {
        for l in &b.legs {
            level_foot(p, l, w);
        }
    }
}

/// Turns a shoe at share `w` toward the sole it has under an upright shin, as far as an ankle bends.
fn level_foot<P: Pose>(p: &mut P, l: &Limb, w: f64) {
    let shin = basis_rotation(&global_pose(p, l.lower));
    let parent = basis_rotation(&global_pose(p, p.parent(l.end)));
    let flat = quat_mul(l.end_rest, quat_inverse(l.end_turn));
    let toes = ankle::held(
        quat_mul(quat_inverse(shin), flat),
        ankle::ANKLE_DEG.to_radians(),
    );
    let want = quat_mul(shin, quat_mul(toes, l.end_turn));
    let q = quat_normalized(quat_mul(quat_inverse(parent), want));
    p.set_rot(l.end, quat_slerp(p.rot(l.end), q, w as f32));
}
