//! A landing, knock or thrown prop is charged once to the player who took it.
//! The watch reports outcomes in seat order. A crossing can follow a blow
//! only if the blow left the course and the player in play.

use godot::classes::RigidBody3D;
use godot::prelude::*;

use super::map::{child, flag, num, real};
use super::watch::GSSimWipeoutWatch;
use crate::stock::Stock;

type Obj = Gd<Object>;
static GAME: Stock = Stock::new(
    "wo_game.gd",
    &["_on_course_knock", "_on_passed", "_finish", "can_be_harmed"],
);
static IO: Stock = Stock::new(
    "wo_game_io.gd",
    &["_hurt_on_course", "_fell", "can_be_harmed"],
);
static STAGE: Stock = Stock::new("wo_course_base.gd", &["water_height", "is_course"]);
static ZONES: Stock = Stock::new("wo_course_zones.gd", &["zones_native", "on_pad"]);

fn feet(player: &Obj) -> Option<Vector3> {
    let state = child(&child(player, "controller")?, "state")?;
    let row = state.get("_f").try_to::<PackedFloat64Array>().ok()?;
    let f = row.as_slice();
    (f.len() >= 3).then(|| Vector3::new(f[0] as f32, f[1] as f32, f[2] as f32))
}

fn charge(game: &mut Obj, player: &Obj, amount: f64, why: &str, dir: Vector3) -> bool {
    if IO.own(game) & 1 != 0 {
        return game
            .call(
                "_hurt_on_course",
                vslice![*player, amount, StringName::from(why), dir],
            )
            .booleanize();
    }
    super::map::hurt(game, player, amount, why.into(), dir)
}

fn knocked(game: &mut Obj, player: &mut Obj) {
    if GAME.own(game) & 1 != 0 {
        game.call("_on_course_knock", &[player.to_variant()]);
        return;
    }
    if let Some(mut progress) = child(game, "progress") {
        progress.call("on_knocked", &[player.get("player_id")]);
    }
    let tick = num(game, "_tick");
    if tick - num(player, "knock_hurt_tick") < num(game, "tick_rate") {
        return;
    }
    let Some(cfg) = child(game, "config") else {
        return;
    };
    let mut amount = real(player, "last_knock_speed") * real(&cfg, "knock_damage_per_speed");
    let struck = flag(player, "last_knock_struck");
    if struck {
        amount = amount.max(real(&cfg, "strike_damage"));
    }
    let dir = player
        .get("last_knock_direction")
        .try_to()
        .unwrap_or_default();
    if charge(
        game,
        player,
        amount,
        if struck { "struck" } else { "knocked" },
        dir,
    ) {
        player.set("knock_hurt_tick", &tick.to_variant());
    }
}

fn sent(game: &mut Obj, stage: &mut Obj, player: &mut Obj, pad: i64) {
    let Some(at) = feet(player) else {
        return;
    };
    let info = if ZONES.own(stage) & 2 != 0 {
        stage.call("on_pad", vslice![pad, at])
    } else if flag(stage, "zones_own") {
        stage.call("teleport_at", &[at.to_variant()])
    } else {
        let Some(value) = stage
            .get("_sent")
            .to::<godot::builtin::AnyArray>()
            .get(pad as usize)
        else {
            return;
        };
        value
    };
    let Ok(entry) = info.try_to::<VarArray>() else {
        return;
    };
    if entry.len() < 2 {
        return;
    }
    let to = entry.at(0).to::<Vector3>();
    super::map::place(player, to, entry.at(1).to::<f64>());
    if flag(player, "is_bot") {
        super::bots::sent(game, player, to);
    }
}

fn passed(game: &mut Obj, stage: &mut Obj, player: &mut Obj, what: i64, which: i64) {
    if num(game, "phase") != 2 || flag(player, "finished") {
        return;
    }
    if GAME.own(game) & 2 != 0 {
        game.call("_on_passed", vslice![*player, what, which]);
        return;
    }
    match what {
        3 => sent(game, stage, player, which),
        4 => {
            player.set("checkpoint", &which.to_variant());
            game.emit_signal(
                "checkpoint_reached",
                &[player.get("player_id"), which.to_variant()],
            );
            if flag(game, "authoritative")
                && child(game, "config").is_some_and(|c| flag(&c, "checkpoint_heals"))
                && let Some(mut health) = child(player, "health")
            {
                let heal = health.get("max_health");
                health.call("heal", &[heal]);
            }
        }
        5 => {
            let key = player.get("player_id");
            let enabled = if GAME.own(game) & 8 != 0 || IO.own(game) & 4 != 0 {
                game.call("can_be_harmed", &[key]).booleanize()
            } else {
                game.get("harm_gate")
                    .try_to::<Callable>()
                    .ok()
                    .is_none_or(|f| !f.is_valid() || f.call(&[key]).booleanize())
            };
            if enabled {
                game.call("_finish", &[player.to_variant()]);
            }
        }
        _ => {}
    }
}

