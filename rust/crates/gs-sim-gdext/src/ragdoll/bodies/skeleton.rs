//! Copy a skinned figure at death and classify bones in parent-before-child order.
use super::{GSSimRagdollBodies, part, scan};
use crate::any_dict::AnyPush as _;
use godot::builtin::AnyArray;
use godot::classes::{MeshInstance3D, Node3D, Skeleton3D};
use godot::prelude::*;
type Skeleton = Gd<Skeleton3D>;
type Body = Gd<Node3D>;
type Mesh = Gd<MeshInstance3D>;

fn attach(source: &Skeleton, target: &mut Skeleton) {
    for child in source.get_children().iter_shared() {
        if child.has_meta("gs_stump")
            && let Some(copy) = child.duplicate_node_ex().done_or_null()
        {
            target.add_child(&copy);
        }
    }
}

fn plain(name: &str) -> String {
    name.to_lowercase().replace(['_', '-', '.', ' '], "")
}

fn lower(text: &str, parent: &str) -> bool {
    let upper = |s: &str| ["upleg", "upperleg", "thigh"].iter().any(|v| s.contains(v));
    [
        "lowerarm", "forearm", "hand", "wrist", "lowerleg", "shin", "calf", "foot", "toe",
    ]
    .iter()
    .any(|v| text.contains(v))
        || (text.contains("leg") && !upper(text) && upper(parent))
}

fn classify(body: &mut Body, sk: &Skeleton) {
    let count = sk.get_bone_count() as usize;
    let mut roles = vec![0; count];
    let mut lost = body.get("_lost").to::<VarDictionary>();
    let mut depth = vec![0; count];
    let mut names = Vec::with_capacity(count);
    let mut order = (0..count as i32).collect::<Vec<_>>();
    for &bone in &order {
        let i = bone as usize;
        let name = sk.get_bone_name(bone).to_string();
        let parent = sk.get_bone_parent(bone);
        let role = scan::role(&name) as i32;
        roles[i] = if role == 6 {
            if parent >= 0 && parent < bone {
                roles[parent as usize]
            } else {
                0
            }
        } else {
            role
        };
        names.push(plain(&name));
        let pose = sk.get_bone_global_pose(bone);
        let rest = sk.get_bone_global_rest(bone);
        if pose.basis.col_a().length_squared() < rest.basis.col_a().length_squared() * 0.0001 {
            lost.set(bone, true);
            roles[i] = 0;
        }
        let mut at = parent;
        while at >= 0 {
            depth[i] += 1;
            at = sk.get_bone_parent(at);
        }
    }
    order.sort_by_key(|i| depth[*i as usize]);
    for &bone in &order {
        if scan::role(&sk.get_bone_name(bone).to_string()) == 6 {
            let parent = sk.get_bone_parent(bone);
            roles[bone as usize] = if parent >= 0 {
                roles[parent as usize]
            } else {
                0
            };
        }
    }
    if let Some(script) = body.get_script()
        && script.get("bend").booleanize()
    {
        for &bone in &order {
            let i = bone as usize;
            if !(2..=5).contains(&roles[i]) {
                continue;
            }
            let parent = sk.get_bone_parent(bone);
            let under = parent >= 0 && roles[parent as usize] == roles[i] + 5;
            let name = if parent >= 0 {
                names[parent as usize].as_str()
            } else {
                ""
            };
            if under || lower(&names[i], name) {
                roles[i] += 5;
            }
        }
        if script.get("waist").booleanize()
            && let Some(&pelvis) = order.iter().find(|&&bone| {
                let i = bone as usize;
                roles[i] == 0 && (names[i].contains("hips") || names[i].contains("pelvis"))
            })
        {
            let mut above = vec![false; count];
            for &bone in &order {
                let parent = sk.get_bone_parent(bone);
                let i = bone as usize;
                above[i] = parent == pelvis || (parent >= 0 && above[parent as usize]);
                if !above[i] && roles[i] == 0 {
                    roles[i] = 11;
                }
            }
        }
    }
    body.set(
        "_bone_order",
        &PackedInt32Array::from(order.as_slice()).to_variant(),
    );
    body.set(
        "_bone_roles",
        &PackedInt32Array::from(roles.as_slice()).to_variant(),
    );
}

