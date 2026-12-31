//! `GSSimLegs` and `GSSimTurnLimit`: a drawn figure's leg posing and limb turn cap after its clip.
//!
//! The twins of gs-player-char's `GSHumanoidLegs` (`restore`, `apply`, `on_floor`, `hold_feet`,
//! `step_off`, `resettle`) and `GSHumanoidTurnLimit` (`step`, `restore`); the kernels are
//! `gs_sim_figure`'s. The script keeps its own fields (the twist, what it last applied) and hands
//! everything in as arguments; this side keeps only what the script kept between calls about the
//! bones (the holds, the saved rotations, the last drawn pose). Drawing only.

use std::cell::Cell;

use godot::classes::{Node3D, PhysicsRayQueryParameters3D, Skeleton3D};
use godot::prelude::*;
use gs_sim_figure::carry_state::CarryDraw;
use gs_sim_figure::last_word::LastWord;
use gs_sim_figure::{
    CarryBody, CarryFrame, CarryStyle, FloorLeg, Legs, Pose, TurnLimit, Wall, WallLeg,
};
use gs_sim_math::{Quat, Vec3, Xform, quat_mul, rotation_quaternion};

use crate::carry_state::GSSimCarryState;

pub(crate) fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

/// [`LastWord`]'s height and most reach, and its release where the plan is not a stride's hold (metres, seconds).
/// The reach comes on top of the hold's own.
const WORD_HEIGHT: f64 = 0.05;
const WORD_REACH: f64 = 0.08;
const WORD_RELEASE: f64 = 0.12;

/// Quaternions packed four floats each (x, y, z, w), as the script hands them in.
pub(crate) fn quats(v: &PackedFloat32Array) -> Vec<Quat> {
    v.as_slice().as_chunks::<4>().0.to_vec()
}

pub(crate) fn xf(t: &Transform3D) -> Xform {
    Xform {
        rows: [
            v3(t.basis.rows[0]),
            v3(t.basis.rows[1]),
            v3(t.basis.rows[2]),
        ],
        origin: v3(t.origin),
    }
}

/// Which skeleton a cache was worked out on: its instance id and bone count, as the script keys it.
#[derive(Default, PartialEq, Clone, Copy)]
struct Seen(i64, i32);

impl Seen {
    fn of(skeleton: &Gd<Skeleton3D>) -> Self {
        Self(skeleton.instance_id().to_i64(), skeleton.get_bone_count())
    }
}

/// One skeleton seen through [`Pose`] for one call: parents from the per-skeleton cache, local
/// poses and rotations read from the engine the first time the call asks for a bone and kept until
/// the call writes that bone (a written bone's pose is read back from the engine on its next ask,
/// so a pose is always the engine's own composition). Each read crosses into the engine once.
pub(crate) struct Skel<'a> {
    gd: &'a mut Gd<Skeleton3D>,
    parents: &'a [i32],
    poses: &'a [Cell<Option<Xform>>],
    rots: &'a [Cell<Option<Quat>>],
}

impl<'a> Skel<'a> {
    pub(crate) fn new(
        gd: &'a mut Gd<Skeleton3D>,
        parents: &'a [i32],
        poses: &'a mut Vec<Option<Xform>>,
        rots: &'a mut Vec<Option<Quat>>,
    ) -> Self {
        poses.clear();
        poses.resize(parents.len(), None);
        rots.clear();
        rots.resize(parents.len(), None);
        Self {
            gd,
            parents,
            poses: Cell::from_mut(poses.as_mut_slice()).as_slice_of_cells(),
            rots: Cell::from_mut(rots.as_mut_slice()).as_slice_of_cells(),
        }
    }
}

impl Pose for Skel<'_> {
    fn parent(&self, bone: i32) -> i32 {
        self.parents.get(bone as usize).copied().unwrap_or(-1)
    }

    fn pose(&self, bone: i32) -> Xform {
        let slot = self.poses.get(bone as usize);
        if let Some(x) = slot.and_then(Cell::get) {
            return x;
        }
        let x = xf(&self.gd.get_bone_pose(bone));
        if let Some(slot) = slot {
            slot.set(Some(x));
        }
        x
    }

    fn rot(&self, bone: i32) -> Quat {
        let slot = self.rots.get(bone as usize);
        if let Some(q) = slot.and_then(Cell::get) {
            return q;
        }
        let q = self.gd.get_bone_pose_rotation(bone);
        let q = [q.x, q.y, q.z, q.w];
        if let Some(slot) = slot {
            slot.set(Some(q));
        }
        q
    }

    fn set_rot(&mut self, bone: i32, q: Quat) {
        self.gd
            .set_bone_pose_rotation(bone, Quaternion::new(q[0], q[1], q[2], q[3]));
        if let Some(slot) = self.rots.get(bone as usize) {
            slot.set(Some(q));
        }
        if let Some(slot) = self.poses.get(bone as usize) {
            slot.set(None);
        }
    }

    fn set_pos(&mut self, bone: i32, v: Vec3) {
        self.gd
            .set_bone_pose_position(bone, Vector3::new(v.x, v.y, v.z));
        if let Some(slot) = self.poses.get(bone as usize) {
            slot.set(None);
        }
    }
}

pub(crate) fn parents_of(skeleton: &Gd<Skeleton3D>) -> Vec<i32> {
    (0..skeleton.get_bone_count())
        .map(|b| skeleton.get_bone_parent(b))
        .collect()
}

/// The legs' bones on a skeleton, as `GSHumanoidLegs._floor_bones`: up to the first leg with a bone missing.
fn floor_bones(skeleton: &Gd<Skeleton3D>, parents: &[i32]) -> Vec<FloorLeg> {
    const LEGS: [[&str; 3]; 2] = [
        ["UpperLeg.L", "LowerLeg.L", "Foot.L"],
        ["UpperLeg.R", "LowerLeg.R", "Foot.R"],
    ];
    let mut out = Vec::new();
    let parent = |b: i32| parents.get(b as usize).copied().unwrap_or(-1);
    for names in LEGS {
        let upper = skeleton.find_bone(names[0]);
        let lower = skeleton.find_bone(names[1]);
        let foot = skeleton.find_bone(names[2]);
        if upper < 0 || lower < 0 || foot < 0 {
            break;
        }
        let shin = xf(&skeleton.get_bone_global_rest(lower));
        let shoe = xf(&skeleton.get_bone_global_rest(foot));
        let end_local = shin.affine_inverse().xform(shoe.origin);
        out.push(FloorLeg {
            end_turn: quat_mul(
                gs_sim_figure::quat_inverse(rotation_quaternion(&shin.rows)),
                rotation_quaternion(&shoe.rows),
            ),
            foot_rest: rotation_quaternion(&xf(&skeleton.get_bone_rest(foot)).rows),
            upper,
            lower,
            end_local,
            chain_upper: gs_sim_figure::chain_to(parent, upper),
            chain_lower: gs_sim_figure::chain_to(parent, lower),
            foot,
            chain_foot: gs_sim_figure::chain_to(parent, parent(foot)),
        });
    }
    out
}

/// The legs `GSHumanoidLegs.on_wall` poses, `None` when a bone is missing (the script then returns).
fn wall_bones(skeleton: &Gd<Skeleton3D>) -> Option<[WallLeg; 2]> {
    let leg = |names: [&str; 3]| {
        let [upper, lower, foot] = names.map(|n| skeleton.find_bone(n));
        if upper < 0 || lower < 0 || foot < 0 {
            return None;
        }
        let foot_rest = v3(skeleton.get_bone_global_rest(foot).origin);
        let end_local = xf(&skeleton.get_bone_global_rest(lower))
            .affine_inverse()
            .xform(foot_rest);
        Some(WallLeg {
            upper,
            lower,
            foot,
            foot_rest,
            end_local,
        })
    };
    Some([
        leg(["UpperLeg.L", "LowerLeg.L", "Foot.L"])?,
        leg(["UpperLeg.R", "LowerLeg.R", "Foot.R"])?,
    ])
}

