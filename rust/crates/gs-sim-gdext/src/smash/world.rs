//! The platform field, flying machines, loose props and the last people standing.

use super::game::{GAME, Obj, SHOWDOWN, flag, int, players, sim};
use super::minds::GSSimCopterMinds;
use crate::decks::GSSimDecks;
use crate::game_frame::{num, obj};
use crate::gs_combat::direct;
use crate::sides::GSSimSides;
use crate::sight::GSSimSightRay;
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Node3D, RigidBody3D};
use godot::prelude::*;

pub(super) fn side_rules(game: &Obj) -> Option<Gd<GSSimSides>> {
    game.get("_side_rules").try_to().ok()
}

pub(super) fn alive(player: &Obj) -> bool {
    if !flag(player, "stock_reads") {
        return player.clone().call("is_alive", &[]).booleanize();
    }
    obj(player, "health").is_none_or(|health| flag(&health, "alive"))
}

fn state(player: &Obj) -> Option<Obj> {
    obj(&obj(player, "controller")?, "state")
}

fn props(game: &Obj) -> AnyArray {
    let Some(mut spawner) = obj(game, "props") else {
        return crate::any_dict::no_array();
    };
    static PROPS: Stock = Stock::new("gs_prop_spawner.gd", &["all_props"]);
    if !PROPS.extends(&spawner) || PROPS.own(&spawner) != 0 {
        return spawner
            .call("all_props", &[])
            .try_to()
            .unwrap_or_else(|_| crate::any_dict::no_array());
    }
    let table = spawner.get("_props").to::<AnyDictionary>();
    table
        .iter_shared()
        .filter_map(|(_, value)| {
            let prop = value.try_to::<Obj>().ok()?;
            (flag(&prop, "alive") && obj(&prop, "node").is_some()).then_some(value)
        })
        .collect::<VarArray>()
        .upcast_any_array()
}

pub(super) fn toys(game: &Obj, delta: f64) {
    let (Some(sim), Some(mut toys)) = (sim(game), obj(game, "toys")) else {
        return;
    };
    static TOYS: Stock = Stock::new("gs_prop_toy_box.gd", &["count"]);
    if (TOYS.extends(&toys) && TOYS.own(&toys) == 0 && toys.get("toys").to::<AnyArray>().is_empty())
        || ((!TOYS.extends(&toys) || TOYS.own(&toys) != 0)
            && toys.call("count", &[]).to::<i64>() == 0)
    {
        return;
    }
    let rows = sim.bind().walkers(players(game));
    #[cfg(feature = "present")]
    {
        crate::toy_box::push_all(
            &mut toys,
            &rows.at(0).to(),
            &rows.at(1).to(),
            &rows.at(2).to(),
            &rows.at(3).to(),
        );
        crate::toy_box::advance(&mut toys, delta);
    }
    #[cfg(not(feature = "present"))]
    {
        toys.call("push_all", &rows.iter_shared().collect::<Vec<_>>());
        toys.call("advance", vslice![delta]);
    }
}

pub(super) fn weapons(game: &Obj) {
    if int(game, "phase") != SHOWDOWN || game.get("combat").is_nil() {
        return;
    }
    let (Some(rules), Some(mut physics), Ok(turn)) = (
        side_rules(game),
        obj(game, "physics"),
        game.get("_turn")
            .try_to::<Gd<crate::armed_turn::GSSimArmedTurn>>(),
    ) else {
        return;
    };
    let armed = rules.bind().armed(players(game), StringName::default());
    if armed.is_empty() {
        return;
    }
    let toys = flag(game, "authoritative")
        .then(|| obj(game, "toys"))
        .flatten();
    static PHYSICS: Stock = Stock::new("gs_physics_layout.gd", &["layer_mask"]);
    let world = StringName::from("world");
    let mask = if PHYSICS.extends(&physics) && PHYSICS.own(&physics) == 0 {
        physics
            .get("_by_id")
            .to::<AnyDictionary>()
            .get(&world)
            .and_then(|v| v.try_to::<Obj>().ok())
            .map_or(0, |layer| {
                1i64.checked_shl(int(&layer, "bit") as u32)
                    .unwrap_or_default()
            })
    } else {
        physics.call("layer_mask", vslice![world]).to()
    };
    turn.bind().run(
        game.clone(),
        armed.upcast_any_array(),
        toys,
        mask,
        flag(game, "_own_command"),
    );
}

