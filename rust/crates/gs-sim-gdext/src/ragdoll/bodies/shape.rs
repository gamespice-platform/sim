//! Skin samples, body proportions and bone offsets for a posed corpse.
use super::{GSSimRagdollBodies, part};
use crate::ragdoll::GSSimRagdollPose;
use godot::builtin::AnyArray;
use godot::classes::{MeshInstance3D, Node3D, Skeleton3D};
use godot::prelude::*;
use std::collections::BTreeMap;
type Body = Gd<Node3D>;
type Obj = Gd<Object>;
type Mesh = Gd<MeshInstance3D>;
type Skeleton = Gd<Skeleton3D>;

pub(super) struct Cloud {
    points: BTreeMap<i32, Vec<Vector3>>,
    anchors: BTreeMap<i32, i32>,
    world: Vec<Transform3D>,
    roles: Vec<i32>,
}

pub(super) fn points(body: &Body, sk: &Skeleton) -> Cloud {
    let base = body.get("_skel_base").to::<Transform3D>();
    let mut cloud = Cloud {
        points: BTreeMap::new(),
        anchors: BTreeMap::new(),
        world: (0..sk.get_bone_count())
            .map(|i| base * sk.get_bone_global_pose(i))
            .collect(),
        roles: body.get("_bone_roles").to::<PackedInt32Array>().to_vec(),
    };
    let lost = body.get("_lost").to::<VarDictionary>();
    let mut counts = vec![0usize; cloud.world.len()];
    #[cfg(feature = "figure")]
    if let Ok(cache) =
        try_load::<godot::classes::Script>("res://addons/gs_player_char/core/gs_skin_surfaces.gd")
    {
        for mesh in body.get("_skinned").to::<AnyArray>().iter_shared() {
            let mesh = mesh.to::<Mesh>();
            let Some(skin) = mesh.get_skin() else {
                continue;
            };
            let surfaces =
                crate::skin_mesh::GSSimSkinMesh::surfaces(mesh.get_mesh(), cache.clone().upcast());
            for surface in surfaces.iter_shared() {
                let samples = surface
                    .to::<VarDictionary>()
                    .get("samples")
                    .unwrap()
                    .to::<Array<PackedVector3Array>>();
                for (index, picked) in samples.iter_shared().enumerate() {
                    if picked.is_empty() || index >= skin.get_bind_count() as usize {
                        continue;
                    }
                    let bind = index as i32;
                    let mut bone = skin.get_bind_bone(bind);
                    if bone < 0 {
                        bone = sk.find_bone(&skin.get_bind_name(bind).to_string());
                    }
                    if bone < 0 || bone >= sk.get_bone_count() || lost.contains_key(bone) {
                        continue;
                    }
                    let pose = cloud.world[bone as usize] * skin.get_bind_pose(bind);
                    let role = cloud.roles[bone as usize];
                    let list = cloud.points.entry(role).or_default();
                    list.extend(picked.as_slice().iter().map(|p| pose * *p));
                    counts[bone as usize] += picked.len();
                    if cloud
                        .anchors
                        .get(&role)
                        .is_none_or(|&old| counts[old as usize] < counts[bone as usize])
                    {
                        cloud.anchors.insert(role, bone);
                    }
                }
            }
        }
    }
    if cloud.points.is_empty() {
        for i in 0..sk.get_bone_count() {
            if lost.contains_key(i) {
                continue;
            }
            let role = cloud.roles[i as usize];
            cloud
                .points
                .entry(role)
                .or_default()
                .push(cloud.world[i as usize].origin);
            cloud.anchors.entry(role).or_insert(i);
        }
    }
    cloud
}

