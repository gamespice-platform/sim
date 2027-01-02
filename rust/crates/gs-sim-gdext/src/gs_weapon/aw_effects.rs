//! Shared viewport effects, with a local node when the active pool serves another viewport.
use super::rig_hooks::GSSimRigHooks;
mod assets;
pub(crate) mod confirmed;
pub(crate) mod grenade;
use crate::stock::Stock;
use godot::classes::{Object, Script};
use godot::prelude::*;
type Obj = Gd<Object>;
type Fx = Gd<Node3D>;

const POOL: &str = "res://addons/fc_weapons/view/aw_fx_pool.gd";
const MISSILES: &str = "res://addons/fc_weapons/art/aw_missile_art.gd";
const SMOKE: &str = "res://addons/fc_weapons/view/aw_barrel_smoke.gd";
const CROWD: &str = "res://addons/fc_weapons/view/aw_shot_crowd.gd";
static FX: Stock = Stock::new(
    "aw_shot_fx.gd",
    &["fires_rocket", "_make_shot_crowd", "prewarm_layers"],
);

fn node(path: &str) -> Option<Gd<Node>> {
    godot::tools::try_load::<Script>(path)
        .ok()?
        .call("new", &[])
        .try_to()
        .ok()
}

pub(super) fn pool() -> Option<Gd<Node>> {
    godot::tools::try_load::<Script>(POOL)
        .ok()?
        .get("_current")
        .try_to::<Gd<Node>>()
        .ok()
        .filter(Gd::is_instance_valid)
}

fn shared(fx: &Gd<Node>) -> Option<Gd<Node>> {
    pool().filter(|pool| pool.can_process() && pool.get_viewport() == fx.get_viewport())
}

pub(crate) fn rocket(fx: &Fx, id: &StringName) -> bool {
    if !FX.extends(fx) || FX.own(fx) & 1 != 0 {
        return fx.clone().call("fires_rocket", vslice![*id]).booleanize();
    }
    fires_rocket(id)
}

fn fires_rocket(id: &StringName) -> bool {
    let Ok(script) = godot::tools::try_load::<Script>(MISSILES) else {
        return false;
    };
    let row = script
        .get_script_constant_map()
        .get("ROUNDS")
        .and_then(|t| crate::any_dict::element(&t).get(id))
        .or_else(|| crate::any_dict::element(&script.get("_registered")).get(id));
    row.and_then(|v| v.to::<VarArray>().get(0))
        .is_some_and(|name| {
            let name = name.stringify().to_string();
            name == "rocket" || name.starts_with("res://")
        })
}

pub(crate) fn smoke(fx: &Gd<Node>) -> Option<Gd<Node>> {
    if !godot::classes::ClassDb::singleton().class_exists("GSSimBarrelSmoke") {
        return None;
    }
    let pool = shared(fx);
    let mut host = pool.clone().unwrap_or_else(|| fx.clone());
    let prior = if pool.is_some() {
        host.get("_barrel_smoke").try_to().ok()
    } else {
        host.get_node_or_null("BarrelSmoke")
    };
    if let Some(node) = prior {
        return Some(node);
    }
    let mut node = node(SMOKE)?;
    node.set_name("BarrelSmoke");
    host.add_child(&node);
    if pool.is_some() {
        host.set("_barrel_smoke", &node.to_variant());
    }
    Some(node)
}

pub(crate) fn crowd(fx: &mut Fx) -> Option<Gd<Node>> {
    if let Some(current) = fx
        .get("_shot_crowd")
        .try_to::<Gd<Node>>()
        .ok()
        .filter(Gd::is_instance_valid)
    {
        return Some(current);
    }
    if !FX.extends(fx) || FX.own(fx) & 2 != 0 {
        return fx.call("_make_shot_crowd", &[]).try_to().ok();
    }
    let crowd = make_crowd(fx)?;
    fx.set("_shot_crowd", &crowd.to_variant());
    Some(crowd)
}