pub(super) fn fly(game: &mut Obj, delta: f64) {
    let (Some(rules), Some(ride), Some(vehicles), Some(config), Some(command)) = (
        side_rules(game),
        obj(game, "ride"),
        obj(game, "vehicles"),
        obj(game, "config"),
        obj(game, "_vehicle_command_type"),
    ) else {
        return;
    };
    let every = if flag(&config, "chopper_may_drop") && !game.get("cannon").is_nil() {
        num(&config, "chopper_drop_interval")
    } else {
        -1.0
    };
    let asked = rules.bind().fly(
        players(game),
        ride.get("_rider_vehicle").to(),
        vehicles.get("_vehicles").to(),
        command,
        "cyclic".into(),
        game.get("_copter_drop").to(),
        1 << 5,
        every,
        delta,
    );
    for pair in asked.iter_shared() {
        let pair = pair.to::<VarArray>();
        if GAME.own(game) & (1 << 21) != 0 {
            game.call("_on_drop_asked", &[pair.at(0), pair.at(1)]);
        } else if let Ok(copter) = pair.at(0).try_to::<Obj>() {
            super::cannon::drop(game, &copter);
        }
    }
}

fn field(game: &Obj) -> Option<(Obj, Gd<GSSimDecks>)> {
    let platforms = obj(game, "platforms")?;
    let decks = platforms.get("_sim").try_to().ok()?;
    Some((platforms, decks))
}

pub(super) fn wind(game: &Obj, delta: f64) {
    let Some(active) = obj(game, "active") else {
        return;
    };
    let wind = num(&active, "wind");
    if wind <= 0.0 {
        return;
    }
    if let Some(sim) = sim(game) {
        let heading = game.get("_wind_heading").to::<Vector3>();
        sim.bind()
            .blow(props(game), players(game), heading * wind as f32, delta, 1);
    }
}

pub(super) fn loads(game: &Obj) {
    let (Some(sim), Some((platforms, decks))) = (sim(game), field(game)) else {
        return;
    };
    let rows = sim.bind().gather_loads(players(game), props(game));
    static LOAD: Stock = Stock::new("sc_platforms_native.gd", &["load_all"]);
    if LOAD.own(&platforms) != 0 {
        platforms.clone().call("load_all", vslice![rows]);
    } else {
        decks.bind().load_field(platforms, rows.upcast_any_array());
    }
}

pub(super) fn platforms(game: &Obj, delta: f64) {
    let Some((mut platforms, mut decks)) = field(game) else {
        return;
    };
    static STEP: Stock = Stock::new("sc_platforms_native.gd", &["step", "_run_events"]);
    let own = STEP.own(&platforms);
    if own & 1 != 0 {
        platforms.call("step", vslice![delta]);
        return;
    }
    if !flag(&platforms, "authoritative") || delta <= 0.0 {
        return;
    }
    let events = decks.bind_mut().step_field(platforms.clone(), delta);
    if own & 2 != 0 {
        platforms.call("_run_events", vslice![events]);
        return;
    }
    for pair in events.as_slice().as_chunks::<2>().0 {
        let index = pair[0];
        let Some(deck) = platforms.get("decks").to::<AnyArray>().get(index as usize) else {
            return;
        };
        if deck.is_nil() {
            return;
        }
        if pair[1] == 0 || pair[1] == 1 {
            let why = StringName::from(if pair[1] == 0 { "lean" } else { "unsupported" });
            if let Ok(deck) = deck.try_to::<Obj>() {
                super::impacts::collapse(&mut platforms, index as i64, deck, why)
            }
        } else {
            if let Ok(deck) = deck.try_to::<Obj>() {
                super::impacts::finish(&mut platforms, index as i64, deck)
            }
        }
    }
}

fn ground(game: &mut Obj, minds: &mut Gd<GSSimCopterMinds>, config: &Obj) {
    let Some(mut arena) = obj(game, "arena") else {
        return;
    };
    let Some(layout) = obj(&arena, "config") else {
        return;
    };
    if game.get("_bot_ground_of") == arena.to_variant() {
        return;
    }
    game.set("_bot_ground_of", &arena.to_variant());
    let count = int(config, "team_count").max(1);
    let mut corners = PackedVector3Array::new();
    corners.push(arena.call("showdown_centre", &[]).to::<Vector3>());
    for i in 0..count {
        corners.push(
            arena
                .call("corner_point", vslice![i, count])
                .to::<Vector3>(),
        );
    }
    let radius = |config: &Obj| num(config, "corner_distance") - num(config, "corner_size") * 0.5;
    let ring = PackedFloat64Array::from([
        num(&layout, "corner_size") * 0.85,
        radius(config),
        radius(&layout) - 1.0,
    ]);
    minds.bind_mut().ground(corners, ring);
}

