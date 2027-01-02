//! Prepare the pose solver once per body and once for each rebuilt set of parts.
use super::part::record_kind;
use crate::any_dict::AnyPush as _;
use crate::ragdoll::GSSimRagdollPose;
use godot::builtin::AnyArray;
use godot::classes::{Animation, Node3D, RigidBody3D, Skeleton3D, animation::TrackType};
use godot::prelude::*;
use std::collections::HashMap;
type Pose = Gd<GSSimRagdollPose>;
type Body = Gd<Node3D>;
type Obj = Gd<Object>;
type Rigid = Gd<RigidBody3D>;

fn parts(body: &Body) -> AnyArray {
    body.get("_parts").to()
}
fn role(part: &Obj) -> i64 {
    part.get("role").to()
}

pub(in crate::ragdoll) fn offer(body: &mut Body, poser: &Pose) {
    let mut sizes = PackedVector3Array::new();
    let mut centres = PackedVector3Array::new();
    let mut wide = PackedByteArray::new();
    let mut parents = Array::new();
    let mut children = Array::new();
    let mut axes = PackedVector3Array::new();
    let mut alongs = PackedVector3Array::new();
    let mut rests = Array::new();
    let mut spans = PackedFloat64Array::new();
    for entry in parts(body).iter_shared() {
        let part = entry.to::<Obj>();
        let size = part.get("size").to::<Vector3>();
        sizes.push(size);
        centres.push(part.get("local_centre").to::<Vector3>());
        let across = size.x + size.y + size.z
            - size.x.max(size.y).max(size.z)
            - size.x.min(size.y).min(size.z);
        wide.push(u8::from(across > 0.2 || matches!(role(&part), 0 | 1 | 11)));
        if part.get("joint").is_nil() || role(&part) == 11 {
            continue;
        }
        let Ok(cone) = part.get("cone").try_to::<Obj>() else {
            continue;
        };
        parents.push(&cone.get("parent").to::<Rigid>());
        children.push(&cone.get("child").to::<Rigid>());
        axes.push(cone.get("axis").to::<Vector3>());
        alongs.push(cone.get("along").to::<Vector3>());
        rests.push(cone.get("rest").to::<Basis>());
        spans.push(cone.get("swing").to::<f64>());
        spans.push(cone.get("twist").to::<f64>());
    }
    let mask = body
        .get("rules")
        .to::<Obj>()
        .get("collision_mask")
        .to::<i64>() as u32;
    let mut pose = poser.clone();
    let mut pose = pose.bind_mut();
    let reaches = pose.reaches(sizes, centres, wide, mask);
    let cones = pose.cones(parents, children, axes, alongs, rests, spans);
    body.set("_offered_to", &poser.to_variant());
    body.set("_reach_turns_native", &reaches.to_variant());
    body.set("_cones_native", &cones.to_variant());
}

pub(in crate::ragdoll) fn links(body: &mut Body, poser: &Pose) {
    let mut parents = Array::new();
    let mut children = Array::new();
    let mut upper = PackedVector3Array::new();
    let mut lower = PackedVector3Array::new();
    for entry in body.get("_links").to::<AnyArray>().iter_shared() {
        let link = entry.to::<Obj>();
        parents.push(&link.get("parent").to::<Rigid>());
        children.push(&link.get("child").to::<Rigid>());
        upper.push(link.get("in_parent").to::<Vector3>());
        lower.push(link.get("in_child").to::<Vector3>());
    }
    let taken = poser
        .clone()
        .bind_mut()
        .links(parents, children, upper, lower);
    body.set("_tied_to", &poser.to_variant());
    body.set("_ties_native", &taken.to_variant());
}

