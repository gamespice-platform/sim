//! Prepare held-arm reach and the trunk hold when a rig or clip changes.
use crate::arms::GSSimViewArms;
use crate::stock::Stock;
use godot::classes::{
    Animation, AnimationPlayer, MeshInstance3D, Node3D, Skeleton3D, animation::TrackType,
};
use godot::prelude::*;
type Rig = Gd<Node3D>;
type Skel = Gd<Skeleton3D>;
type Obj = Gd<Object>;
static ARMS: Stock = Stock::new(
    "gs_player_view_arms.gd",
    &["_fit", "_bind_reach", "_trunk_bind", "_holding", "_clip_of"],
);

fn measure(node: &Rig, pose: Transform3D, mut bounds: Aabb) -> Aabb {
    if let Ok(mesh) = node.clone().try_cast::<MeshInstance3D>()
        && mesh.is_visible()
        && mesh.get_aabb().has_volume()
    {
        let local = pose * mesh.get_aabb();
        bounds = if bounds.has_volume() {
            bounds.merge(local)
        } else {
            local
        };
    }
    for child in node.get_children().iter_shared() {
        if let Ok(node) = child.try_cast::<Node3D>() {
            bounds = measure(&node, pose * node.get_transform(), bounds);
        }
    }
    bounds
}

pub(super) fn bounds(grip: &Obj, old: Aabb) -> Aabb {
    static GRIP: Stock = Stock::new("gs_view_grip.gd", &["bounds_local", "is_valid", "_measure"]);
    if !GRIP.extends(grip) || GRIP.own(grip) & 1 != 0 {
        return grip
            .clone()
            .call("bounds_local", &[])
            .try_to()
            .unwrap_or(old);
    }
    if old.has_volume() || grip.get("_measured").booleanize() {
        return old;
    }
    let Ok(anchor) = grip.get("anchor").try_to::<Rig>() else {
        return old;
    };
    let valid = if GRIP.own(grip) & 2 != 0 {
        grip.clone().call("is_valid", &[]).booleanize()
    } else {
        anchor.is_inside_tree() && grip.get("grip").to::<Vector3>().is_finite()
    };
    if !valid {
        return old;
    }
    let mut grip = grip.clone();
    grip.set("_measured", &true.to_variant());
    let found = measure(&anchor, Transform3D::IDENTITY, Aabb::default());
    grip.set("bounds", &found.to_variant());
    found
}

pub(super) fn fit(arms: &mut Rig) {
    if !ARMS.extends(arms) || ARMS.own(arms) & 1 != 0 {
        arms.call("_fit", &[]);
        return;
    }
    arms.set("_fitted", &true.to_variant());
    let Ok(mut figure) = arms.get("_arms").try_to::<Rig>() else {
        return;
    };
    let Ok(skeleton) = figure.get("_skeleton").try_to::<Skel>() else {
        return;
    };
    let head = arms.get("_head").to::<i32>();
    if head < 0 || head >= skeleton.get_bone_count() {
        return;
    }
    figure.set_transform(Transform3D::IDENTITY);
    let local = (figure.get_global_transform().affine_inverse()
        * (skeleton.get_global_transform() * skeleton.get_bone_global_pose(head)))
    .origin;
    let held = if ARMS.own(arms) & 8 != 0 {
        arms.call("_holding", &[]).booleanize()
    } else {
        !arms.get("_grip").is_nil() && !arms.get("_downed").booleanize()
    };
    let eye = arms
        .get(if held {
            "held_eye_from_head"
        } else {
            "eye_from_head"
        })
        .to::<Vector3>();
    let scale = arms.get("held_scale").to::<f32>();
    let basis = if held {
        Basis::from_scale(Vector3::new(
            scale * arms.get("held_spread").to::<f32>(),
            scale,
            scale,
        ))
    } else {
        Basis::IDENTITY
    };
    let pose = Transform3D::new(basis, -(basis * local + eye));
    figure.set_transform(pose);
    arms.set("_base", &pose.origin.to_variant());
}

fn clip(arms: &Rig, figure: &Rig) -> Option<(Rig, Gd<Animation>)> {
    let model = figure.get("_model").try_to::<Rig>().ok()?;
    if ARMS.own(arms) & 16 != 0 {
        let clip = arms.clone().call("_clip_of", vslice![*figure]);
        return Some((model, clip.try_to().ok()?));
    }
    let player = model
        .find_child_ex("AnimationPlayer")
        .owned(false)
        .done()?
        .try_cast::<AnimationPlayer>()
        .ok()?;
    let key = figure.get("clip").to::<StringName>();
    let clip = player.get_animation(&key)?;
    Some((model, clip))
}

fn side(sk: &Skel, clip: &Gd<Animation>, model: &Rig, letter: &str) -> Vec<i32> {
    let prefix = model.get_path_to(sk).to_string();
    let mut keys = Vec::new();
    for name in ["UpperArm", "LowerArm", "Middle1"] {
        let name = format!("{name}.{letter}");
        let bone = sk.find_bone(&name);
        if bone < 0
            || (keys.len() < 2
                && clip.find_track(
                    &NodePath::from(&format!("{prefix}:{name}")),
                    TrackType::ROTATION_3D,
                ) < 0)
        {
            return Vec::new();
        }
        keys.push(bone);
    }
    keys
}

