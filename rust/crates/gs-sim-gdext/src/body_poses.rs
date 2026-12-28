//! Poses a figure's arms and chest hold over its clip: a throw's windup and release, sprinting arms, a raised blade,
//! closed hands, and the lean and reach of a wall run. All tuning and state is on the figure's script parts.

use godot::classes::animation::TrackType;
use godot::classes::{Animation, AnimationPlayer, Node, Skeleton3D};
use godot::prelude::*;
use gs_sim_figure::{Pose, chain_rotation, global_pose, two_bone_under};
use gs_sim_math::{Quat, Vec3, Xform, quat_mul, quat_normalized, quat_slerp};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::figure::{Skel, parents_of, v3, xf};
use crate::names::{names, read, write};

const ARM_R: [&str; 3] = ["UpperArm.R", "LowerArm.R", "Middle1.R"];
const ARM_L: [&str; 3] = ["UpperArm.L", "LowerArm.L", "Middle1.L"];
const CHEST: [&str; 2] = ["Torso", "UpperArm.R"];
const UP: Vec3 = Vec3::new(0.0, 1.0, 0.0);
const BACK: Vec3 = Vec3::new(0.0, 0.0, 1.0);

/// The hand cocked by the ear, of the arm's length from the shoulder, and where its elbow points.
const COCKED: Vec3 = Vec3::new(0.12, 0.42, 0.42);
const COCKED_POLE: Vec3 = Vec3::new(1.0, -0.1, 0.5);
/// The share of the cock a throw starts with when its button is only just down.
const COCK_START: f64 = 0.25;
const TWIST_DEG: f64 = 22.0;
const FOLLOW_TWIST_DEG: f64 = -18.0;
/// The throw itself: when, the hand, the elbow's side.
const THROWN: (f64, Vec3, Vec3) = (0.28, Vec3::new(0.02, 0.12, -0.92), Vec3::new(1.0, -0.6, 0.2));
const FOLLOWED: (f64, Vec3, Vec3) = (0.6, Vec3::new(-0.32, -0.5, -0.6), Vec3::new(1.0, -0.3, 0.4));
const RUN_SWING_DEG: f64 = 38.0;
const RUN_ELBOW_DEG: f64 = 92.0;
const RUN_INWARD: f64 = 0.12;
const READY_RIGHT: Vec3 = Vec3::new(-0.12, -0.45, -0.6);
const READY_LEFT: Vec3 = Vec3::new(0.22, -0.55, -0.45);
/// How near the wall a wall runner's hand may come, in metres.
const WALL_GAP: f32 = 0.04;
/// Skeleton and clip pairs whose bones are remembered before all are forgotten.
const KEYED_MOST: usize = 4096;

names!(Keys {
    weight,
    wall,
    side,
    lean_deg,
    reach,
    wind,
    cocked,
    release_at,
    release_from,
    run,
    run_phase,
    ready,
    strike,
    fist,
    free_hand,
    fist_bones = "_fist_bones",
    fist_pose = "_fist_pose",
    fist_skeleton = "_fist_skeleton",
    measure_fist = "_measure_fist",
});

type Bones = Option<Vec<i32>>;

