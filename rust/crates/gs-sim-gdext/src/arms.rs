//! `GSSimViewArms`: the view arms' elbow clearance scan (gs-player-char `GSViewArmsClear.scan`) and
//! one arm's whole reach (`GSPlayerViewArms._reach`), bit for bit the script's. Presentation only: it
//! never feeds the simulation.

use std::cell::Cell;

use godot::classes::Skeleton3D;
use godot::prelude::*;
use gs_sim_arms::{Aabb as Box3, ArmIn, Pose, PoseXform, Vec3 as V3, Xform, reach_arm, scan};

#[inline]
fn v3(v: Vector3) -> V3 {
    V3::new(v.x, v.y, v.z)
}

#[inline]
fn pxf(t: &Transform3D) -> PoseXform {
    let rows = t.basis.rows;
    PoseXform {
        rows: [v3(rows[0]), v3(rows[1]), v3(rows[2])],
        origin: v3(t.origin),
    }
}

/// The skeleton behind [`Pose`]: parents read once per skeleton, local poses read once per call and
/// dropped when a bone is set.
struct Skel<'a> {
    gd: &'a mut Gd<Skeleton3D>,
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

/// One per view arms node; keeps the skeleton's parents and a pose cache between calls.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimViewArms {
    skeleton: Option<InstanceId>,
    parents: Vec<i32>,
    poses: Vec<Option<PoseXform>>,
}

#[godot_api]
impl GSSimViewArms {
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
        let mut skel = Skel {
            gd: &mut skeleton,
            parents: &self.parents,
            poses: Cell::from_mut(self.poses.as_mut_slice()).as_slice_of_cells(),
        };
        let o = reach_arm(&mut skel, &input);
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
}