/// The share of a leg's length a wall runner's hips hang off the wall at most.
const WALL_REACH: f64 = 0.55;
/// Nearest hip distance, in leg lengths, where pulling the wall out starts and where it is whole.
const WALL_NEAR: f64 = 0.75;
const WALL_FAR: f64 = 0.88;
/// The least upward part of a floor's normal a body stands on.
const FLOOR_NORMAL: f64 = 0.7;

fn wall_within_reach(skeleton: &Gd<Skeleton3D>, wall: Plane) -> Option<Plane> {
    if wall.normal == Vector3::ZERO {
        return None;
    }
    let xform = skeleton.get_global_transform();
    let (mut near, mut middle, mut length) = (f64::INFINITY, 0.0, 0.0);
    for leg in wall_bones(skeleton)? {
        let hip = xform * skeleton.get_bone_global_pose(leg.upper).origin;
        let off = f64::from(wall.normal.dot(hip) - wall.d);
        near = near.min(off);
        middle += off * 0.5;
        let rest = |bone| skeleton.get_bone_global_rest(bone).origin;
        let knee = rest(leg.lower);
        length += (f64::from(knee.distance_to(rest(leg.upper)))
            + f64::from(knee.distance_to(rest(leg.foot))))
            * 0.5;
    }
    length *= f64::from(xform.basis.get_scale().y);
    let over = (middle - length * WALL_REACH).max(0.0)
        * gs_sim_figure::smoothstep(WALL_NEAR * length, WALL_FAR * length, near);
    (over > 0.0).then(|| Plane {
        normal: wall.normal,
        d: (f64::from(wall.d) + over) as f32,
    })
}

fn lift_of(figure: &Gd<Node3D>, mask: u32, reach: f64) -> Option<f64> {
    if mask == 0 || reach <= 0.0 || !figure.is_inside_tree() {
        return None;
    }
    let mut space = figure.get_world_3d()?.get_direct_space_state()?;
    let at = figure.get_global_position();
    let mut query = PhysicsRayQueryParameters3D::new_gd();
    query.set_from(at + Vector3::UP * reach as f32);
    query.set_to(at);
    query.set_collision_mask(mask);
    query.set_hit_back_faces(false);
    let hit = space.intersect_ray(&query);
    let normal: Vector3 = hit.get("normal")?.to();
    if f64::from(normal.y) < FLOOR_NORMAL {
        return None;
    }
    let point: Vector3 = hit.get("position")?.to();
    Some(f64::from(point.y - at.y).clamp(0.0, reach))
}

/// One figure's `GSHumanoidLegs` bone work. The script calls it in the same places with the same
/// arguments; null skeletons and the zero twist stay on the script's side.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimLegs {
    /// Degrees a shoe turns off its shin at most while the legs are on a wall or in the air
    /// ([method lower]); 0 leaves it, and a foot on a wall, as posed. Since API 237.
    #[var]
    #[init(val = gs_sim_figure::ankle::ANKLE_DEG)]
    ankle_deg: f64,
    legs: Legs,
    floor_seen: Seen,
    turn_seen: Seen,
    root: i32,
    hips: i32,
    parents: Vec<i32>,
    parents_seen: Seen,
    poses: Vec<Option<Xform>>,
    rots: Vec<Option<Quat>>,
    wall_legs: Option<[WallLeg; 2]>,
    wall_seen: Seen,
}

impl GSSimLegs {
    /// Reads the ankles before the leg passes (whether the legs are free, and the step), or with none holds them.
    fn ankles(&mut self, skeleton: &Option<Gd<Skeleton3D>>, read: Option<(bool, f64)>) {
        let Some(mut skeleton) = skeleton.clone() else {
            return;
        };
        self.legs_for(&skeleton);
        let mut s = Skel::new(
            &mut skeleton,
            &self.parents,
            &mut self.poses,
            &mut self.rots,
        );
        match read {
            Some((free, dt)) => self
                .legs
                .read_ankles(&s, free, self.ankle_deg.to_radians(), dt),
            None => self.legs.hold_ankles(&mut s),
        }
    }

    fn feet_to_legs(&mut self, skeleton: &Option<Gd<Skeleton3D>>, wall: Option<&Wall>) {
        let Some(mut skeleton) = skeleton.clone() else {
            return;
        };
        self.legs_for(&skeleton);
        let mut s = Skel::new(
            &mut skeleton,
            &self.parents,
            &mut self.poses,
            &mut self.rots,
        );
        self.legs.feet_on_legs_off(&mut s, wall);
    }

    fn parents_for(&mut self, skeleton: &Gd<Skeleton3D>) {
        let seen = Seen::of(skeleton);
        if self.parents_seen != seen {
            self.parents_seen = seen;
            self.parents = parents_of(skeleton);
        }
    }

    /// The root and the hips [`Self::apply`] turns, looked up once per skeleton; `None` without both.
    fn twist_bones(&mut self, skeleton: &Gd<Skeleton3D>) -> Option<(i32, i32)> {
        let seen = Seen::of(skeleton);
        if self.turn_seen != seen {
            self.turn_seen = seen;
            self.root = skeleton.find_bone("Root");
            self.hips = skeleton.find_bone("Hips");
        }
        (self.root >= 0 && self.hips >= 0).then_some((self.root, self.hips))
    }

    /// `GSHumanoidLegs._legs_for`.
    fn legs_for(&mut self, skeleton: &Gd<Skeleton3D>) {
        self.parents_for(skeleton);
        let seen = Seen::of(skeleton);
        if self.floor_seen != seen {
            self.floor_seen = seen;
            self.legs.floor_legs = floor_bones(skeleton, &self.parents);
        }
    }
}

#[godot_api]
impl GSSimLegs {
    /// `GSHumanoidLegs.restore`.
    #[func]
    fn restore(&mut self, skeleton: Option<Gd<Skeleton3D>>) {
        crate::calls::hit("GSSimLegs.restore");
        let Some(mut skeleton) = skeleton else { return };
        self.parents_for(&skeleton);
        let mut s = Skel::new(
            &mut skeleton,
            &self.parents,
            &mut self.poses,
            &mut self.rots,
        );
        self.legs.restore(&mut s);
    }

    /// A figure's three restores before its clip in one call, in the script's order: the turn
    /// limit, then the legs, then the stride limit (each undoes what it wrote, newest first).
    #[func]
    pub(crate) fn restore_with(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        turn: Option<Gd<GSSimTurnLimit>>,
        stride: Option<Gd<GSSimTurnLimit>>,
    ) {
        crate::calls::hit("GSSimLegs.restore_with");
        if let Some(mut turn) = turn {
            turn.bind_mut().restore(skeleton.clone());
        }
        self.restore(skeleton.clone());
        if let Some(mut stride) = stride {
            stride.bind_mut().restore(skeleton);
        }
    }