thread_local! {
    static KEYS: Rc<Keys> = Rc::new(Keys::default());
    static KEYED: RefCell<HashMap<(i64, i64, &'static str), Bones>> = RefCell::new(HashMap::new());
}

/// The figure a pose is written on this frame.
pub(crate) struct Posed {
    pub(crate) skeleton: Gd<Skeleton3D>,
    pub(crate) model: Gd<Node>,
    pub(crate) animation: Gd<Animation>,
    pub(crate) to_figure: Transform3D,
}

impl Posed {
    /// The bones of `names`, or none when the rig lacks one or the clip does not write it. The last is only measured, so
    /// it needs no track. A bone no clip writes would keep the pose of the frame before and turn further every frame.
    fn keyed(&self, names: &[&'static str]) -> Bones {
        let key = (
            self.skeleton.instance_id().to_i64(),
            self.animation.instance_id().to_i64(),
            names[0],
        );
        if let Some(known) = KEYED.with(|all| all.borrow().get(&key).cloned()) {
            return known;
        }
        let found = self.find(names);
        KEYED.with(|all| {
            let mut all = all.borrow_mut();
            if all.len() > KEYED_MOST {
                all.clear();
            }
            all.insert(key, found.clone());
        });
        found
    }

    fn find(&self, names: &[&'static str]) -> Bones {
        let prefix = self.model.get_path_to(&self.skeleton).to_string();
        let mut out = Vec::with_capacity(names.len());
        for (at, name) in names.iter().enumerate() {
            let bone = self.skeleton.find_bone(*name);
            if bone < 0 {
                return None;
            }
            if at + 1 < names.len() {
                let path = NodePath::from(&format!("{prefix}:{name}"));
                if self.animation.find_track(&path, TrackType::ROTATION_3D) < 0 {
                    return None;
                }
            }
            out.push(bone);
        }
        Some(out)
    }

    fn arm(&self, names: &[&'static str; 3]) -> Option<[i32; 3]> {
        self.keyed(names)?.try_into().ok()
    }
}

/// Where an arm is in the figure's space: its shoulder and the lengths of its two halves.
struct Measured {
    shoulder: Vec3,
    upper: f32,
    fore: f32,
}

struct Limbs<'a, 'b> {
    p: &'b mut Skel<'a>,
    to: Xform,
    inv: Xform,
    spin: Quat,
}

fn about(axis: Vec3, angle: f64) -> Quat {
    let half = angle * 0.5;
    let (s, c) = (half.sin() as f32, half.cos() as f32);
    [axis.x * s, axis.y * s, axis.z * s, c]
}

fn undo(q: Quat) -> Quat {
    [-q[0], -q[1], -q[2], q[3]]
}

fn mix(from: Vec3, to: Vec3, by: f64) -> Vec3 {
    from + (to - from).scale(by)
}

fn mixf(from: f64, to: f64, by: f64) -> f64 {
    from + (to - from) * by
}

fn smooth(x: f64) -> f64 {
    let f = x.clamp(0.0, 1.0);
    f * f * (3.0 - 2.0 * f)
}

impl<'a, 'b> Limbs<'a, 'b> {
    fn new(p: &'b mut Skel<'a>, to_figure: &Transform3D) -> Self {
        let to = xf(to_figure);
        let q = to_figure.basis.orthonormalized().get_quaternion();
        Limbs { p, to, inv: to.affine_inverse(), spin: [q.x, q.y, q.z, q.w] }
    }

    /// Turns a bone about an axis of the figure, whatever its parents' pose is.
    fn turn(&mut self, bone: i32, axis: Vec3, angle: f64) {
        let turn = quat_mul(quat_mul(undo(self.spin), about(axis, angle)), self.spin);
        let parent = chain_rotation(&*self.p, self.p.parent(bone));
        let global = quat_mul(parent, self.p.rot(bone));
        let local = quat_mul(quat_mul(undo(parent), turn), global);
        self.p.set_rot(bone, quat_normalized(local));
    }

    fn measure(&self, bones: [i32; 3]) -> Measured {
        let [shoulder, elbow, hand] = bones.map(|bone| self.to.xform(global_pose(&*self.p, bone).origin));
        Measured { shoulder, upper: shoulder.distance_to(elbow), fore: elbow.distance_to(hand) }
    }

    fn hand_to(&mut self, bones: [i32; 3], target: Vec3, pole: Vec3, weight: f64) {
        let parent = global_pose(&*self.p, self.p.parent(bones[0]));
        let (target, pole) = (self.inv.xform(target), self.inv.basis_xform(pole));
        two_bone_under(self.p, bones, &parent, target, pole, weight);
    }

    /// The hand at `offset` arm lengths from the shoulder.
    fn reach(&mut self, bones: [i32; 3], offset: Vec3, pole: Vec3, weight: f64) {
        let arm = self.measure(bones);
        let target = arm.shoulder + offset.scale(f64::from(arm.upper + arm.fore));
        self.hand_to(bones, target, pole, weight);
    }

    /// A sprinting arm: bent at the elbow and swung from the shoulder.
    fn run_arm(&mut self, bones: [i32; 3], swing: f64, side: f64, weight: f64) {
        let arm = self.measure(bones);
        // Straight down, turned about the figure's right by the angle.
        let hung = |angle: f64| Vec3::new(0.0, -angle.cos() as f32, -angle.sin() as f32);
        let elbow = arm.shoulder + hung(swing).scale(f64::from(arm.upper));
        let inward = Vec3::new((-side * RUN_INWARD * 2.0) as f32, 0.0, 0.0);
        let fore = (hung(swing + RUN_ELBOW_DEG.to_radians()) + inward).normalized();
        let hand = elbow + fore.scale(f64::from(arm.fore));
        let pole = elbow - (arm.shoulder + hand).scale(0.5);
        self.hand_to(bones, hand, pole, weight);
    }
}

/// The lean into a wall and the hand on it. `bare` is empty hands, `free` a left hand that holds nothing up.
pub(crate) fn wall_run(run: &mut Gd<Object>, on: &mut Posed, bare: bool, free: bool) {
    let k = KEYS.with(Rc::clone);
    let weight: f64 = read(run, &k.weight);
    let wall: Plane = run.get(&k.wall).try_to().unwrap_or(Plane::new(Vector3::UP, 0.0));
    if weight <= 0.0 || run.get(&k.wall).is_nil() || wall.normal == Vector3::ZERO {
        return;
    }
    // The wall in the figure's space, by hand: a point on it and its normal.
    let seen = on.to_figure * on.skeleton.get_global_transform().affine_inverse();
    let point = seen * (wall.normal * wall.d);
    let normal = (seen.basis.inverse().transposed() * wall.normal).normalized_or_zero();
    let across = -f64::from(normal.x);
    let mut side: f64 = read(run, &k.side);
    if across.abs() > 0.05 {
        side = across.signum();
        write(run, &k.side, side);
    }
    if side == 0.0 {
        return;
    }
    let lean: f64 = read(run, &k.lean_deg);
    let reach: f64 = read(run, &k.reach);
    let chest = on.keyed(&CHEST).filter(|_| lean != 0.0);
    let arm = if side > 0.0 { on.arm(&ARM_R).filter(|_| bare) } else { on.arm(&ARM_L).filter(|_| free) };
    let parents = parents_of(&on.skeleton);
    let (mut poses, mut rots) = (vec![None; parents.len()], vec![None; parents.len()]);
    let mut p = Skel::new(&mut on.skeleton, &parents, &mut poses, &mut rots);
    let mut limbs = Limbs::new(&mut p, &on.to_figure);
    if let Some(chest) = chest {
        limbs.turn(chest[0], BACK, -side * lean.to_radians() * weight);
    }
    let Some(arm) = arm.filter(|_| reach > 0.0) else {
        return;
    };
    let at = limbs.measure(arm);
    let away = Vec3::new((side * 0.85) as f32, -0.15, -0.35).normalized();
    let mut out = at.shoulder + away.scale(f64::from(at.upper + at.fore)).scale(reach);
    let normal = v3(normal);
    let gap = normal.dot(out - v3(point));
    if gap < WALL_GAP {
        out = out + normal.scale(f64::from(WALL_GAP - gap));
    }
    limbs.hand_to(arm, out, Vec3::new((side * 0.2) as f32, -1.0, 0.5), weight);
}

/// Where a throw holds the right hand: hand, elbow side, the chest's twist in degrees and how much of it counts.
fn thrown(wind: f64, cocked: f64, release_at: f64, from: f64) -> (Vec3, Vec3, f64, f64) {
    if release_at < 1.0 {
        let (first, hand0, pole0) = THROWN;
        let (second, hand1, pole1) = FOLLOWED;
        if release_at < first {
            let u = smooth(release_at / first);
            return (mix(COCKED, hand0, u), mix(COCKED_POLE, pole0, u), mixf(TWIST_DEG * from, 0.0, u), from.max(u));
        }
        if release_at < second {
            let u = smooth((release_at - first) / (second - first));
            return (mix(hand0, hand1, u), mix(pole0, pole1, u), FOLLOW_TWIST_DEG * u, 1.0);
        }
        let u = smooth((release_at - second) / (1.0 - second));
        return (hand1, pole1, FOLLOW_TWIST_DEG * (1.0 - u), 1.0 - u);
    }
    let share = wind * mixf(COCK_START, 1.0, smooth(cocked));
    (COCKED, COCKED_POLE, TWIST_DEG * share, share.max(0.0))
}

/// The windup, the throw, the sprint and the raised hands, over what the clip wrote.
pub(crate) fn arms(arms: &Gd<Object>, on: &mut Posed) {
    let k = KEYS.with(Rc::clone);
    let run: f64 = read(arms, &k.run);
    let strike: f64 = read(arms, &k.strike);
    let ready = read::<f64>(arms, &k.ready) * (1.0 - strike);
    let phase: f64 = read(arms, &k.run_phase);
    let (hand, pole, twist, w) = thrown(
        read(arms, &k.wind),
        read(arms, &k.cocked),
        read(arms, &k.release_at),
        read(arms, &k.release_from),
    );
    let twist = twist * (1.0 - run * 0.5);
    let chest = on.keyed(&CHEST).filter(|_| twist.abs() > 0.01);
    let (right, left) = (on.arm(&ARM_R), on.arm(&ARM_L));
    let parents = parents_of(&on.skeleton);
    let (mut poses, mut rots) = (vec![None; parents.len()], vec![None; parents.len()]);
    let mut p = Skel::new(&mut on.skeleton, &parents, &mut poses, &mut rots);
    let mut limbs = Limbs::new(&mut p, &on.to_figure);
    if let Some(chest) = chest {
        limbs.turn(chest[0], UP, -twist.to_radians());
    }
    let swing = (std::f64::consts::TAU * phase).sin() * RUN_SWING_DEG.to_radians();
    if let Some(right) = right {
        if ready > 0.0 {
            limbs.reach(right, READY_RIGHT, Vec3::new(1.0, -0.5, 0.3), ready * (1.0 - run) * (1.0 - w));
        }
        if run > 0.0 {
            limbs.run_arm(right, swing, 1.0, run * (1.0 - w));
        }
        if w > 0.0 {
            limbs.reach(right, hand, pole, w);
        }
    }
    if let Some(left) = left {
        if ready > 0.0 {
            limbs.reach(left, READY_LEFT, Vec3::new(-1.0, -0.5, 0.3), ready * (1.0 - run));
        }
        if run > 0.0 {
            limbs.run_arm(left, -swing, -1.0, run);
        }
        if w > 0.0 && run < 1.0 {
            let out = Vec3::new(0.1, 0.05, -0.75);
            limbs.reach(left, out, Vec3::new(-1.0, -0.6, 0.1), w * 0.7 * (1.0 - run));
        }
    }
}

/// Curls the fingers to a fist by the part's `fist`, and the left hand at least by its `free_hand`. The closed pose is
/// measured once per skeleton by the script.
pub(crate) fn close_hands(
    arms: &mut Gd<Object>,
    skeleton: &mut Gd<Skeleton3D>,
    model: &Gd<Node>,
    anim: &Gd<AnimationPlayer>,
) {
    let k = KEYS.with(Rc::clone);
    let fist: f64 = read(arms, &k.fist);
    let free: f64 = read(arms, &k.free_hand);
    let id = skeleton.instance_id().to_i64();
    if read::<i64>(arms, &k.fist_skeleton) != id {
        write(arms, &k.fist_skeleton, id);
        arms.call(&k.measure_fist, &[skeleton.to_variant(), model.to_variant(), anim.to_variant()]);
    }
    let bones: PackedInt32Array = read(arms, &k.fist_bones);
    let closed: Array<Quaternion> = read(arms, &k.fist_pose);
    let further = if free > fist { (free - fist) / (1.0 - fist) } else { 0.0 };
    for (bone, closed) in bones.as_slice().iter().zip(closed.iter_shared()) {
        let to: Quat = [closed.x, closed.y, closed.z, closed.w];
        let q = skeleton.get_bone_pose_rotation(*bone);
        let was: Quat = [q.x, q.y, q.z, q.w];
        let mut now = was;
        if fist > 0.0 {
            now = quat_slerp(now, to, fist as f32);
        }
        if further > 0.0 && skeleton.get_bone_name(*bone).to_string().ends_with(".L") {
            now = quat_slerp(now, to, further as f32);
        }
        if now != was {
            skeleton.set_bone_pose_rotation(*bone, Quaternion::new(now[0], now[1], now[2], now[3]));
        }
    }
}
