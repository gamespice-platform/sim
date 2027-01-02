//! gs-player-char's clip building, done once per rig or clip: skeleton-space pose arithmetic, the
//! aim's bone plan and the walks up a rig's bones or nodes. Pose lists are indexed by bone.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::animation::TrackType;
use godot::classes::{Animation, Node, Node3D, Skeleton3D};
use godot::prelude::*;

#[derive(GodotClass)]
#[class(no_init, base = RefCounted)]
pub struct GSSimClipPose;

/// The node path in front of the bone names in the clip's tracks.
fn prefix_of(animation: &Gd<Animation>) -> String {
    (0..animation.get_track_count())
        .map(|track| animation.track_get_path(track))
        .find(|path| path.get_subname_count() > 0)
        .map_or_else(
            || "Skeleton3D".to_owned(),
            |path| path.get_concatenated_names().to_string(),
        )
}

/// GDScript's `Basis.get_rotation_quaternion`.
fn rotation_of(basis: Basis) -> Quaternion {
    let mut rotation = basis.orthonormalized();
    if rotation.determinant() < 0.0 {
        rotation = Basis::from_scale(Vector3::splat(-1.0)) * rotation;
    }
    rotation.get_quaternion()
}

fn track(animation: &Gd<Animation>, path: &NodePath, kind: TrackType) -> Option<i32> {
    let found = animation.find_track(path, kind);
    (found >= 0).then_some(found)
}

fn at(list: &AnyArray, i: usize) -> Transform3D {
    list.at(i).to::<Transform3D>()
}

/// Bone `i`'s skeleton-space pose, its parents' first.
fn global_of(
    i: usize,
    locals: &AnyArray,
    skeleton: &Gd<Skeleton3D>,
    out: &mut [Option<Transform3D>],
) -> Transform3D {
    if let Some(done) = out[i] {
        return done;
    }
    let global = match usize::try_from(skeleton.get_bone_parent(i as i32)) {
        Ok(parent) => global_of(parent, locals, skeleton, out) * at(locals, i),
        Err(_) => at(locals, i),
    };
    out[i] = Some(global);
    global
}

/// The clip's `Body` position track, or -1.
fn body_track_of(animation: &Gd<Animation>) -> i32 {
    (0..animation.get_track_count())
        .find(|&t| {
            animation.track_get_type(t) == TrackType::POSITION_3D
                && animation
                    .track_get_path(t)
                    .get_concatenated_subnames()
                    .to_string()
                    == "Body"
        })
        .unwrap_or(-1)
}

#[godot_api]
impl GSSimClipPose {
    #[func]
    fn skeleton_prefix(animation: Gd<Animation>) -> GString {
        crate::calls::hit("GSSimClipPose.skeleton_prefix");
        GString::from(prefix_of(&animation).as_str())
    }

    /// The local pose of every bone at `time`: the clip's keys where it has them, the rest where
    /// it does not.
    #[func]
    fn locals(animation: Gd<Animation>, time: f64, skeleton: Gd<Skeleton3D>) -> VarArray {
        crate::calls::hit("GSSimClipPose.locals");
        let prefix = prefix_of(&animation);
        (0..skeleton.get_bone_count())
            .map(|i| {
                let rest = skeleton.get_bone_rest(i);
                let path = NodePath::from(&format!("{prefix}:{}", skeleton.get_bone_name(i)));
                let q = track(&animation, &path, TrackType::ROTATION_3D).map_or_else(
                    || rotation_of(rest.basis),
                    |t| animation.rotation_track_interpolate(t, time),
                );
                let p = track(&animation, &path, TrackType::POSITION_3D).map_or(rest.origin, |t| {
                    animation.position_track_interpolate(t, time)
                });
                let s = track(&animation, &path, TrackType::SCALE_3D).map_or_else(
                    || rest.basis.get_scale(),
                    |t| animation.scale_track_interpolate(t, time),
                );
                Transform3D::new(Basis::from_scale(s) * Basis::from_quaternion(q), p).to_variant()
            })
            .collect()
    }

    #[func]
    fn globals(locals: AnyArray, skeleton: Gd<Skeleton3D>) -> VarArray {
        crate::calls::hit("GSSimClipPose.globals");
        let mut out = vec![None; locals.len()];
        (0..locals.len())
            .map(|i| global_of(i, &locals, &skeleton, &mut out).to_variant())
            .collect()
    }

    #[func]
    fn back_to_locals(globals: AnyArray, skeleton: Gd<Skeleton3D>) -> VarArray {
        crate::calls::hit("GSSimClipPose.back_to_locals");
        (0..globals.len())
            .map(|i| {
                let global = at(&globals, i);
                match usize::try_from(skeleton.get_bone_parent(i as i32)) {
                    Ok(parent) => at(&globals, parent).affine_inverse() * global,
                    Err(_) => global,
                }
                .to_variant()
            })
            .collect()
    }

    /// `by` applied to `bone` and everything under it, in place.
    #[func]
    fn move_subtree(mut globals: VarArray, skeleton: Gd<Skeleton3D>, bone: i32, by: Transform3D) {
        crate::calls::hit("GSSimClipPose.move_subtree");
        for i in 0..globals.len() {
            let mut j = i as i32;
            while j >= 0 && j != bone {
                j = skeleton.get_bone_parent(j);
            }
            if j == bone {
                let moved = by * globals.at(i).to::<Transform3D>();
                globals.set(i, &moved.to_variant());
            }
        }
    }