    /// `GSHumanoidLegs.apply` past its null and zero-twist checks: the root turned by [param twist]
    /// about [param up] (skeleton space), the hips back by as much.
    #[func]
    pub(crate) fn apply(&mut self, skeleton: Option<Gd<Skeleton3D>>, up: Vector3, twist: f64) {
        crate::calls::hit("GSSimLegs.apply");
        let Some(mut skeleton) = skeleton else { return };
        let Some((root, hips)) = self.twist_bones(&skeleton) else {
            return;
        };
        self.parents_for(&skeleton);
        let mut s = Skel::new(
            &mut skeleton,
            &self.parents,
            &mut self.poses,
            &mut self.rots,
        );
        self.legs.apply(&mut s, root, hips, v3(up), twist);
    }

    /// `GSHumanoidLegs.on_floor`.
    #[func]
    pub(crate) fn on_floor(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        to_figure: Transform3D,
        floor_y: PackedFloat32Array,
        raised: f64,
    ) {
        crate::calls::hit("GSSimLegs.on_floor");
        let Some(mut skeleton) = skeleton else { return };
        if floor_y.len() < gs_sim_figure::LEGS {
            return;
        }
        self.legs_for(&skeleton);
        let mut s = Skel::new(
            &mut skeleton,
            &self.parents,
            &mut self.poses,
            &mut self.rots,
        );
        self.legs
            .on_floor(&mut s, &xf(&to_figure), floor_y.as_slice(), raised);
    }

    /// `GSHumanoidLegs.on_wall` past its weight and wall checks: [param plane] and [param up] are
    /// in skeleton space, [param weight] already clamped.
    #[func]
    fn on_wall(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        plane: Plane,
        up: Vector3,
        weight: f64,
    ) {
        crate::calls::hit("GSSimLegs.on_wall");
        let Some(mut skeleton) = skeleton else { return };
        self.parents_for(&skeleton);
        let seen = Seen::of(&skeleton);
        if self.wall_seen != seen {
            self.wall_seen = seen;
            self.wall_legs = wall_bones(&skeleton);
        }
        let Some(legs) = self.wall_legs.clone() else {
            return;
        };
        let wall = Wall {
            normal: v3(plane.normal),
            d: plane.d,
        };
        let mut s = Skel::new(
            &mut skeleton,
            &self.parents,
            &mut self.poses,
            &mut self.rots,
        );
        gs_sim_figure::on_wall(&mut s, &legs, &wall, v3(up), weight);
    }

