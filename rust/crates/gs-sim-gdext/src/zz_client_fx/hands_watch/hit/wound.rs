//! A wet mark rides the nearest visible bone. Wounds and blood pools share the same cap.
use godot::classes::{
    BoneAttachment3D, DisplayServer, MeshInstance3D, Script, Skeleton3D, SphereMesh,
    StandardMaterial3D,
};
use godot::prelude::*;
use std::cell::RefCell;

const GROUP: &str = "gs_npc_wounds";
const GORE: &str = "res://addons/gs_npc/core/gs_npc_gore.gd";

thread_local! {
    static BLOB: RefCell<Option<Gd<SphereMesh>>> = const { RefCell::new(None) };
}

fn blob() -> Gd<SphereMesh> {
    if let Some(mesh) = BLOB.with_borrow(|slot| slot.clone()) {
        return mesh;
    }
    let mut material = StandardMaterial3D::new_gd();
    material.set_albedo(Color::from_rgb(0.32, 0.01, 0.03));
    material.set_roughness(0.15);
    let mut mesh = SphereMesh::new_gd();
    mesh.set_radius(1.0);
    mesh.set_height(2.0);
    mesh.set_radial_segments(8);
    mesh.set_rings(4);
    mesh.set_material(&material);
    BLOB.with_borrow_mut(|slot| *slot = Some(mesh.clone()));
    mesh
}

pub(super) fn mark(mut skeleton: Gd<Skeleton3D>, point: Vector3, size: f64) {
    if !skeleton.is_inside_tree() || DisplayServer::singleton().get_name() == "headless" {
        return;
    }
    let Ok(gore) = godot::tools::try_load::<Script>(GORE) else {
        return;
    };
    if gore
        .get("level")
        .to::<i64>()
        .min(gore.get("view_cap").to::<i64>())
        < 2
    {
        return;
    }
    let local = skeleton.get_global_transform().affine_inverse() * point;
    let gone = skeleton
        .get_meta_ex("gs_npc_collapsed_bones")
        .default(&VarArray::new().to_variant())
        .done()
        .to::<AnyArray>();
    let mut best = None;
    let mut gap = f32::INFINITY;
    for bone in 0..skeleton.get_bone_count() {
        if gone
            .iter_shared()
            .any(|id| id.try_to::<i64>().ok() == Some(i64::from(bone)))
        {
            continue;
        }
        let pose = skeleton.get_bone_global_pose(bone);
        let distance = pose.origin.distance_squared_to(local);
        if distance < gap {
            gap = distance;
            best = Some((bone, pose));
        }
    }
    let Some((bone, pose)) = best else { return };
    let cap = gore.get("max_wounds").to::<i64>();
    if cap > 0
        && let Some(tree) = skeleton.get_tree_or_null()
    {
        let live = tree.get_nodes_in_group(GROUP);
        let excess = (live.len() + 1).saturating_sub(cap as usize);
        for mut oldest in live.iter_shared().take(excess) {
            if let Some(mut parent) = oldest.get_parent() {
                parent.remove_child(&oldest);
            }
            oldest.queue_free();
        }
    }
    let mut mount = BoneAttachment3D::new_alloc();
    mount.set_name(format!("Wound_{bone}").as_str());
    mount.add_to_group(GROUP);
    skeleton.add_child(&mount);
    mount.set("bone_idx", &i64::from(bone).to_variant());

    let at = pose.affine_inverse() * local;
    let forward = if at.length() > 0.001 {
        at.normalized_or_zero()
    } else {
        Vector3::UP
    };
    let up = if forward.dot(Vector3::UP).abs() < 0.95 {
        Vector3::UP
    } else {
        Vector3::RIGHT
    };
    let scale = Vector3::new(1.0, 0.8, 0.22) * size as f32;
    let basis = Basis::looking_at_ex(forward).up(up).done() * Basis::from_scale(scale);
    let mut marker = MeshInstance3D::new_alloc();
    marker.set_mesh(&blob());
    marker.set_transform(Transform3D::new(basis, at));
    mount.add_child(&marker);
}
