//! Visual lifetime of a barrel burst, with the ring reaching the full
//! gameplay radius before the smoke fades.
use super::{
    draw::GSSimBusesDraw,
    world::{Obj, flag},
};
use crate::game_frame::{num, obj};
use godot::builtin::AnyArray;
use godot::classes::MeshInstance3D;
use godot::prelude::*;

fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0., 1.)).powi(3)
}
fn fade(
    mut mesh: Gd<MeshInstance3D>,
    scale: Vector3,
    at: Vector3,
    alpha: f32,
    color: Option<Color>,
) {
    mesh.set_scale(scale);
    mesh.set_position(at);
    if let Some(mut material) = obj(&mesh.clone().upcast(), "material_override") {
        let mut tint = color.unwrap_or_else(|| material.get("albedo_color").to());
        tint.a = alpha.clamp(0., 1.);
        material.set("albedo_color", &tint.to_variant());
    }
    mesh.set_visible(alpha > 0.01);
}

fn apply(effect: &Obj) {
    if !flag(effect, "_built") {
        return;
    }
    let r = num(effect, "radius") as f32;
    let t = num(effect, "age") as f32;
    let mesh = |name: &str| effect.get(name).try_to::<Gd<MeshInstance3D>>().ok();
    if let Some(core) = mesh("_core") {
        let size = r * 0.22 * (0.6 + 0.4 * ease(t / 0.08));
        fade(
            core,
            Vector3::ONE * size,
            Vector3::UP * r * 0.12,
            0.95 * (1.0 - t / 0.25),
            None,
        );
    }
    if let Some(ball) = mesh("_fireball") {
        let size = r * 0.45 * (0.35 + 0.65 * ease(t / 0.22));
        let tint = Color::from_rgb(1.0, 0.42, 0.08).lerp(
            Color::from_rgb(0.55, 0.12, 0.05),
            f64::from(((t - 0.1) / 0.5).clamp(0., 1.)),
        );
        fade(
            ball,
            Vector3::ONE * size,
            Vector3::UP * size * 0.45,
            0.85 * (1.0 - ((t - 0.22) / 0.45).clamp(0., 1.)),
            Some(tint),
        );
    }
    let out = (r * ease(t / 0.28)).max(0.01);
    let alpha = 1.0 - ((t - 0.28) / 0.9).clamp(0., 1.);
    for (key, height, y, weight) in [("_ring", 0.6, -0.52, 0.95), ("_area", 1.0, -0.55, 0.28)] {
        if let Some(node) = mesh(key) {
            fade(
                node,
                Vector3::new(out, height, out),
                Vector3::UP * y,
                weight * alpha,
                None,
            );
        }
    }
    if let Some(mut light) = obj(effect, "_light") {
        light.set("omni_range", &(r * 1.6).to_variant());
        light.set(
            "light_energy",
            &(2.0 * (1.0 - t / 0.4).max(0.)).to_variant(),
        );
        light.set("position", &Vector3::UP.to_variant());
    }
    let puffs = effect.get("_puffs").to::<AnyArray>();
    let grow = ((t - 0.15) / 1.1).clamp(0., 1.);
    let spread = r * (0.12 + 0.28 * grow);
    let size = Vector3::ONE * r * (0.1 + 0.14 * grow);
    let rise = ((t - 0.15) / 0.25).clamp(0., 1.);
    let smoke = 0.7 * rise * (1.0 - ((t - 0.6) / 0.8).clamp(0., 1.));
    for (index, item) in puffs.iter_shared().enumerate() {
        let Ok(puff) = item.try_to::<Gd<MeshInstance3D>>() else {
            continue;
        };
        let angle = std::f32::consts::TAU * index as f32 / puffs.len() as f32;
        let y = r * (0.25 + 0.4 * grow) + 0.2 * (index % 3) as f32;
        let at = Vector3::new(angle.cos() * spread, y, angle.sin() * spread);
        fade(puff, size, at, smoke, None);
    }
}

pub(super) fn advance(effect: &mut Obj, delta: f64) {
    let age = (num(effect, "age") + delta.max(0.0)).to_variant();
    effect.set("age", &age);
    apply(effect);
}

#[godot_api(secondary)]
impl GSSimBusesDraw {
    #[func]
    fn apply_blast(effect: Obj) {
        apply(&effect)
    }
    /// Moves a blast on by `delta` seconds, for a check that steps it to a moment.
    #[func]
    fn step_blast(mut effect: Obj, delta: f64) {
        advance(&mut effect, delta)
    }
}
