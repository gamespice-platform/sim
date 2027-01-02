//! A grenade pays for at most one decoy, and never when it damaged a prop player.
use super::{GSSimPhGame, Obj, flag, num, obj, players, sides, whole};
use crate::stock::Stock;
use godot::{builtin::AnyArray, classes::Node3D, prelude::*};
static GAME: Stock = Stock::new(
    "ph_game.gd",
    &[
        "_on_blast",
        "blast_cost",
        "_clear_between",
        "_charge",
        "_on_furniture_broke",
    ],
);
static MAP: Stock = Stock::new(
    "ph_map.gd",
    &["props_near", "nearest_on_prop", "break_prop", "_prop_live"],
);
static PLAYER: Stock = Stock::new("ph_player.gd", &["aim_direction"]);
static TOYS: Stock = Stock::new("gs_prop_toy_box.gd", &["blast", "shot_along"]);
fn clear(game: &Obj, from: Vector3, to: Vector3) -> bool {
    if GAME.own(game) & 4 != 0 {
        return game
            .clone()
            .call("_clear_between", vslice![from, to])
            .booleanize();
    }
    super::clock::clear(game, from, to, false)
}
fn nearest(row: &VarDictionary, point: Vector3) -> Vector3 {
    let at = row.at("transform").to::<Transform3D>();
    let size = row.at("size").to::<Vector3>();
    let half = size * 0.5;
    let p = at.affine_inverse() * point;
    at * Vector3::new(
        p.x.clamp(-half.x, half.x),
        p.y.clamp(0., size.y),
        p.z.clamp(-half.z, half.z),
    )
}
fn player(game: &Obj, entity: i64) -> Option<Obj> {
    players(game)
        .values_array()
        .iter_shared()
        .filter_map(|v| v.try_to::<Obj>().ok())
        .find(|player| whole(player, "entity_id") == entity)
}
fn cost(game: &Obj, at: Vector3, radius: f64, amount: f64, shot: Option<&Obj>) -> f64 {
    if GAME.own(game) & 2 != 0 {
        return game
            .clone()
            .call("blast_cost", vslice![at, radius, amount, shot.cloned()])
            .to();
    }
    let (Some(config), Some(mut map)) = (obj(game, "config"), obj(game, "map")) else {
        return 0.;
    };
    let penalty = num(&config, "decoy_penalty");
    if penalty <= 0. {
        return 0.;
    }
    if let Some(shot) = shot {
        for value in shot.get("damages").to::<AnyArray>().iter_shared() {
            let Ok(damage) = value.try_to::<Obj>() else {
                continue;
            };
            if flag(&damage, "refused") || num(&damage, "health_lost") <= 0. {
                continue;
            }
            if let Some(who) = player(game, whole(&damage, "victim"))
                && sides(game)
                    .get(&who.get("player_id"))
                    .is_some_and(|side| side.to::<i64>() == 1)
            {
                return 0.;
            }
        }
    }
    let lifted = at + Vector3::UP * 0.05;
    let charge = (amount * penalty).max(num(&config, "decoy_penalty_min"));
    let reached = |point: Vector3| {
        let short = if lifted.distance_to(point) > 0.06 {
            point + (lifted - point).normalized_or_zero() * 0.05
        } else {
            lifted
        };
        clear(game, lifted, short)
    };
    // A map's own hooks are asked; everything else is read here.
    let (own, stock) = (MAP.own(&map), MAP.extends(&map));
    let props = map
        .get("props")
        .try_to::<Array<VarDictionary>>()
        .unwrap_or_default();
    let point_on = |map: &mut Obj, i: i64, row: &VarDictionary| -> Vector3 {
        if !stock || own & 2 != 0 {
            map.call("nearest_on_prop", vslice![i, at]).to()
        } else {
            nearest(row, at)
        }
    };
    if !stock || own & 1 != 0 {
        let list = map
            .call("props_near", vslice![at, radius])
            .to::<Array<i64>>();
        for i in list.iter_shared() {
            let row = props.get(i as usize).unwrap_or_default();
            if reached(point_on(&mut map, i, &row)) {
                return charge;
            }
        }
    } else {
        for (i, row) in props.iter_shared().enumerate() {
            let live = if own & 8 != 0 {
                map.call("_prop_live", vslice![i as i64]).booleanize()
            } else {
                !row.at("broken").booleanize()
            };
            if !live {
                continue;
            }
            let point = point_on(&mut map, i as i64, &row);
            if f64::from(point.distance_to(at)) <= radius && reached(point) {
                return charge;
            }
        }
    }
    0.
}
pub(crate) fn charge(game: &Obj, who: &Obj, amount: f64) {
    if !GAME.extends(game) || GAME.own(game) & 8 != 0 {
        game.clone().call("_charge", vslice![*who, amount]);
        return;
    }
    let (Some(mut combat), Some(state)) = (
        obj(game, "combat"),
        obj(who, "controller").and_then(|c| obj(&c, "state")),
    ) else {
        return;
    };
    let Some(mut damage) =
        crate::gs_combat::direct::make(0, whole(who, "entity_id"), amount, Variant::nil())
    else {
        return;
    };
    let direction = if PLAYER.extends(who) && PLAYER.own(who) == 0 {
        let angles = Vector3::new(
            num(&state, "pitch").to_radians() as f32,
            crate::fps_state::value::<f64>(&state, "yaw").to_radians() as f32,
            0.,
        );
        -Basis::from_euler(EulerOrder::YXZ, angles).col_c()
    } else {
        who.clone().call("aim_direction", &[]).to()
    };
    damage.set("point", &state.get("position"));
    damage.set("direction", &direction.to_variant());
    damage.set("tick", &game.get("_tick"));
    damage.set("weapon_id", &StringName::from("decoy").to_variant());
    damage.set(
        "context",
        &vdict! {"why"=>&StringName::from("decoy")}.to_variant(),
    );
    crate::gs_combat::direct::apply(&mut combat, damage);
    let id = who.get("player_id");
    if let Some(mut progress) = obj(game, "progress") {
        static PROGRESS: Stock = Stock::new("ph_progress.gd", &["on_decoy"]);
        if PROGRESS.extends(&progress) && PROGRESS.own(&progress) == 0 {
            progress.call("record", vslice![id, StringName::from("ph.decoys_shot")]);
        } else {
            progress.call("on_decoy", std::slice::from_ref(&id));
        }
    }
    game.clone().emit_signal("decoy_hit", vslice![id, amount]);
}
fn throw_toys(game: &Obj, at: Vector3, radius: f64) {
    let Some(mut toys) = obj(game, "map").and_then(|map| obj(&map, "toys")) else {
        return;
    };
    if !TOYS.extends(&toys) || TOYS.own(&toys) & 1 != 0 {
        toys.call("blast", vslice![at, radius, 12.0]);
        return;
    }
    if !flag(&toys, "authoritative")
        || !obj(&toys, "rules").is_some_and(|rules| flag(&rules, "enabled"))
    {
        return;
    }
    let sight = toys.get("blast_sight").to::<Callable>();
    for value in toys.get("toys").to::<AnyArray>().iter_shared() {
        let Ok(mut toy) = value.try_to::<Obj>() else {
            continue;
        };
        let Some(body) = obj(&toy, "body").and_then(|node| node.try_cast::<Node3D>().ok()) else {
            continue;
        };
        let position = body.get_global_position();
        let from = position - at;
        let dist = f64::from(from.length());
        if dist >= radius {
            continue;
        }
        let away = if dist > 0.01 {
            from.normalized_or_zero()
        } else {
            Vector3::UP
        };
        let direction = (away + Vector3::UP * 0.35).normalized_or_zero();
        let mass = toy
            .get("def")
            .to::<VarDictionary>()
            .get("mass")
            .map_or(1., |v| crate::game_frame::float(&v))
            .max(0.25);
        let impulse = 12. * (1. - dist / radius) * mass;
        if sight.is_valid() && !sight.call(vslice![at, position]).booleanize() {
            continue;
        }
        #[cfg(feature = "zombie")]
        crate::zz_shot_hits::props::hit(
            &mut toys,
            &mut toy,
            &body.to_variant(),
            position,
            direction,
            impulse,
        );
        #[cfg(not(feature = "zombie"))]
        if toy
            .call("hit", vslice![position, direction, impulse])
            .booleanize()
        {
            toy.set("touched_at", &toys.get("_now"));
        }
    }
}