fn make_crowd(fx: &Fx) -> Option<Gd<Node>> {
    if !godot::classes::ClassDb::singleton().class_exists("GSSimShotCrowd") {
        return None;
    }
    let pool = if fx.is_inside_tree() {
        shared(&fx.clone().upcast())
    } else {
        None
    };
    let mut host = pool.clone().unwrap_or_else(|| fx.clone().upcast());
    let prior = if pool.is_some() {
        host.get("_shot_crowd").try_to().ok()
    } else {
        host.get_node_or_null("ShotCrowd")
    };
    if let Some(node) = prior {
        return Some(node);
    }
    let mut node = node(CROWD)?;
    node.set_name("ShotCrowd");
    host.add_child(&node);
    let (trim, quads, lights) = pool.as_ref().map_or((30.0, 2, 1), |pool| {
        (
            pool.get("shared_trim_secs").to::<f64>(),
            (pool.get("shared_meshes").to::<i64>() + 7) / 8,
            pool.get("shared_lights").to::<i64>(),
        )
    });
    #[cfg(feature = "present")]
    if HOST.extends(&node) && HOST.own(&node) == 0 {
        dress(&node, fx, trim, quads, lights);
    } else {
        node.call("dress", vslice![*fx, trim, quads, lights]);
    }
    #[cfg(not(feature = "present"))]
    node.call("dress", vslice![fx, trim, quads, lights]);
    if pool.is_some() {
        host.set("_shot_crowd", &node.to_variant());
    }
    Some(node)
}

pub(crate) fn prewarm(fx: &mut Fx) -> bool {
    if !FX.extends(fx) || FX.own(fx) & 4 != 0 {
        return fx.call("prewarm_layers", &[]).booleanize();
    }
    warm(fx)
}

#[cfg(not(feature = "audio"))]
fn warm(fx: &mut Fx) -> bool {
    fx.set("layered_shots", &false.to_variant());
    false
}

#[cfg(feature = "audio")]
fn warm(fx: &mut Fx) -> bool {
    use super::layered;
    if !fx.get("layered_shots").booleanize() || !fx.is_inside_tree() {
        return false;
    }
    if let Some(layers) = fx
        .get("_layers")
        .try_to::<Obj>()
        .ok()
        .filter(Gd::is_instance_valid)
    {
        return layers.get("_ready_ok").booleanize();
    }
    fx.set("_layers", &Variant::nil());
    if !layered::available() {
        fx.set("layered_shots", &false.to_variant());
        return false;
    }
    let bus = fx.get("bus").to::<StringName>();
    let first = fx.get("first_person").booleanize();
    fx.set("_layers_shared", &false.to_variant());
    if !first
        && let Some(pool) = pool().filter(|pool| pool.get_viewport() == fx.get_viewport())
        && let Some(layers) = layered::shared(pool, &bus)
    {
        fx.set("_layers", &layers.to_variant());
        fx.set("_layers_shared", &true.to_variant());
        return true;
    }
    let Some(mut layers) = layered::new() else {
        return false;
    };
    fx.set("_layers", &layers.to_variant());
    fx.add_child(&layers);
    fx.set_process(true);
    let ready = layered::setup(&mut layers, &bus, first);
    if !ready {
        fx.set("layered_shots", &false.to_variant());
    }
    ready
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn aw_rocket(id: StringName) -> bool {
        fires_rocket(&id)
    }
    #[func]
    fn aw_smoke(fx: Gd<Node>) -> Option<Gd<Node>> {
        smoke(&fx)
    }
    #[func]
    fn aw_crowd(fx: Fx) -> Option<Gd<Node>> {
        make_crowd(&fx)
    }
    #[func]
    fn aw_warm(mut fx: Fx) -> bool {
        warm(&mut fx)
    }
}

