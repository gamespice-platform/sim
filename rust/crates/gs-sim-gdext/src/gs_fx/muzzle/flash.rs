//! The flash node's incremental pool and the stock animation restart.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{GSSimFxLightBudget, GSSimFxMuzzle};
use crate::stock::Stock;
use godot::classes::{
    AnimationPlayer, DisplayServer, GeometryInstance3D, GpuParticles3D, OmniLight3D, PackedScene,
    Script, ShaderMaterial,
};
use godot::prelude::*;
use godot::tools::try_load;
type Flash = Gd<Node3D>;
type Obj = Gd<Object>;
const CONFIG: &str = "res://addons/gs_fx/core/gs_muzzle_flash_config.gd";
const LIGHTS: &str = "res://addons/gs_fx/runtime/gs_fx_light_budget.gd";
pub(crate) const SCRIPT: &str = "res://addons/gs_fx/runtime/gs_muzzle_flash.gd";
static FLASH: Stock = Stock::new(
    "gs_muzzle_flash.gd",
    &[
        "fire",
        "stop",
        "set_aimed",
        "_prepare",
        "_add_one",
        "_ensure_built",
        "pool_target",
        "is_ready",
    ],
);
static ART: Stock = Stock::new(
    "vfx_controller.gd",
    &["play", "_reset_particles", "_get_anim"],
);
pub(crate) fn available(script: &Gd<Script>) -> bool {
    script.get("force_available").booleanize()
        || DisplayServer::singleton().get_name() != "headless"
}

pub(crate) fn size(category: &str, name: &str, suppressed: bool) -> i64 {
    if suppressed {
        return 0;
    }
    match name.to_lowercase().as_str() {
        "none" => 0,
        "very_small" => 1,
        "small" => 2,
        "medium" => 3,
        "big" => 4,
        _ => match category.to_lowercase().as_str() {
            "pistol" => 1,
            "rifle" | "ar" | "lmg" | "dmr" | "magnum" => 3,
            "shotgun" | "sniper" => 4,
            _ => 2,
        },
    }
}

fn target(flash: &mut Flash) -> i64 {
    if FLASH.own(flash) & 64 != 0 {
        return flash.call("pool_target", &[]).to();
    }
    if flash.get("first_person").booleanize() {
        return 3;
    }
    flash
        .get("config")
        .try_to::<Obj>()
        .map_or(1, |cfg| cfg.get("world_pool").to::<i64>().clamp(1, 3))
}

fn prepare(flash: &mut Flash) -> bool {
    if FLASH.own(flash) & 8 != 0 {
        return flash.call("_prepare", &[]).booleanize();
    }
    if flash.get("_scene_ready").booleanize() {
        return !flash.get("_chosen").is_nil();
    }
    flash.set("_scene_ready", &true.to_variant());
    let Some(script) = flash.get_script() else {
        return false;
    };
    let Some(cfg) = flash.get("config").try_to::<Obj>().ok().or_else(|| {
        try_load::<Script>(CONFIG)
            .ok()?
            .call("new", &[])
            .try_to()
            .ok()
    }) else {
        return false;
    };
    flash.set("config", &cfg.to_variant());
    let size = flash.get("size").to::<i64>();
    if !available(&script) || cfg.get("quality").to::<i64>() <= 0 || size == 0 {
        return false;
    }
    let folder = match size.min(cfg.get("max_size").to::<i64>()) {
        1 => "wide_flash/wide_flash_",
        2 => "short_flash/short_flash_",
        3 => "muzzle_flash/muzzle_flash_",
        4 => "big_flash/big_flash_",
        _ => return false,
    };
    let variant = flash.get("variant").to::<i64>();
    let pick = if variant > 0 {
        variant
    } else {
        (flash.get_path().to_variant().hash_u32() as i64).rem_euclid(6) + 1
    };
    let path = format!(
        "res://addons/gs_fx/art/binbun_muzzle/BinbunVFX/muzzle_flash/effects/{folder}{pick:02}.tscn"
    );
    let mut scenes = script.get("_scenes").to::<VarDictionary>();
    let scene = scenes.get(path.as_str()).unwrap_or_else(|| {
        let scene = try_load::<PackedScene>(&path).ok().to_variant();
        scenes.set(path.as_str(), &scene);
        scene
    });
    flash.set("_chosen", &scene);
    !scene.is_nil()
}