pub(in crate::ragdoll) fn bends(body: &Body, poser: &Pose) -> bool {
    let mut upper = Array::new();
    let mut lower = Array::new();
    let mut axes = PackedVector3Array::new();
    let mut rests = Array::new();
    let mut stops = PackedFloat64Array::new();
    for entry in body.get("_bends").to::<AnyArray>().iter_shared() {
        let bend = entry.to::<Obj>();
        upper.push(&bend.get("upper").to::<Rigid>());
        lower.push(&bend.get("lower").to::<Rigid>());
        axes.push(bend.get("axis").to::<Vector3>());
        rests.push(bend.get("rest").to::<Basis>());
        for key in ["start", "least", "most"] {
            stops.push(bend.get(key).to::<f64>());
        }
    }
    poser
        .clone()
        .bind_mut()
        .bends(upper, lower, axes, rests, stops)
}

pub(in crate::ragdoll) fn hand_driven(body: &mut Body, poser: &Pose) {
    let mut parents = Array::new();
    let mut children = Array::new();
    let mut hinges = PackedVector3Array::new();
    let mut pivots = PackedVector3Array::new();
    let mut centres = PackedVector3Array::new();
    let mut shares = PackedFloat64Array::new();
    let mut counts = PackedInt32Array::new();
    let mut turns = PackedFloat32Array::new();
    for entry in body.get("_driven").to::<AnyArray>().iter_shared() {
        let joint = entry.to::<Obj>();
        parents.push(&joint.get("parent").to::<Rigid>());
        children.push(&joint.get("child").to::<Rigid>());
        hinges.push(joint.get("hinge").to::<Vector3>());
        pivots.push(joint.get("pivot").to::<Vector3>());
        centres.push(joint.get("centre").to::<Vector3>());
        shares.push(joint.get("share").to::<f64>());
        let samples = joint.get("poses").to::<Array<Quaternion>>();
        counts.push(samples.len() as i32);
        for turn in samples.iter_shared() {
            for v in [turn.x, turn.y, turn.z, turn.w] {
                turns.push(v);
            }
        }
    }
    let taken = poser.clone().bind_mut().drives(
        parents, children, hinges, pivots, centres, shares, counts, turns,
    );
    body.set("_driven_to", &poser.to_variant());
    body.set("_drives_native", &taken.to_variant());
}

fn bone(
    sk: &Gd<Skeleton3D>,
    part: &Obj,
    parts: &HashMap<i64, Obj>,
    order: &PackedInt32Array,
    roles: &PackedInt32Array,
) -> Option<i32> {
    let r = role(part);
    let bones = part.get("bones").to::<PackedInt32Array>();
    if (7..=10).contains(&r) {
        for &i in bones.as_slice() {
            let parent = sk.get_bone_parent(i);
            if parent >= 0 && i64::from(roles[parent as usize]) == r - 5 {
                return Some(i);
            }
        }
    }
    if (2..=5).contains(&r)
        && let Some(lower) = parts.get(&(r + 5))
        && let Some(b) = bone(sk, lower, parts, order, roles)
    {
        let parent = sk.get_bone_parent(b);
        if bones.as_slice().contains(&parent) {
            return Some(parent);
        }
    }
    order.as_slice().iter().copied().find(|&i| {
        if !bones.as_slice().contains(&i) {
            return false;
        }
        let name = sk
            .get_bone_name(i)
            .to_string()
            .to_lowercase()
            .replace(['_', '-', '.', ' '], "");
        !["ctrl", "ik", "roll", "pole"]
            .iter()
            .any(|term| name.contains(term))
    })
}

fn turn(part: &Obj, bone: i32) -> Quaternion {
    let bones = part.get("bones").to::<PackedInt32Array>();
    let Some(index) = bones.as_slice().iter().position(|&i| i == bone) else {
        return Quaternion::IDENTITY;
    };
    part.get("bone_offsets")
        .to::<Array<Transform3D>>()
        .at(index)
        .basis
        .get_quaternion()
}