const FLASH_MATS: &str = "res://addons/fc_weapons/view/aw_shot_fx_materials.gd";
static FLASH: Stock = Stock::new("aw_shot_fx_flash.gd", &["_unfade"]);
fn over(source: Gd<godot::classes::Shader>) -> Option<Gd<godot::classes::Shader>> {
    let script = godot::tools::try_load::<Script>(FLASH_MATS).ok()?;
    let mut cache = script.get("_over_shaders").to::<VarDictionary>();
    if let Some(hit) = cache.get(&source) {
        return hit.try_to().ok();
    }
    let code = source.get_code().to_string();
    let shader = if code.contains("render_mode ") {
        let mut shader = godot::classes::Shader::new_gd();
        let code = code.replace("render_mode ", "render_mode depth_test_disabled, ");
        shader.set_code(code.as_str());
        shader
    } else {
        source.clone()
    };
    cache.set(&source, &shader);
    cache.set(&shader, &shader);
    Some(shader)
}
fn unlit(fx: &Fx, flash: &Gd<Node>) {
    use godot::classes::{GeometryInstance3D, ShaderMaterial};
    let mut cache = fx.get("_unfaded").to::<VarDictionary>();
    for node in flash
        .find_children_ex("*")
        .type_("GeometryInstance3D")
        .owned(false)
        .done()
        .iter_shared()
    {
        let Ok(mut geo) = node.try_cast::<GeometryInstance3D>() else {
            continue;
        };
        let Some(mat) = geo
            .get_material_override()
            .and_then(|m| m.try_cast::<ShaderMaterial>().ok())
        else {
            continue;
        };
        let copy = if let Some(known) = cache.get(&mat) {
            known.to::<Gd<ShaderMaterial>>()
        } else {
            let Some(source) = mat.get_shader() else {
                continue;
            };
            let Some(shader) = over(source.clone()) else {
                continue;
            };
            let Some(mut copy) = mat
                .duplicate_resource_ex()
                .done_or_null()
                .and_then(|m| m.try_cast::<ShaderMaterial>().ok())
            else {
                continue;
            };
            copy.set_shader(&shader);
            for row in source.get_shader_uniform_list().iter_shared() {
                let Some(name) = crate::any_dict::element(&row).get("name") else {
                    continue;
                };
                let name = StringName::from(&name.stringify());
                copy.set_shader_parameter(&name, &mat.get_shader_parameter(&name));
            }
            copy.set_shader_parameter("proximity_fade", &false.to_variant());
            copy.set_render_priority(2);
            cache.set(&mat, &copy);
            cache.set(&copy, &copy);
            copy
        };
        geo.set_material_override(&copy);
    }
}
pub(crate) fn unfade(fx: &mut Fx, flash: &Fx) {
    if !FLASH.extends(fx) || FLASH.own(fx) != 0 {
        fx.call("_unfade", vslice![*flash]);
    } else {
        unlit(fx, &flash.clone().upcast());
    }
}
#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn aw_unfade(fx: Fx, flash: Gd<Node>) {
        unlit(&fx, &flash)
    }
    #[func]
    fn aw_over_shader(
        shader: Option<Gd<godot::classes::Shader>>,
    ) -> Option<Gd<godot::classes::Shader>> {
        over(shader?)
    }
}

static HOST: Stock = Stock::new("aw_shot_crowd.gd", &["dress"]);
#[cfg(feature = "present")]
fn dress(node: &Gd<Node>, fx: &Fx, trim: f64, quads: i64, lights: i64) {
    use crate::shot_crowd::GSSimShotCrowd;
    let Ok(mut crowd) = node.get("_crowd").try_to::<Gd<GSSimShotCrowd>>() else {
        return;
    };
    let (Ok(quad), Ok(streak)) = (
        assets::get("_quad").try_to(),
        assets::get("_streak").try_to(),
    ) else {
        return;
    };
    let Some(budget) =
        godot::tools::try_load::<Script>("res://addons/gs_fx/runtime/gs_fx_light_budget.gd").ok()
    else {
        return;
    };
    let light = budget.callable("try_take").bind(vslice![0.06f64]);
    let mut crowd = crowd.bind_mut();
    crowd.set_looks(node.clone(), quad, streak, assets::looks(), light, trim);
    crowd.warm(quads, lights);
    let Ok(rules) = fx.get("rules").try_to::<Obj>() else {
        return;
    };
    let pcm = godot::tools::try_load::<Script>("res://addons/gs_audio/sink/gs_audio_pcm.gd").ok();
    let slow = pcm.is_none() || !crate::shot_play::threaded();
    crowd.set_limits(
        rules,
        PackedFloat64Array::from(&[48., 32., 6., if slow { 1. } else { 0. }][..]),
    );
    #[cfg(feature = "audio")]
    if let Some(host) = node.get_script()
        && let Some(audio) = fx.get_script()
    {
        let lookup =
            godot::tools::try_load::<Script>("res://addons/gs_audio/core/gs_audio_stock.gd")
                .map_or_else(
                    |_| Callable::invalid(),
                    |script| script.callable("surface_of"),
                );
        let head = pcm.map_or(0., |s| {
            s.get_script_constant_map()
                .get("HEADROOM_DB")
                .map_or(0., |v| v.to())
        });
        crowd.set_impacts(
            host.callable("_load_impact_takes"),
            lookup,
            audio.callable("_pcm_of"),
            head,
        );
    }
}
#[cfg(feature = "present")]
#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn aw_dress_crowd(node: Gd<Node>, fx: Fx, trim: f64, quads: i64, lights: i64) {
        dress(&node, &fx, trim, quads, lights)
    }
}
