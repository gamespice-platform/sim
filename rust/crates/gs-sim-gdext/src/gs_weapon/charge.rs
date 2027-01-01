//! Arena charge orb and whine, shared between the view and watched weapon models.
use super::{aw_effects, aw_sound, aw_view, rig_hooks::GSSimRigHooks};
use crate::stock::Stock;
use crate::weapon_fx::charge::GSSimChargeFx;
use godot::classes::audio_stream_wav::{Format, LoopMode};
use godot::classes::{
    AudioServer, AudioStream, AudioStreamPlayer3D, AudioStreamWav, MeshInstance3D, OmniLight3D,
    Script, SphereMesh, StandardMaterial3D,
};
use godot::prelude::*;
type Obj = Gd<Object>;
type Fx = Gd<Node3D>;
static CHARGE: Stock = Stock::new("aw_charge_fx.gd", &["_build", "_glow_mesh"]);
const BALL: &str = "res://addons/fc_weapons/view/aw_charge_fx.gd";

fn whine() -> Option<Gd<AudioStream>> {
    let mut sounds = godot::tools::try_load::<Script>(aw_sound::SOUND).ok()?;
    if let Some(own) = sounds
        .get("_overrides")
        .to::<VarDictionary>()
        .get(&StringName::from("charge_whine"))
    {
        return own.try_to().ok();
    }
    if let Ok(held) = sounds.get("_whine").try_to() {
        return Some(held);
    }
    let rate = 22050;
    let mut data = vec![0u8; rate * 2];
    for i in 0..rate {
        let t = std::f64::consts::TAU * i as f64 / rate as f64;
        let hum = (180.0 * t).sin() * 0.45
            + (361.0 * t).sin() * 0.25
            + (722.0 * t).sin() * 0.18
            + (1447.0 * t).sin() * 0.08;
        let flutter = 0.75 + 0.25 * (14.0 * t).sin();
        let pcm = (hum * flutter * 0.7 * 32767.0) as i16;
        data[i * 2..i * 2 + 2].copy_from_slice(&pcm.to_le_bytes());
    }
    let mut stream = AudioStreamWav::new_gd();
    stream.set_format(Format::FORMAT_16_BITS);
    stream.set_mix_rate(rate as i32);
    stream.set_data(&PackedByteArray::from(data));
    stream.set_loop_mode(LoopMode::FORWARD);
    stream.set_loop_end(rate as i32);
    sounds.set("_whine", &stream.to_variant());
    Some(stream.upcast())
}

fn glow(fx: &mut Fx, sphere: &Gd<SphereMesh>, color: Color, soft: bool) -> Gd<MeshInstance3D> {
    if CHARGE.own(fx) & 2 != 0 {
        return fx.call("_glow_mesh", vslice![*sphere, color, soft]).to();
    }
    let mut node = MeshInstance3D::new_alloc();
    node.set_mesh(sphere);
    let mut mat = StandardMaterial3D::new_gd();
    mat.set("shading_mode", &0i64.to_variant());
    mat.set_albedo(color);
    if soft {
        mat.set("transparency", &1i64.to_variant());
        mat.set("blend_mode", &1i64.to_variant());
    }
    node.set_material_override(&mat);
    node.set("cast_shadow", &0i64.to_variant());
    let layer = fx.get("view_layer").to::<i64>();
    if (1..=32).contains(&layer) {
        node.set_layer_mask(1 << (layer - 1));
    }
    fx.add_child(&node);
    node
}

pub(super) fn build(fx: &mut Fx) {
    if !CHARGE.extends(fx) || CHARGE.own(fx) & 1 != 0 {
        fx.call("_build", &[]);
        return;
    }
    build_stock(fx)
}

