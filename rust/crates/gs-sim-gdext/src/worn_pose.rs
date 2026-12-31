//! `GSSimWornPose`: an uploaded model worn over a figure takes the figure's pose.
//!
//! The twin of gs-player-char's `GSHumanoidWorn.follow`; the kernel is `gs_sim_figure::worn`. The
//! script fits the model once and hands the fit over ([method kit], then [method model]); a step is
//! then one call per worn model. Drawing only.

pub(crate) mod copy;
use godot::classes::Skeleton3D;
use godot::prelude::*;
use gs_sim_figure::worn::{Entry, Kit, Model, WornPose};
use gs_sim_math::Xform;

use crate::figure::{v3, xf};
use crate::world_hold::gt;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWornPose {
    kit: Kit,
    kernel: Option<WornPose>,
    /// Each entry's node, and its bone where the node is a skeleton (-1 for the node itself).
    places: Vec<(InstanceId, i32)>,
}

fn basis(b: &Basis) -> Xform {
    xf(&Transform3D::new(*b, Vector3::ZERO))
}

#[godot_api]
impl GSSimWornPose {
    #[constant]
    const API: i64 = 1;

    /// The figure's side: the bones read, parents first, with each one's parent's place in that list
    /// (-1 none), the places of the two thighs and of the feet, the hip centre and the lowest ankle at rest.
    #[func]
    fn kit(
        &mut self,
        read: PackedInt32Array,
        parent: PackedInt32Array,
        thighs: PackedInt32Array,
        feet: PackedInt32Array,
        centre: Vector3,
        ankle: f64,
    ) {
        crate::calls::hit("GSSimWornPose.kit");
        self.kernel = None;
        self.kit = Kit {
            read: read.as_slice().to_vec(),
            parent: parent.as_slice().to_vec(),
            thighs: thighs.as_slice().first_chunk().copied().unwrap_or([-1; 2]),
            feet: feet.as_slice().to_vec(),
            centre: v3(centre),
            ankle,
        };
    }

    /// The model's side, after [method kit]. Per entry, parents first: its node, bone (-1 none), rest,
    /// parent, kit bone and the turn undone. [param hips] is their entry, with [param hips_at] their
    /// offset from the hip centre and that centre; then the soles and the lowest one's rest height.
    /// False when the fit does not hold together: the caller then poses the model itself.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn model(
        &mut self,
        nodes: PackedInt64Array,
        bones: PackedInt32Array,
        rest: Array<Transform3D>,
        parent: PackedInt32Array,
        kit: PackedInt32Array,
        undo: Array<Basis>,
        facing: Basis,
        size: f64,
        hips: i32,
        hips_at: PackedVector3Array,
        soles: PackedInt32Array,
        sole_at: PackedVector3Array,
        sole_rest: f64,
    ) -> bool {
        crate::calls::hit("GSSimWornPose.model");
        self.kernel = None;
        let count = rest.len();
        let whole = [
            nodes.len(),
            bones.len(),
            parent.len(),
            kit.len(),
            undo.len(),
        ]
        .iter()
        .all(|&n| n == count)
            && soles.len() == sole_at.len();
        let (true, &[hips_off, centre]) = (whole, hips_at.as_slice()) else {
            return false;
        };
        let ids: Option<Vec<InstanceId>> = nodes
            .as_slice()
            .iter()
            .map(|&id| InstanceId::try_from_i64(id))
            .collect();
        let Some(ids) = ids else {
            return false;
        };
        self.places = ids
            .into_iter()
            .zip(bones.as_slice().iter().copied())
            .collect();
        let entries = rest
            .iter_shared()
            .zip(undo.iter_shared())
            .zip(parent.as_slice().iter().zip(kit.as_slice()))
            .map(|((rest, undo), (&parent, &kit))| Entry {
                rest: xf(&rest),
                parent,
                kit,
                undo: basis(&undo),
            })
            .collect();
        let model = Model {
            entries,
            facing: basis(&facing),
            size,
            hips,
            hips_off: v3(hips_off),
            centre: v3(centre),
            soles: soles
                .as_slice()
                .iter()
                .copied()
                .zip(sole_at.as_slice().iter().map(|&p| v3(p)))
                .collect(),
            sole_rest,
        };
        self.kernel = WornPose::new(std::mem::take(&mut self.kit), model);
        self.kernel.is_some()
    }

    /// The model takes the pose of [param skeleton]. False before a fit was taken.
    #[func]
    pub(crate) fn follow(&mut self, skeleton: Option<Gd<Skeleton3D>>) -> bool {
        crate::calls::hit("GSSimWornPose.follow");
        let (Some(kernel), Some(from)) = (self.kernel.as_mut(), skeleton) else {
            return false;
        };
        let places = &self.places;
        // Most entries are bones of one skeleton, so the last one looked up is kept.
        let mut last: Option<(InstanceId, Gd<Skeleton3D>)> = None;
        kernel.follow(
            |bone| xf(&from.get_bone_pose(bone)),
            |bone| xf(&from.get_bone_rest(bone)),
            |i, local| {
                let (id, bone) = places[i];
                if bone < 0 {
                    if let Ok(mut node) = Gd::<Node3D>::try_from_instance_id(id) {
                        node.set_transform(gt(*local));
                    }
                    return;
                }
                if last.as_ref().is_none_or(|(at, _)| *at != id) {
                    last = Gd::try_from_instance_id(id).ok().map(|s| (id, s));
                }
                if let Some((_, to)) = last.as_mut() {
                    to.set_bone_pose(bone, gt(*local));
                }
            },
        );
        true
    }
}