    /// The script's `legs.on_wall` then `_stride_limit.step` in one call. [param weight] 0 (or less)
    /// skips the wall as the script's check does; the stride limit always steps.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn on_wall_with(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        plane: Plane,
        up: Vector3,
        weight: f64,
        stride: Option<Gd<GSSimTurnLimit>>,
        rate: f64,
        dt: f64,
    ) {
        crate::calls::hit("GSSimLegs.on_wall_with");
        if weight > 0.0 {
            self.on_wall(skeleton.clone(), plane, up, weight);
        }
        if let Some(mut stride) = stride {
            stride.bind_mut().step(skeleton, rate, dt, -1.0);
        }
    }

    /// The script's step after the clip and the upper body, in one call: [method on_wall_with]
    /// (the wall at [code]args[0][/code], the stride limit at rate [code]args[1][/code] over
    /// [code]args[2][/code]), then the floor: [code]args[3][/code] 1 holds the feet
    /// ([method hold_feet] with height, settle, reach and release in [code]args[5..9][/code]), 2
    /// steps them off ([method step_off] with height, seconds and lift in [code]args[5..8][/code]),
    /// 3 lets go, 0 leaves the hold; [code]args[4][/code] 1 keeps the drawn ankles out of the floor
    /// raised [code]args[9][/code] ([method on_floor]). Then [param turn] steps at the same rate
    /// (arm rate [code]args[10][/code]) and, on the floor and turned, the held feet are resettled and
    /// lifted again. [code]args[11][/code] 1, when given, says the body is off the floor: its legs are
    /// drawn as posed by both limits ([method frees_air_stride]). [code]args[12][/code] 1, when given, ends with
    /// [method feet_on_legs]. A [param turn] with [method GSSimTurnLimit.set_accel] follows the legs' pose in the air and
    /// just after a landing instead of capping its rate: no stride limit, no resettling, and a falling body's legs are
    /// kept out of the floor it comes down on. With [method GSSimTurnLimit.set_even] it follows them on the floor
    /// too, averaged over that window. Returns [method holding] after it all.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn lower(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        wall: Plane,
        up: Vector3,
        turn: Option<Gd<GSSimTurnLimit>>,
        stride: Option<Gd<GSSimTurnLimit>>,
        to_world: Transform3D,
        to_figure: Transform3D,
        floor_y: PackedFloat32Array,
        args: PackedFloat64Array,
    ) -> bool {
        crate::calls::hit("GSSimLegs.lower");
        let a = args.as_slice();
        if a.len() < 11 {
            return self.legs.holding();
        }
        let (rate, dt) = (a[1], a[2]);
        let airborne = a.len() > 11 && a[11] > 0.0;
        let o = to_world.origin;
        let body = gs_sim_math::Vec3::new(o.x, o.y, o.z);
        // Feet on a wall, and a body neither on the floor nor in the air (a seat, a ladder), are the pose's own.
        let grounded = a[4] > 0.0;
        let worded = a[0] <= 0.0 && (grounded || airborne);
        // Followed legs need no rate: they are drawn whenever the figure is, in the air too.
        let tune = turn.as_ref().and_then(|t| {
            let mut t = t.clone();
            let mut t = t.bind_mut();
            let followed = t.limit.watch(body, airborne, !worded, dt);
            t.limit.strides(a[3] as i64 == 1, dt);
            let drawn = rate > 0.0 || airborne || a.len() > 12 && a[12] > 0.0;
            Some(t.limit.tune).filter(|t| t.accel > 0.0 && followed && drawn)
        });
        let stride_rate = if tune.is_some() {
            0.0
        } else {
            gs_sim_figure::stride_rate(rate, airborne)
        };
        let on_wall = a[0] > 0.0;
        self.ankles(&skeleton, Some((on_wall || airborne, dt)));
        self.on_wall_with(skeleton.clone(), wall, up, a[0], stride, stride_rate, dt);
        match a[3] as i64 {
            1 => self.hold_feet(
                skeleton.clone(),
                to_world,
                to_figure,
                floor_y.clone(),
                tune.map_or(a[5], |t| a[5].min(t.plant_height)),
                a[6],
                a[7],
                a[8],
                dt,
            ),
            2 => self.step_off(
                skeleton.clone(),
                to_world,
                to_figure,
                floor_y.clone(),
                a[5],
                a[6],
                a[7],
                dt,
            ),
            3 => self.let_go(),
            _ => {}
        }
        if grounded {
            self.on_floor(skeleton.clone(), to_figure, floor_y.clone(), a[9]);
        }
        let mut turned = false;
        let mut shoes = None;
        if let (Some(tune), Some(turn)) = (tune, turn.as_ref()) {
            let mut turn = turn.clone();
            // A falling leg already keeps out of the floor it comes down on, so the first frame on it has nothing
            // left to bend.
            if !grounded && airborne && a[0] <= 0.0 && turn.bind().limit.falls() {
                self.on_floor(skeleton.clone(), to_figure, floor_y.clone(), 0.0);
            }
            if worded
                && (tune.window > 0.0 || turn.bind().limit.window() > 0.0)
                && let Some(mut skeleton) = skeleton.clone()
            {
                self.legs_for(&skeleton);
                self.legs.save_legs(&Skel::new(
                    &mut skeleton,
                    &self.parents,
                    &mut self.poses,
                    &mut self.rots,
                ));
            }
            turn.bind_mut().limit.worded = worded;
            turn.bind_mut()
                .follow(skeleton.clone(), rate, dt, a[10], &self.legs.held_bones());
            // Read after the step, which opens the window on a body's first frame.
            let behind = if worded {
                turn.bind().limit.window()
            } else {
                0.0
            };
            // A leg still swinging past its pose is kept out of the floor by the body.
            if let Some(mut skeleton) = skeleton.clone() {
                self.legs_for(&skeleton);
                let mut s = Skel::new(
                    &mut skeleton,
                    &self.parents,
                    &mut self.poses,
                    &mut self.rots,
                );
                let floor = if grounded { floor_y.as_slice() } else { &[] };
                self.legs
                    .raise_body(&mut s, &xf(&to_figure), floor, a[9], dt);
            }
            // No second floor lift, which would bend the knee at once. A later capped step turns from these legs.
            if grounded {
                turn.bind_mut().drawn_as(skeleton.clone());
            }
            // Averaged legs carry the foot off its hold, which has the last word ([`LastWord`]). The average goes on
            // from its own turn, not from this.
            if behind <= 0.0 {
                self.legs.drop_word();
            }
            if behind > 0.0
                && let Some(mut skeleton) = skeleton.clone()
            {
                let strides = a[3] as i64 == 1;
                shoes = Some(tune);
                let word = LastWord {
                    height: WORD_HEIGHT,
                    reach: if strides {
                        a[7].min(WORD_REACH)
                    } else {
                        WORD_REACH
                    },
                    release: if strides { a[8] } else { WORD_RELEASE },
                    behind,
                    track: turn.bind().limit.tune_now(),
                    speed: turn.bind().limit.speed,
                    on_the_spot: turn.bind().limit.on_the_spot(),
                };
                let mut s = Skel::new(
                    &mut skeleton,
                    &self.parents,
                    &mut self.poses,
                    &mut self.rots,
                );
                self.legs.word_from(&turn.bind().limit, dt);
                let floor = if grounded { floor_y.as_slice() } else { &[] };
                let (world, figure) = (xf(&to_world), xf(&to_figure));
                self.legs
                    .last_word(&mut s, &world, &figure, floor, a[9], &word, dt);
                // The rig's feet hang off its root: left where the pose had them, the boots would slide on.
                self.legs.feet_within(&mut s, 0.0, None);
                // A capped step may be next, getting on a wall: it turns from the legs drawn.
                turn.bind_mut().limit.capped_from(&s);
            }
        } else if let Some(turn) = turn.as_ref() {
            let mut turn = turn.clone();
            // A foot stepping off its hold is the floor IK's, and a body off the floor (args[11] 1) draws its
            // legs as posed: a leg held back from either leaves its foot off the end of it.
            self.legs.drop_word();
            turn.bind_mut().limit.free_legs = self.legs.drawn_free(a[3] as i64, airborne);
            turn.bind_mut().step(skeleton.clone(), rate, dt, a[10]);
            turned = turn.bind().turned();
        }
        if grounded && turned {
            self.resettle(skeleton.clone(), to_world);
            self.on_floor(skeleton.clone(), to_figure, floor_y, a[9]);
            // The next step turns from the lifted legs, the pose drawn, not from the step's.
            if let Some(mut turn) = turn {
                turn.bind_mut().drawn_as(skeleton.clone());
            }
        }
        // On a wall too: the limits leave the leg short of the foot the wall IK placed.
        if on_wall && self.ankle_deg > 0.0 {
            let plane = Wall {
                normal: v3(wall.normal),
                d: wall.d,
            };
            self.feet_to_legs(&skeleton, Some(&plane));
        } else if a.len() > 12 && a[12] > 0.0 {
            self.feet_on_legs(skeleton.clone());
        }
        self.ankles(&skeleton, None);
        if let (Some(tune), Some(mut skeleton)) = (shoes, skeleton.clone()) {
            let mut s = Skel::new(
                &mut skeleton,
                &self.parents,
                &mut self.poses,
                &mut self.rots,
            );
            self.legs.last_shoes(&mut s, &tune, dt);
        }
        // A shoe held back stays within what its ankle bends.
        if shoes.is_some() {
            self.ankles(&skeleton, None);
        }
        self.legs.holding()
    }

    /// `GSHumanoidLegs.feet_on_legs`. A library with it also reads [method lower]'s [code]args[12][/code].
    #[func]
    pub(crate) fn feet_on_legs(&mut self, skeleton: Option<Gd<Skeleton3D>>) {
        crate::calls::hit("GSSimLegs.feet_on_legs");
        self.feet_to_legs(&skeleton, None);
    }

    /// The wall a body stands [param wall]'s legs on: as given, or pulled out to where the feet reach when the hips
    /// ride too far off it. The hips' distance and the legs' rest length decide, so the legs never stretch.
    #[func]
    pub(crate) fn feet_wall(&self, skeleton: Option<Gd<Skeleton3D>>, wall: Plane) -> Plane {
        crate::calls::hit("GSSimLegs.feet_wall");
        skeleton
            .and_then(|skeleton| wall_within_reach(&skeleton, wall))
            .unwrap_or(wall)
    }

    /// How far the floor under [param figure] stands above its origin, looked for up to [param reach]: 0 with no floor
    /// there, or one too steep to stand on.
    #[func]
    fn floor_lift(&self, figure: Option<Gd<Node3D>>, mask: u32, reach: f64) -> f64 {
        crate::calls::hit("GSSimLegs.floor_lift");
        figure
            .and_then(|figure| lift_of(&figure, mask, reach))
            .unwrap_or(0.0)
    }

    /// `GSHumanoidLegs.lowest_ankle`.
    #[func]
    pub(crate) fn lowest_ankle(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        to_figure: Transform3D,
        floor_y: PackedFloat32Array,
    ) -> f64 {
        crate::calls::hit("GSSimLegs.lowest_ankle");
        let Some(mut skeleton) = skeleton else {
            return f64::INFINITY;
        };
        self.legs_for(&skeleton);
        let s = Skel::new(
            &mut skeleton,
            &self.parents,
            &mut self.poses,
            &mut self.rots,
        );
        self.legs
            .lowest_ankle(&s, &xf(&to_figure), floor_y.as_slice())
    }

    /// `GSHumanoidLegs.hold_feet`.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn hold_feet(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        to_world: Transform3D,
        to_figure: Transform3D,
        floor_y: PackedFloat32Array,
        height: f64,
        settle: f64,
        reach: f64,
        release: f64,
        dt: f64,
    ) {
        crate::calls::hit("GSSimLegs.hold_feet");
        let Some(mut skeleton) = skeleton else { return };
        if floor_y.len() < gs_sim_figure::LEGS || dt <= 0.0 {
            return;
        }
        self.legs_for(&skeleton);
        let mut s = Skel::new(
            &mut skeleton,
            &self.parents,
            &mut self.poses,
            &mut self.rots,
        );
        self.legs.hold_feet(
            &mut s,
            &xf(&to_world),
            &xf(&to_figure),
            floor_y.as_slice(),
            height,
            settle,
            reach,
            release,
            dt,
        );
    }

    /// `GSHumanoidLegs.step_off`.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn step_off(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        to_world: Transform3D,
        to_figure: Transform3D,
        floor_y: PackedFloat32Array,
        height: f64,
        seconds: f64,
        lift: f64,
        dt: f64,
    ) {
        crate::calls::hit("GSSimLegs.step_off");
        let Some(mut skeleton) = skeleton else { return };
        if dt <= 0.0 || floor_y.len() < gs_sim_figure::LEGS {
            return;
        }
        self.legs_for(&skeleton);
        let mut s = Skel::new(
            &mut skeleton,
            &self.parents,
            &mut self.poses,
            &mut self.rots,
        );
        self.legs.step_off(
            &mut s,
            &xf(&to_world),
            &xf(&to_figure),
            floor_y.as_slice(),
            height,
            seconds,
            lift,
            dt,
        );
    }

    /// `GSHumanoidLegs.resettle`: on the legs the last call worked out (it does not look again).
    #[func]
    fn resettle(&mut self, skeleton: Option<Gd<Skeleton3D>>, to_world: Transform3D) {
        crate::calls::hit("GSSimLegs.resettle");
        let Some(mut skeleton) = skeleton else { return };
        if self.legs.floor_legs.is_empty() {
            return;
        }
        self.parents_for(&skeleton);
        let s = Skel::new(
            &mut skeleton,
            &self.parents,
            &mut self.poses,
            &mut self.rots,
        );
        self.legs.resettle(&s, &xf(&to_world));
    }

    /// True: [method lower] reads [code]args[11][/code], the body off the floor, and draws its legs as posed.
    #[func]
    fn frees_air_legs(&self) -> bool {
        crate::calls::hit("GSSimLegs.frees_air_legs");
        true
    }

    /// True: with [code]args[11][/code] 1, [method lower] steps the stride limit at no rate as well, not only the turn limit.
    #[func]
    fn frees_air_stride(&self) -> bool {
        crate::calls::hit("GSSimLegs.frees_air_stride");
        true
    }

    /// The standing foot planter in place of the step off: a planted foot steps once the pose is
    /// [param distance] m or [param angle] radians from it, one foot at a time, a step [param seconds]
    /// long and [param lift] m high. A distance of 0 turns it off (the step off of both feet at once).
    #[func]
    fn set_stand(&mut self, distance: f64, angle: f64, seconds: f64, lift: f64) {
        crate::calls::hit("GSSimLegs.set_stand");
        self.legs.set_stand(gs_sim_figure::stand::StandTune {
            distance,
            angle,
            seconds,
            lift,
        });
    }

    /// A stride's foot that travels without being planted passes [param clearance] m over the floor (0: as posed);
    /// with [param keep] a standing foot is held on as the body strides off and as it stops.
    #[func]
    fn set_step(&mut self, clearance: f64, keep: bool) {
        crate::calls::hit("GSSimLegs.set_step");
        self.legs
            .set_step(gs_sim_figure::step_clear::StepTune { clearance, keep });
    }

    #[func]
    pub(crate) fn holding(&self) -> bool {
        crate::calls::hit("GSSimLegs.holding");
        self.legs.holding()
    }

    #[func]
    pub(crate) fn arm(&mut self) {
        crate::calls::hit("GSSimLegs.arm");
        self.legs.arm();
    }

    #[func]
    fn let_go(&mut self) {
        crate::calls::hit("GSSimLegs.let_go");
        self.legs.let_go();
    }
}