pub(super) fn reach(arms: &mut Rig, sk: &Skel, figure: &Rig) {
    if !ARMS.extends(arms) || ARMS.own(arms) & 2 != 0 {
        arms.call("_bind_reach", vslice![*sk, *figure]);
        return;
    }
    let (right, left) = clip(arms, figure)
        .map(|(model, clip)| (side(sk, &clip, &model, "R"), side(sk, &clip, &model, "L")))
        .unwrap_or_default();
    let upper = right
        .get(1)
        .map_or(0.0, |&b| sk.get_bone_rest(b).origin.length());
    let scale = if upper > 0.05 {
        (0.233 / upper).max(1.0)
    } else {
        1.0
    };
    let mut packed = PackedInt32Array::new();
    if right.len() == 3 {
        for &bone in &right {
            packed.push(bone);
        }
        for i in 0..3 {
            packed.push(left.get(i).copied().unwrap_or(-1));
        }
    }
    for (name, side) in [("_right", right), ("_left", left)] {
        let mut list = Array::<i64>::new();
        for bone in side {
            list.push(i64::from(bone));
        }
        arms.set(name, &list.to_variant());
    }
    arms.set("_extend_scale", &scale.to_variant());
    arms.set("_pass_bones", &packed.to_variant());
}

fn track(clip: &Gd<Animation>, name: &str, kind: TrackType) -> Option<i32> {
    let end = format!(":{name}");
    (0..clip.get_track_count()).find(|&i| {
        clip.track_get_type(i) == kind && clip.track_get_path(i).to_string().ends_with(&end)
    })
}

pub(super) fn trunk(arms: &mut Rig, sk: &Skel, figure: &Rig) {
    if !ARMS.extends(arms) || ARMS.own(arms) & 4 != 0 {
        arms.call("_trunk_bind", vslice![*sk, *figure]);
        return;
    }
    arms.set("_trunk_skeleton", &sk.to_variant());
    arms.set("_trunk_clip", &figure.get("clip"));
    let mut bones = PackedInt32Array::new();
    let mut means = PackedFloat32Array::new();
    let mut quats = Array::<Quaternion>::new();
    let mut places = PackedVector3Array::new();
    if let Some((_, clip)) = clip(arms, figure) {
        for name in [
            "Root",
            "Body",
            "Hips",
            "Abdomen",
            "Torso",
            "Shoulder.L",
            "Shoulder.R",
        ] {
            let bone = sk.find_bone(name);
            let rot = track(&clip, name, TrackType::ROTATION_3D);
            let pos = track(&clip, name, TrackType::POSITION_3D);
            if bone < 0 || (rot.is_none() && pos.is_none()) {
                continue;
            }
            let mut sum = Vector4::ZERO;
            let mut place = Vector3::ZERO;
            let first = rot.map_or(Quaternion::IDENTITY, |t| {
                clip.rotation_track_interpolate(t, 0.0)
            });
            for i in 0..16 {
                let at = f64::from(clip.get_length()) * f64::from(i) / 16.0;
                if let Some(t) = pos {
                    place += clip.position_track_interpolate(t, at) / 16.0;
                }
                if let Some(t) = rot {
                    let q = clip.rotation_track_interpolate(t, at);
                    let sign = if q.dot(first) < 0.0 { -1.0 } else { 1.0 };
                    sum += Vector4::new(q.x, q.y, q.z, q.w) * sign;
                }
            }
            let sum = if sum.length_squared() > 0.0 {
                sum.normalized()
            } else {
                Vector4::ZERO
            };
            bones.push(bone);
            places.push(if pos.is_some() { place } else { Vector3::INF });
            quats.push(Quaternion::new(sum.x, sum.y, sum.z, sum.w));
            for value in [sum.x, sum.y, sum.z, sum.w] {
                means.push(value);
            }
        }
    }
    arms.set("_trunk_bones", &bones.to_variant());
    arms.set("_trunk_mean", &quats.to_variant());
    arms.set("_trunk_place", &places.to_variant());
    if let Ok(mut poser) = arms.get("_poser").try_to::<Gd<GSSimViewArms>>() {
        poser.bind_mut().trunk_set(bones, means, places);
    }
}

#[godot_api(secondary)]
impl GSSimViewArms {
    #[func]
    fn fit_head(mut arms: Rig) {
        let _entered = crate::stock::entered(&arms, "_fit");
        fit(&mut arms);
    }
    #[func]
    fn bind_reach(mut arms: Rig, sk: Skel, figure: Rig) {
        let _entered = crate::stock::entered(&arms, "_bind_reach");
        reach(&mut arms, &sk, &figure);
    }
    #[func]
    fn bind_trunk(mut arms: Rig, sk: Skel, figure: Rig) {
        let _entered = crate::stock::entered(&arms, "_trunk_bind");
        trunk(&mut arms, &sk, &figure);
    }
    #[func]
    fn grip_bounds(grip: Obj) -> Aabb {
        let _entered = crate::stock::entered(&grip, "bounds_local");
        bounds(&grip, grip.get("bounds").to())
    }
}