fn tint(node: &mut Flash, cfg: &Obj) {
    for (field, key) in [
        ("flash_color", "primary_color"),
        ("flash_edge_color", "secondary_color"),
    ] {
        let color = cfg.get(field).to::<Color>();
        let paint = if color.a > 0.0 {
            color.to_variant()
        } else {
            node.get(key)
        };
        node.set(key, &paint);
    }
    let scale = cfg.get("emission_scale").to::<f64>();
    if scale == 1.0 {
        return;
    }
    for child in node.get_children().iter_shared() {
        let Ok(geo) = child.try_cast::<GeometryInstance3D>() else {
            continue;
        };
        let Some(mut mat) = geo
            .get_material_override()
            .and_then(|m| m.try_cast::<ShaderMaterial>().ok())
        else {
            continue;
        };
        for key in ["emission_strength", "emission_amount"] {
            let old = mat.get_shader_parameter(key);
            if !old.is_nil() {
                mat.set_shader_parameter(key, &(old.to::<f64>() * scale).to_variant());
            }
        }
    }
}

fn add(flash: &mut Flash, pool: &mut Gd<GSSimFxMuzzle>) {
    if FLASH.own(flash) & 16 != 0 {
        flash.call("_add_one", &[]);
        return;
    }
    let Ok(scene) = flash.get("_chosen").try_to::<Gd<PackedScene>>() else {
        return;
    };
    let Some(mut node) = scene
        .instantiate()
        .and_then(|node| node.try_cast::<Node3D>().ok())
    else {
        return;
    };
    let cfg = flash.get("config").to::<Obj>();
    let quality = cfg.get("quality").to::<i64>();
    let first = flash.get("first_person").booleanize();
    let mode = match quality {
        1 => 2i64,
        2 => 1,
        _ => 0,
    };
    node.set_rotation(Vector3::new(0., std::f32::consts::FRAC_PI_2, 0.));
    node.set("autoplay", &false.to_variant());
    node.set("one_shot", &true.to_variant());
    node.set("alpha_mode", &mode.to_variant());
    let fade = first && cfg.get("first_person_fade").to::<f64>() > 0.0;
    node.set("proximity_fade", &fade.to_variant());
    if fade {
        node.set("proximity_fade_distance", &cfg.get("first_person_fade"));
        node.set("camera_fade_near", &cfg.get("first_person_fade_near"));
        node.set("camera_fade_distance", &cfg.get("first_person_fade"));
    }
    if flash.get("_aimed").booleanize() {
        node.set("opacity", &cfg.get("aimed_opacity"));
    }
    let light = cfg.get("light_scale").to::<f64>();
    node.set(
        "light_enable",
        &(flash.get("light").booleanize() && quality >= 2 && light > 0.0).to_variant(),
    );
    let energy = node.get("light_energy").to::<f64>();
    node.set("light_energy", &(energy * light).to_variant());
    let color = cfg.get("light_color").to::<Color>();
    if color.a > 0.0 {
        node.set("light_color", &color.to_variant());
    }
    let reach = cfg.get("light_range").to::<f64>();
    if reach > 0.0
        && let Some(mut lamp) = node
            .get_node_or_null("Light")
            .and_then(|n| n.try_cast::<OmniLight3D>().ok())
    {
        lamp.set("omni_range", &reach.to_variant());
    }
    tint(&mut node, &cfg);
    let grow = cfg
        .get(if first {
            "first_person_scale"
        } else {
            "world_scale"
        })
        .to::<f64>();
    if grow != 1.0 {
        node.set_scale(Vector3::ONE * grow as f32);
    }
    node.set_visible(false);
    flash.add_child(&node);
    node.set(
        "speed_scale",
        &(0.2 / cfg.get("lifetime").to::<f64>().max(0.01)).to_variant(),
    );
    pool.bind_mut().add(node);
}

fn pool(flash: &Flash) -> Option<Gd<GSSimFxMuzzle>> {
    flash.get("_pool").try_to().ok()
}
fn ready(flash: &mut Flash) -> bool {
    if FLASH.own(flash) & 128 != 0 {
        return flash.call("is_ready", &[]).booleanize();
    }
    let Some(pool) = pool(flash) else { return true };
    let count = pool.bind().size();
    count >= target(flash)
        || flash.get("_scene_ready").booleanize() && flash.get("_chosen").is_nil()
        || !flash.get_script().is_some_and(|s| available(&s))
        || flash.get("size").to::<i64>() == 0
}