pub(super) fn carry(
    body: &mut Body,
    part: &mut Obj,
    bones: &[i32],
    cloud: &Cloud,
    reshape: bool,
    column: bool,
) {
    if body.get("_armed").booleanize()
        && let Ok(poser) = body.get("_poser").try_to::<Gd<GSSimRagdollPose>>()
    {
        body.set("_still_for", &poser.bind().still_for().to_variant());
    }
    body.set("_armed", &false.to_variant());
    body.set("_poser", &Variant::nil());
    let mut holder = part.get("body").to::<Body>();
    let inverse = holder.get_global_transform().affine_inverse();
    let mut offsets = part.get("bone_offsets").to::<AnyArray>();
    let mut roles = Vec::new();
    for &bone in bones {
        offsets.push(&(inverse * cloud.world[bone as usize]).to_variant());
        let role = cloud.roles[bone as usize];
        if !roles.contains(&role) && !(column && matches!(role, 2 | 3 | 7 | 8)) {
            roles.push(role);
        }
    }
    part.set("bones", &PackedInt32Array::from(bones).to_variant());
    let mut vertices = Vec::new();
    for role in roles {
        if let Some(points) = cloud.points.get(&role) {
            vertices.extend_from_slice(points);
        }
    }
    let mut bounds = Aabb::default();
    if !vertices.is_empty() {
        let whole = matches!(part.get("role").to::<i64>(), 4 | 5 | 9 | 10);
        bounds = GSSimRagdollPose::new_gd().bind().trimmed(
            PackedVector3Array::from(vertices.as_slice()),
            inverse,
            whole,
        );
    } else {
        for copy in part.get("copies").to::<AnyArray>().iter_shared() {
            let mesh = copy.to::<Mesh>();
            if let Some(resource) = mesh.get_mesh() {
                bounds = mesh.get_transform() * resource.get_aabb();
            }
        }
    }
    if holder.is_class("RigidBody3D") {
        if reshape {
            for mut child in holder.get_children().iter_shared() {
                if child.is_class("CollisionShape3D") {
                    holder.remove_child(&child);
                    child.free();
                }
            }
            part::give_box(body, part, bounds);
        }
    } else {
        part.set("size", &bounds.size.to_variant());
        part.set("local_centre", &bounds.center().to_variant());
    }
}

fn fold(cloud: &mut Cloud, from: i32, to: i32) {
    if let Some(list) = cloud.points.remove(&from) {
        cloud.points.entry(to).or_default().extend(list);
        if let Some(&bone) = cloud.anchors.get(&from) {
            cloud.anchors.entry(to).or_insert(bone);
        }
    }
    for role in &mut cloud.roles {
        if *role == from {
            *role = to;
        }
    }
}

fn share(role: i32, cloud: &Cloud) -> f64 {
    let shares = [0.46, 0.08, 0.055, 0.055, 0.175, 0.175];
    if role == 11 {
        return shares[0] * 0.6;
    }
    if role >= 7 {
        return shares[(role - 5) as usize] * 0.4;
    }
    let mass = shares[role as usize];
    if role == 0 && cloud.points.contains_key(&11) {
        mass * 0.4
    } else if role >= 2 && cloud.points.contains_key(&(role + 5)) {
        mass * 0.6
    } else {
        mass
    }
}

fn split(groups: &VarDictionary, cloud: &Cloud) -> BTreeMap<i32, Array<Mesh>> {
    let mut result = BTreeMap::new();
    for (key, list) in groups.iter_shared() {
        let role = key.to::<i32>();
        for mesh in list.to::<Array<Mesh>>().iter_shared() {
            let mut to = role;
            if (2..=5).contains(&role) && cloud.points.contains_key(&(role + 5)) {
                let position = mesh.get_global_position();
                let mut best = f32::INFINITY;
                for (i, &r) in cloud.roles.iter().enumerate() {
                    if r != role && r != role + 5 {
                        continue;
                    }
                    let d = position.distance_squared_to(cloud.world[i].origin);
                    if d < best {
                        best = d;
                        to = r;
                    }
                }
            }
            result.entry(to).or_insert_with(Array::new).push(&mesh);
        }
    }
    result
}

fn mean(list: Option<&Vec<Vector3>>, fallback: Vector3) -> Vector3 {
    let Some(points) = list.filter(|v| !v.is_empty()) else {
        return fallback;
    };
    points.iter().fold(Vector3::ZERO, |sum, p| sum + *p) / points.len() as f32
}

fn unit(v: Vector3, fallback: Vector3) -> Vector3 {
    let big = v.x.abs().max(v.y.abs()).max(v.z.abs());
    if v.is_finite() && big >= 0.01 {
        (v / big).normalized()
    } else {
        fallback
    }
}

fn frame(
    cloud: &Cloud,
    sk: &Skeleton,
    bones: &[i32],
    role: i32,
    centre: Vector3,
    torso: Vector3,
    forward: Vector3,
) -> Transform3D {
    if role == 0 || role == 11 {
        let basis = cloud.world[cloud.anchors[&role] as usize].basis;
        let valid = [basis.col_a(), basis.col_b(), basis.col_c()]
            .iter()
            .all(|v| v.is_finite() && v.length_squared() >= 0.000001);
        return Transform3D::new(
            if valid && basis.determinant().abs() >= 0.000001 {
                basis.orthonormalized()
            } else {
                Basis::IDENTITY
            },
            centre,
        );
    }
    let mut top = torso;
    let mut best = f32::INFINITY;
    for &bone in bones {
        let parent = sk.get_bone_parent(bone);
        if bones.contains(&parent) {
            continue;
        }
        let at = cloud.world[bone as usize].origin;
        if role >= 7 && parent >= 0 && cloud.roles[parent as usize] == role - 5 {
            top = at;
            break;
        }
        let d = at.distance_squared_to(torso);
        if d < best {
            best = d;
            top = at;
        }
    }
    let delta = centre - top;
    let y = if delta.length_squared() > 0.0001 {
        delta.normalized()
    } else {
        Vector3::DOWN
    };
    let mut z = forward - y * forward.dot(y);
    if z.length_squared() < 0.0001 {
        z = Vector3::RIGHT.cross(y);
    }
    z = z.normalized();
    Transform3D::new(Basis::from_cols(y.cross(z).normalized(), y, z), top)
}

