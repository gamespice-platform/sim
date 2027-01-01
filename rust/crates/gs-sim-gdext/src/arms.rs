//! `GSSimViewArms`: the view arms' elbow clearance scan (gs-player-char `GSViewArmsClear.scan`), one
//! arm's whole reach (`GSPlayerViewArms._reach`), the lean and stretch before it, and the trunk hold
//! and swap ease around it, bit for bit the script's. Presentation only: it
//! never feeds the simulation.

use std::cell::Cell;

use godot::builtin::{AnyDictionary, Variant};
use godot::classes::Skeleton3D;
use godot::prelude::*;
use gs_sim_arms::{
    Aabb as Box3, ArmIn, LeanIn, Pose, PoseXform, StretchIn, Swap, SwapView, Trunk, Vec3 as V3,
    Xform, lean, reach_arm, scan, stretch, trunk_hold,
};

#[inline]
pub(crate) fn v3(v: Vector3) -> V3 {
    V3::new(v.x, v.y, v.z)
}

#[inline]
pub(crate) fn pxf(t: &Transform3D) -> PoseXform {
    let rows = t.basis.rows;
    PoseXform {
        rows: [v3(rows[0]), v3(rows[1]), v3(rows[2])],
        origin: v3(t.origin),
    }
}

/// The skeleton behind [`Pose`]: parents read once per skeleton, local poses read once per call and
/// dropped when a bone is set.
pub(crate) struct Skel<'a> {
    pub(crate) gd: &'a mut Gd<Skeleton3D>,
    parents: &'a [i32],
    poses: &'a [Cell<Option<PoseXform>>],
}

impl Pose for Skel<'_> {
    fn parent(&self, bone: i32) -> i32 {
        self.parents.get(bone as usize).copied().unwrap_or(-1)
    }

    fn pose(&self, bone: i32) -> PoseXform {
        let slot = self.poses.get(bone as usize);
        if let Some(x) = slot.and_then(Cell::get) {
            return x;
        }
        let x = pxf(&self.gd.get_bone_pose(bone));
        if let Some(slot) = slot {
            slot.set(Some(x));
        }
        x
    }

    fn rot(&self, bone: i32) -> [f32; 4] {
        let q = self.gd.get_bone_pose_rotation(bone);
        [q.x, q.y, q.z, q.w]
    }

    fn set_rot(&mut self, bone: i32, q: [f32; 4]) {
        self.gd
            .set_bone_pose_rotation(bone, Quaternion::new(q[0], q[1], q[2], q[3]));
        if let Some(slot) = self.poses.get(bone as usize) {
            slot.set(None);
        }
    }

    fn set_pos(&mut self, bone: i32, v: V3) {
        self.gd
            .set_bone_pose_position(bone, Vector3::new(v.x, v.y, v.z));
        if let Some(slot) = self.poses.get(bone as usize) {
            slot.set(None);
        }
    }
}

/// The skeleton's parents, read once, and the pose cache's memory.
#[derive(Default)]
pub(crate) struct Rig {
    skeleton: Option<InstanceId>,
    parents: Vec<i32>,
    poses: Vec<Option<PoseXform>>,
}

impl Rig {
    /// `skeleton` as a [`Pose`], with an empty pose cache.
    pub(crate) fn on<'a>(&'a mut self, skeleton: &'a mut Gd<Skeleton3D>) -> Skel<'a> {
        let id = skeleton.instance_id();
        let count = skeleton.get_bone_count().max(0) as usize;
        if self.skeleton != Some(id) || self.parents.len() != count {
            self.skeleton = Some(id);
            self.parents = (0..count as i32)
                .map(|i| skeleton.get_bone_parent(i))
                .collect();
        }
        self.poses.clear();
        self.poses.resize(count, None);
        Skel {
            gd: skeleton,
            parents: &self.parents,
            poses: Cell::from_mut(self.poses.as_mut_slice()).as_slice_of_cells(),
        }
    }
}

/// An arm's three bones, or none when the array is not one arm.
pub(crate) fn arm(bones: &PackedInt32Array) -> Option<[i32; 3]> {
    <[i32; 3]>::try_from(bones.as_slice()).ok()
}

/// One per view arms node; keeps the skeleton's parents, the trunk's means and the last drawn arms.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimViewArms {
    pub(crate) rig: Rig,
    trunk: Vec<Trunk>,
    swap: Swap,
    pub(crate) moved: Vec<i32>,
    /// What the whole reach (`arms_pass`) stretched and puts back.
    pub(crate) pass: crate::arms_pass::Stretched,
    /// The right and left gloves the sleeves end in (`arms_sleeve`).
    pub(crate) sleeves: [Option<crate::arms_sleeve::Glove>; 2],
}

