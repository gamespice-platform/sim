//! The modern pack's stock muzzle, case, tracer and impact effects.
use super::flight::GSSimModernFlight;
use godot::classes::{
    BoxMesh, CylinderMesh, Mesh, MeshInstance3D, Node, Node3D, OmniLight3D, QuadMesh, Script,
    SphereMesh, StandardMaterial3D,
    base_material_3d::{CullMode, Feature, ShadingMode, Transparency},
    geometry_instance_3d::ShadowCastingSetting,
};
use godot::prelude::*;
use godot::tools::try_load;
use std::f32::consts::FRAC_PI_2;

const ART: &str = "res://addons/zz_modern_weapons/zz_weapon_art.gd";
thread_local! {
    static TABLE:VarDictionary = table("TABLE");
    static FLASH:VarDictionary = table("FLASH_CATEGORY");
    static CASE:(Gd<CylinderMesh>,Gd<StandardMaterial3D>) = case();
}

fn table(key: &str) -> VarDictionary {
    try_load::<Script>(ART)
        .ok()
        .and_then(|script| script.get_script_constant_map().get(key))
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}

pub(super) fn row(id: &StringName) -> VarDictionary {
    TABLE
        .with(|table| table.get(id))
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}

pub(super) fn eject(id: &StringName) -> Option<Vector3> {
    let art = row(id);
    let name = id.to_string();
    if art.is_empty()
        || art.get("style").is_some_and(|style| {
            matches!(style.stringify().to_string().as_str(), "melee" | "throw")
        })
        || ["m79", "rpg", "revolver"]
            .iter()
            .any(|suffix| name.ends_with(suffix))
    {
        return None;
    }
    let script = try_load::<Script>(ART).ok()?;
    let sockets = script
        .get("_sockets")
        .to::<VarDictionary>()
        .get(id)?
        .to::<VarDictionary>();
    if let Some(point) = sockets.get("eject").and_then(|v| v.try_to().ok()) {
        return Some(point);
    }
    let tip = sockets
        .get("muzzle")
        .and_then(|v| v.try_to::<Vector3>().ok())
        .unwrap_or(Vector3::ZERO);
    Some(Vector3::new(0.025, tip.y + 0.01, tip.z * 0.35))
}

pub(super) fn expire(node: &Gd<Node>, seconds: f64) {
    if let Some(mut tree) = node.get_tree()
        && let Some(mut timer) = tree.create_timer(seconds)
    {
        timer.connect("timeout", &node.callable("queue_free"));
    }
}

fn glow(color: Color, blend: bool) -> Gd<StandardMaterial3D> {
    let mut mat = StandardMaterial3D::new_gd();
    mat.set_shading_mode(ShadingMode::UNSHADED);
    mat.set_albedo(color);
    if blend {
        mat.set_transparency(Transparency::ALPHA);
        mat.set_cull_mode(CullMode::DISABLED);
    }
    mat
}

fn piece(mesh: Gd<Mesh>, material: Gd<StandardMaterial3D>) -> Gd<MeshInstance3D> {
    let mut piece = MeshInstance3D::new_alloc();
    piece.set_mesh(&mesh);
    piece.set_material_override(&material);
    piece.set_cast_shadows_setting(ShadowCastingSetting::OFF);
    piece
}

fn puff(radius: f32, c: Color, blend: bool) -> Gd<MeshInstance3D> {
    let mut sphere = SphereMesh::new_gd();
    sphere.set_radius(radius);
    sphere.set_height(radius * 2.);
    piece(sphere.upcast(), glow(c, blend))
}

#[cfg(feature = "weapon")]
fn pooled(
    muzzle: &mut Gd<Node3D>,
    id: &StringName,
    first: bool,
    quiet: bool,
    aimed: bool,
) -> Option<Gd<Node3D>> {
    use crate::gs_weapon::muzzle::{GSSimWeaponMuzzle, attach};
    let category = FLASH
        .with(|table| table.get(id))
        .or_else(|| row(id).get("style"))
        .map_or_else(|| "rifle".to_owned(), |v| v.stringify().to_string());
    let key = StringName::from(format!("zz_pooled_flash_{quiet}{category}").as_str());
    if !muzzle.has_meta(&key) {
        let made = attach(muzzle, &category, "", first, quiet)
            .map_or_else(|| false.to_variant(), |node| node.to_variant());
        muzzle.set_meta(&key, &made);
    }
    let node = muzzle.get_meta(&key).try_to::<Gd<Node3D>>().ok()?;
    GSSimWeaponMuzzle::aim(node.clone(), aimed);
    GSSimWeaponMuzzle::fire(node.clone()).then_some(node)
}

