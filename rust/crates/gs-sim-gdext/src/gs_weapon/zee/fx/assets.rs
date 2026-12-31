//! Shared tracer, muzzle, mark and spent case resources.
use super::GSSimRigHooks;
use godot::classes::{
    BoxMesh, CylinderMesh, Gradient, GradientTexture2D, QuadMesh, Script, StandardMaterial3D,
};
use godot::prelude::*;
type Mat = Gd<StandardMaterial3D>;
const MATERIALS: &str = "res://addons/zee_weapons/view/zee_shot_fx_materials.gd";
fn soft() -> Option<Gd<GradientTexture2D>> {
    let mut script = godot::tools::try_load::<Script>(MATERIALS).ok()?;
    if let Ok(texture) = script.get("_soft").try_to() {
        return Some(texture);
    }
    let mut gradient = Gradient::new_gd();
    gradient.set_color(0, Color::WHITE);
    gradient.set_color(1, Color::from_rgba(1., 1., 1., 0.));
    gradient.add_point(0.35, Color::from_rgba(1., 1., 1., 0.75));
    let mut texture = GradientTexture2D::new_gd();
    texture.set("gradient", &gradient.to_variant());
    texture.set("fill", &1i64.to_variant());
    texture.set("fill_from", &Vector2::new(0.5, 0.5).to_variant());
    texture.set("fill_to", &Vector2::new(1., 0.5).to_variant());
    texture.set("width", &64i64.to_variant());
    texture.set("height", &64i64.to_variant());
    script.set("_soft", &texture.to_variant());
    Some(texture)
}
fn glow(colour: Color, billboard: bool, additive: bool) -> Mat {
    let mut mat = StandardMaterial3D::new_gd();
    mat.set("shading_mode", &0i64.to_variant());
    mat.set("transparency", &1i64.to_variant());
    mat.set("blend_mode", &i64::from(additive).to_variant());
    mat.set_albedo(colour);
    mat.set("cull_mode", &2i64.to_variant());
    if billboard {
        mat.set("albedo_texture", &soft().to_variant());
        mat.set("billboard_mode", &1i64.to_variant());
        mat.set("billboard_keep_scale", &true.to_variant());
    }
    mat
}
fn casing(hull: bool) -> Mat {
    let mut mat = StandardMaterial3D::new_gd();
    let (colour, metal, rough, emission, power) = if hull {
        (
            Color::from_rgb(0.75, 0.12, 0.1),
            0.0f64,
            0.6f64,
            Color::from_rgb(0.5, 0.06, 0.05),
            0.5f64,
        )
    } else {
        (
            Color::from_rgb(0.85, 0.62, 0.22),
            0.6,
            0.35,
            Color::from_rgb(0.5, 0.33, 0.1),
            0.6,
        )
    };
    mat.set_albedo(colour);
    mat.set("metallic", &metal.to_variant());
    mat.set("roughness", &rough.to_variant());
    mat.set("emission_enabled", &true.to_variant());
    mat.set("emission", &emission.to_variant());
    mat.set("emission_energy_multiplier", &power.to_variant());
    mat
}
fn material(name: &str) -> Mat {
    let (colour, billboard, additive) = match name {
        "_tracer_material" => (Color::from_rgba(1., 0.86, 0.52, 0.95), false, true),
        "_beam_material" => (Color::from_rgba(0.45, 0.85, 1., 0.9), false, true),
        "_flash_material" => (Color::from_rgb(1., 0.74, 0.32), true, true),
        "_spark_material" => (Color::from_rgb(1., 0.9, 0.6), true, true),
        "_puff_material" => (Color::from_rgba(0.36, 0.32, 0.27, 0.8), true, false),
        "_petal_material" => (Color::from_rgba(1., 0.62, 0.22, 0.95), false, true),
        "_hit_material" => (Color::from_rgba(0.85, 0.05, 0.04, 0.95), true, false),
        "_mist_material" => (Color::from_rgba(0.45, 0.02, 0.03, 0.6), true, false),
        "_mark_material" => (Color::from_rgba(0.05, 0.045, 0.04, 0.85), false, false),
        _ => return casing(name == "_hull_material"),
    };
    let mut mat = glow(colour, billboard, additive);
    if matches!(name, "_mark_material" | "_petal_material") {
        mat.set("albedo_texture", &soft().to_variant());
    }
    if matches!(name, "_petal_material" | "_flash_material") {
        mat.set("no_depth_test", &true.to_variant());
        mat.set_render_priority(1);
    } else if name == "_mark_material" {
        mat.set_render_priority(-1);
    }
    mat
}
pub(super) fn get(name: &str) -> Variant {
    let Ok(mut script) = godot::tools::try_load::<Script>(MATERIALS) else {
        return Variant::nil();
    };
    let cached = script.get(name);
    if !cached.is_nil() {
        return cached;
    }
    let value = match name {
        "_streak" => {
            let mut mesh = BoxMesh::new_gd();
            mesh.set_size(Vector3::ONE);
            mesh.to_variant()
        }
        "_quad" => {
            let mut mesh = QuadMesh::new_gd();
            mesh.set_size(Vector2::ONE);
            mesh.to_variant()
        }
        "_shell_mesh" => {
            let mut mesh = CylinderMesh::new_gd();
            mesh.set_top_radius(0.5);
            mesh.set_bottom_radius(0.5);
            mesh.set_height(1.);
            mesh.set_radial_segments(6);
            mesh.set_rings(0);
            mesh.to_variant()
        }
        "_soft" => return soft().to_variant(),
        _ => material(name).to_variant(),
    };
    script.set(name, &value);
    value
}
#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn zee_shot_asset(name: GString) -> Variant {
        get(&name.to_string())
    }
    #[func]
    fn zee_shot_glow(colour: Color, billboard: bool, additive: bool) -> Mat {
        glow(colour, billboard, additive)
    }
}