    /// Per bone of `shares` the clip keys: its index, its parent, its share and whether it is the arm.
    #[func]
    fn aim_plan(
        skeleton: Gd<Skeleton3D>,
        animation: Gd<Animation>,
        prefix: GString,
        shares: AnyDictionary,
        arm: AnyDictionary,
    ) -> VarArray {
        crate::calls::hit("GSSimClipPose.aim_plan");
        let (shares, arm) = (crate::any_dict::read(shares), crate::any_dict::read(arm));
        let mut out = VarArray::new();
        for (bone, share) in shares.iter_shared() {
            let name = bone.stringify();
            let i = skeleton.find_bone(&name);
            let path = NodePath::from(&format!("{prefix}:{name}"));
            if i < 0 || animation.find_track(&path, TrackType::ROTATION_3D) < 0 {
                continue;
            }
            out.push(&i.to_variant());
            out.push(&skeleton.get_bone_parent(i).to_variant());
            out.push(&share.to::<f64>().to_variant());
            out.push(&arm.contains_key(&bone).to_variant());
        }
        out
    }

    /// `aim_plan`'s rows as numbers, true 1 and false 0.
    #[func]
    fn flat_plan(plan: AnyArray) -> PackedFloat64Array {
        crate::calls::hit("GSSimClipPose.flat_plan");
        plan.iter_shared()
            .map(|v| match v.try_to::<bool>() {
                Ok(flag) => f64::from(u8::from(flag)),
                Err(_) => v.try_to::<f64>().unwrap_or_else(|_| v.to::<i64>() as f64),
            })
            .collect()
    }

    /// `bone`'s skeleton-space pose at the first key of `gun`, the rest pose where it keys nothing.
    #[func]
    fn held_pose(
        skeleton: Gd<Skeleton3D>,
        gun: Option<Gd<Animation>>,
        prefix: GString,
        bone: i32,
    ) -> Transform3D {
        crate::calls::hit("GSSimClipPose.held_pose");
        let mut chain = Vec::new();
        let mut i = bone;
        while i >= 0 {
            chain.push(i);
            i = skeleton.get_bone_parent(i);
        }
        let mut global = Transform3D::IDENTITY;
        for &b in chain.iter().rev() {
            let mut local = skeleton.get_bone_rest(b);
            if let Some(gun) = &gun {
                let path = NodePath::from(&format!("{prefix}:{}", skeleton.get_bone_name(b)));
                let q = track(gun, &path, TrackType::ROTATION_3D).map_or_else(
                    || rotation_of(local.basis),
                    |t| gun.rotation_track_interpolate(t, 0.0),
                );
                let p = track(gun, &path, TrackType::POSITION_3D)
                    .map_or(local.origin, |t| gun.position_track_interpolate(t, 0.0));
                local = Transform3D::new(
                    Basis::from_scale(local.basis.get_scale()) * Basis::from_quaternion(q),
                    p,
                );
            }
            global = global * local;
        }
        global
    }

    /// `node`'s frame to `model`'s, from the local transforms between them.
    #[func]
    fn to_model(node: Option<Gd<Node>>, model: Option<Gd<Node3D>>) -> Transform3D {
        crate::calls::hit("GSSimClipPose.to_model");
        let model = model.map(|m| m.instance_id());
        let mut out = Transform3D::IDENTITY;
        let mut at = node;
        while let Some(node) = at {
            if Some(node.instance_id()) == model {
                break;
            }
            at = node.get_parent();
            if let Ok(spatial) = node.try_cast::<Node3D>() {
                out = spatial.get_transform() * out;
            }
        }
        out
    }

    /// The bones from the root down to `bone`.
    #[func]
    fn chain_to(skeleton: Gd<Skeleton3D>, bone: i32) -> PackedInt32Array {
        crate::calls::hit("GSSimClipPose.chain_to");
        let mut chain = Vec::new();
        let mut i = bone;
        while i >= 0 {
            chain.push(i);
            i = skeleton.get_bone_parent(i);
        }
        chain.reverse();
        PackedInt32Array::from(chain.as_slice())
    }

    #[func]
    fn body_track(animation: Gd<Animation>) -> i32 {
        crate::calls::hit("GSSimClipPose.body_track");
        body_track_of(&animation)
    }

    /// The `Body` bone's height at `time`, infinity without its track.
    #[func]
    fn body_height(animation: Gd<Animation>, time: f64) -> f64 {
        crate::calls::hit("GSSimClipPose.body_height");
        match body_track_of(&animation) {
            -1 => f64::INFINITY,
            t => f64::from(animation.position_track_interpolate(t, time).y),
        }
    }

    /// Shows each of a sprite character's layers that has a choice other than `none`.
    #[func]
    fn show_layers(layers: AnyDictionary, choices: Variant) {
        crate::calls::hit("GSSimClipPose.show_layers");
        let choices = choices
            .try_to::<AnyDictionary>()
            .ok()
            .map(crate::any_dict::read);
        for (slot, sprite) in crate::any_dict::read(layers).iter_shared() {
            let chosen = choices
                .as_ref()
                .and_then(|c| c.get(&slot.stringify()))
                .map_or_else(String::new, |v| v.stringify().to_string());
            if let Ok(mut sprite) = sprite.try_to::<Gd<godot::classes::Sprite2D>>() {
                sprite.set_visible(!chosen.is_empty() && chosen != "none");
            }
        }
    }
}