pub(super) fn flash(
    mut muzzle: Gd<Node3D>,
    size: f64,
    id: StringName,
    first: bool,
    quiet: bool,
    aimed: bool,
) -> Option<Gd<Node3D>> {
    if !muzzle.is_inside_tree() {
        return None;
    }
    #[cfg(feature = "weapon")]
    if !id.is_empty() {
        let quiet = quiet || row(&id).get("suppressed").is_some_and(|v| v.booleanize());
        if let Some(node) = pooled(&mut muzzle, &id, first, quiet, aimed) {
            return Some(node);
        }
    }
    let size = size as f32;
    let mut root = Node3D::new_alloc();
    root.set_name("MuzzleFlash");
    let mut burst = Node3D::new_alloc();
    burst.set_name("Burst");
    root.add_child(&burst);
    for roll in [0., FRAC_PI_2] {
        let mut quad = QuadMesh::new_gd();
        quad.set_size(Vector2::new(0.07, 0.16) * size);
        let mut blade = piece(quad.upcast(), glow(Color::from_rgb(1., 0.8, 0.35), true));
        let basis = Basis::from_axis_angle(Vector3::BACK, roll)
            * Basis::from_axis_angle(Vector3::RIGHT, FRAC_PI_2);
        blade.set_transform(Transform3D::new(basis, Vector3::FORWARD * 0.08 * size));
        burst.add_child(&blade);
    }
    burst.add_child(&puff(0.02 * size, Color::from_rgb(1., 0.95, 0.7), false));
    let mut smoke = puff(0.025 * size, Color::from_rgba(0.7, 0.7, 0.72, 0.35), true);
    smoke.set_name("Smoke");
    smoke.set_position(Vector3::FORWARD * 0.05 * size);
    root.add_child(&smoke);
    let mut light = OmniLight3D::new_alloc();
    light.set_color(Color::from_rgb(1., 0.75, 0.4));
    light.set_param(godot::classes::light_3d::Param::ENERGY, 2. * size);
    light.set_param(godot::classes::light_3d::Param::RANGE, 3. * size.min(1.));
    light.set_shadow(false);
    burst.add_child(&light);
    muzzle.add_child(&root);
    expire(burst.upcast_ref(), 0.05);
    expire(root.upcast_ref(), 0.25);
    if let Some(mut tween) = smoke.create_tween() {
        tween.tween_property(&smoke, "scale", &(Vector3::ONE * 3.).to_variant(), 0.25);
    }
    Some(root)
}

fn case() -> (Gd<CylinderMesh>, Gd<StandardMaterial3D>) {
    let mut mesh = CylinderMesh::new_gd();
    mesh.set_top_radius(0.0048);
    mesh.set_bottom_radius(0.0048);
    mesh.set_height(0.045);
    mesh.set_radial_segments(8);
    mesh.set_rings(1);
    let mut brass = StandardMaterial3D::new_gd();
    brass.set_albedo(Color::from_rgb(0.88, 0.66, 0.28));
    brass.set_metallic(0.55);
    brass.set_roughness(0.35);
    brass.set_feature(Feature::EMISSION, true);
    brass.set_emission(Color::from_rgb(0.88, 0.62, 0.22));
    brass.set_emission_energy_multiplier(0.18);
    (mesh, brass)
}

pub(super) fn shell(
    mut world: Gd<Node>,
    from: Vector3,
    right: Vector3,
    size: f64,
) -> Option<Gd<Node3D>> {
    if !world.is_inside_tree() {
        return None;
    }
    let mut case = CASE.with(|(mesh, brass)| piece(mesh.clone().upcast(), brass.clone()));
    case.set_name("Shell");
    world.add_child(&case);
    case.set_as_top_level(true);
    case.set_global_position(from);
    case.set_rotation(Vector3::RIGHT * FRAC_PI_2);
    case.set_scale(Vector3::ONE * size as f32);
    let velocity = right.normalized_or_zero() * 1.4 + Vector3::UP * 0.7;
    let fall = GSSimModernFlight::fall(
        case.clone().upcast(),
        from,
        velocity,
        4.9,
        f64::NEG_INFINITY,
    );
    if let Some(mut tween) = case.create_tween() {
        tween.tween_method(&fall, &0.0.to_variant(), &0.5.to_variant(), 0.5);
        tween.parallel().tween_property(
            &case,
            "rotation",
            &Vector3::new(FRAC_PI_2 + 9., 4., 0.).to_variant(),
            0.5,
        );
    }
    expire(case.upcast_ref(), 0.5);
    Some(case.upcast())
}

pub(super) fn tracer(mut world: Gd<Node>, from: Vector3, to: Vector3) -> Option<Gd<Node3D>> {
    let dist = from.distance_to(to);
    if !world.is_inside_tree() || dist < 0.05 {
        return None;
    }
    let mut mesh = BoxMesh::new_gd();
    mesh.set_size(Vector3::new(0.012, 0.012, 1.));
    let mut trail = piece(mesh.upcast(), glow(Color::from_rgb(1., 0.85, 0.45), false));
    trail.set_name("Tracer");
    world.add_child(&trail);
    trail.set_as_top_level(true);
    let dir = (to - from) / dist;
    let up = if dir.y.abs() < 0.99 {
        Vector3::UP
    } else {
        Vector3::RIGHT
    };
    let look = Basis::looking_at_ex(dir).up(up).done();
    let seconds = f64::from((dist / 400.).max(0.03));
    let fly = GSSimModernFlight::streak(trail.clone().upcast(), look, from, dist as f64, 1.5);
    let start = (1.5 / dist).min(1.) as f64;
    fly.callv(&varray![start]);
    if let Some(mut tween) = trail.create_tween() {
        tween.tween_method(&fly, &start.to_variant(), &1.0.to_variant(), seconds);
    }
    expire(trail.upcast_ref(), seconds);
    Some(trail.upcast())
}

pub(super) fn impact(mut world: Gd<Node>, point: Vector3, normal: Vector3) -> Option<Gd<Node3D>> {
    if !world.is_inside_tree() {
        return None;
    }
    let mut root = Node3D::new_alloc();
    root.set_name("Impact");
    let smoke = puff(0.05, Color::from_rgb(0.75, 0.7, 0.62), false);
    root.add_child(&smoke);
    world.add_child(&root);
    root.set_global_position(point + normal * 0.02);
    if let Some(mut tween) = root.create_tween() {
        tween.tween_property(&smoke, "scale", &(Vector3::ONE * 2.5).to_variant(), 0.25);
    }
    expire(root.upcast_ref(), 0.25);
    Some(root)
}
