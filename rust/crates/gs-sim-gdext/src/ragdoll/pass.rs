//! A tick's loops over a ragdoll as one call each: `after_step` is everything the script's `advance` does to a
//! falling body after its step (`_hold_together`, `_drive_to_clip`, `_brake_bends`, `_brake_cones`,
//! `_cap_limb_spin`, `_note_step`), and [`GSSimRagdollFade`] is the fade of a ragdoll or a broken body.

use super::{GSSimRagdollPose, from_godot, to_godot};
use godot::classes::{MeshInstance3D, Node3D, Skeleton3D};
use godot::prelude::*;
use gs_sim_math::Xform;

/// [method GSSimRagdollPose.after_step] flag bits: the passes this tick runs.
const REACH: i64 = 1;
const JOIN: i64 = 2;
const WALLS: i64 = 4;
const DRIVE: i64 = 8;
const BRAKE: i64 = 16;
const CONES: i64 = 32;
const CAP: i64 = 64;
const NOTE: i64 = 128;

#[godot_api(secondary)]
impl GSSimRagdollPose {
    /// The passes [param flags] names, in the script's order. [param turn] is the wall check's half of the ends,
    /// [param mask] the walls', [param grip] the clip drive's share, [param ceiling] the fastest a limb spins.
    /// The bones are posed again only when a joint was tied back.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn after_step(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        base_inverse: Transform3D,
        flags: i64,
        turn: i64,
        mask: u32,
        delta: f64,
        age: f64,
        grip: f64,
        ceiling: f64,
    ) {
        crate::calls::hit("GSSimRagdollPose.after_step");
        if flags & REACH != 0 {
            self.hold_reach_turn(turn);
        }
        if flags & JOIN != 0 && self.keep_joined(flags & WALLS != 0, mask) {
            self.pose(skeleton, base_inverse);
        }
        if flags & DRIVE != 0 {
            self.drive(age, grip);
        }
        if flags & BRAKE != 0 {
            self.brake(delta);
        }
        if flags & CONES != 0 {
            self.brake_cones(delta);
        }
        if flags & CAP != 0 {
            self.cap_spins(ceiling);
        }
        if flags & NOTE != 0 {
            self.note_between();
        }
    }
}

/// A faded mesh, and its transform on its part at rest if it is moved as well.
struct Faded {
    mesh: Gd<MeshInstance3D>,
    rest: Option<Xform>,
}

/// One part and the rigid meshes hanging on it.
struct Shrinking {
    body: Gd<Node3D>,
    copies: Vec<Faded>,
}

/// What fades out of one body: a ragdoll's parts, skeleton and skinned meshes, or a broken body's pieces.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRagdollFade {
    parts: Vec<Shrinking>,
    skeleton: Option<(Gd<Node3D>, Xform)>,
    skinned: Vec<Gd<MeshInstance3D>>,
    pieces: Vec<(Gd<Node3D>, Vector3)>,
}

#[godot_api]
impl GSSimRagdollFade {
    /// Adds a part and its meshes; [param rest] may be shorter than [param copies], and the meshes past its end
    /// only fade.
    #[func]
    fn part(
        &mut self,
        body: Gd<Node3D>,
        copies: Array<Gd<MeshInstance3D>>,
        rest: Array<Transform3D>,
    ) {
        crate::calls::hit("GSSimRagdollFade.part");
        let copies = copies
            .iter_shared()
            .enumerate()
            .map(|(i, mesh)| Faded {
                mesh,
                rest: rest.get(i).map(|t| from_godot(&t)),
            })
            .collect();
        self.parts.push(Shrinking { body, copies });
    }

    /// The posed skeleton, its transform when the body was built, and the skinned meshes on it.
    #[func]
    fn skin(
        &mut self,
        skeleton: Gd<Node3D>,
        base: Transform3D,
        skinned: Array<Gd<MeshInstance3D>>,
    ) {
        crate::calls::hit("GSSimRagdollFade.skin");
        self.skeleton = Some((skeleton, from_godot(&base)));
        self.skinned = skinned.iter_shared().collect();
    }

    /// The script's fade of a ragdoll: [param left] (1 whole, 0 gone) of every mesh, shrunk by [param about].
    #[func]
    fn fade(&mut self, left: f64, about: Transform3D) {
        crate::calls::hit("GSSimRagdollFade.fade");
        let about = from_godot(&about);
        let clear = (1.0 - left) as f32;
        for part in &mut self.parts {
            if !part.body.is_instance_valid() {
                continue;
            }
            let at = from_godot(&part.body.get_global_transform());
            let shrink = at.affine_inverse().mul(&about).mul(&at);
            for copy in &mut part.copies {
                if !copy.mesh.is_instance_valid() {
                    continue;
                }
                copy.mesh.set_transparency(clear);
                if let Some(rest) = &copy.rest {
                    copy.mesh.set_transform(to_godot(&shrink.mul(rest)));
                }
            }
        }
        if let Some((skeleton, base)) = &mut self.skeleton {
            if skeleton.is_instance_valid() {
                skeleton.set_global_transform(to_godot(&about.mul(base)));
            }
            for mesh in &mut self.skinned {
                if mesh.is_instance_valid() {
                    mesh.set_transparency(clear);
                }
            }
        }
    }

    /// Takes a broken body's pieces for [method shrink]: each piece's mesh is its first child, at [param sizes].
    #[func]
    fn pieces(&mut self, pieces: Array<Gd<Node3D>>, sizes: PackedVector3Array) {
        crate::calls::hit("GSSimRagdollFade.pieces");
        self.pieces = pieces
            .iter_shared()
            .zip(sizes.as_slice().iter().copied())
            .collect();
    }

    /// The script's fade of a broken body: every piece's mesh at [param left] of its size.
    #[func]
    fn shrink(&mut self, left: f64) {
        crate::calls::hit("GSSimRagdollFade.shrink");
        let left = left as f32;
        for (piece, size) in &mut self.pieces {
            if !piece.is_instance_valid() || piece.get_child_count() == 0 {
                continue;
            }
            if let Some(mut mesh) = piece.get_child(0).and_then(|c| c.try_cast::<Node3D>().ok()) {
                mesh.set_scale(*size * left);
            }
        }
    }
}