pub(super) fn clip(body: &mut Body) {
    let mut driven = body.get("_driven").to::<AnyArray>();
    driven.clear();
    body.set("_driven_to", &Variant::nil());
    let rules = body.get("rules").to::<Obj>();
    let duration = rules.get("drive_time").to::<f64>();
    if duration <= 0. || rules.get("drive_strength").to::<f64>() <= 0. {
        return;
    }
    let Ok(clip) = body.get("_clip").try_to::<Gd<Animation>>() else {
        return;
    };
    let Ok(sk) = body.get("_skel").try_to::<Gd<Skeleton3D>>() else {
        return;
    };
    let order = body.get("_bone_order").to::<PackedInt32Array>();
    let roles = body.get("_bone_roles").to::<PackedInt32Array>();
    let reaction = body.get("reaction").to::<Obj>();
    let offset = reaction.get("clip_from").to::<f64>();
    let rate = reaction.get("clip_rate").to::<f64>();
    let list = parts(body);
    let parts = list
        .iter_shared()
        .map(|v| v.to::<Obj>())
        .map(|p| (role(&p), p))
        .collect::<HashMap<_, _>>();
    let Some(torso) = parts.get(&0) else { return };
    let mut tracks = HashMap::new();
    for i in 0..clip.get_track_count() {
        let path = clip.track_get_path(i);
        if clip.track_get_type(i) == TrackType::ROTATION_3D && path.get_subname_count() == 1 {
            tracks.insert(sk.find_bone(&path.get_subname(0).to_string()), i);
        }
    }
    for item in list.iter_shared() {
        let part = item.to::<Obj>();
        let r = role(&part);
        if r == 0 {
            continue;
        }
        let (upper, lower) = match r {
            11 => (&part, torso),
            7..=10 => {
                let Some(upper) = parts.get(&(r - 5)) else {
                    continue;
                };
                (upper, &part)
            }
            4 | 5 => (parts.get(&11).unwrap_or(torso), &part),
            _ => (torso, &part),
        };
        let Some(start) = bone(&sk, lower, &parts, &order, &roles) else {
            continue;
        };
        let mut chain = Vec::new();
        let mut above = start;
        let bones = upper.get("bones").to::<PackedInt32Array>();
        while above >= 0 && !bones.as_slice().contains(&above) {
            chain.push(above);
            above = sk.get_bone_parent(above);
        }
        if above < 0 {
            continue;
        }
        let parent = upper.get("body").to::<Rigid>();
        let child = lower.get("body").to::<Rigid>();
        let mut pivot = part.get("pivot").to::<Vector3>();
        if pivot == Vector3::INF {
            pivot = part.get("body").to::<Rigid>().get_global_transform()
                * part.get("joint_local").to::<Transform3D>().origin;
        }
        let Some(mut joint) = record_kind("Driven") else {
            continue;
        };
        joint.set("parent", &parent.to_variant());
        joint.set("child", &child.to_variant());
        joint.set(
            "pivot",
            &(child.get_global_transform().affine_inverse() * pivot).to_variant(),
        );
        joint.set("centre", &lower.get("local_centre"));
        for bend in body.get("_bends").to::<AnyArray>().iter_shared() {
            let bend = bend.to::<Obj>();
            if bend.get("lower") == child.to_variant() {
                joint.set("hinge", &bend.get("axis"));
            }
        }
        let mine = child.get_mass() * lower.get("size").to::<Vector3>().length_squared();
        let theirs = parent.get_mass() * upper.get("size").to::<Vector3>().length_squared();
        joint.set(
            "share",
            &(theirs / (mine + theirs).max(0.0001)).to_variant(),
        );
        let before = turn(upper, above);
        let after = turn(lower, start).inverse();
        let mut poses = joint.get("poses").to::<Array<Quaternion>>();
        for i in 0..=(duration * 15.0).ceil() as usize {
            let at = (offset + i as f64 / 15.0 * rate).min(f64::from(clip.get_length()));
            let mut q = Quaternion::IDENTITY;
            for &bone in &chain {
                let local = tracks.get(&bone).map_or_else(
                    || sk.get_bone_rest(bone).basis.get_quaternion(),
                    |&t| clip.rotation_track_interpolate(t, at),
                );
                q = local * q;
            }
            poses.push((before * q * after).normalized());
        }
        driven.push(&joint.to_variant());
    }
}
