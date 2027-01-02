//! Zombie Zone's drawn map. The four sets of daylight values are captured by the
//! map builder, then applied without parsing property names on each frame.
use super::{
    lamp_budget::GSSimZzLampBudget, object, sky_flight::GSSimZzSkyFlight, worn::GSSimZzWorn,
};
use crate::stock::Stock;
use godot::classes::{INode, Node, Node3D};
use godot::prelude::*;

type Obj = Gd<Object>;
static MAP: Stock = Stock::new(
    "zz_map.gd",
    &["daylight", "set_daylight", "set_underwater", "_process"],
);
static SKY: Stock = Stock::new("zz_sky_view.gd", &["_process"]);
static HAZARD: Stock = Stock::new("zz_hazard_view.gd", &["_process"]);
static BUDGET: Stock = Stock::new("zz_lamp_budget.gd", &["update"]);

fn field(owner: &Obj, name: &str) -> Option<Obj> {
    object(owner.get(name))
}
fn environment(map: &Obj) -> Option<Obj> {
    field(&field(map, "_environment")?, "environment")
}

const SUN: &[(&str, &str)] = &[
    ("sun:light_energy", "light_energy"),
    ("sun:light_color", "light_color"),
    ("sun:rotation_degrees", "rotation_degrees"),
];
const WORLD: &[(&str, &str)] = &[
    ("env:ambient_light_color", "ambient_light_color"),
    ("env:ambient_light_energy", "ambient_light_energy"),
    ("env:fog_light_color", "fog_light_color"),
    ("env:fog_depth_begin", "fog_depth_begin"),
    ("env:fog_depth_end", "fog_depth_end"),
    ("env:fog_density", "fog_density"),
];
const SKY_LIGHT: &[(&str, &str)] = &[
    ("sky:sky_top_color", "sky_top_color"),
    ("sky:sky_horizon_color", "sky_horizon_color"),
    ("sky:ground_horizon_color", "ground_horizon_color"),
    ("sky:ground_bottom_color", "ground_bottom_color"),
    ("sky:sky_cover_modulate", "sky_cover_modulate"),
    ("sky:sun_angle_max", "sun_angle_max"),
];
const FILL: &[(&str, &str)] = &[
    ("fill:light_energy", "light_energy"),
    ("fill:light_color", "light_color"),
    ("fill:rotation", "rotation"),
];
const FOG: &[&str] = &[
    "fog_enabled",
    "fog_mode",
    "fog_density",
    "fog_light_color",
    "fog_sky_affect",
    "fog_light_energy",
];