pub(super) fn jointed(body: &mut Body, groups: &VarDictionary) {
    let sk = body.get("_skel").to::<Skeleton>();
    let mut cloud = points(body, &sk);
    for upper in 2..=5 {
        if cloud.points.contains_key(&upper) != cloud.points.contains_key(&(upper + 5)) {
            fold(&mut cloud, upper + 5, upper);
        }
    }
    let waist = body
        .get("_bone_order")
        .to::<PackedInt32Array>()
        .as_slice()
        .iter()
        .find_map(|&bone| {
            let parent = sk.get_bone_parent(bone);
            (parent >= 0 && cloud.roles[bone as usize] == 0 && cloud.roles[parent as usize] == 11)
                .then(|| cloud.world[bone as usize].origin)
        });
    if waist.is_none() || !cloud.points.contains_key(&11) || !cloud.points.contains_key(&0) {
        fold(&mut cloud, 11, 0);
    }
    body.set(
        "_bone_roles",
        &PackedInt32Array::from(cloud.roles.as_slice()).to_variant(),
    );
    let mut dressed = split(groups, &cloud);
    let mass = body.get("rules").to::<Obj>().get("mass").to::<f64>();
    let total = cloud
        .points
        .keys()
        .map(|&r| share(r, &cloud))
        .sum::<f64>()
        .max(0.01);
    let centre = mean(cloud.points.get(&0), body.get_global_position());
    let forward = unit(
        -body.get("_skel_base").to::<Transform3D>().basis.col_c(),
        Vector3::FORWARD,
    );
    let mut torso = None;
    let mut hips = None;
    let bend = body
        .get_script()
        .is_some_and(|s| s.get("bend").booleanize());
    for role in [0, 11, 1, 2, 7, 3, 8, 4, 9, 5, 10] {
        let Some(list) = cloud.points.get(&role) else {
            continue;
        };
        let bones = (0..sk.get_bone_count())
            .filter(|&i| cloud.roles[i as usize] == role)
            .collect::<Vec<_>>();
        let pose = frame(
            &cloud,
            &sk,
            &bones,
            role,
            mean(Some(list), centre),
            centre,
            forward,
        );
        let Some(mut part) =
            part::new_body(body, role as i64, pose, mass * share(role, &cloud) / total)
        else {
            continue;
        };
        if let Some(meshes) = dressed.remove(&role) {
            part::copies(body, &part, &meshes, pose);
        }
        carry(body, &mut part, &bones, &cloud, true, false);
        if role != 0 {
            part.set(
                "pivot",
                &if role == 11 {
                    waist.unwrap_or(Vector3::INF)
                } else {
                    pose.origin
                }
                .to_variant(),
            );
        }
        if role == 0 {
            torso = Some(part.clone());
        }
        if role == 11 {
            hips = Some(part.clone());
        }
        if bend
            && matches!(role, 4 | 5)
            && let Some(parent) = hips.as_ref().or(torso.as_ref())
        {
            let normal = forward.cross(Vector3::UP).normalized_or_zero();
            let hip = pose.origin - centre;
            let down = (hip - normal * hip.dot(normal)).normalized_or_zero();
            let fwd = (forward - down * forward.dot(down)).normalized_or_zero();
            let axis = down.cross(fwd).normalized_or_zero();
            let dir = if axis == Vector3::ZERO {
                down
            } else {
                down.rotated(axis, 25.0f32.to_radians())
            };
            let basis = parent.get("body").to::<Body>().get_global_transform().basis;
            part.set("swing_centre", &(basis.inverse() * dir).to_variant());
        }
    }
    if let Some(torso) = &torso {
        let frame = torso.get("body").to::<Body>().get_global_transform();
        for meshes in dressed.values() {
            part::copies(body, torso, meshes, frame);
        }
    }
    body.call("_finish_joints", &vslice![torso]);
}

#[godot_api(secondary)]
impl GSSimRagdollBodies {
    #[func]
    fn jointed_skeleton(mut body: Body, groups: VarDictionary) {
        jointed(&mut body, &groups);
    }
}