#[godot_api]
impl GSSimViewArms {
    /// The hand kind a held weapon poses with: its art's own id in `kinds`, else its pose's in `poses`, else a rifle.
    #[func]
    pub(crate) fn hand_kind(
        art: Option<Gd<godot::classes::Object>>,
        kinds: AnyDictionary,
        pose: StringName,
        poses: AnyDictionary,
    ) -> StringName {
        crate::calls::hit("GSSimViewArms.hand_kind");
        let id = art.map_or_else(Variant::nil, |a| a.get("id"));
        let id = if id.is_nil() {
            StringName::default().to_variant()
        } else {
            id
        };
        crate::any_dict::read(kinds)
            .get(&id)
            .or_else(|| crate::any_dict::read(poses).get(&pose.to_variant()))
            .and_then(|v| v.try_to_relaxed::<StringName>().ok())
            .unwrap_or_else(|| StringName::from("rifle"))
    }

    /// `GSViewArmsClear.scan`'s `[turned.x, turned.y, turned.z, turn, depth]`.
    #[allow(clippy::too_many_arguments)]
    #[func]
    fn clear_pole(
        &self,
        shoulder: Vector3,
        target: Vector3,
        lengths: Vector2,
        pole: Vector3,
        dir: Vector3,
        to_anchor: Transform3D,
        bounds: Aabb,
        up: Vector3,
        prev_turn: f64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimViewArms.clear_pole");
        let rows = to_anchor.basis.rows;
        let xf = Xform {
            rows: [v3(rows[0]), v3(rows[1]), v3(rows[2])],
            origin: v3(to_anchor.origin),
        };
        let b = Box3 {
            position: v3(bounds.position),
            size: v3(bounds.size),
        };
        let c = scan(
            v3(shoulder),
            v3(target),
            lengths.x,
            lengths.y,
            v3(pole),
            v3(dir),
            &xf,
            &b,
            v3(up),
            prev_turn,
        );
        PackedFloat64Array::from(
            &[
                c.turned.x as f64,
                c.turned.y as f64,
                c.turned.z as f64,
                c.turn,
                c.depth,
            ][..],
        )
    }

    /// One arm of `GSPlayerViewArms._reach` on `skeleton`'s `bones` (upper arm, forearm, hand end):
    /// `vecs` is `[target, slide_to, pole, down, up]`, `state` `[prev_turn, last_pole.xyz, speed]`,
    /// `flags` gs-sim-arms' `EXTEND | SLIDE | CLEAR | UNWIND | HOLD_CLEAR_TURN`. Returns
    /// `[extended, turn, depth, pole.xyz, speed, gap, target.xyz]`.
    #[allow(clippy::too_many_arguments)]
    #[func]
    fn reach_arm(
        &mut self,
        mut skeleton: Gd<Skeleton3D>,
        bones: PackedInt32Array,
        skel_xf: Transform3D,
        to_skeleton: Transform3D,
        to_anchor: Transform3D,
        bounds: Aabb,
        vecs: PackedVector3Array,
        flags: i64,
        extend_max: f64,
        state: PackedFloat64Array,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimViewArms.reach_arm");
        let (b, v, st) = (bones.as_slice(), vecs.as_slice(), state.as_slice());
        if b.len() < 3 || v.len() < 5 || st.len() < 5 {
            godot_error!("GSSimViewArms.reach_arm: 3 bones, 5 vectors and 5 state values");
            return PackedFloat64Array::new();
        }
        let input = ArmIn {
            bones: [b[0], b[1], b[2]],
            skel: pxf(&skel_xf),
            to_skel: pxf(&to_skeleton),
            to_anchor: pxf(&to_anchor),
            bounds: Box3 {
                position: v3(bounds.position),
                size: v3(bounds.size),
            },
            target: v3(v[0]),
            slide_to: v3(v[1]),
            pole: v3(v[2]),
            down: v3(v[3]),
            up: v3(v[4]),
            flags: flags as u32,
            extend_max,
            prev_turn: st[0],
            last_pole: V3::new(st[1] as f32, st[2] as f32, st[3] as f32),
            speed: st[4],
        };
        let o = reach_arm(&mut self.rig.on(&mut skeleton), &input);
        let vals = [
            o.extended,
            o.turn,
            o.depth,
            o.pole.x as f64,
            o.pole.y as f64,
            o.pole.z as f64,
            o.speed,
            o.gap,
            o.target.x as f64,
            o.target.y as f64,
            o.target.z as f64,
        ];
        PackedFloat64Array::from(&vals[..])
    }

    /// The trunk bones [`Self::trunk_hold`] holds: each one's mean rotation as 4 floats (all 0: leave
    /// it) and place (not finite: leave it). Set when the skeleton or the clip changes.
    #[func]
    pub(crate) fn trunk_set(
        &mut self,
        bones: PackedInt32Array,
        means: PackedFloat32Array,
        places: PackedVector3Array,
    ) {
        crate::calls::hit("GSSimViewArms.trunk_set");
        self.trunk.clear();
        if means.len() != bones.len() * 4 || places.len() != bones.len() {
            godot_error!("GSSimViewArms.trunk_set: 4 mean floats and a place for each bone");
            return;
        }
        let means = means.as_slice().as_chunks::<4>().0;
        let rows = bones.as_slice().iter().zip(means).zip(places.as_slice());
        self.trunk
            .extend(rows.map(|((&bone, &mean), &place)| Trunk {
                bone,
                mean,
                place: v3(place),
            }));
    }