fn fire_stock(flash: &mut Flash) -> bool {
    let Some(mut pool) = pool(flash) else {
        return false;
    };
    if FLASH.own(flash) & 32 != 0 {
        if !flash.call("_ensure_built", &[]).booleanize() {
            return false;
        }
    } else {
        if !prepare(flash) {
            return false;
        }
        let count = pool.bind().size();
        for _ in count..target(flash) {
            add(flash, &mut pool);
        }
    }
    let Some(lights) = try_load::<Script>(LIGHTS).ok() else {
        return false;
    };
    let config = lights.get("config").to::<Obj>();
    let cap = crate::gs_fx::lights::cap(&config);
    let budget = lights.get("native").try_to::<Gd<GSSimFxLightBudget>>().ok();

    pool.bind_mut().fire(
        flash.clone(),
        flash.get("config").to(),
        flash.get("first_person").booleanize(),
        flash.get("light").booleanize(),
        budget,
        cap,
    )
}

pub(crate) fn fire(flash: &mut Flash) -> bool {
    if !FLASH.extends(flash) || FLASH.own(flash) & 1 != 0 {
        return flash.call("fire", &[]).booleanize();
    }
    fire_stock(flash)
}

pub(crate) fn stop(flash: &mut Obj) {
    if !FLASH.extends(flash) || FLASH.own(flash) & 2 != 0 {
        flash.call("stop", &[]);
        return;
    }
    if let Ok(mut pool) = flash.get("_pool").try_to::<Gd<GSSimFxMuzzle>>() {
        pool.bind_mut().stop();
    }
}

pub(crate) fn aim(flash: &mut Flash, on: bool) {
    if !FLASH.extends(flash) || FLASH.own(flash) & 4 != 0 {
        // A plain node (no GameSpice FX) has no dimming to do.
        if flash.has_method("set_aimed") {
            flash.call("set_aimed", vslice![on]);
        }
        return;
    }
    if flash.get("_aimed").booleanize() == on {
        return;
    }
    flash.set("_aimed", &on.to_variant());
    if let Some(mut pool) = pool(flash) {
        let alpha = if on {
            flash
                .get("config")
                .try_to::<Obj>()
                .map_or(1.0, |cfg| cfg.get("aimed_opacity").to())
        } else {
            1.0
        };
        pool.bind_mut().set_opacity(alpha);
    }
}

pub(super) fn play(node: &mut Flash, lit: bool) {
    if !ART.extends(node) || ART.own(node) != 0 {
        node.set("light_enable", &lit.to_variant());
        node.set_visible(true);
        node.call("play", &[]);
        return;
    }
    // The art's own switch, which its lamp follows; written only when a shot changes it.
    if node.get("light_enable").booleanize() != lit {
        node.set("light_enable", &lit.to_variant());
    }
    if let Some(mut lamp) = node
        .get_node_or_null("Light")
        .and_then(|n| n.try_cast::<Node3D>().ok())
    {
        lamp.set_visible(lit);
    }
    node.set_visible(true);
    for child in node.get_children().iter_shared() {
        if let Ok(mut particle) = child.try_cast::<GpuParticles3D>() {
            particle.restart();
        }
    }
    if let Some(mut anim) = node
        .get_node_or_null("AnimationPlayer")
        .and_then(|n| n.try_cast::<AnimationPlayer>().ok())
    {
        if anim.has_animation("oneshot") {
            anim.play_ex().name("oneshot").done();
            anim.seek(0.0);
        } else {
            anim.play_ex().name("main").done();
        }
    }
}

#[derive(GodotClass)]
#[class(base=Node3D,init)]
pub struct GSSimMuzzleFlashNode {
    base: Base<Node3D>,
}

#[godot_api]
impl INode3D for GSSimMuzzleFlashNode {
    fn process(&mut self, _delta: f64) {
        let mut flash = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        if !flash.get("_scene_ready").booleanize() {
            return;
        }
        if ready(&mut flash) {
            flash.set_process(false);
        } else if GSSimFxMuzzle::may_build()
            && let Some(mut pool) = pool(&flash)
        {
            add(&mut flash, &mut pool);
        }
    }
}

#[godot_api]
impl GSSimMuzzleFlashNode {
    #[func(gd_self)]
    fn fire(this: Gd<Self>) -> bool {
        fire_stock(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _prepare(this: Gd<Self>) -> bool {
        let _entered = crate::stock::entered(&this, "_prepare");
        prepare(&mut this.upcast())
    }
    #[func(gd_self)]
    fn is_ready(this: Gd<Self>) -> bool {
        let _entered = crate::stock::entered(&this, "is_ready");
        ready(&mut this.upcast())
    }
}
