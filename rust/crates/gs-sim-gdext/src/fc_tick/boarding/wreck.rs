use super::*;
use crate::gs_combat::{self, direct};
use godot::classes::Script;
thread_local! {
    static SHOT:Option<Gd<Script>>=try_load("res://addons/gs_combat/core/gs_shot.gd").ok();
    static SPAWN:Option<Gd<Script>>=try_load("res://addons/gs_weapon/core/gs_weapon_spawn.gd").ok();
}
fn damage_type(owner: &Obj, combat: &mut Obj, key: &str) -> Variant {
    let id = obj(owner, "FcContent")
        .map(|c| c.get(key).to::<StringName>())
        .unwrap_or_default();
    direct::kind(combat, id)
}
fn shoot(owner: &Obj, vehicle: &Obj, id: i64, round: &VarDictionary) {
    let Some(mut game) = obj(owner, "game") else {
        return;
    };
    let Some(mut combat) = obj(&game, "combat") else {
        return;
    };
    let Some(def) = obj(vehicle, "def") else {
        return;
    };
    let weapon = def.get("id");
    let origin = round.at("origin").to::<Vector3>();
    let direction = round.at("direction").to::<Vector3>();
    let damage = round.at("damage");
    let tick = who::tick(&mut game);
    if round.at("kind").stringify() == "mg" {
        let Some(script) = SHOT.with(|s| s.clone()) else {
            return;
        };
        let Some(mut shot) = super::super::world::make_shot(
            &mut script.upcast(),
            weapon,
            id.to_variant(),
            tick.to_variant(),
        ) else {
            return;
        };
        shot.set("origin", &origin.to_variant());
        shot.set("direction", &direction.to_variant());
        shot.set("pellets", &Array::from(&[direction][..]).to_variant());
        shot.set("damage", &damage);
        shot.set(
            "damage_type",
            &damage_type(owner, &mut combat, "DAMAGE_BULLET"),
        );
        shot.set("max_range", &500f64.to_variant());
        gs_combat::set_origin(&mut combat, id, origin);
        let rows = varray![&shot];
        gs_combat::resolve::resolve_all(&combat, &rows);
        super::super::vehicles_after::shoot(owner, rows.to_variant());
        return;
    }
    let Some(mut layer) = obj(&game, "projectiles") else {
        return;
    };
    let Some(mut script) = SPAWN.with(|s| s.clone()) else {
        return;
    };
    let Ok(mut spawn) = script.call("new", &[]).try_to::<Obj>() else {
        return;
    };
    let speed = crate::game_frame::float(&round.at("speed_mps")).max(30.) as f32;
    spawn.set("id", &weapon);
    spawn.set("origin", &origin.to_variant());
    spawn.set("velocity", &(direction * speed).to_variant());
    spawn.set("radius", &0.15f64.to_variant());
    spawn.set("life_ticks", &(whole(&game, "tick_rate") * 8).to_variant());
    spawn.set("damage", &damage);
    spawn.set(
        "damage_type",
        &damage_type(owner, &mut combat, "DAMAGE_BLAST"),
    );
    spawn.set("splash_radius", &round.at("splash_m"));
    spawn.set("splash_damage", &damage);
    spawn.set("owner_entity", &id.to_variant());
    spawn.set("tick", &tick.to_variant());
    spawn
        .get("meta")
        .to::<VarDictionary>()
        .set(&StringName::from("explodes"), true);
    static LAYER: Stock = Stock::new("fc_projectiles.gd", &["launch"]);
    if LAYER.own(&layer) != 0 {
        layer.call("launch", vslice![spawn]);
        return;
    }
    if let Some(mut flying) = super::super::launch::flying(&layer)
        && let Ok(mut row) = flying.call("new", &[]).try_to::<Obj>()
    {
        super::super::launch::launch(&mut layer, &mut spawn, &mut row);
    }
}
fn destroyed(owner: &mut Obj, vehicle: &Obj, by: &StringName) {
    let Some(mut game) = obj(owner, "game") else {
        return;
    };
    let instance = whole(vehicle, "instance_id");
    let hit = owner
        .get("_last_hit")
        .to::<VarDictionary>()
        .get(instance)
        .map(|v| v.to::<VarArray>());
    let attacker = hit.as_ref().map_or_else(
        || by.to_string().parse::<i64>().unwrap_or(0),
        |v| v.at(0).to::<i64>(),
    );
    let weapon = hit.map_or_else(
        || obj(vehicle, "def").map_or_else(Variant::nil, |d| d.get("id")),
        |v| v.at(1),
    );
    let seats = owner.get("seated").to::<VarDictionary>();
    for key in seats.keys_array().iter_shared() {
        let Some(info) = seats
            .get(&key)
            .and_then(|v| v.try_to::<VarDictionary>().ok())
        else {
            continue;
        };
        if info.at("vehicle").to::<i64>() != instance {
            continue;
        }
        let id = key.to::<i64>();
        unseat(owner, id, Variant::nil());
        let Some(mut player) = who::player_of(&mut game, id) else {
            continue;
        };
        if !who::living(&mut player) {
            continue;
        }
        let Some(mut combat) = obj(&game, "combat") else {
            continue;
        };
        let kind = damage_type(owner, &mut combat, "DAMAGE_WORLD");
        let Some(mut damage) = direct::make(attacker, id, 10000., kind) else {
            continue;
        };
        damage.set("weapon_id", &weapon);
        damage.set("tick", &who::tick(&mut game).to_variant());
        direct::apply(&mut combat, damage);
    }
}
#[godot_api(secondary)]
impl GSSimFcVehicles {
    #[func(gd_self)]
    fn _launch(this: Gd<Self>, vehicle: Obj, id: i64, round: VarDictionary) {
        shoot(&this.upcast(), &vehicle, id, &round);
    }
    #[func(gd_self)]
    fn _on_destroyed(this: Gd<Self>, vehicle: Obj, by: StringName) {
        destroyed(&mut this.upcast(), &vehicle, &by);
    }
    #[func(gd_self)]
    fn _on_removed(this: Gd<Self>, vehicle: Obj, _reason: StringName) {
        let owner = this.upcast::<Object>();
        let id = whole(&vehicle, "instance_id");
        for field in ["mounts", "_last_hit"] {
            owner.get(field).to::<VarDictionary>().remove(id);
        }
        if let Some(mut crew) = obj(&owner, "crew") {
            static CREW: Stock = Stock::new("gs_vehicle_crew.gd", &["forget"]);
            if !CREW.extends(&crew) || CREW.own(&crew) != 0 {
                crew.call("forget", vslice![id]);
            } else {
                crew.get("_driving").to::<VarDictionary>().remove(id);
            }
        }
    }
    #[func(gd_self)]
    fn _on_vehicle_exit(
        this: Gd<Self>,
        _vehicle: Obj,
        _rider: StringName,
        _seat: Obj,
        at: Vector3,
    ) {
        this.upcast::<Object>().set("_put_out", &at.to_variant());
    }
}