pub(super) fn bots(game: &mut Obj, delta: f64) {
    let (Ok(mut minds), Some((platforms, mut decks)), Some(config)) = (
        game.get("_bot_minds").try_to::<Gd<GSSimCopterMinds>>(),
        field(game),
        obj(game, "config"),
    ) else {
        return;
    };
    let field = platforms.get("decks").to::<AnyArray>();
    if field.is_empty() {
        return;
    }
    decks.bind_mut().pull(field);
    let own = GAME.own(game);
    let showdown = int(game, "phase") == SHOWDOWN;
    let mut ray = None;
    if showdown {
        if own & (1 << 24) != 0 {
            game.call("_setup_bot_ground", &[]);
        } else {
            ground(game, &mut minds, &config)
        }
        ray = game.get("_bot_sight").try_to::<Gd<GSSimSightRay>>().ok();
        if own & (1 << 23) != 0 {
            game.call("_bind_bot_sight", &[]);
        } else if let Some(ray) = ray.as_mut()
            && let Some(trace) = obj(game, "combat").and_then(|combat| obj(&combat, "trace"))
            && let Ok(node) = game.clone().try_cast::<Node3D>()
            && let Some(world) = node.get_world_3d()
        {
            ray.bind_mut().bind(
                world.get_direct_space_state(),
                int(&trace, "collision_mask"),
                game.get("_bot_no_rids").to(),
                None,
                None,
                0,
                Vector3::ZERO,
                0.0,
                0.0,
            );
        }
    }
    let tick = int(game, "_tick") as f64;
    let now = if own & (1 << 22) != 0 {
        game.call("_bot_now", &[]).to()
    } else {
        tick / num(game, "tick_rate").max(1.0)
    };
    let clock = PackedFloat64Array::from([
        now,
        delta,
        tick,
        if showdown { 1.0 } else { 0.0 },
        num(&config, "bot_lean_notice_degrees").to_radians(),
        num(&config, "bot_spray_metres"),
        num(&config, "bot_advance_metres"),
    ]);
    let key = StringName::from("gs_bot_settings");
    if !game.has_meta(&key) {
        return;
    }
    let Ok(settings) = game.get_meta(&key).try_to::<Obj>() else {
        return;
    };
    minds.bind_mut().drive(
        players(game),
        game.get("sides").to(),
        decks,
        clock,
        settings,
        ray,
    );
}

pub(super) fn landings(game: &mut Obj, delta: f64) {
    let (Some(mut sim), Some(config)) = (sim(game), obj(game, "config")) else {
        return;
    };
    let all = props(game);
    let mut from = 0;
    loop {
        let hit = sim.bind_mut().landing(
            all.clone(),
            from,
            game.get("_prop_velocity").to(),
            num(&config, "impact_min_speed"),
            num(&config, "impact_loss"),
        );
        if hit.is_empty() {
            return;
        }
        let index = hit.at(0).to::<i64>();
        let Some(prop) = all.get(index as usize) else {
            return;
        };
        if GAME.own(game) & (1 << 16) != 0 {
            game.call("_land", &[prop, hit.at(1), hit.at(2), delta.to_variant()]);
        } else if let Ok(prop) = prop.try_to::<Obj>() {
            super::impacts::land(game, &prop, hit.at(1).to(), hit.at(2).to());
        }
        from = index + 1;
    }
}

pub(super) fn fell(game: &Obj, player: &Obj, at: Vector3) {
    if let Some(health) = obj(player, "health") {
        damage(game, player, num(&health, "max_health") * 4.0, at, "fell");
    }
}

/// `ScGame.can_be_harmed`, its own or the module's gate.
fn harmable(game: &mut Obj, id: &Variant) -> bool {
    if GAME.own(game) & (1 << 18) != 0 {
        return game
            .call("can_be_harmed", std::slice::from_ref(id))
            .booleanize();
    }
    game.get("harm_gate")
        .try_to::<Callable>()
        .ok()
        .is_none_or(|gate| !gate.is_valid() || gate.call(std::slice::from_ref(id)).booleanize())
}

fn key_of(game: &Obj, entity: i64) -> Variant {
    obj(game, "entities").map_or_else(
        || StringName::default().to_variant(),
        |mut table| crate::gs_entity::key_for_id(&mut table, entity).to_variant(),
    )
}

/// The damage resolver's `adjust`: a seat behind its loading cover is not hurt, an admin's word passes.
pub(super) fn harm_gate(damage: &mut Obj, game: &mut Obj) {
    let admin = damage
        .get("context")
        .try_to::<AnyDictionary>()
        .ok()
        .and_then(|context| context.get(&"admin".to_variant()))
        .is_some_and(|admin| admin.booleanize());
    if admin {
        return;
    }
    let id = key_of(game, int(damage, "victim"));
    if !harmable(game, &id) {
        damage.call("refuse", vslice!["still loading"]);
    }
}

