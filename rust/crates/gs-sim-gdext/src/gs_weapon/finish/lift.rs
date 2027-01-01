//! A first imported copy of a Zee weapon may have a fully metallic black surface.
use super::{Mat, script};
use crate::gs_weapon::rig_hooks::GSSimRigHooks;
use godot::classes::{MeshInstance3D, Texture2D};
use godot::global::Error;
use godot::prelude::*;
fn mean(texture: &Gd<Texture2D>, colour: bool, channel: i64) -> f64 {
    let Some(script) = script(true) else {
        return 1.0;
    };
    let mut means = script.get("_means").to::<VarDictionary>();
    let key =
        GString::from(format!("{}:{colour}:{channel}", texture.instance_id().to_i64()).as_str());
    if let Some(value) = means.get(&key) {
        return value.to();
    }
    let Some(mut image) = texture.get_image() else {
        return 1.0;
    };
    if image.is_empty() || image.is_compressed() && image.decompress() != Error::OK {
        return 1.0;
    }
    let mut total = 0.0;
    let size = image.get_size();
    for y in 0..32 {
        for x in 0..32 {
            let pixel = image.get_pixel(x * size.x / 32, y * size.y / 32);
            let value = if colour {
                pixel.srgb_to_linear().luminance()
            } else {
                f64::from([pixel.r, pixel.g, pixel.b, pixel.a][channel.clamp(0, 3) as usize])
            };
            total += value;
        }
    }
    let result = total / 1024.0;
    means.set(&key, result);
    result
}
fn albedo(mat: &Mat) -> f64 {
    let tint = mat.get("albedo_color").to::<Color>().srgb_to_linear();
    let value = f64::from(tint.luminance());
    mat.get("albedo_texture")
        .try_to::<Gd<Texture2D>>()
        .map_or(value, |tex| value * mean(&tex, true, 0))
}
fn reflectance(mat: &Mat) -> f64 {
    if mat.get("emission_enabled").booleanize()
        || mat.get("vertex_color_use_as_albedo").booleanize()
    {
        return 1.0;
    }
    let mut metal = mat.get("metallic").to::<f64>().clamp(0.0, 1.0);
    if metal > 0.0
        && let Ok(tex) = mat.get("metallic_texture").try_to::<Gd<Texture2D>>()
    {
        metal *= mean(&tex, false, mat.get("metallic_texture_channel").to());
    }
    let reflected = 0.04 * (1.0 - metal);
    if reflected >= 0.02 {
        1.0
    } else {
        albedo(mat) + reflected
    }
}
fn materials(node: &Gd<Node>) -> Array<Mat> {
    let mut stack = vec![node.clone()];
    let mut out = Array::new();
    while let Some(node) = stack.pop() {
        stack.extend(node.get_children().iter_shared());
        let Ok(mesh) = node.try_cast::<MeshInstance3D>() else {
            continue;
        };
        let Some(resource) = mesh.get_mesh() else {
            continue;
        };
        for i in 0..resource.get_surface_count() {
            if let Some(mat) = mesh
                .get_active_material(i)
                .and_then(|mat| mat.try_cast::<godot::classes::BaseMaterial3D>().ok())
                && !out.contains(&mat)
            {
                out.push(&mat);
            }
        }
    }
    out
}
pub(in crate::gs_weapon) fn lift(node: &Gd<Node>) -> i64 {
    let mut count = 0;
    for mut mat in materials(node).iter_shared() {
        if reflectance(&mat) >= 0.02 {
            continue;
        }
        let value = albedo(&mat).max(0.0005);
        let metallic = mat.get("metallic").to::<f64>().min(0.3);
        mat.set(
            "metallic",
            &metallic.to_variant(),
        );
        if value < 0.03 {
            let tint = mat.get("albedo_color").to::<Color>();
            let mut raised = if tint.r + tint.g + tint.b < 0.001 {
                Color::from_rgba(0.03, 0.03, 0.03, tint.a).linear_to_srgb()
            } else {
                (tint.srgb_to_linear() * (0.03 / value) as f32).linear_to_srgb()
            };
            raised.a = tint.a;
            mat.set_albedo(raised);
        }
        count += 1;
    }
    count
}
#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn lift_black(node: Gd<Node>) -> i64 {
        lift(&node)
    }
    #[func]
    fn finish_materials(node: Gd<Node>) -> Array<Mat> {
        materials(&node)
    }
    #[func]
    fn finish_reflectance(material: Mat) -> f64 {
        reflectance(&material)
    }
    #[func]
    fn finish_albedo(material: Mat) -> f64 {
        albedo(&material)
    }
    #[func]
    fn finish_mean(texture: Gd<Texture2D>, colour: bool, channel: i64) -> f64 {
        mean(&texture, colour, channel)
    }
}
