//! Reusable roughness, normal and wear noise for the two stock weapon packs.
use super::{Mat, layer, script};
use crate::gs_weapon::rig_hooks::GSSimRigHooks;
use godot::classes::{FastNoiseLite, Gradient, NoiseTexture2D};
use godot::prelude::*;
type Texture = Gd<NoiseTexture2D>;
fn make(
    size: i64,
    seed: i64,
    frequency: f64,
    fractal: i64,
    octaves: i64,
    ramp: Option<Gd<Gradient>>,
    bump: f64,
) -> Texture {
    let mut noise = FastNoiseLite::new_gd();
    noise.set("noise_type", &1i64.to_variant());
    noise.set("seed", &seed.to_variant());
    noise.set("frequency", &frequency.to_variant());
    noise.set("fractal_type", &fractal.to_variant());
    noise.set("fractal_octaves", &octaves.to_variant());
    let mut texture = NoiseTexture2D::new_gd();
    texture.set("width", &size.to_variant());
    texture.set("height", &size.to_variant());
    texture.set("seamless", &true.to_variant());
    texture.set("noise", &noise.to_variant());
    if let Some(ramp) = ramp {
        texture.set("color_ramp", &ramp.to_variant());
    }
    if bump > 0.0 {
        texture.set("as_normal_map", &true.to_variant());
        texture.set("bump_strength", &bump.to_variant());
    }
    texture
}
fn ramp(low: Color, high: Color, more: &[(f32, Color)]) -> Gd<Gradient> {
    let mut ramp = Gradient::new_gd();
    ramp.set_color(0, low);
    ramp.set_color(1, high);
    for &(at, colour) in more {
        ramp.add_point(at, colour);
    }
    ramp
}
fn colour(kind: &str, amount: f64, zee: bool) -> Option<Gd<Gradient>> {
    let a = if zee { amount } else { amount.clamp(0.0, 1.0) } as f32;
    match kind {
        "grain" => {
            let c = 1.0 - a;
            Some(ramp(
                Color::from_rgba(c, c, c, if zee { 1.0 } else { c }),
                Color::WHITE,
                &[],
            ))
        }
        "wear" => {
            let wear = Color::from_rgba(0.46, 0.45, 0.42, 0.0);
            let grime = Color::from_rgba(0.03, 0.03, 0.03, 0.0);
            let low = Color::from_rgba(0.03, 0.03, if zee { 0.03 } else { 0.027 }, a * 0.6);
            let high = Color::from_rgba(
                wear.r,
                wear.g,
                wear.b,
                (a * if zee { 2.4 } else { 0.9 }).min(1.0),
            );
            Some(ramp(
                low,
                high,
                &[(0.4, grime), (if zee { 0.8 } else { 0.9 }, wear)],
            ))
        }
        "wood" => Some(ramp(
            Color::from_rgba(0.66, 0.56, 0.48, 0.9),
            Color::from_rgba(1., 0.97, 0.92, 0.9),
            &[(0.45, Color::from_rgba(0.86, 0.78, 0.7, 0.9))],
        )),
        _ => None,
    }
}
pub(super) fn map(kind: &str, amount: f64, zee: bool) -> Option<Texture> {
    let mut script = script(zee)?;
    let key = ((if zee { amount } else { amount.clamp(0.0, 1.0) }) * 1000.0).round() as i64;
    let (name, size, seed, freq, fractal, octaves, bump) = match kind {
        "grain" => ("_grain_rough", 128, 2213, 0.06, 1, 3, 0.0),
        "grain_normal" => ("_grain_normal", 128, 2213, 0.06, 1, 3, 4.0),
        "wear" => (
            "_detail_albedo",
            256,
            4127,
            0.035 * 0.7,
            2,
            if zee { 3 } else { 2 },
            0.0,
        ),
        "wear_normal" => (
            "_detail_normal",
            256,
            9151,
            0.035,
            2,
            if zee { 3 } else { 2 },
            if zee { 8.0 } else { 2.0 },
        ),
        "wood" => ("_wood_albedo", 256, 6173, 0.035 * 1.4, 2, 4, 0.0),
        "wood_normal" => ("_wood_normal", 256, 6173, 0.035 * 1.4, 2, 4, 3.0),
        _ => return None,
    };
    let variable = matches!(kind, "grain" | "wear");
    let cache = script.get(if zee { "_textures" } else { name });
    let key = if zee {
        if variable {
            GString::from(format!("{kind}_{key}").as_str()).to_variant()
        } else {
            kind.to_variant()
        }
    } else {
        key.to_variant()
    };
    if let Ok(found) = if zee || variable {
        cache.call("get", std::slice::from_ref(&key))
    } else {
        cache.clone()
    }
    .try_to::<Texture>()
    {
        return Some(found);
    }
    let texture = make(
        size,
        seed,
        freq,
        fractal,
        octaves,
        colour(kind, amount, zee),
        bump,
    );
    if zee || variable {
        cache.call("set", vslice![key, texture]);
    } else {
        script.set(name, &texture.to_variant());
    }
    Some(texture)
}
pub(in crate::gs_weapon) fn wood(material: &mut Mat, scale: f64) {
    material.set("metallic", &0.0f64.to_variant());
    material.set("metallic_texture", &Variant::nil());
    material.set("metallic_specular", &0.35f64.to_variant());
    let s = scale.max(0.01) as f32;
    layer(
        material,
        map("wood", 0.0, false).to_variant(),
        map("wood_normal", 0.0, false).to_variant(),
        Vector3::new(s, s, s / 12.0),
        3,
        false,
    );
}
pub(in crate::gs_weapon) fn is_wood(colour: Color) -> bool {
    if colour.a <= 0.0 {
        return false;
    }
    let Ok(hsv) = colour.try_to_hsv() else {
        return false;
    };
    (0.02..=0.13).contains(&hsv.h) && hsv.s >= 0.35 && (0.15..=0.8).contains(&hsv.v)
}
#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn finish_map(kind: GString, amount: f64, zee: bool) -> Option<Texture> {
        map(&kind.to_string(), amount, zee)
    }
    #[func]
    fn finish_wood(mut material: Mat, scale: f64) {
        wood(&mut material, scale)
    }
    #[func]
    fn wood_colour(colour: Color) -> bool {
        is_wood(colour)
    }
    #[func]
    fn finish_noise(
        key: GString,
        size: i64,
        seed: i64,
        frequency: f64,
        fractal: i64,
        ramp: Option<Gd<Gradient>>,
        bump: f64,
    ) -> Option<Texture> {
        let cache = script(true)?.get("_textures");
        if let Ok(hit) = cache.call("get", vslice![key]).try_to() {
            return Some(hit);
        }
        let tex = make(size, seed, frequency, fractal, 3, ramp, bump);
        cache.call("set", vslice![key, tex]);
        Some(tex)
    }
}