fn build_stock(fx: &mut Fx) {
    if !fx.get("_ball").is_nil() {
        return;
    }
    let mut voice = AudioStreamPlayer3D::new_alloc();
    voice.set_name("ChargeWhine");
    if let Some(stream) = whine() {
        voice.set_stream(&stream);
    }
    voice.set_bus(if AudioServer::singleton().get_bus_index("SFX") >= 0 {
        "SFX"
    } else {
        "Master"
    });
    voice.set_unit_size(6.0);
    voice.set_max_distance(60.0);
    fx.set("_voice", &voice.to_variant());
    fx.add_child(&voice);
    let mut sphere = SphereMesh::new_gd();
    sphere.set_radius(1.0);
    sphere.set_height(2.0);
    sphere.set_radial_segments(12);
    sphere.set_rings(6);
    let ball = glow(fx, &sphere, Color::from_rgb(0.6, 0.9, 1.0), false);
    fx.set("_ball", &ball.to_variant());
    let halo = glow(fx, &sphere, Color::from_rgba(0.25, 0.65, 1.0, 0.3), true);
    let mut motes = Array::new();
    for _ in 0..6 {
        let mote = glow(fx, &sphere, Color::from_rgb(0.8, 0.95, 1.0), false);
        motes.push(&mote);
    }
    let mut light = OmniLight3D::new_alloc();
    light.set("light_color", &Color::from_rgb(0.45, 0.8, 1.0).to_variant());
    light.set("shadow_enabled", &false.to_variant());
    light.set_visible(fx.get("with_light").booleanize());
    let layer = fx.get("view_layer").to::<i64>();
    if (1..=32).contains(&layer) {
        let mask = 1u32 << (layer - 1);
        light.set("light_cull_mask", &mask.to_variant());
        light.set_layer_mask(mask);
    }
    fx.set("_light", &light.to_variant());
    fx.add_child(&light);
    if let Ok(mut core) = fx.get("_drawn").try_to::<Gd<GSSimChargeFx>>() {
        let row = fx
            .get_script()
            .and_then(|s| s.get_script_constant_map().get("LOOK"))
            .map(|v| {
                v.to::<Array<f64>>()
                    .iter_shared()
                    .collect::<PackedFloat64Array>()
            })
            .unwrap_or_default();
        let mut core = core.bind_mut();
        core.set_look(row);
        core.hold(ball, halo, light, motes, Some(voice));
    }
}

pub(super) fn spare() -> Option<Fx> {
    let mut pool = aw_effects::pool()?;
    let charges = pool.get("_charges");
    while !charges.call("is_empty", &[]).booleanize() {
        let Some(fx) = charges
            .call("pop_back", &[])
            .try_to::<Fx>()
            .ok()
            .filter(Gd::is_instance_valid)
        else {
            continue;
        };
        let mut parked = pool.get("_parked").to::<Gd<Node>>();
        parked.remove_child(&fx);
        let handed = (pool.get("handed").to::<i64>() + 1).to_variant();
        pool.set("handed", &handed);
        return Some(fx);
    }
    let missed = (pool.get("missed").to::<i64>() + 1).to_variant();
    pool.set("missed", &missed);
    None
}

pub(super) fn world(model: &mut Obj, fraction: f64) {
    let mut fx = model.get("_charge_fx").try_to::<Fx>().ok();
    if fx.is_none()
        && fraction > 0.0
        && model.get("effects").booleanize()
        && let Ok(mut node) = model.clone().try_cast::<Node3D>()
        && node.is_inside_tree()
    {
        fx = spare().or_else(|| {
            godot::tools::try_load::<Script>(BALL)
                .ok()?
                .call("new", &[])
                .try_to()
                .ok()
        });
        if let Some(fx) = fx.as_mut() {
            model.set("_charge_fx", &fx.to_variant());
            fx.set_name("ChargeFx");
            fx.set("follow", &node.callable("muzzle_transform").to_variant());
            fx.set("with_light", &false.to_variant());
            node.add_child(&*fx);
        }
    }
    if let Some(fx) = fx {
        aw_view::charge_fx(fx, fraction);
    }
    model.set("_last_charge", &fraction.to_variant());
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn aw_build_charge(mut fx: Fx) {
        build_stock(&mut fx)
    }
    #[func]
    fn aw_world_charge(mut model: Obj, fraction: f64) {
        world(&mut model, fraction)
    }
    #[func]
    fn aw_charge_whine() -> Option<Gd<AudioStream>> {
        whine()
    }
}