    /// `GSPlayerViewArms._hold_trunk`: each trunk bone taken `hold` (0 to 1) of the way to its mean.
    #[func]
    pub(crate) fn trunk_hold(&mut self, mut skeleton: Gd<Skeleton3D>, hold: f64) {
        crate::calls::hit("GSSimViewArms.trunk_hold");
        trunk_hold(&mut self.rig.on(&mut skeleton), &self.trunk, hold);
    }

    /// The bones a cut eases, and the firing and support wrist (-1 without one).
    /// The kept pose stays while the bones are the same.
    #[func]
    pub(crate) fn swap_set(&mut self, bones: PackedInt32Array, right_wrist: i32, left_wrist: i32) {
        crate::calls::hit("GSSimViewArms.swap_set");
        self.swap.set(bones.as_slice(), [right_wrist, left_wrist]);
    }

    /// `GSPlayerViewArms._swap_blend`'s ease from the pose [`Self::swap_keep`] kept, `t` of the way.
    /// `starts` is each wrist's distance from the eye at the cut. A cut made with the arms under the
    /// camera's view goes straight to the end.
    #[func]
    pub(crate) fn swap_ease(
        &mut self,
        mut skeleton: Gd<Skeleton3D>,
        skel_xf: Transform3D,
        eye: Vector3,
        t: f64,
        starts: Vector2,
        folded: bool,
    ) {
        crate::calls::hit("GSSimViewArms.swap_ease");
        let starts = [starts.x as f64, starts.y as f64];
        let node = skeleton.clone();
        let view = || {
            let camera = node.get_viewport()?.get_camera_3d()?;
            Some(SwapView {
                skel_to_eye: pxf(&(camera.get_global_transform().affine_inverse() * skel_xf)),
                edge: (camera.get_fov() * 0.5).to_radians().tan(),
            })
        };
        let xf = pxf(&skel_xf);
        let mut skel = self.rig.on(&mut skeleton);
        self.swap
            .ease(&mut skel, &xf, v3(eye), t, starts, folded, view);
    }

    /// Keeps this tick's arm pose for the next cut; the firing and support wrists' distance from the eye.
    #[func]
    pub(crate) fn swap_keep(
        &mut self,
        mut skeleton: Gd<Skeleton3D>,
        skel_xf: Transform3D,
        eye: Vector3,
    ) -> Vector2 {
        crate::calls::hit("GSSimViewArms.swap_keep");
        let skel = self.rig.on(&mut skeleton);
        let [right, left] = self.swap.keep(&skel, &pxf(&skel_xf), v3(eye));
        Vector2::new(right as f32, left as f32)
    }

    /// `GSPlayerViewArms._lean_far`: how far (world) the figure leans so the arms reach. An empty
    /// `left` has no goal; `limits` is `max_lean` and `lean_shoulder_ahead`.
    #[allow(clippy::too_many_arguments)]
    #[func]
    fn lean(
        &mut self,
        mut skeleton: Gd<Skeleton3D>,
        right: PackedInt32Array,
        left: PackedInt32Array,
        target: Vector3,
        support: Vector3,
        skel_xf: Transform3D,
        view_xf: Transform3D,
        limits: PackedFloat64Array,
    ) -> Vector3 {
        crate::calls::hit("GSSimViewArms.lean");
        let (Some(right), &[max, ahead]) = (arm(&right), limits.as_slice()) else {
            godot_error!("GSSimViewArms.lean: 3 bones and 2 limits");
            return Vector3::ZERO;
        };
        let input = LeanIn {
            right,
            left: arm(&left),
            target: v3(target),
            support: v3(support),
            skel: pxf(&skel_xf),
            view: pxf(&view_xf),
            max,
            ahead,
        };
        let to = lean(&self.rig.on(&mut skeleton), &input);
        Vector3::new(to.x, to.y, to.z)
    }

    /// `GSPlayerViewArms._stretch_upper`: `[short, bones moved...]`, `short` 0 (and no bones) when the
    /// arm reaches. `limits` is the length the skin's own limit leaves (below 0: none), the most it
    /// stretches (0: no limit) and `reach_forearm_max`.
    #[func]
    fn stretch(
        &mut self,
        mut skeleton: Gd<Skeleton3D>,
        bones: PackedInt32Array,
        to_skeleton: Transform3D,
        target: Vector3,
        limits: PackedFloat64Array,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimViewArms.stretch");
        let (Some(bones), &[leave, max, forearm_max]) = (arm(&bones), limits.as_slice()) else {
            godot_error!("GSSimViewArms.stretch: 3 bones and 3 limits");
            return PackedFloat64Array::from(&[0.0][..]);
        };
        let input = StretchIn {
            bones,
            to_skel: pxf(&to_skeleton),
            target: v3(target),
            leave,
            max,
            forearm_max,
        };
        let count = skeleton.get_bone_count();
        let mut skel = self.rig.on(&mut skeleton);
        let scale = |s: &Skel, bone: i32| s.gd.get_bone_pose_scale(bone).x as f64;
        let short = stretch(&mut skel, &input, count, scale, &mut self.moved);
        std::iter::once(short)
            .chain(self.moved.iter().map(|&b| b as f64))
            .collect()
    }
}
