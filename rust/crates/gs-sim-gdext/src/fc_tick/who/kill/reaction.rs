//! A kill's direction, server reaction and the body parts hit in the shooter's view.
use super::{Obj, num, obj, player_of, position};
use crate::fc_tick::{global, path, who};
use crate::gs_player::death;
use crate::stock::Stock;
use godot::prelude::*;

pub(super) fn decide(
    game: &mut Obj,
    entity: i64,
    victim: &Obj,
    damage: &Obj,
    head: bool,
) -> Option<Obj> {
    let attacker = damage.get("attacker").to::<i64>();
    let mut direction = damage.get("direction").to::<Vector3>();
    if direction.length_squared() < 0.0001
        && attacker != 0
        && attacker != entity
        && let Some(killer) = player_of(game, attacker)
    {
        direction = position(victim) - position(&killer);
    }
    direction.y = direction.y.clamp(-0.4, 0.4);
    let def = obj(victim, "arsenal")
        .and_then(|a| crate::gs_weapon::inventory::definition(&a, &damage.get("weapon_id").to()));
    let mut fall = death::decide(
        global("GSPlayerDeath"),
        death::reactions(game),
        head,
        num(damage, "amount"),
        direction,
        entity,
        game.get("_tick").to(),
        def.as_ref(),
    )?;
    #[cfg(feature = "world")]
    let parts = sever(game, victim, damage, def.as_ref(), attacker).unwrap_or_default();
    #[cfg(not(feature = "world"))]
    let parts = 0i64;
    fall.set("parts", &parts.to_variant());
    Some(fall)
}

#[cfg(feature = "world")]
fn body(game: &Obj, victim: &Obj, entity: i64) -> Option<PackedFloat64Array> {
    let state = path(victim, &["controller", "state"])?;
    let tune = path(victim, &["controller", "tunables"])?;
    let moved = game
        .get("_unlag_moved")
        .to::<VarDictionary>()
        .contains_key(entity);
    let feet = if moved {
        victim
            .clone()
            .try_cast::<godot::classes::Node3D>()
            .ok()?
            .get_global_position()
    } else {
        position(victim)
    };
    let lift = crate::fc_tick::asks::tunables().map_or(0.0, |t| {
        num(&t, "avatar_crouch_zone_lift_units").max(0.0) * num(&t, "avatar_unit_metres")
    });
    let squeeze = ((num(&tune, "crouch_height") + lift) / num(&tune, "stand_height").max(0.01))
        .clamp(0.0, 1.0);
    Some(PackedFloat64Array::from(
        &[
            f64::from(feet.x),
            f64::from(feet.y),
            f64::from(feet.z),
            num(&state, "crouch_fraction"),
            num(&state, "yaw"),
            who::body()[1] / 1.8,
            squeeze,
        ][..],
    ))
}

#[cfg(feature = "world")]
fn rules(game: &mut Obj) -> Option<PackedFloat64Array> {
    static GAME: Stock = Stock::new("fc_game.gd", &["break_rules", "rule"]);
    if !GAME.extends(game) || GAME.own(game) != 0 {
        let custom = game.call("break_rules", &[]).try_to::<Obj>().ok()?;
        return Some(PackedFloat64Array::from(
            &[
                num(&custom, "mode"),
                num(&custom, "limbs"),
                f64::from(u8::from(custom.get("criticals_only").booleanize())),
                num(&custom, "min_power"),
                num(&custom, "blast_damage"),
                num(&custom, "pellet_share"),
            ][..],
        ));
    }
    let settings = game.get("movement_rules").to::<VarDictionary>();
    let read = |key: &str, fallback: f64| {
        settings
            .get(key)
            .map_or(fallback, |v| crate::game_frame::float(&v))
    };
    Some(PackedFloat64Array::from(
        &[
            read("break_mode", 1.0).trunc().clamp(0.0, 2.0),
            read("break_limbs", 1.0).trunc().max(1.0),
            f64::from(u8::from(read("break_criticals_only", 0.0) != 0.0)),
            read("break_min_power", 0.6),
            100.0,
            0.5,
        ][..],
    ))
}

#[cfg(feature = "world")]
fn sever(
    game: &mut Obj,
    victim: &Obj,
    damage: &Obj,
    def: Option<&Obj>,
    attacker: i64,
) -> Option<i64> {
    static BALLISTICS: Stock = Stock::new("gs_weapon_ballistics.gd", &[]);
    let body = body(game, victim, damage.get("victim").to())?;
    let blast =
        obj(damage, "type").is_some_and(|kind| kind.get("id").to::<StringName>() == "blast");
    let mut gun = [
        death::power(def),
        0.0,
        1.0,
        0.0,
        f64::from(u8::from(damage.get("critical").booleanize())),
        f64::from(u8::from(blast)),
        1.0,
    ];
    if let Some(tuning) = def
        .and_then(|d| obj(d, "tuning"))
        .filter(|t| BALLISTICS.extends(t))
    {
        gun[1] = num(&tuning, "falloff_start");
        gun[2] = num(&tuning, "falloff_min");
        gun[3] = num(&tuning, "max_range");
        gun[6] = num(&tuning, "pellets");
    }
    let shot = obj(game, "_resolving_shot").filter(|s| s.get("attacker").to::<i64>() == attacker);
    let mut shown = PackedFloat64Array::new();
    #[cfg(feature = "present")]
    if shot.is_some()
        && let Some(shots) = path(game, &["_rust_tick", "guns", "shots", "rust"]).and_then(|s| {
            s.try_cast::<crate::fatal_contact::shots::GSSimFcShots>()
                .ok()
        })
    {
        shown = shots.bind().shown_to(attacker);
    }
    let parts = crate::sever::GSSimSever {}.parts(
        damage.clone(),
        shot,
        shown,
        body,
        PackedFloat64Array::from(&gun[..]),
        rules(game)?,
    );
    Some(parts.max(0))
}
