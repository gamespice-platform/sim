//! Marks on a body and pools in the world share a cap and an age order.
use super::{GSSimNpcLimbs, drawn, gore, level, script};
use godot::classes::{
    BoneAttachment3D, CylinderMesh, MeshInstance3D, Node3D, SceneTree, Skeleton3D, SphereMesh,
    StandardMaterial3D, geometry_instance_3d::ShadowCastingSetting,
};
use godot::prelude::*;

const GROUP: &str = "gs_npc_wounds";

fn trim(tree: &Gd<SceneTree>) {
    let cap = gore().map_or(0, |g| g.get("max_wounds").to::<i64>());
    if cap <= 0 {
        return;
    }
    let live = tree.get_nodes_in_group(GROUP);
    let excess = (live.len() + 1).saturating_sub(cap as usize);
    for mut old in live.iter_shared().take(excess) {
        if let Some(mut parent) = old.get_parent() {
            parent.remove_child(&old)
        }
        old.queue_free();
    }
}

fn blob() -> Option<Gd<SphereMesh>> {
    let mut script = script()?;
    if let Ok(mesh) = script.get("_blob_mesh").try_to() {
        return Some(mesh);
    }
    let mut material = StandardMaterial3D::new_gd();
    material.set_albedo(Color::from_rgb(0.32, 0.01, 0.03));
    material.set_roughness(0.15);
    let mut mesh = SphereMesh::new_gd();
    mesh.set_radius(1.);
    mesh.set_height(2.);
    mesh.set_radial_segments(8);
    mesh.set_rings(4);
    mesh.set_material(&material);
    script.set("_blob_mat", &material.to_variant());
    script.set("_blob_mesh", &mesh.to_variant());
    Some(mesh)
}

pub(crate) fn mark(mut skeleton: Gd<Skeleton3D>, point: Vector3, size: f64) -> Option<Gd<Node3D>> {
    if !skeleton.is_inside_tree() || !drawn() || level() < 2 {
        return None;
    }
    let local = skeleton.get_global_transform().affine_inverse() * point;
    let gone = skeleton
        .get_meta_ex("gs_npc_collapsed_bones")
        .default(&VarArray::new().to_variant())
        .done()
        .to::<VarArray>();
    let mut gap = f32::INFINITY;
    let mut best = None;
    for bone in 0..skeleton.get_bone_count() {
        if gone.contains(&i64::from(bone).to_variant()) {
            continue;
        }
        let pose = skeleton.get_bone_global_pose(bone);
        let distance = pose.origin.distance_squared_to(local);
        if distance < gap {
            gap = distance;
            best = Some((bone, pose))
        }
    }
    let (bone, pose) = best?;
    let mesh = blob()?;
    trim(&skeleton.get_tree_or_null()?);
    let mut mount = BoneAttachment3D::new_alloc();
    mount.set_name(format!("Wound_{bone}").as_str());
    mount.add_to_group(GROUP);
    skeleton.add_child(&mount);
    mount.set_bone_idx(bone);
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
    let basis = Basis::looking_at_ex(forward).up(up).done()
        * Basis::from_scale(Vector3::new(1., 0.8, 0.22) * size as f32);
    let mut marker = MeshInstance3D::new_alloc();
    marker.set_mesh(&mesh);
    marker.set_transform(Transform3D::new(basis, at));
    mount.add_child(&marker);
    Some(mount.upcast())
}

fn pool_mesh() -> Option<Gd<CylinderMesh>> {
    let mut script = script()?;
    if let Ok(mesh) = script.get("_pool_mesh").try_to() {
        return Some(mesh);
    }
    let mut material = StandardMaterial3D::new_gd();
    material.set_albedo(Color::from_rgb(0.28, 0., 0.02));
    material.set_roughness(0.1);
    let mut mesh = CylinderMesh::new_gd();
    mesh.set_top_radius(1.);
    mesh.set_bottom_radius(1.);
    mesh.set_height(0.004);
    mesh.set_radial_segments(10);
    mesh.set_rings(1);
    mesh.set_material(&material);
    script.set("_pool_mat", &material.to_variant());
    script.set("_pool_mesh", &mesh.to_variant());
    Some(mesh)
}

pub(crate) fn pool(mut tree: Gd<SceneTree>, at: Vector3, radius: f32) -> Option<Gd<Node3D>> {
    if !drawn() || level() < 2 {
        return None;
    }
    let mut parent = tree
        .get_current_scene()
        .or_else(|| crate::tree_root::of(&tree).map(|root| root.upcast()))?;
    trim(&tree);
    let mut pool = MeshInstance3D::new_alloc();
    pool.set_mesh(&pool_mesh()?);
    pool.add_to_group(GROUP);
    pool.set_scale(Vector3::new(radius, 1., radius * 0.8));
    pool.set_rotation(Vector3::new(
        0.,
        godot::global::randf() as f32 * std::f32::consts::TAU,
        0.,
    ));
    pool.set_position(at + Vector3::UP * 0.012);
    pool.set_cast_shadows_setting(ShadowCastingSetting::OFF);
    parent.add_child(&pool);
    tree.create_timer(25.)
        .connect("timeout", &pool.callable("queue_free"));
    Some(pool.upcast())
}

#[godot_api(secondary)]
impl GSSimNpcLimbs {
    #[func]
    fn add_wound(
        skeleton: Option<Gd<Skeleton3D>>,
        point: Vector3,
        size: f64,
    ) -> Option<Gd<Node3D>> {
        mark(skeleton?, point, size)
    }
    #[func]
    fn add_pool(tree: Option<Gd<SceneTree>>, at: Vector3, radius: f64) -> Option<Gd<Node3D>> {
        pool(tree?, at, radius as f32)
    }
}