pub(super) fn copy(body: &mut Body, meshes: &Array<Mesh>) {
    let first = meshes.at(0);
    let Some(source) = first.try_get_node_as::<Skeleton3D>(&first.get_skeleton_path()) else {
        return;
    };
    let mut sk = Skeleton3D::new_alloc();
    sk.set_name("Skeleton");
    for i in 0..source.get_bone_count() {
        sk.add_bone(&source.get_bone_name(i).to_string());
    }
    for i in 0..source.get_bone_count() {
        sk.set_bone_parent(i, source.get_bone_parent(i));
        sk.set_bone_rest(i, source.get_bone_rest(i));
        sk.set_bone_pose_position(i, source.get_bone_pose_position(i));
        sk.set_bone_pose_rotation(i, source.get_bone_pose_rotation(i));
        sk.set_bone_pose_scale(i, source.get_bone_pose_scale(i));
    }
    body.add_child(&sk);
    let base = source.get_global_transform();
    sk.set_global_transform(base);
    body.set("_skel", &sk.to_variant());
    body.set("_skel_base", &base.to_variant());
    let mut copies = body.get("_skinned").to::<AnyArray>();
    let mut rest = body.get("_skinned_rest").to::<AnyArray>();
    let inverse = base.affine_inverse();
    for mesh in meshes.iter_shared() {
        let mut item = part::copy(&mesh);
        item.set_skin(mesh.get_skin().as_ref());
        sk.add_child(&item);
        let pose = inverse * mesh.get_global_transform();
        item.set_transform(pose);
        item.set_skeleton_path(&NodePath::from(".."));
        copies.push(&item.to_variant());
        rest.push(&pose.to_variant());
    }
    #[cfg(feature = "figure")]
    crate::worn_pose::copy::pass(
        &source,
        &mut sk,
        &copies
            .iter_shared()
            .filter_map(|value| value.try_to::<Mesh>().ok())
            .collect(),
    );
    attach(&source, &mut sk);
    classify(body, &sk);
}

#[godot_api(secondary)]
impl GSSimRagdollBodies {
    #[func]
    fn attach_stumps(from: Skeleton, mut to: Skeleton) {
        attach(&from, &mut to);
    }
    #[func]
    pub(crate) fn clear_stumps(mut skeleton: Skeleton) {
        for mut child in skeleton.get_children().iter_shared() {
            if child.has_meta("gs_stump") {
                skeleton.remove_child(&child);
                child.queue_free();
            }
        }
    }
}

pub(in crate::ragdoll) fn plan(body: &mut Body) -> Gd<crate::ragdoll::GSSimRagdollPose> {
    let mut poser = crate::ragdoll::GSSimRagdollPose::new_gd();
    poser.bind_mut().plan_parts(
        body.get("_parts").to(),
        body.get("_plan_bodies").to(),
        body.get("_plan_offsets").to(),
        body.get("_bone_order").to(),
    );
    body.set("_poser", &poser.to_variant());
    poser
}

pub(super) fn pose(body: &mut Body) {
    let Ok(sk) = body.get("_skel").try_to::<Skeleton>() else {
        return;
    };
    let mut poser = body
        .get("_poser")
        .try_to::<Gd<crate::ragdoll::GSSimRagdollPose>>()
        .unwrap_or_else(|_| plan(body));
    poser.bind_mut().pose(
        Some(sk),
        body.get("_skel_base").to::<Transform3D>().affine_inverse(),
    );
}

#[godot_api(secondary)]
impl GSSimRagdollBodies {
    #[func]
    fn plan(mut body: Body) {
        plan(&mut body);
    }
}