fn blend(
    mut target: Obj,
    keys: &[(&str, &str)],
    day: &VarDictionary,
    night: &VarDictionary,
    amount: f64,
) {
    for &(key, property) in keys {
        let (Some(a), Some(b)) = (night.get(key), day.get(key)) else {
            continue;
        };
        let value = if let (Ok(a), Ok(b)) = (a.try_to::<Color>(), b.try_to::<Color>()) {
            a.lerp(b, amount).to_variant()
        } else if let (Ok(a), Ok(b)) = (a.try_to::<Vector3>(), b.try_to::<Vector3>()) {
            a.lerp(b, amount as f32).to_variant()
        } else {
            let a = a.try_to_relaxed::<f64>().unwrap_or_default();
            let b = b.try_to_relaxed::<f64>().unwrap_or_default();
            (a + (b - a) * amount).to_variant()
        };
        target.set(property, &value);
    }
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimZzMapLook {}

#[godot_api]
impl GSSimZzMapLook {
    #[func]
    pub(crate) fn set_daylight(mut map: Obj, amount: f64) {
        let day = map.get("_day_light").to::<VarDictionary>();
        if day.is_empty() {
            return;
        }
        let (Some(sun), Some(mut env)) = (field(&map, "_sun"), environment(&map)) else {
            return;
        };
        let amount = amount.clamp(0., 1.);
        let previous = map.get("_daylight").to::<f64>();
        if (previous - amount).abs() < 1e-5 * previous.abs().max(1.) {
            return;
        }
        let night = map.get("_night_light").to::<VarDictionary>();
        map.set("_daylight", &amount.to_variant());
        blend(sun, SUN, &day, &night, amount);
        blend(env.clone(), WORLD, &day, &night, amount);
        if let Some(sky) = field(&env, "sky").and_then(|sky| field(&sky, "sky_material")) {
            blend(sky, SKY_LIGHT, &day, &night, amount);
        }
        if let Some(fill) = field(&map, "_fill") {
            blend(fill, FILL, &day, &night, amount);
        }
        if field(&map, "baked").is_some() {
            let exposure = map.get("_baked_exposure").to::<f64>() * (1. + 0.5 * amount);
            env.set("tonemap_exposure", &exposure.to_variant());
        }
    }

    #[func]
    pub(crate) fn set_underwater(mut map: Obj, under: bool, tint: Color) {
        if map.get("_wet").booleanize() == under {
            return;
        }
        let Some(mut env) = environment(&map) else {
            return;
        };
        map.set("_wet", &under.to_variant());
        if under {
            let mut dry = VarDictionary::new();
            for key in FOG {
                dry.set(*key, &env.get(*key));
            }
            map.set("_dry_fog", &dry.to_variant());
            env.set("fog_enabled", &true.to_variant());
            env.set("fog_mode", &0i64.to_variant());
            env.set("fog_density", &0.09f64.to_variant());
            env.set("fog_light_color", &tint.to_variant());
            env.set("fog_sky_affect", &1f64.to_variant());
            env.set("fog_light_energy", &1f64.to_variant());
        } else {
            let dry = map.get("_dry_fog").to::<VarDictionary>();
            for key in FOG {
                if let Some(value) = dry.get(*key) {
                    env.set(*key, &value);
                }
            }
            map.set("_dry_fog", &VarDictionary::new().to_variant());
        }
    }

    #[func]
    fn attach_lamps(map: Gd<Node3D>) -> Gd<Node> {
        attach(map, Work::Lamps, &MAP)
    }
    #[func]
    fn attach_sky(view: Gd<Node3D>) {
        attach(view, Work::Flight, &SKY);
    }
    #[func]
    fn attach_hazards(view: Gd<Node3D>, survivors: i64) {
        attach(view, Work::Worn(survivors), &HAZARD);
    }
}

pub(crate) fn daylight(map: &mut Obj) -> f64 {
    let now = if MAP.extends(map) && MAP.own(map) & 1 == 0 {
        map.get("_daylight")
    } else {
        map.call("daylight", &[])
    };
    now.try_to().unwrap_or_default()
}
pub(crate) fn set_daylight(map: &mut Obj, amount: f64) {
    if MAP.extends(map) && MAP.own(map) & 2 == 0 {
        GSSimZzMapLook::set_daylight(map.clone(), amount);
    } else {
        map.call("set_daylight", vslice![amount]);
    }
}
pub(crate) fn underwater(map: &mut Obj, under: bool) {
    if MAP.extends(map) && MAP.own(map) & 4 == 0 {
        GSSimZzMapLook::set_underwater(map.clone(), under, Color::from_rgb(0.05, 0.28, 0.36));
    } else {
        map.call("set_underwater", vslice![under]);
    }
}

#[derive(Clone, Copy)]
enum Work {
    Lamps,
    Flight,
    Worn(i64),
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimZzMapTicker {
    work: Option<(Gd<Node3D>, Work)>,
}

fn attach(mut owner: Gd<Node3D>, work: Work, stock: &Stock) -> Gd<Node> {
    let enabled = stock.own(&owner) & if matches!(work, Work::Lamps) { 8 } else { 1 } == 0;
    let mut ticker = GSSimZzMapTicker::new_alloc();
    ticker.bind_mut().work = Some((owner.clone(), work));
    owner.add_child(&ticker);
    ticker.set_process(enabled);
    ticker.upcast()
}

#[godot_api]
impl INode for GSSimZzMapTicker {
    fn process(&mut self, delta: f64) {
        let Some((owner, work)) = self
            .work
            .as_ref()
            .filter(|(node, _)| node.is_instance_valid())
        else {
            return;
        };
        match work {
            Work::Lamps => {
                let Some(camera) = owner
                    .get_viewport()
                    .and_then(|viewport| viewport.get_camera_3d())
                else {
                    return;
                };
                let Ok(drawn) = owner.get("_drawn").try_to::<Gd<Node3D>>() else {
                    return;
                };
                let Ok(mut budget) = owner.get("_lamp_budget").try_to::<Obj>() else {
                    return;
                };
                let at = drawn.to_local(camera.get_global_position());
                if BUDGET.own(&budget) != 0 {
                    budget.call("update", vslice![at, delta]);
                } else if let Ok(mut native) =
                    budget.get("_native").try_to::<Gd<GSSimZzLampBudget>>()
                {
                    native.bind_mut().update(at, delta);
                }
            }
            Work::Flight => {
                if let Ok(native) = owner.get("_flight").try_to::<Gd<GSSimZzSkyFlight>>() {
                    GSSimZzSkyFlight::advance(native, owner.clone(), delta);
                }
            }
            Work::Worn(side) => {
                if let Ok(mut native) = owner.get("_worn").try_to::<Gd<GSSimZzWorn>>()
                    && let Ok(game) = owner.get("_game").try_to::<Obj>()
                {
                    native.bind_mut().frame(owner.clone(), game, *side);
                }
            }
        }
    }
}
