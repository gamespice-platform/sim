use super::{effects, flight::GSSimModernFlight};
use godot::classes::{
    BoxMesh, Mesh, MeshInstance3D, Node, Node3D, StandardMaterial3D,
    geometry_instance_3d::ShadowCastingSetting,
};
use godot::prelude::*;
use std::f32::consts::FRAC_PI_2;

pub(super) fn prop(size: Vector3, look: Option<Gd<Mesh>>) -> Gd<MeshInstance3D> {
    let mut mag = MeshInstance3D::new_alloc();
    mag.set_name("ReloadMag");
    mag.set_cast_shadows_setting(ShadowCastingSetting::OFF);
    if let Some(mesh) = look {
        mag.set_mesh(&mesh);
    } else {
        let mut mesh = BoxMesh::new_gd();
        mesh.set_size(size);
        mag.set_mesh(&mesh);
        let mut material = StandardMaterial3D::new_gd();
        material.set_albedo(Color::from_rgb(0.24, 0.25, 0.27));
        material.set_roughness(0.55);
        material.set_metallic(0.4);
        mag.set_material_override(&material);
    }
    mag
}

pub(super) fn drop(
    mut parent: Gd<Node>,
    from: Vector3,
    size: Vector3,
    velocity: Vector3,
    floor: f64,
    look: Option<Gd<Mesh>>,
    local: bool,
) -> Option<Gd<Node3D>> {
    if !parent.is_inside_tree() {
        return None;
    }
    let mut mag = prop(size, look);
    mag.set_name("DroppedMag");
    parent.add_child(&mag);
    let (pull, rest, turn, time) = if local {
        mag.set_position(from);
        (2., f64::NEG_INFINITY, Vector3::new(0.3, 0., 1.2), 1.2)
    } else {
        mag.set_as_top_level(true);
        mag.set_global_position(from);
        (
            4.9,
            floor + f64::from(size.x.min(size.z)) * 0.5,
            Vector3::new(FRAC_PI_2, 0., 0.4),
            0.6,
        )
    };
    let fall = GSSimModernFlight::fall(mag.clone().upcast(), from, velocity, pull, rest);
    if let Some(mut tween) = mag.create_tween() {
        tween.tween_method(&fall, &0.0.to_variant(), &1.2.to_variant(), 1.2);
        tween
            .parallel()
            .tween_property(&mag, "rotation", &turn.to_variant(), time);
    }
    effects::expire(mag.upcast_ref(), if local { 1.2 } else { 8. });
    Some(mag.upcast())
}

pub(super) fn insert(
    mut holder: Gd<Node3D>,
    well: Vector3,
    rise: f64,
    size: Vector3,
    look: Option<Gd<Mesh>>,
) -> Option<Gd<Node3D>> {
    if !holder.is_inside_tree() {
        return None;
    }
    let mut mag = prop(size, look);
    mag.set_name("InsertMag");
    holder.add_child(&mag);
    mag.set_position(well + Vector3::DOWN * rise as f32);
    if let Some(mut tween) = mag.create_tween() {
        tween.tween_property(&mag, "position", &well.to_variant(), 0.3);
    }
    effects::expire(mag.upcast_ref(), 0.3);
    Some(mag.upcast())
}

pub(super) fn cue(world: &mut Gd<Node3D>, drop_old: bool, floor: f64) {
    if !world.is_inside_tree() || world.get("_model").is_nil() || !world.get("_boxed").booleanize()
    {
        return;
    }
    let well = world.get("_mag_well").to::<Vector3>();
    let look = world.get("_mag_look").try_to::<Gd<Mesh>>().ok();
    let size = look.as_ref().map_or_else(
        || world.get("_mag_size_hint").to::<Vector3>(),
        |mesh| mesh.get_aabb().size,
    );
    if !drop_old {
        insert(world.clone(), well, 0.24, size, look);
        return;
    }
    let basis = world.get_global_basis();
    let grow = basis.get_scale().x;
    let flat = |v: Vector3| Vector3::new(v.x, 0., v.z).normalized_or_zero();
    let out = flat(-basis.col_c()) + flat(basis.col_a());
    let velocity = if out.is_finite() {
        out.normalized_or_zero() * 1.2
    } else {
        Vector3::ZERO
    };
    let cut = look.is_some();
    if let Some(mut mag) = drop(
        world.clone().upcast(),
        world.to_global(well),
        size * grow,
        velocity,
        floor,
        look,
        false,
    ) && cut
    {
        mag.set_scale(Vector3::ONE * grow);
    }
}
