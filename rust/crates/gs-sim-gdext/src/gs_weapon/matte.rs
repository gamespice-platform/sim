//! Watched weapon finishes and the material overrides for moving parts.
use super::rig_hooks::GSSimRigHooks;
use crate::stock::Stock;
use godot::classes::{
    BaseMaterial3D, Image, ImageTexture, Material, MeshInstance3D, Script, image::Format,
};
use godot::prelude::*;
type Mat = Gd<Material>;
type Obj = Gd<Object>;
type Gun = Gd<Node3D>;
const FIT: &str = "res://addons/fc_weapons/view/aw_world_model_fit.gd";
const FINISH: &str = "res://addons/fc_weapons/view/aw_weapon_finish.gd";
static HOOKS: Stock = Stock::new("aw_world_model_fit.gd", &["_apply_matte", "_meshes"]);
fn script(path: &str) -> Option<Gd<Script>> {
    godot::tools::try_load::<Script>(path).ok()
}
fn cache() -> Option<Variant> {
    Some(script(FIT)?.get("_matte_materials"))
}
fn num(mat: &Gd<BaseMaterial3D>, name: &str) -> f64 {
    mat.get(name).to()
}
fn copy(mat: &Gd<BaseMaterial3D>) -> Option<Gd<BaseMaterial3D>> {
    mat.duplicate()?.try_cast().ok()
}
fn tint(art: &Obj, key: &str, part: &GString) -> Color {
    crate::any_dict::element(&art.get(key))
        .get(part)
        .map_or(Color::from_rgba(0., 0., 0., 0.), |value| value.to())
}
fn lift_map(lift: f64) -> Option<Gd<ImageTexture>> {
    let weight = (lift * 255.0).round().clamp(0., 255.) as i64;
    let cache = script(FIT)?.get("_lift_maps");
    if let Ok(hit) = cache.call("get", &vslice![weight]).try_to() {
        return Some(hit);
    }
    let mut image = Image::create_empty(4, 4, false, Format::RGBA8)?;
    image.fill(Color::from_rgba(0.25, 0.25, 0.25, weight as f32 / 255.0));
    let texture = ImageTexture::create_from_image(&image)?;
    cache.call("set", &vslice![weight, texture]);
    Some(texture)
}
pub(super) fn matte(
    source: &Mat,
    metal: f64,
    rough: f64,
    spec: f64,
    tint: Color,
    lift: f64,
) -> Option<Mat> {
    let base = source.clone().try_cast::<BaseMaterial3D>().ok()?;
    if tint.a <= 0.0
        && lift <= 0.0
        && base.get("ao_texture").is_nil()
        && num(&base, "metallic") <= metal
        && num(&base, "roughness") >= rough
        && num(&base, "metallic_specular") <= spec
    {
        return None;
    }
    let cache = cache()?;
    let key = format!(
        "{}/{metal:.3}/{rough:.3}/{spec:.3}/{}/{lift:.3}",
        source.instance_id().to_i64(),
        tint.to_variant().stringify()
    );
    if let Ok(hit) = cache.call("get", &vslice![key]).try_to() {
        return Some(hit);
    }
    let mut out = copy(&base)?;
    if tint.a > 0.0 {
        out.set_albedo(tint);
    }
    out.set("metallic", &num(&base, "metallic").min(metal).to_variant());
    out.set(
        "roughness",
        &num(&base, "roughness").max(rough).to_variant(),
    );
    out.set(
        "metallic_specular",
        &num(&base, "metallic_specular").min(spec).to_variant(),
    );
    out.set("ao_enabled", &false.to_variant());
    for key in ["metallic_texture", "roughness_texture", "ao_texture"] {
        out.set(key, &Variant::nil());
    }
    if lift > 0.0
        && let Some(texture) = lift_map(lift)
    {
        out.set("detail_enabled", &true.to_variant());
        out.set("detail_blend_mode", &0i64.to_variant());
        out.set("detail_albedo", &texture.to_variant());
    }
    cache.call("set", &vslice![key, out]);
    Some(out.upcast())
}

fn painted(art: &Obj, part: &GString, source: Option<Mat>) -> Option<Mat> {
    let source = source?;
    let metal = art.get("world_matte").to::<f64>();
    if metal < 0.0 {
        return None;
    }
    let name = source.get("resource_name").to::<GString>();
    let matte = matte(
        &source,
        metal,
        art.get("world_matte_rough").to(),
        art.get("world_matte_specular").to(),
        tint(art, "world_tints", &name),
        art.get("world_lift").to(),
    );
    let colour = tint(art, "view_parts", part);
    if colour.a <= 0.0 {
        return matte;
    }
    let Ok(base) = matte
        .as_ref()
        .unwrap_or(&source)
        .clone()
        .try_cast::<BaseMaterial3D>()
    else {
        return matte;
    };
    let cache = cache()?;
    let html = colour.to_variant().call("to_html", &[]).stringify();
    let key = format!("{}/{html}", base.instance_id().to_i64());
    if let Ok(hit) = cache.call("get", &vslice![key]).try_to() {
        return Some(hit);
    }
    let mut out = copy(&base)?;
    out.set("albedo_texture", &Variant::nil());
    out.set("detail_enabled", &false.to_variant());
    let peak = colour.r.max(colour.g).max(colour.b);
    let shade = if peak > 0.0 {
        0.75f32.max(0.16 / peak)
    } else {
        0.75
    };
    let paint = if peak > 0.0 {
        Color::from_rgba(
            colour.r * shade,
            colour.g * shade,
            colour.b * shade,
            colour.a,
        )
    } else {
        Color::from_rgba(0.16, 0.16, 0.16, colour.a)
    };
    out.set_albedo(paint);
    out.set("metallic", &0.0f64.to_variant());
    out.set("metallic_texture", &Variant::nil());
    if let Some(mut finish) = script(FINISH)
        && finish.call("is_wood_colour", &vslice![colour]).booleanize()
    {
        finish.call("wood", &vslice![out, 70.0f64]);
    }
    cache.call("set", &vslice![key, out]);
    Some(out.upcast())
}

pub(super) fn apply(model: &mut Gun, art: &Obj) {
    if HOOKS.own(model) & 1 != 0 {
        model.call("_apply_matte", &vslice![art]);
        return;
    }
    let Ok(weapon) = model.get("_weapon").try_to::<Gun>() else {
        return;
    };
    let mut nodes = vec![weapon.upcast::<Node>()];
    while let Some(node) = nodes.pop() {
        nodes.extend(node.get_children().iter_shared());
        let Ok(mut mesh) = node.try_cast::<MeshInstance3D>() else {
            continue;
        };
        let Some(resource) = mesh.get_mesh() else {
            continue;
        };
        let name = GString::from(&mesh.get_name());
        for i in 0..resource.get_surface_count() {
            let material = painted(art, &name, resource.surface_get_material(i));
            mesh.set_surface_override_material(i, material.as_ref());
        }
    }
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn lift_map(lift: f64) -> Option<Gd<ImageTexture>> {
        lift_map(lift)
    }
    #[func]
    fn world_matte(mut model: Gun, art: Obj) {
        apply(&mut model, &art)
    }
    #[func]
    fn world_override(art: Obj, part: GString, source: Option<Mat>) -> Option<Mat> {
        painted(&art, &part, source)
    }
    #[func]
    fn matte_of(
        source: Option<Mat>,
        metal: f64,
        rough: f64,
        spec: f64,
        tint: Color,
        lift: f64,
    ) -> Option<Mat> {
        matte(&source?, metal, rough, spec, tint, lift)
    }
}