pub(super) fn progress(game: &mut Obj) {
    let (Some(mut stage), Some(watch)) = (
        child(game, "stage"),
        game.get("_watch").try_to::<Gd<GSSimWipeoutWatch>>().ok(),
    ) else {
        return;
    };
    if stage.get("doc").to::<VarDictionary>().is_empty() {
        return;
    }
    let zones = if ZONES.own(&stage) & 1 != 0 {
        stage.call("zones_native", &[])
    } else {
        stage.get("_zones")
    }
    .try_to::<Gd<crate::course::GSSimZones>>()
    .ok();
    let water = if STAGE.own(&stage) & 1 != 0 {
        stage.call("water_height", &[]).try_to().unwrap_or_default()
    } else {
        real(&stage, "_water")
    };
    let course = if STAGE.own(&stage) & 2 != 0 {
        stage.call("is_course", &[]).booleanize()
    } else {
        flag(&stage, "_course")
    };
    let flags = i64::from(course && num(game, "phase") == 2)
        | (i64::from(flag(game, "authoritative")) << 1)
        | (i64::from(zones.is_some() && flag(&stage, "zones_own")) << 2);
    let seats = game.get("players").to::<VarDictionary>().values_array();
    let seen = watch.bind().progress(
        seats.clone().upcast_any_array(),
        Some(stage.clone()),
        zones,
        water,
        flags,
    );
    for row in seen.as_slice().as_chunks::<3>().0 {
        let Some(mut player) = seats
            .get(row[0] as usize)
            .and_then(|v| v.try_to::<Obj>().ok())
        else {
            continue;
        };
        let what = row[1] as i64;
        match what {
            0 => knocked(game, &mut player),
            1 => {
                let Some(cfg) = child(game, "config") else {
                    continue;
                };
                let excess = row[2] - real(&cfg, "fall_safe_height");
                let rate = real(&cfg, "fall_damage_per_metre");
                if excess > 0.0 && rate > 0.0 {
                    charge(game, &player, excess * rate, "landed", Vector3::ZERO);
                }
            }
            2 => {
                game.call("_fell", &[player.to_variant()]);
            }
            _ => passed(game, &mut stage, &mut player, what, row[2] as i64),
        };
    }
}

pub(super) fn impact(game: &mut Obj, player: &Obj, prop: &Obj, by: StringName) {
    let id = player.get("player_id");
    let tick = num(game, "_tick");
    let mut hits = game.get("_thrown_hit").to::<VarDictionary>();
    if id == by.to_variant()
        || !super::map::alive(player)
        || hits
            .get(&id)
            .and_then(|v| v.try_to_relaxed::<i64>().ok())
            .unwrap_or(-1000)
            > tick - 20
    {
        return;
    }
    let (Some(cfg), Some(mut combat), Some(def)) = (
        child(game, "config"),
        child(game, "combat"),
        child(prop, "def"),
    ) else {
        return;
    };
    let Some(mut state) = child(player, "controller").and_then(|c| child(&c, "state")) else {
        return;
    };
    let Ok(body) = prop.get("node").try_to::<Gd<RigidBody3D>>() else {
        return;
    };
    let velocity = body.get_linear_velocity();
    let speed = velocity.length();
    let thrower = game
        .get("players")
        .to::<VarDictionary>()
        .get(&by)
        .and_then(|v| v.try_to::<Obj>().ok());
    let amount = real(&def, "mass") * f64::from(speed) * real(&cfg, "throw_damage_per_impulse");
    let Some(mut damage) = crate::gs_combat::direct::make(
        thrower.map_or(0, |p| num(&p, "entity_id")),
        num(player, "entity_id"),
        amount,
        Variant::nil(),
    ) else {
        return;
    };
    hits.set(&id, tick);
    damage.set(
        "point",
        &(feet(player).unwrap_or_default() + Vector3::UP * 0.9).to_variant(),
    );
    damage.set("direction", &velocity.normalized().to_variant());
    damage.set("tick", &tick.to_variant());
    damage.set(
        "context",
        &vdict! {"why" => &StringName::from("thrown")}.to_variant(),
    );
    crate::gs_combat::direct::apply(&mut combat, damage);
    let shove = Vector3::new(velocity.x, 0.0, velocity.z).normalized() * (speed * 0.6).min(12.0)
        + Vector3::UP * 4.0;
    let mut row = state.get("_f").to::<PackedFloat64Array>();
    let f = row.as_mut_slice();
    if f.len() < 10 {
        return;
    }
    f[3] += f64::from(shove.x);
    f[4] += f64::from(shove.y);
    f[5] += f64::from(shove.z);
    f[9] = 1.0;
    state.set("_f", &row.to_variant());
    #[cfg(feature = "motor")]
    crate::map_warp::stale(&mut state);
    #[cfg(not(feature = "motor"))]
    state.call("mark_dirty", &[]);
}

#[godot_api(secondary)]
impl GSSimWipeoutWatch {
    #[func]
    fn game_progress(mut game: Obj) {
        progress(&mut game);
    }
    #[func]
    fn game_impact(mut game: Obj, player: Obj, prop: Obj, by: StringName) {
        impact(&mut game, &player, &prop, by);
    }
}
