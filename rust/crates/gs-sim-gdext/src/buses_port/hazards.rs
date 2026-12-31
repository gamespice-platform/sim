//! Stuck and overturned buses, barrel blasts and the live props shared by both road queries.
use super::{
    tick::GSSimBusesTick,
    world::{Obj, flag},
};
use crate::{
    buses::GSSimBuses,
    game_frame::{num, obj},
    stock::Stock,
};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Node3D, RigidBody3D};
use godot::prelude::*;

pub(crate) fn live(spawner: &mut Obj) -> Variant {
    static LIST: Stock = Stock::new("gs_prop_spawner.gd", &["live_props"]);
    if LIST.extends(spawner)
        && LIST.own(spawner) == 0
        && let Some(mut cache) = obj(spawner, "_live")
    {
        if flag(&cache, "_stale") {
            cache.call("_rebuild_live", &[spawner.get("_props")]);
        }
        return cache.get("_list");
    }
    spawner.call("live_props", &[])
}

pub(super) fn freed(game: &mut Obj, bus: Obj, event: i64) -> bool {
    static GAME: Stock = Stock::new("bfh_game.gd", &["_on_bus_freed"]);
    if !GAME.extends(game) || GAME.own(game) != 0 {
        return false;
    }
    free(game, bus, event);
    true
}

fn free(game: &mut Obj, bus: Obj, event: i64) {
    static DRIVER: Stock = Stock::new("bfh_game.gd", &["driver_of", "_clear_props_under"]);
    let id = bus.get("instance_id");
    if event != 4 {
        let by = if DRIVER.own(game) & 1 != 0 {
            game.call("driver_of", std::slice::from_ref(&id)).to()
        } else {
            let players: AnyDictionary = game.get("players").to();
            let riders = obj(game, "ride")
                .map(|ride| ride.get("_rider_vehicle").to::<AnyDictionary>())
                .unwrap_or_default();
            players
                .keys_shared()
                .find(|key| riders.get(key).is_some_and(|v| v == id))
                .and_then(|v| v.try_to::<StringName>().ok())
                .unwrap_or_default()
        };
        if DRIVER.own(game) & 2 != 0 {
            game.call("_clear_props_under", vslice![bus, by]);
        } else if let Ok(turns) = game.get("_turns").try_to::<Gd<GSSimBuses>>() {
            GSSimBuses::clear_under(turns, game.clone(), bus.clone(), by);
        }
    }
    let Ok(mut body) = bus.get("node").try_to::<Gd<RigidBody3D>>() else {
        return;
    };
    let pose = body.get_global_transform();
    let mut behind = pose.basis.col_c();
    behind.y = 0.0;
    let (at, facing) = match event {
        2 => {
            let Some(config) = obj(game, "config") else {
                return;
            };
            let offset = behind.normalized_or_zero() * num(&config, "bus_stuck_hop_metres") as f32
                + Vector3::UP * 0.4;
            body.set_linear_velocity(Vector3::ZERO);
            body.set_angular_velocity(Vector3::ZERO);
            body.set_global_position(pose.origin + offset);
            return;
        }
        3 => {
            let Some(mut arena) = obj(game, "arena") else {
                return;
            };
            static ARENA: Stock = Stock::new("bfh_arena.gd", &["bus_start"]);
            let ids: AnyArray = game.get("_bus_ids").to();
            let i = ids.iter_shared().position(|v| v == id).unwrap_or_default();
            let start = if ARENA.own(&arena) != 0 || !ARENA.extends(&arena) {
                arena
                    .call("bus_start", vslice![i as i64, ids.len().max(1) as i64])
                    .to()
            } else {
                let side = if i % 2 == 0 { 1.0 } else { -1.0 };
                Vector3::new(
                    side * (5.25 + 6.0 * (i / 2) as f32),
                    1.4,
                    20.0 - num(&arena, "radius") as f32,
                )
            };
            (start, Vector3::new(-start.x, 0., -start.z))
        }
        4 => (pose.origin + Vector3::UP, -behind),
        _ => return,
    };
    let basis = if facing.length() > 0.01 {
        Basis::from_cols(
            Vector3::UP.cross(-facing).normalized(),
            Vector3::UP,
            -facing.normalized(),
        )
    } else {
        Basis::IDENTITY
    };
    body.set_linear_velocity(Vector3::ZERO);
    body.set_angular_velocity(Vector3::ZERO);
    body.set_global_transform(Transform3D::new(basis, at));
}

#[godot_api(secondary)]
impl GSSimBusesTick {
    #[func]
    fn free_bus(&self, mut game: Obj, bus: Obj, event: i64) {
        free(&mut game, bus, event)
    }
    #[func]
    fn barrel(
        &self,
        mut game: Obj,
        at: Vector3,
        radius: f64,
        amount: f64,
        force: f64,
        by: StringName,
    ) {
        game.emit_signal("barrel_exploded", vslice![at, radius]);
        let (Some(config), Some(mut combat)) = (obj(&game, "config"), obj(&game, "combat")) else {
            return;
        };
        let players: AnyDictionary = game.get("players").to();
        let attacker = players
            .get(&by)
            .and_then(|v| v.try_to::<Obj>().ok())
            .map_or(0, |p| p.get("entity_id").to());
        for item in players.values_array().iter_shared() {
            let Ok(player) = item.try_to::<Gd<Node3D>>() else {
                continue;
            };
            let who = player.clone().upcast::<Object>();
            if flag(&who, "riding")
                || obj(&who, "health").is_none_or(|h| !flag(&h, "alive"))
                || crate::buses::turns::loading(&mut game, &who)
            {
                continue;
            }
            let point = player.get_global_position();
            let offset = point - at;
            let distance = f64::from(offset.length());
            if distance > radius {
                continue;
            }
            let falloff = 1.0 - distance / radius;
            let Some(mut damage) = crate::gs_combat::direct::make(
                attacker,
                who.get("entity_id").to(),
                amount * falloff,
                Variant::nil(),
            ) else {
                continue;
            };
            let direction = if distance > 0.01 {
                offset.normalized()
            } else {
                Vector3::UP
            };
            damage.set("point", &point.to_variant());
            damage.set("direction", &direction.to_variant());
            damage.set(
                "context",
                &vdict! {"why":StringName::from("barrel")}.to_variant(),
            );
            crate::gs_combat::direct::apply(&mut combat, damage);
            let Some(mut state) = obj(&who, "controller").and_then(|c| obj(&c, "state")) else {
                continue;
            };
            let mut push = direction * (force * falloff * 0.004) as f32;
            push.y = 0.;
            let mut velocity = state.get("velocity").to::<Vector3>() + push;
            let lift = (2.0
                * num(&config, "gravity")
                * (num(&config, "barrel_lift_height") * falloff).max(0.0))
            .sqrt();
            velocity.y = velocity.y.max(lift as f32);
            state.set("velocity", &velocity.to_variant());
            state.set("mode", &1i64.to_variant());
            state.set("time_since_grounded", &1000.0f64.to_variant());
        }
    }
}
