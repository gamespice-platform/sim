//! Finish a material once, before it enters the view cache.
use super::rig_hooks::GSSimRigHooks;
pub(super) mod lift;
pub(super) mod noise;
pub(super) mod paint;
use godot::classes::{BaseMaterial3D, Script};
use godot::prelude::*;
type Mat = Gd<BaseMaterial3D>;
const AW: &str = "res://addons/fc_weapons/view/aw_weapon_finish.gd";
const ZEE: &str = "res://addons/zee_weapons/view/zee_weapon_finish.gd";
const TIERS: &str = "res://addons/fc_weapons/art/aw_texture_tiers.gd";

fn script(zee: bool) -> Option<Gd<Script>> {
    godot::tools::try_load::<Script>(if zee { ZEE } else { AW }).ok()
}

pub(super) fn kind(material: &Mat, zee: bool) -> &'static str {
    let name = material
        .get("resource_name")
        .stringify()
        .to_string()
        .to_lowercase();
    if name.contains("glass") {
        "glass"
    } else if name.contains("wood") {
        "wood"
    } else if name.contains("metal")
        || name.starts_with("main")
        || name == "grey"
        || !zee && name == "nickel"
    {
        "metal"
    } else if matches!(name.as_str(), "black" | "green")
        || !zee && matches!(name.as_str(), "polymer" | "dark")
    {
        "polymer"
    } else if !zee && !material.get("metallic_texture").is_nil() {
        "mapped"
    } else {
        ""
    }
}

pub(super) fn apply(
    material: &mut Mat,
    metal: f64,
    rough: f64,
    polymer: f64,
    wood: f64,
    lift: f64,
    zee: bool,
) -> bool {
    let kind = kind(material, zee);
    let (metal, rough) = match kind {
        "metal" => {
            material.set("metallic_specular", &0.7f64.to_variant());
            (metal, rough)
        }
        "polymer" => (0.0, polymer),
        "wood" => (0.0, wood),
        "glass" => (0.2, 0.08),
        "mapped" => {
            let cap = material
                .get("metallic")
                .to::<f64>()
                .min(metal.clamp(0.0, 1.0) * 0.4);
            material.set("metallic", &cap.to_variant());
            let spec = material.get("metallic_specular").to::<f64>().min(0.4);
            material.set("metallic_specular", &spec.to_variant());
            paint::roughness(material);
            return true;
        }
        _ => return false,
    };
    material.set("metallic", &metal.clamp(0., 1.).to_variant());
    material.set("roughness", &rough.clamp(0., 1.).to_variant());
    if kind != "glass" && lift != 1.0 {
        let c = material.get("albedo_color").to::<Color>();
        let lift = lift as f32;
        material.set(
            "albedo_color",
            &Color::from_rgba(
                (c.r * lift).min(1.),
                (c.g * lift).min(1.),
                (c.b * lift).min(1.),
                c.a,
            )
            .to_variant(),
        );
    }
    true
}

pub(super) fn grain(material: &mut Mat, amount: f64, scale: f64, zee: bool) -> bool {
    if amount <= 0.0
        || !material.get("albedo_texture").is_nil()
        || !material.get("roughness_texture").is_nil()
        || material.get("normal_enabled").booleanize()
    {
        return false;
    }
    let kind = kind(material, zee);
    if !matches!(kind, "metal" | "wood" | "polymer") {
        return false;
    }
    let drawn = if kind == "polymer" {
        amount * 0.6
    } else {
        amount
    };
    let Some(roughness) = noise::map("grain", if zee { amount } else { drawn }, zee) else {
        return false;
    };
    let Some(normal) = noise::map("grain_normal", 0.0, zee) else {
        return false;
    };
    let roughness = roughness.to_variant();
    let normal = normal.to_variant();
    material.set("roughness_texture", &roughness);
    material.set("roughness_texture_channel", &0i64.to_variant());
    material.set("normal_enabled", &true.to_variant());
    material.set("normal_texture", &normal);
    material.set("normal_scale", &drawn.clamp(0., 1.).to_variant());
    material.set("uv1_triplanar", &true.to_variant());
    material.set("uv1_world_triplanar", &false.to_variant());
    material.set(
        "uv1_scale",
        &(Vector3::ONE * scale.max(0.01) as f32).to_variant(),
    );
    material.set("uv1_triplanar_sharpness", &4.0f64.to_variant());
    true
}

fn layer(
    material: &mut Mat,
    colour: Variant,
    normal: Variant,
    scale: Vector3,
    blend: i64,
    zee: bool,
) {
    material.set("detail_enabled", &true.to_variant());
    material.set("detail_blend_mode", &blend.to_variant());
    material.set("detail_uv_layer", &1i64.to_variant());
    material.set("detail_albedo", &colour);
    material.set("detail_normal", &normal);
    material.set("uv2_triplanar", &true.to_variant());
    material.set("uv2_scale", &scale.to_variant());
    material.set("uv2_triplanar_sharpness", &4.0f64.to_variant());
    if !zee {
        material.set("uv2_world_triplanar", &false.to_variant());
        material.set("normal_enabled", &true.to_variant());
    }
}

pub(super) fn detail(material: &mut Mat, amount: f64, scale: f64, zee: bool) -> bool {
    if amount <= 0.0
        || matches!(kind(material, zee), "" | "glass")
        || zee && material.get("detail_enabled").booleanize()
    {
        return false;
    }
    let Some(colour) = noise::map("wear", amount, zee) else {
        return false;
    };
    let Some(normal) = noise::map("wear_normal", 0.0, zee) else {
        return false;
    };
    let colour = colour.to_variant();
    let normal = normal.to_variant();
    layer(
        material,
        colour,
        normal,
        Vector3::ONE * scale.max(0.01) as f32,
        0,
        zee,
    );
    true
}

pub(super) fn tint(material: &mut Mat, by: Color) {
    if by.a <= 0.0 {
        return;
    }
    let c = material.get("albedo_color").to::<Color>();
    material.set(
        "albedo_color",
        &Color::from_rgba(c.r * by.r, c.g * by.g, c.b * by.b, c.a).to_variant(),
    );
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn finish_apply(
        mut material: Mat,
        metal: f64,
        rough: f64,
        polymer: f64,
        wood: f64,
        lift: f64,
        zee: bool,
    ) -> bool {
        apply(&mut material, metal, rough, polymer, wood, lift, zee)
    }
    #[func]
    fn finish_grain(mut material: Mat, amount: f64, scale: f64, zee: bool) -> bool {
        grain(&mut material, amount, scale, zee)
    }
    #[func]
    fn finish_detail(mut material: Mat, amount: f64, scale: f64, zee: bool) -> bool {
        detail(&mut material, amount, scale, zee)
    }
    #[func]
    fn finish_tint(mut material: Mat, by: Color) {
        tint(&mut material, by)
    }
}