/// The damage resolver's `team_of`: the side an entity is on, 0 for none.
pub(super) fn side_of(entity: i64, game: &mut Obj) -> i64 {
    let id = key_of(game, entity);
    if GAME.own(game) & (1 << 29) != 0 {
        return game
            .call("team_of", &[id])
            .try_to_relaxed()
            .unwrap_or_default();
    }
    game.get("sides")
        .to::<AnyDictionary>()
        .get(&id)
        .and_then(|side| side.try_to_relaxed().ok())
        .unwrap_or_default()
}

fn damage(game: &Obj, player: &Obj, amount: f64, point: Vector3, why: &str) {
    let Some(mut combat) = obj(game, "combat") else {
        return;
    };
    let Some(mut damage) = direct::make(0, int(player, "entity_id"), amount, Variant::nil()) else {
        return;
    };
    damage.set("point", &point.to_variant());
    damage.set("direction", &Vector3::DOWN.to_variant());
    damage.set("tick", &game.get("_tick"));
    damage.set(
        "context",
        &vdict! {"why" => &StringName::from(why)}.to_variant(),
    );
    direct::apply(&mut combat, damage);
}

pub(super) fn crush(game: &Obj, at: Vector3, impulse: f64) {
    if game.get("combat").is_nil() || impulse <= 0.0 {
        return;
    }
    let Some(config) = obj(game, "config") else {
        return;
    };
    let radius = num(&config, "impact_hurt_radius");
    if radius <= 0.0 {
        return;
    }
    for (_, v) in players(game).iter_shared() {
        let Ok(player) = v.try_to::<Obj>() else {
            continue;
        };
        if flag(&player, "riding") || !alive(&player) {
            continue;
        }
        let Some(mut state) = state(&player) else {
            continue;
        };
        let feet = state.get("position").to::<Vector3>();
        let offset = feet + Vector3::UP * 0.9 - at;
        let falloff = 1.0 - (f64::from(offset.length()) / radius).clamp(0.0, 1.0);
        let amount = impulse * num(&config, "impact_hurt_per_impulse") * falloff;
        if amount < 1.0 {
            continue;
        }
        damage(game, &player, amount, feet, "crushed");
        let shove = Vector3::new(offset.x, 0.0, offset.z);
        if shove.length() > 0.01 {
            let velocity = state.get("velocity").to::<Vector3>()
                + shove.normalized() * (impulse * 0.004 * falloff).min(9.0) as f32;
            state.set("velocity", &velocity.to_variant());
        }
    }
}

fn rider(game: &Obj, player: &Obj, floor: f64) -> Option<Vector3> {
    let mut ride = obj(game, "ride")?;
    let id = player.get("player_id");
    let aboard = ride.get("_rider_vehicle").to::<AnyDictionary>().get(&id)?;
    let instance = obj(game, "vehicles")?
        .get("_vehicles")
        .to::<AnyDictionary>()
        .get(&aboard)?
        .try_to::<Obj>()
        .ok()?;
    if !flag(&instance, "alive") {
        return None;
    }
    let body = instance.get("node").try_to::<Gd<RigidBody3D>>().ok()?;
    let at = body.get_global_position();
    if f64::from(at.y) > floor + 2.0 {
        return None;
    }
    ride.call("exit", &[instance.to_variant(), id, true.to_variant()]);
    Some(at)
}

pub(super) fn falls(game: &mut Obj) {
    if game.get("combat").is_nil() {
        return;
    }
    let (Some(sim), Some(config)) = (sim(game), obj(game, "config")) else {
        return;
    };
    let floor = num(&config, "kill_height");
    let candidates = sim.bind().fallen(players(game), floor + 0.5);
    let own = GAME.own(game);
    for id in candidates.at(0).to::<VarArray>().iter_shared() {
        let Some(player) = players(game).get(&id).and_then(|p| p.try_to::<Obj>().ok()) else {
            continue;
        };
        if !alive(&player) {
            continue;
        }
        if !harmable(game, &id) {
            continue;
        }
        let at = if flag(&player, "riding") {
            if own & (1 << 20) != 0 {
                game.call("_watch_rider_fall", vslice![player]);
                continue;
            }
            let Some(at) = rider(game, &player, floor) else {
                continue;
            };
            at
        } else {
            let Some(state) = state(&player) else {
                continue;
            };
            let at = state.get("position").to::<Vector3>();
            if f64::from(at.y) > floor + 0.5 {
                continue;
            }
            at
        };
        if own & (1 << 19) != 0 {
            game.call("_kill_by_fall", vslice![player, at]);
        } else {
            fell(game, &player, at);
        }
    }
}
