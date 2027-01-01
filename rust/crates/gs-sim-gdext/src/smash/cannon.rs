//! The cannon owns the budget and age of thrown and dropped props. Draws
//! remain in wire order so a replay sees the same tier, arc and tumble.
use super::game::{Obj, flag, int};
use super::specials::{index, range, weighted};
use crate::copter::GSSimCopter;
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary, EulerOrder};
use godot::classes::{Node3D, RigidBody3D};
use godot::prelude::*;

static CANNON: Stock = Stock::new(
    "sc_cannon.gd",
    &[
        "advance",
        "_age_props",
        "interval_at",
        "fire",
        "volley_at",
        "_launch_one",
        "_pick_tier",
        "_pick_prop",
        "_pick_target",
        "_put_up",
        "_gravity",
        "drop",
        "_expire",
    ],
);

fn age(cannon: &mut Obj, delta: f64) {
    let (Some(props), Some(config), Some(native)) = (
        obj(cannon, "props"),
        obj(cannon, "config"),
        obj(cannon, "_native"),
    ) else {
        return;
    };
    let Ok(sim) = native.get("sim").try_to::<Gd<GSSimCopter>>() else {
        return;
    };
    let mut ages = cannon.get("_ages").to::<VarDictionary>();
    let expired = sim
        .bind()
        .age(ages.clone(), delta, num(&config, "prop_life_seconds"));
    for &id in expired.as_slice() {
        if CANNON.own(cannon) & 4096 != 0 {
            cannon.call("_expire", vslice![id]);
        } else {
            ages.remove(id);
            props
                .clone()
                .call("remove", vslice![id, StringName::from("cleanup")]);
        }
    }
}

fn ramp(config: &Obj, elapsed: f64, key: &str) -> f64 {
    let progress = (elapsed / num(config, "survival_seconds").max(0.001)).clamp(0., 1.);
    1.0 + (num(config, key) - 1.0) * progress
}

pub(super) fn advance(cannon: &mut Obj, delta: f64, elapsed: f64, active: Obj) {
    let own = CANNON.own(cannon);
    if own & 1 != 0 || !CANNON.extends(cannon) {
        cannon.call("advance", vslice![delta, elapsed, active]);
        return;
    }
    if own & 2 != 0 {
        cannon.call("_age_props", vslice![delta]);
    } else {
        age(cannon, delta)
    }
    let Some(config) = obj(cannon, "config") else {
        return;
    };
    if !flag(&config, "cannon_enabled")
        || cannon.get("props").is_nil()
        || cannon.get("stream").is_nil()
    {
        return;
    }
    let mut time = num(cannon, "_cooldown") - delta;
    if time <= 0.0 {
        let interval = if own & 4 != 0 {
            cannon
                .call("interval_at", vslice![elapsed, active])
                .to::<f64>()
        } else {
            num(&config, "cannon_interval")
                * ramp(&config, elapsed, "cannon_interval_ramp")
                * num(&active, "cannon_interval_scale").max(0.01)
        };
        time += interval.max(0.05);
        cannon.set("_cooldown", &time.to_variant());
        if own & 8 != 0 {
            cannon.call("fire", vslice![elapsed, active]);
        } else {
            fire(cannon, elapsed, &active);
        }
    } else {
        cannon.set("_cooldown", &time.to_variant());
    }
}

fn fire(cannon: &mut Obj, elapsed: f64, active: &Obj) -> i64 {
    let Some(config) = obj(cannon, "config") else {
        return 0;
    };
    let own = CANNON.own(cannon);
    let count = if own & 16 != 0 {
        cannon
            .call("volley_at", vslice![elapsed, *active])
            .to::<i64>()
    } else {
        (num(&config, "cannon_volley")
            * ramp(&config, elapsed, "cannon_volley_ramp")
            * num(active, "cannon_volley_scale").max(0.))
        .round()
        .max(1.) as i64
    };
    let mut sent = 0i64;
    for _ in 0..count {
        let launched = if own & 32 != 0 {
            !cannon
                .call("_launch_one", vslice![elapsed, *active])
                .is_nil()
        } else {
            launch(cannon, elapsed, active).is_some()
        };
        if launched {
            sent += 1;
        }
    }
    if sent > 0 {
        let shots_fired = (int(cannon, "shots_fired") + 1).to_variant();
        cannon.set(
            "shots_fired",
            &shots_fired,
        );
    }
    sent
}

fn tier(cannon: &Obj, elapsed: f64, active: &Obj) -> i64 {
    let (Some(config), Some(mut rng)) = (obj(cannon, "config"), obj(cannon, "stream")) else {
        return 1;
    };
    let ceiling = (int(&config, "cannon_max_tier") + int(active, "cannon_tier_bonus")).clamp(1, 4);
    let unlock = config.get("cannon_tier_unlock").to::<PackedFloat32Array>();
    let weights = config.get("cannon_tier_weights").to::<PackedFloat32Array>();
    let mut tiers = Vec::new();
    let mut chances = Vec::new();
    for i in 0..ceiling as usize {
        if unlock
            .get(i)
            .is_none_or(|seconds| f64::from(seconds) > elapsed)
        {
            continue;
        }
        tiers.push(i as i64 + 1);
        chances.push(weights.get(i).unwrap_or_default().max(0.));
    }
    tiers
        .get(weighted(&mut rng, &chances))
        .copied()
        .unwrap_or(1)
}