#[godot_api(secondary)]
impl GSSimPhGame {
    #[func(gd_self)]
    fn _on_blast(this: Gd<Self>, at: Vector3, spawn: Option<Obj>, shot: Option<Obj>) {
        let game = this.upcast::<Object>();
        let Some(spawn) = spawn.filter(|_| flag(&game, "authoritative")) else {
            return;
        };
        let radius = num(&spawn, "splash_radius");
        let owner = whole(&spawn, "owner_entity");
        let who = if owner == 0 {
            None
        } else {
            player(&game, owner)
        };
        throw_toys(&game, at, radius.max(2.));
        let Some(who) = who.filter(Gd::is_instance_valid) else {
            return;
        };
        if let Some(shot) = shot.as_ref() {
            crate::armed_turn::confirm_ph(&game, &who, shot);
        }
        let due = cost(
            &game,
            at,
            radius,
            num(&spawn, "splash_damage"),
            shot.as_ref(),
        );
        if due > 0. && super::requests::alive(&who) {
            charge(&game, &who, due);
        }
    }
    #[func(gd_self)]
    fn blast_cost(this: Gd<Self>, at: Vector3, radius: f64, damage: f64, shot: Option<Obj>) -> f64 {
        let _entered = crate::stock::entered(&this, "blast_cost");
        cost(&this.upcast(), at, radius, damage, shot.as_ref())
    }
    #[func(gd_self)]
    fn _charge(this: Gd<Self>, player: Obj, amount: f64) {
        let _entered = crate::stock::entered(&this, "_charge");
        charge(&this.upcast(), &player, amount);
    }
    #[func(gd_self)]
    fn blast_draw(this: Gd<Self>, at: Vector3, spawn: Option<Obj>) {
        let id = spawn.map_or_else(StringName::default, |s| s.get("id").to());
        this.upcast::<Object>()
            .emit_signal("blast_drawn", vslice![at, id]);
    }
}
