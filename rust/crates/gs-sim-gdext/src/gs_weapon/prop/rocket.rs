use super::*;
use godot::classes::{BaseMaterial3D, PackedScene};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};
const CACHE: &str = "res://addons/fc_weapons/art/aw_model_cache.gd";
const MODEL: &str = "res://addons/fc_weapons/assets/models/rocket_round.glb";
pub(super) fn is_model(part: &StringName) -> bool {
    part.to_string().starts_with("res://")
}
pub(super) fn finish(root: &Model, paint: bool) {
    for node in root
        .find_children_ex("*")
        .type_("MeshInstance3D")
        .owned(false)
        .done()
        .iter_shared()
    {
        let Ok(mut mesh) = node.try_cast::<MeshInstance3D>() else {
            continue;
        };
        let Some(resource) = mesh.get_mesh() else {
            continue;
        };
        for index in 0..resource.get_surface_count() {
            let Some(source) = mesh
                .get_active_material(index)
                .and_then(|m| m.try_cast::<BaseMaterial3D>().ok())
            else {
                continue;
            };
            let Some(mut copy) = source
                .duplicate_resource_ex()
                .done_or_null()
                .and_then(|m| m.try_cast::<BaseMaterial3D>().ok())
            else {
                continue;
            };
            let mut colour = copy.get("albedo_color").to::<Color>();
            colour.a = 1.0;
            copy.set("transparency", &0i64.to_variant());
            copy.set_albedo(if paint {
                Color::from_rgb(0.5, 0.52, 0.45)
            } else {
                colour
            });
            let metal = copy.get("metallic").to::<f64>().min(0.3);
            let rough = copy.get("roughness").to::<f64>().max(0.6);
            let spec = copy.get("metallic_specular").to::<f64>().min(0.4);
            copy.set("metallic", &(if paint { 0.0 } else { metal }).to_variant());
            copy.set("roughness", &(if paint { 0.8 } else { rough }).to_variant());
            copy.set("metallic_specular", &spec.to_variant());
            if paint {
                copy.set("roughness_texture", &Variant::nil());
            }
            mesh.set_surface_override_material(index, &copy.upcast::<godot::classes::Material>());
        }
    }
}
fn load(path: &GString, merged: bool) -> Option<Model> {
    if !godot::classes::ResourceLoader::singleton().exists(path) {
        return None;
    }
    if !merged {
        return super::super::aw_build::cache(&path.to_variant());
    }
    let mut cache = godot::tools::try_load::<Script>(CACHE).ok()?;
    if let Some(scene) = crate::any_dict::element(&cache.get("_merged"))
        .get(path)
        .and_then(|v| v.try_to::<Gd<PackedScene>>().ok())
    {
        return scene.instantiate()?.try_cast().ok();
    }
    cache
        .call("instantiate_merged", vslice![*path])
        .try_to()
        .ok()
}
fn primitives() -> Model {
    let mut root = named("Rocket");
    let olive = mat(0.33, 0.38, 0.22, 0.15, 0.6);
    let dark = mat(0.10, 0.11, 0.12, 0.5, 0.45);
    let steel = mat(0.55, 0.56, 0.58, 0.85, 0.35);
    let id = Basis::IDENTITY;
    taper(
        &mut root,
        0.012,
        0.017,
        0.02,
        Vector3::new(0., 0.01, 0.),
        &steel,
        id,
        16,
    );
    cylinder(
        &mut root,
        0.016,
        0.16,
        Vector3::new(0., 0.10, 0.),
        &dark,
        id,
    );
    cylinder(
        &mut root,
        0.02,
        0.012,
        Vector3::new(0., 0.186, 0.),
        &steel,
        id,
    );
    for i in 0..4 {
        let turn = basis(Vector3::UP, FRAC_PI_2 * i as f32 + FRAC_PI_4);
        block(
            &mut root,
            Vector3::new(0.003, 0.07, 0.03),
            Vector3::new(0., 0.06, 0.) + turn * Vector3::new(0., 0., 0.03),
            &dark,
            turn * basis(Vector3::RIGHT, -0.25),
        );
    }
    taper(
        &mut root,
        0.02,
        0.042,
        0.045,
        Vector3::new(0., 0.215, 0.),
        &olive,
        id,
        16,
    );
    cylinder(
        &mut root,
        0.042,
        0.06,
        Vector3::new(0., 0.2675, 0.),
        &olive,
        id,
    );
    cylinder(
        &mut root,
        0.0425,
        0.008,
        Vector3::new(0., 0.255, 0.),
        &dark,
        id,
    );
    taper(
        &mut root,
        0.042,
        0.014,
        0.085,
        Vector3::new(0., 0.34, 0.),
        &olive,
        id,
        16,
    );
    cylinder(
        &mut root,
        0.007,
        0.03,
        Vector3::new(0., 0.3975, 0.),
        &steel,
        id,
    );
    taper(
        &mut root,
        0.007,
        0.0,
        0.015,
        Vector3::new(0., 0.42, 0.),
        &steel,
        id,
        16,
    );
    root
}
fn zee_rocket() -> Model {
    let mut holder = named("Rocket");
    let mut root = named("Body");
    root.set_transform(Transform3D::new(
        basis(Vector3::RIGHT, -FRAC_PI_2),
        Vector3::new(0., 0., 0.225),
    ));
    holder.add_child(&root);
    let olive = mat(0.36, 0.42, 0.24, 0.1, 0.7);
    let dark = mat(0.12, 0.13, 0.16, 0.2, 0.6);
    cylinder(
        &mut root,
        0.03,
        0.34,
        Vector3::new(0., 0.17, 0.),
        &olive,
        Basis::IDENTITY,
    );
    let mut nose = CylinderMesh::new_gd();
    nose.set_top_radius(0.0);
    nose.set_bottom_radius(0.03);
    nose.set_height(0.11);
    nose.set("material", &dark.to_variant());
    mesh(
        &mut root,
        nose.upcast(),
        Vector3::new(0., 0.395, 0.),
        Basis::IDENTITY,
    );
    for i in 0..2 {
        block(
            &mut root,
            Vector3::new(0.004, 0.06, 0.09),
            Vector3::new(0., 0.03, 0.),
            &dark,
            basis(Vector3::UP, FRAC_PI_2 * i as f32),
        );
    }
    holder
}
pub(super) fn rocket(zee: bool, path: Option<GString>) -> Model {
    if zee {
        return zee_rocket();
    }
    let path = path.unwrap_or_else(|| GString::from(MODEL));
    let Some(model) = load(&path, true) else {
        return primitives();
    };
    let mut root = named("Rocket");
    root.add_child(&model);
    finish(&root, path == MODEL);
    root
}
pub(in crate::gs_weapon) fn loaded(part: StringName) -> Option<Model> {
    let path = if part == "rocket" {
        GString::from(MODEL)
    } else {
        GString::from(&part)
    };
    let model = if part == "rocket" || is_model(&part) {
        load(&path, false)
    } else {
        None
    };
    let mut root = if let Some(model) = model {
        let mut root = named("LoadedRound");
        root.add_child(&model);
        if let Some(motor) = model.find_child_ex("motor").owned(false).done() {
            motor.free();
        }
        finish(&root, part == "rocket");
        root
    } else {
        let root = build(part, false)?;
        finish(&root, false);
        root
    };
    root.set_name("LoadedRound");
    Some(root)
}
#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn reload_loaded(part: StringName) -> Option<Model> {
        loaded(part)
    }
}