fn choose(cannon: &Obj, tier: i64) -> Option<StringName> {
    let catalog = obj(&obj(cannon, "props")?, "catalogue")?;
    let mut rng = obj(cannon, "stream")?;
    let mut ids = Vec::new();
    let mut best = 0;
    for value in catalog.get("props").to::<AnyArray>().iter_shared() {
        let Ok(def) = value.try_to::<Obj>() else {
            continue;
        };
        let data = def.get("meta").to::<VarDictionary>();
        let kind = data
            .get(&StringName::from("tier"))
            .and_then(|t| t.try_to_relaxed::<i64>().ok())
            .unwrap_or_default();
        if kind <= 0 || kind > tier || kind < best {
            continue;
        }
        if kind > best {
            ids.clear();
            best = kind;
        }
        ids.push(def.get("id").to::<StringName>());
    }
    if ids.is_empty() {
        return None;
    }
    Some(ids[index(&mut rng, ids.len())].clone())
}

fn prop(cannon: &mut Obj, tier: i64) -> Option<StringName> {
    let id = if CANNON.own(cannon) & 128 != 0 {
        cannon.call("_pick_prop", vslice![tier]).to()
    } else {
        choose(cannon, tier).unwrap_or_default()
    };
    if id.is_empty() {
        cannon.call("_say_nothing_to_fire", vslice![tier]);
        return None;
    }
    Some(id)
}

fn target(cannon: &Obj) -> Vector3 {
    let (Some(config), Some(mut rng)) = (obj(cannon, "config"), obj(cannon, "stream")) else {
        return Vector3::ZERO;
    };
    let mut points = Vec::new();
    if let Some(platforms) = obj(cannon, "platforms") {
        for d in platforms.get("decks").to::<AnyArray>().iter_shared() {
            if let Ok(deck) = d.try_to::<Obj>()
                && int(&deck, "state") == 0
            {
                points.push(deck.get("centre").to::<Vector3>());
            }
        }
    }
    let mut at = if points.is_empty() {
        Vector3::ZERO
    } else {
        points[index(&mut rng, points.len())]
    };
    let spread = num(&config, "cannon_spread").max(0.);
    at.x = (f64::from(at.x) + range(&mut rng, -spread, spread)) as f32;
    at.z = (f64::from(at.z) + range(&mut rng, -spread, spread)) as f32;
    at
}

fn budget(cannon: &Obj) -> bool {
    let (Some(props), Some(cfg)) = (obj(cannon, "props"), obj(cannon, "config")) else {
        return false;
    };
    (props.get("_props").to::<AnyDictionary>().len() as i64) < int(&cfg, "prop_budget")
}

fn launch(cannon: &mut Obj, elapsed: f64, active: &Obj) -> Option<Obj> {
    if !budget(cannon) {
        cannon.set("_held_for_budget", &true.to_variant());
        return None;
    }
    if flag(cannon, "_held_for_budget") {
        cannon.set("_held_for_budget", &false.to_variant());
    }
    let own = CANNON.own(cannon);
    let config = obj(cannon, "config")?;
    let mut rng = obj(cannon, "stream")?;
    let mut arena = obj(cannon, "arena")?;
    let tier = if own & 64 != 0 {
        cannon.call("_pick_tier", vslice![elapsed, *active]).to()
    } else {
        tier(cannon, elapsed, active)
    };
    let id = prop(cannon, tier)?;
    static ARENA: Stock = Stock::new("sc_arena.gd", &["muzzle"]);
    let from = if ARENA.own(&arena) != 0 || !ARENA.extends(&arena) {
        arena.call("muzzle", &[]).to()
    } else {
        Vector3::UP * (num(&obj(&arena, "config")?, "deck_height") * 0.86 + 2.6) as f32
    };
    let to = if own & 256 != 0 {
        cannon.call("_pick_target", &[]).to()
    } else {
        target(cannon)
    };
    let gravity = if own & 1024 != 0 {
        cannon.call("_gravity", vslice![*active]).to::<f64>()
    } else {
        num(&config, "gravity") * num(active, "gravity_scale").max(0.05)
    };
    let g = gravity.max(0.01);
    let rise = num(&config, "cannon_apex").max(0.5);
    let up = (2.0 * g * rise).sqrt();
    let drop = (f64::from(from.y) + rise - f64::from(to.y)).max(0.);
    let time = (up / g + (2.0 * drop / g).sqrt()).max(0.05);
    let mut velocity = Vector3::new(
        (f64::from(to.x - from.x) / time) as f32,
        up as f32,
        (f64::from(to.z - from.z) / time) as f32,
    );
    velocity.x = (f64::from(velocity.x) + range(&mut rng, -1.1, 1.1)) as f32;
    velocity.z = (f64::from(velocity.z) + range(&mut rng, -1.1, 1.1)) as f32;
    put(cannon, id, from, velocity, tier)
}