/// One `GSHumanoidTurnLimit`: [method setup] with its bone names, then the same calls.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimTurnLimit {
    limit: TurnLimit,
    names: Vec<GString>,
    arm_names: Vec<GString>,
    seen: Seen,
    parents: Vec<i32>,
    poses: Vec<Option<Xform>>,
    rots: Vec<Option<Quat>>,
}

impl GSSimTurnLimit {
    /// Resolves the bones by name when the skeleton is a new one.
    fn find_bones(&mut self, skeleton: &Gd<Skeleton3D>) {
        let seen = Seen::of(skeleton);
        if self.seen == seen {
            return;
        }
        self.seen = seen;
        self.parents = parents_of(skeleton);
        let mut bones = Vec::new();
        let mut arm = Vec::new();
        for name in &self.names {
            let bone = skeleton.find_bone(name);
            if bone >= 0 {
                bones.push(bone);
                arm.push(self.arm_names.contains(name));
            }
        }
        self.limit.set_bones(bones, arm);
    }

    fn follow(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        rate: f64,
        dt: f64,
        arm_rate: f64,
        held: &[i32],
    ) {
        let Some(mut skeleton) = skeleton else {
            self.limit.forget();
            return;
        };
        self.find_bones(&skeleton);
        let mut s = Skel::new(
            &mut skeleton,
            &self.parents,
            &mut self.poses,
            &mut self.rots,
        );
        self.limit.follow(&mut s, rate, dt, arm_rate, held);
    }
}

#[godot_api]
impl GSSimTurnLimit {
    /// The bones to turn, and those of them the arm rate governs.
    #[func]
    fn setup(&mut self, names: PackedStringArray, arm_names: PackedStringArray) {
        crate::calls::hit("GSSimTurnLimit.setup");
        self.names = names.as_slice().to_vec();
        self.arm_names = arm_names.as_slice().to_vec();
        self.seen = Seen::default();
        self.limit = TurnLimit::default();
    }

    /// `GSHumanoidTurnLimit.step`.
    #[func]
    fn step(&mut self, skeleton: Option<Gd<Skeleton3D>>, rate: f64, dt: f64, arm_rate: f64) {
        crate::calls::hit("GSSimTurnLimit.step");
        let Some(mut skeleton) = skeleton else {
            self.limit.forget();
            return;
        };
        if rate <= 0.0 {
            self.limit.forget();
            return;
        }
        self.find_bones(&skeleton);
        let mut s = Skel::new(
            &mut skeleton,
            &self.parents,
            &mut self.poses,
            &mut self.rots,
        );
        self.limit.step(&mut s, rate, dt, arm_rate);
    }

    /// Draws the legs as a follower of their pose in [method GSSimLegs.lower], not under its turn rate, while the body
    /// is off the floor and for [param land_time] seconds after: a leg bone's
    /// turn speed changes by at most [param accel] (radians a second squared), braking for the pose with
    /// [param brake] of it, and a stride's foot is held from [param plant_height] metres over its rest height down.
    /// A leg whose foot is held while the body moves under [param slow_speed] metres a second takes
    /// [param slow_accel] when that is more. [param accel] 0 (the start) is the rate cap. The arms keep their rate either way.
    #[func]
    fn set_accel(
        &mut self,
        accel: f64,
        brake: f64,
        plant_height: f64,
        slow_accel: f64,
        slow_speed: f64,
        land_time: f64,
    ) {
        crate::calls::hit("GSSimTurnLimit.set_accel");
        self.limit.tune = gs_sim_figure::track::TrackTune {
            accel: accel.max(0.0),
            brake,
            plant_height,
            slow_accel,
            slow_speed,
            land_time,
            ..self.limit.tune
        };
    }

    /// Draws the legs [method set_accel] follows as the mean of their poses over the last [param window] seconds
    /// ([param window_speed] more per metre a second over its `slow_speed`), on the floor too: a planted foot stands
    /// where the rate cap dragged it. [param window] 0 (the start) is none. On the floor, once a landing is over, a leg
    /// takes [param floor_accel] when that is more than [method set_accel]'s.
    #[func]
    fn set_even(&mut self, window: f64, window_speed: f64, floor_accel: f64) {
        crate::calls::hit("GSSimTurnLimit.set_even");
        self.limit.tune.window = window.max(0.0);
        self.limit.tune.window_speed = window_speed.max(0.0);
        self.limit.tune.floor_accel = floor_accel.max(0.0);
    }

    /// Past [param speed] metres a second along the ground [method set_even]'s floor_accel grows with the square of
    /// the speed, as the turn a stride needs does with its cadence. 0 (the start) leaves it.
    #[func]
    fn set_floor_speed(&mut self, speed: f64) {
        crate::calls::hit("GSSimTurnLimit.set_floor_speed");
        self.limit.tune.floor_speed = speed.max(0.0);
    }

    /// The most a followed leg and its shoe speed up as drawn, radians a second squared, however much more
    /// [method set_even]'s floor_accel grew to. 0 (the start) is no bound, and leaves the shoes as posed.
    #[func]
    fn set_last_accel(&mut self, accel: f64) {
        crate::calls::hit("GSSimTurnLimit.set_last_accel");
        self.limit.tune.last_accel = accel.max(0.0);
    }

    /// `GSHumanoidTurnLimit.restore`.
    #[func]
    fn restore(&mut self, skeleton: Option<Gd<Skeleton3D>>) {
        crate::calls::hit("GSSimTurnLimit.restore");
        match skeleton {
            Some(mut skeleton) => {
                let mut s = Skel::new(
                    &mut skeleton,
                    &self.parents,
                    &mut self.poses,
                    &mut self.rots,
                );
                self.limit.restore(Some(&mut s));
            }
            None => self.limit.restore(None::<&mut Skel>),
        }
    }

    /// `GSHumanoidTurnLimit.drawn_as`.
    #[func]
    pub(crate) fn drawn_as(&mut self, skeleton: Option<Gd<Skeleton3D>>) {
        crate::calls::hit("GSSimTurnLimit.drawn_as");
        let Some(mut skeleton) = skeleton else {
            return;
        };
        if self.seen != Seen::of(&skeleton) {
            return;
        }
        let s = Skel::new(
            &mut skeleton,
            &self.parents,
            &mut self.poses,
            &mut self.rots,
        );
        self.limit.drawn_as(&s);
    }

    /// `GSHumanoidTurnLimit.ease`: seconds to reach the rate cap from rest; 0 = a hard cap.
    #[func]
    fn set_ease(&mut self, seconds: f64) {
        crate::calls::hit("GSSimTurnLimit.set_ease");
        self.limit.ease = seconds.max(0.0);
    }

    /// `GSHumanoidTurnLimit.free_legs`: the leg bones are drawn as posed until set false.
    #[func]
    fn set_free_legs(&mut self, free: bool) {
        crate::calls::hit("GSSimTurnLimit.set_free_legs");
        self.limit.free_legs = free;
    }

    #[func]
    pub(crate) fn turned(&self) -> bool {
        crate::calls::hit("GSSimTurnLimit.turned");
        self.limit.turned()
    }

    #[func]
    pub(crate) fn clear(&mut self) {
        crate::calls::hit("GSSimTurnLimit.clear");
        self.limit.clear();
    }
}

/// One figure's arm posing after its clip: `GSHumanoidAim.apply_plan`, the gun arm's
/// `GSHumanoidCarryPose.apply` and the support hand's `GSHumanoidIk.two_bone_under`. The script
/// keeps the plans, chains and its carry state; this side caches the skeleton's parents and what
/// the carry measured on the body and baked from the style.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFigurePose {
    parents: Vec<i32>,
    parents_seen: Seen,
    poses: Vec<Option<Xform>>,
    rots: Vec<Option<Quat>>,
    carry_body: Option<CarryBody>,
    chest_kick: gs_sim_figure::ChestKick,
    carry_style: Option<CarryStyle>,
    carry_state: Option<Gd<GSSimCarryState>>,
    /// The ease out of a clip cut the next [`GSSimFigurePose::upper`] writes over its aim.
    pub(crate) pending: Option<Blend>,
    /// The reference rotations each arm solves from, by upper-arm bone ([method arm_base]).
    arm_bases: Vec<(i32, [Quat; 2])>,
}

/// One step of `GSHumanoidBlend`: the pose left behind, and how far the drawn one is from it.
pub(crate) struct Blend {
    pub(crate) rots: Vec<(i32, Quat)>,
    pub(crate) spots: Vec<(i32, Vec3)>,
    pub(crate) weight: f32,
}

impl Blend {
    pub(crate) fn write(&self, s: &mut Skel) {
        for &(bone, from) in &self.rots {
            let now = s.rot(bone);
            s.set_rot(bone, gs_sim_math::quat_slerp(from, now, self.weight));
        }
        for &(bone, from) in &self.spots {
            let now = s.pose(bone).origin;
            let lerp = |a, b| gs_sim_math::lerp_f32(a, b, self.weight);
            let at = Vec3 {
                x: lerp(from.x, now.x),
                y: lerp(from.y, now.y),
                z: lerp(from.z, now.z),
            };
            s.set_pos(bone, at);
        }
    }
}

impl GSSimFigurePose {
    fn arm_base_of(&self, upper: i32) -> Option<[Quat; 2]> {
        self.arm_bases
            .iter()
            .find(|(bone, _)| *bone == upper)
            .map(|(_, q)| *q)
    }

    /// The script's full frame, or its short one ([`CarryDraw`]) with the carry state's eases.
    fn carry_frame(&self, v: &[f64]) -> Option<CarryFrame> {
        match CarryDraw::from_slice(v) {
            Some(draw) => Some(self.carry_state.as_ref()?.bind().frame(draw)),
            None => CarryFrame::from_slice(v).map(|frame| CarryFrame {
                swing: self.elbow_swing(),
                ..frame
            }),
        }
    }

    /// Turns this frame's elbow swing into the skeleton's space and returns it.
    fn swing_in(&mut self, to_figure: &Transform3D) -> Vector3 {
        self.carry_state.as_mut().map_or(Vector3::ZERO, |s| {
            let mut s = s.bind_mut();
            s.swing_in(to_figure);
            s.pole_by()
        })
    }

    /// [`Self::support`] with a pole that already swings.
    pub(crate) fn support_on(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        bones: &PackedInt32Array,
        chain: &PackedInt32Array,
        target: Vector3,
        pole: Vector3,
        weight: f64,
    ) {
        let Some(mut skeleton) = skeleton else { return };
        let &[a, b, c] = bones.as_slice() else { return };
        let base = self.arm_base_of(a);
        self.parents_for(&skeleton);
        let mut s = Skel::new(
            &mut skeleton,
            &self.parents,
            &mut self.poses,
            &mut self.rots,
        );
        let under = gs_sim_figure::chain_pose(&s, chain.as_slice());
        gs_sim_figure::two_bone_from(
            &mut s,
            [a, b, c],
            &under,
            base.as_ref(),
            v3(target),
            v3(pole),
            weight,
        );
    }

    /// How far this frame's stride swings the elbows, off the carry's state.
    pub(crate) fn elbow_swing(&self) -> f64 {
        self.carry_state.as_ref().map_or(0.0, |s| s.bind().swing())
    }

    fn parents_for(&mut self, skeleton: &Gd<Skeleton3D>) {
        let seen = Seen::of(skeleton);
        if self.parents_seen != seen {
            self.parents_seen = seen;
            self.parents = parents_of(skeleton);
        }
    }
}

#[godot_api]
impl GSSimFigurePose {
    /// `GSHumanoidAim.apply_plan` with the plan flat (index, parent, share, 1 for an arm bone) and
    /// the sprint drop worked out: [param drop] is `-SPRINT_DROP * sprint_blend`.
    #[func]
    pub(crate) fn aim(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        plan: PackedFloat64Array,
        to_figure: Transform3D,
        pitch: f64,
        drop: f64,
    ) {
        crate::calls::hit("GSSimFigurePose.aim");
        let Some(mut skeleton) = skeleton else { return };
        self.parents_for(&skeleton);
        let rows = xf(&to_figure).rows;
        let mut s = Skel::new(
            &mut skeleton,
            &self.parents,
            &mut self.poses,
            &mut self.rots,
        );
        gs_sim_figure::aim(&mut s, plan.as_slice(), &rows, pitch, drop);
    }