fn spin(rng: &mut Obj, max: f64) -> Vector3 {
    let mut draw = || range(rng, -max, max) as f32;
    Vector3::new(draw(), draw(), draw())
}

fn put(
    cannon: &mut Obj,
    id: StringName,
    from: Vector3,
    velocity: Vector3,
    tier: i64,
) -> Option<Obj> {
    if CANNON.own(cannon) & 512 != 0 {
        return cannon
            .call("_put_up", vslice![id, from, velocity, tier])
            .try_to()
            .ok();
    }
    let mut rng = obj(cannon, "stream")?;
    let mut props = obj(cannon, "props")?;
    let basis = Basis::from_euler(EulerOrder::YXZ, spin(&mut rng, std::f64::consts::PI));
    let spawned = props.call("spawn", vslice![id, StringName::from("world"), from, basis]);
    let Ok(prop) = spawned.try_to::<Obj>() else {
        cannon.set("_said_refused", &true.to_variant());
        return None;
    };
    if let Ok(mut body) = prop.get("node").try_to::<Gd<RigidBody3D>>() {
        body.set_linear_velocity(velocity);
        body.set_angular_velocity(spin(&mut rng, 3.4));
    }
    cannon
        .get("_ages")
        .to::<VarDictionary>()
        .set(&prop.get("instance_id"), 0.0);
    let props_launched = (int(cannon, "props_launched") + 1).to_variant();
    cannon.set(
        "props_launched",
        &props_launched,
    );
    cannon.emit_signal("launched", vslice![id, from, velocity, tier]);
    Some(prop)
}

fn drop_prop(cannon: &mut Obj, from: Vector3, inherited: Vector3, tier: i64) -> Option<Obj> {
    if !budget(cannon) || cannon.get("stream").is_nil() {
        return None;
    }
    let id = prop(cannon, tier.clamp(1, 4))?;
    put(cannon, id, from, inherited, tier)
}

pub(super) fn drop(game: &Obj, copter: &Obj) {
    let (Some(mut cannon), Some(config), Ok(mut body)) = (
        obj(game, "cannon"),
        obj(game, "config"),
        copter.get("node").try_to::<Gd<RigidBody3D>>(),
    ) else {
        return;
    };
    if !flag(copter, "alive") {
        return;
    }
    let at = body
        .get_node_or_null("DropBay")
        .and_then(|n| n.try_cast::<Node3D>().ok())
        .map_or_else(
            || body.get_global_position() - Vector3::UP * 2.2,
            |bay| bay.get_global_position(),
        );
    let tier = int(&config, "chopper_drop_tier").clamp(1, 4);
    let inherited = body.get_linear_velocity();
    let launched = if CANNON.own(&cannon) & 2048 != 0 {
        !cannon.call("drop", vslice![at, inherited, tier]).is_nil()
    } else {
        drop_prop(&mut cannon, at, inherited, tier).is_some()
    };
    if launched {
        game.get("_copter_drop")
            .to::<VarDictionary>()
            .set(&copter.get("instance_id"), 0.0);
    }
}

#[godot_api(secondary)]
impl GSSimCopter {
    #[func]
    fn cannon(mut cannon: Obj, delta: f64, elapsed: f64, active: Obj) {
        let _entered = crate::stock::entered(&cannon, "advance");
        advance(&mut cannon, delta, elapsed, active)
    }
    #[func]
    fn age_props(mut cannon: Obj, delta: f64) {
        age(&mut cannon, delta)
    }
    #[func]
    fn volley(mut cannon: Obj, elapsed: f64, active: Obj) -> i64 {
        fire(&mut cannon, elapsed, &active)
    }
    #[func]
    fn launch(mut cannon: Obj, elapsed: f64, active: Obj) -> Option<Obj> {
        launch(&mut cannon, elapsed, &active)
    }
    #[func]
    fn pick_tier(cannon: Obj, elapsed: f64, active: Obj) -> i64 {
        tier(&cannon, elapsed, &active)
    }
    #[func]
    fn pick_prop(cannon: Obj, tier: i64) -> StringName {
        choose(&cannon, tier).unwrap_or_default()
    }
    #[func]
    fn pick_target(cannon: Obj) -> Vector3 {
        target(&cannon)
    }
    #[func]
    fn drop_chopper(game: Obj, copter: Obj) {
        drop(&game, &copter)
    }
    #[func]
    fn drop_prop(mut cannon: Obj, at: Vector3, inherited: Vector3, tier: i64) -> Option<Obj> {
        drop_prop(&mut cannon, at, inherited, tier)
    }
}