    /// `GSHumanoidIk.two_bone_under(skeleton, bones, chain_pose(skeleton, chain), target, pole, weight)`.
    #[func]
    pub(crate) fn support(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        bones: PackedInt32Array,
        chain: PackedInt32Array,
        target: Vector3,
        pole: Vector3,
        weight: f64,
    ) {
        crate::calls::hit("GSSimFigurePose.support");
        let by = self
            .carry_state
            .as_ref()
            .map_or(Vector3::ZERO, |s| s.bind().pole_by());
        self.support_on(skeleton, &bones, &chain, target, pole + by, weight);
    }

    /// Both hands on a mounted gun, the waist leaning at most [param lean] radians to reach:
    /// [param arms] is upper, lower and hand of the right arm then the left, targets and poles in
    /// skeleton space (`gs_sim_figure::brace`). [param hinge] -1 never leans.
    #[func]
    pub(crate) fn brace(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        hinge: i32,
        arms: PackedInt32Array,
        targets: PackedVector3Array,
        poles: PackedVector3Array,
        lean: f64,
    ) {
        crate::calls::hit("GSSimFigurePose.brace");
        let Some(mut skeleton) = skeleton else { return };
        let (&[a, b, c, d, e, f], &[right, left], &[out_right, out_left]) =
            (arms.as_slice(), targets.as_slice(), poles.as_slice())
        else {
            return;
        };
        let count = skeleton.get_bone_count();
        let known = |bone: &i32| (0..count).contains(bone);
        if hinge >= count || !arms.as_slice().iter().all(known) {
            return;
        }
        self.parents_for(&skeleton);
        let mut s = Skel::new(
            &mut skeleton,
            &self.parents,
            &mut self.poses,
            &mut self.rots,
        );
        gs_sim_figure::brace(
            &mut s,
            hinge,
            &[[a, b, c], [d, e, f]],
            &[v3(right), v3(left)],
            &[v3(out_right), v3(out_left)],
            lean,
        );
    }

    /// What `GSHumanoidCarryPose._measure` found on a body, quaternions packed four floats each.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn carry_body(
        &mut self,
        chest_chain: PackedInt32Array,
        shoulder: i32,
        hand_frame: Transform3D,
        hand_frame_inv: Transform3D,
        chest_ref: Transform3D,
        hand_rest: Quaternion,
        fingers: PackedInt32Array,
        finger_rest: PackedFloat32Array,
        grip_bones: PackedInt32Array,
        grip_pose: PackedFloat32Array,
    ) {
        crate::calls::hit("GSSimFigurePose.carry_body");
        self.chest_kick = None;
        self.carry_body = Some(CarryBody {
            chest_chain: chest_chain.to_vec(),
            shoulder,
            hand_frame: xf(&hand_frame),
            hand_frame_inv: xf(&hand_frame_inv),
            chest_ref: xf(&chest_ref),
            arm_base: None,
            hand_rest: [hand_rest.x, hand_rest.y, hand_rest.z, hand_rest.w],
            fingers: fingers.to_vec(),
            finger_rest: quats(&finger_rest),
            grip_bones: grip_bones.to_vec(),
            grip_pose: quats(&grip_pose),
        });
    }

    /// The pose an arm is solved from, by its upper-arm bone [param bone]: the skeleton-space poses
    /// of the shoulder, upper and lower arm at the held-gun idle. [method carry], [method support]
    /// and [method upper] then start the solve from these rather than from the clip's pose, so the
    /// arm's roll holds through a clip change. Given once a body.
    #[func]
    fn arm_base(
        &mut self,
        bone: i32,
        shoulder: Transform3D,
        upper: Transform3D,
        lower: Transform3D,
    ) {
        crate::calls::hit("GSSimFigurePose.arm_base");
        let turns = gs_sim_figure::held_turns(&xf(&shoulder), &xf(&upper), &xf(&lower));
        self.arm_bases.retain(|(b, _)| *b != bone);
        self.arm_bases.push((bone, turns));
    }

    /// Whether [`GSSimFigurePose::carry_style`] reads a seventh value, the body kick in degrees.
    #[func]
    fn carry_kicks_body(&self) -> bool {
        crate::calls::hit("GSSimFigurePose.carry_kicks_body");
        true
    }

    /// Whether [`GSSimFigurePose::carry_style`] reads an eighth value, the grip's pitch cap in degrees.
    #[func]
    fn carry_caps_grip(&self) -> bool {
        crate::calls::hit("GSSimFigurePose.carry_caps_grip");
        true
    }

    /// Whether [`GSSimFigurePose::carry_style`] reads a ninth value, how far a look off level raises the gun.
    #[func]
    fn carry_raises_look(&self) -> bool {
        crate::calls::hit("GSSimFigurePose.carry_raises_look");
        true
    }

    /// A `GSHumanoidCarry` as the carry reads it: the five grips and baked turns (ready, sprint,
    /// aim, reload, swap), `values` = follow, kick, kick_climb, bolt, bolt_back, bolt_roll[, body_kick
    /// [, grip_pitch_up[, look_raise]]].
    #[func]
    pub(crate) fn carry_style(
        &mut self,
        grips: PackedVector3Array,
        turns: PackedFloat32Array,
        values: PackedFloat64Array,
        walk_sway: Vector3,
        run_sway: Vector3,
        support: Vector3,
    ) {
        crate::calls::hit("GSSimFigurePose.carry_style");
        let turns = quats(&turns);
        let (
            Ok(g),
            Ok(t),
            &[
                follow,
                kick,
                kick_climb,
                bolt,
                bolt_back,
                bolt_roll,
                ref more @ ..,
            ],
        ) = (
            <[Vector3; 5]>::try_from(grips.as_slice()),
            <[Quat; 5]>::try_from(turns.as_slice()),
            values.as_slice(),
        )
        else {
            self.carry_style = None;
            return;
        };
        self.carry_style = Some(CarryStyle {
            grips: g.map(v3),
            turns: t,
            follow,
            walk_sway: v3(walk_sway),
            run_sway: v3(run_sway),
            kick,
            kick_climb,
            body_kick: more.first().copied().unwrap_or(0.0),
            grip_pitch_up: more.get(1).copied().unwrap_or(0.0),
            look_raise: more.get(2).copied().unwrap_or(0.0),
            bolt,
            bolt_back,
            bolt_roll,
            support: v3(support),
            reload_kind: 0,
        });
    }

    /// The reload's choreography for the style just given (`gs_sim_figure::reload`), 0 the shared path.
    #[func]
    pub(crate) fn carry_reload(&mut self, kind: i64) {
        crate::calls::hit("GSSimFigurePose.carry_reload");
        if let Some(style) = self.carry_style.as_mut() {
            style.reload_kind = u8::try_from(kind).unwrap_or(0);
        }
    }

    /// The carry whose eases a short frame takes: weight drawn, sprint, phase, pitch, size, speed, 1
    /// for the other hand on the gun. Null: every frame is a full one.
    #[func]
    pub(crate) fn set_carry_state(&mut self, state: Option<Gd<GSSimCarryState>>) {
        crate::calls::hit("GSSimFigurePose.set_carry_state");
        self.carry_state = state;
    }

    /// `GSHumanoidCarryPose.apply` past its checks: poses the gun arm (`bones`: upper, lower,
    /// hand) and returns the support grip, `Vector3.INF` for none. `frame` is the
    /// [`CarryFrame`] layout; `keyed` whether the clip keys each finger root.
    #[func]
    pub(crate) fn carry(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        bones: PackedInt32Array,
        keyed: PackedByteArray,
        to_figure: Transform3D,
        frame: PackedFloat64Array,
    ) -> Vector3 {
        crate::calls::hit("GSSimFigurePose.carry");
        self.swing_in(&to_figure);
        let none = Vector3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);
        let base = bones.as_slice().first().and_then(|&a| self.arm_base_of(a));
        if let Some(body) = self.carry_body.as_mut() {
            body.arm_base = base;
        }
        let (Some(mut skeleton), Some(body), Some(style)) = (
            skeleton,
            self.carry_body.as_ref(),
            self.carry_style.as_ref(),
        ) else {
            return none;
        };
        let (&[a, b, c], Some(f)) = (bones.as_slice(), self.carry_frame(frame.as_slice())) else {
            return none;
        };
        let seen = Seen::of(&skeleton);
        if self.parents_seen != seen {
            self.parents_seen = seen;
            self.parents = parents_of(&skeleton);
        }
        let mut s = Skel::new(
            &mut skeleton,
            &self.parents,
            &mut self.poses,
            &mut self.rots,
        );
        gs_sim_figure::body_kick(
            &mut s,
            &body.chest_chain,
            &xf(&to_figure),
            f.chest_degrees(style),
            &mut self.chest_kick,
        );
        match gs_sim_figure::carry(
            &mut s,
            body,
            style,
            [a, b, c],
            keyed.as_slice(),
            &xf(&to_figure),
            &f,
        ) {
            Some(v) => Vector3::new(v.x, v.y, v.z),
            None => none,
        }
    }

    /// A figure's bone work between its overlays and its swim in one call, in the script's order and
    /// on one read of each bone: the aim (`aim`, skipped for an empty [param plan]), the legs' turn
    /// (`GSSimLegs.apply`, skipped for a null [param legs]), the carry (`carry`, skipped for empty
    /// [param carry_bones]) and the support hand (`support`, skipped unless [param support_bones]
    /// holds three). [param values]: pitch, drop, twist, up (3), support target (3), pole (3), support
    /// weight, then 1 to aim the support hand at the grip this call's carry returns instead of the
    /// target. Returns the carry's grip, `Vector3.INF` for none or no carry.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn upper(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        legs: Option<Gd<GSSimLegs>>,
        to_figure: Transform3D,
        plan: PackedFloat64Array,
        values: PackedFloat64Array,
        carry_bones: PackedInt32Array,
        keyed: PackedByteArray,
        carry_frame: PackedFloat64Array,
        support_bones: PackedInt32Array,
        chain: PackedInt32Array,
    ) -> Vector3 {
        crate::calls::hit("GSSimFigurePose.upper");
        let by = self.swing_in(&to_figure);
        let mut values = values;
        if by != Vector3::ZERO && values.len() == 14 {
            for (at, add) in values.as_mut_slice()[9..12].iter_mut().zip(by.to_array()) {
                *at += f64::from(add);
            }
        }
        self.upper_on(
            skeleton,
            legs,
            to_figure,
            plan,
            values,
            carry_bones,
            keyed,
            carry_frame,
            support_bones,
            chain,
            None,
        )
    }
}

impl GSSimFigurePose {
    /// [`Self::upper`] with the support target as a point on a bone (`on_bone`), read once the aim,
    /// the legs and the carry have moved that bone. The target in `values` was read before them:
    /// solved toward that, the arm rolled 48 degrees away from a solve toward the drawn gun, and
    /// the hold after it kept the roll.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn upper_on(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        legs: Option<Gd<GSSimLegs>>,
        to_figure: Transform3D,
        plan: PackedFloat64Array,
        values: PackedFloat64Array,
        carry_bones: PackedInt32Array,
        keyed: PackedByteArray,
        carry_frame: PackedFloat64Array,
        support_bones: PackedInt32Array,
        chain: PackedInt32Array,
        on_bone: Option<(i32, Vector3)>,
    ) -> Vector3 {
        let none = Vector3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);
        let Some(mut skeleton) = skeleton else {
            return none;
        };
        let &[
            pitch,
            drop,
            twist,
            ux,
            uy,
            uz,
            tx,
            ty,
            tz,
            px,
            py,
            pz,
            weight,
            from_carry,
        ] = values.as_slice()
        else {
            return none;
        };
        let mut legs = legs.and_then(|mut l| {
            let bones = l.bind_mut().twist_bones(&skeleton);
            bones.map(|b| (l, b))
        });
        let frame = self.carry_frame(carry_frame.as_slice());
        let base = support_bones
            .as_slice()
            .first()
            .and_then(|&a| self.arm_base_of(a));
        let gun_base = carry_bones
            .as_slice()
            .first()
            .and_then(|&a| self.arm_base_of(a));
        if let Some(body) = self.carry_body.as_mut() {
            body.arm_base = gun_base;
        }
        self.parents_for(&skeleton);
        let to = xf(&to_figure);
        let ease = self.pending.take();
        let mut s = Skel::new(
            &mut skeleton,
            &self.parents,
            &mut self.poses,
            &mut self.rots,
        );
        if !plan.is_empty() {
            gs_sim_figure::aim(&mut s, plan.as_slice(), &to.rows, pitch, drop);
        }
        if let Some(ease) = ease {
            ease.write(&mut s);
        }
        if let Some((l, (root, hips))) = legs.as_mut() {
            let up = Vec3 {
                x: ux as f32,
                y: uy as f32,
                z: uz as f32,
            };
            l.bind_mut().legs.apply(&mut s, *root, *hips, up, twist);
        }
        let mut grip = None;
        let mut carried = false;
        if let (&[a, b, c], Some(body), Some(style), Some(f)) = (
            carry_bones.as_slice(),
            self.carry_body.as_ref(),
            self.carry_style.as_ref(),
            frame,
        ) {
            carried = true;
            gs_sim_figure::body_kick(
                &mut s,
                &body.chest_chain,
                &to,
                f.chest_degrees(style),
                &mut self.chest_kick,
            );
            grip = gs_sim_figure::carry(&mut s, body, style, [a, b, c], keyed.as_slice(), &to, &f);
        }
        if let &[a, b, c] = support_bones.as_slice() {
            let target = if from_carry != 0.0 && carried {
                grip
            } else if let Some((bone, point)) = on_bone {
                let point = Vec3 {
                    x: point.x,
                    y: point.y,
                    z: point.z,
                };
                Some(gs_sim_figure::global_pose(&s, bone).xform(point))
            } else {
                Some(Vec3 {
                    x: tx as f32,
                    y: ty as f32,
                    z: tz as f32,
                })
            };
            if let Some(t) =
                target.filter(|t| t.x.is_finite() && t.y.is_finite() && t.z.is_finite())
            {
                let pole = Vec3 {
                    x: px as f32,
                    y: py as f32,
                    z: pz as f32,
                };
                let under = gs_sim_figure::chain_pose(&s, chain.as_slice());
                gs_sim_figure::two_bone_from(
                    &mut s,
                    [a, b, c],
                    &under,
                    base.as_ref(),
                    t,
                    pole,
                    weight,
                );
            }
        }
        match grip {
            Some(v) => Vector3::new(v.x, v.y, v.z),
            None => none,
        }
    }
}
