//! Drop the live grenade and remaining weapon before disabling the dead player's arsenal.
use super::super::{global, launch, respawn, who};
use super::{as_object, class_def, drops_allowed, int, object, path, pin_held, vec3};
use crate::gs_weapon::carry;
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
static BALLISTICS: Stock = Stock::new("gs_weapon_ballistics.gd", &[]);
static PROJECTILES: Stock = Stock::new("fc_projectiles.gd", &["launch"]);
static AMMO: Stock = Stock::new("gs_weapon_ammo.gd", &["take"]);
static ARSENAL: Stock = Stock::new("gs_weapon_arsenal.gd", &["ammo", "ticks_for"]);

pub(in crate::fc_tick) fn drop_gear(game: &mut Obj, player: &mut Obj) {
    let id = int(&player.get("player_id"));
    respawn::reset_drop(game, id);
    player.set("nade_latch", &false.to_variant());
    if !game.get("is_authority").booleanize() {
        return;
    }
    let (Some(arsenal), Some(state)) = (
        object(player, "arsenal"),
        path(player, &["controller", "state"]),
    ) else {
        return;
    };
    let velocity = vec3(&state.get("velocity")) * 0.5;
    if pin_held(player)
        && let Some(mut layer) = object(game, "projectiles")
        && live(game, player, &arsenal, &mut layer, id, velocity).unwrap_or(false)
    {
        return;
    }
    if let Some(mut drops) = object(game, "weapon_drops")
        && drops_allowed(game)
    {
        let position = vec3(&state.get("position")) + Vector3::UP;
        let class = class_def(game, &id.to_variant());
        crate::weapon_ticks::spawn::dead(
            &mut drops,
            arsenal,
            position,
            velocity + Vector3::UP * 2.0,
            id,
            &class,
        );
    }
}

fn take(arsenal: &Obj, pool: &StringName, cost: i64) -> Option<()> {
    let mut ammo = if !ARSENAL.extends(arsenal) || ARSENAL.own(arsenal) & 1 != 0 {
        as_object(&arsenal.clone().call("ammo", &[]))?
    } else {
        object(arsenal, "_ammo")?
    };
    if !AMMO.extends(&ammo) || AMMO.own(&ammo) != 0 {
        return (int(&ammo.call("take", &vslice![pool, cost])) > 0).then_some(());
    }
    let have = carry::counts(arsenal, pool).0;
    if have <= 0 {
        return None;
    }
    carry::set_pool(&mut ammo, &pool.to_variant(), have - cost, false);
    Some(())
}

fn live(
    game: &Obj,
    player: &mut Obj,
    arsenal: &Obj,
    layer: &mut Obj,
    owner: i64,
    velocity: Vector3,
) -> Option<bool> {
    let def = as_object(&crate::held_slot::current_def(arsenal))?;
    let ballistics = object(&def, "tuning")?;
    if !BALLISTICS.extends(&ballistics) {
        return None;
    }
    let params = def.get("params").to::<VarDictionary>();
    let pool = def.get("ammo_type").to::<StringName>();
    let cost = int(&def.get("cost_per_use"));
    let uses_ammo = !pool.is_empty() && cost > 0;
    let mut spawn = as_object(&global("GSWeaponSpawn")?.call("new", &[]))?;
    if uses_ammo {
        take(arsenal, &pool, cost)?;
    }
    let ticks = |duration: i64| {
        if !ARSENAL.extends(arsenal) || ARSENAL.own(arsenal) & 2 != 0 {
            arsenal
                .clone()
                .call("ticks_for", &vslice![def, duration])
                .to::<i64>()
        } else {
            carry::ticks_for(arsenal, &def, duration)
        }
    };
    let tick = int(&game.get("_tick"));
    let since = int(&arsenal.get("_charge_started"));
    let left = (ticks(int(&params.get(&StringName::from("fuse_ticks"))?)) - (tick - since)).max(1);
    let id = params
        .get(&StringName::from("projectile_id"))
        .unwrap_or_else(|| def.get("id"));
    spawn.set("id", &id.stringify().to_variant());
    spawn.set("origin", &who::muzzle(player).to_variant());
    spawn.set("velocity", &velocity.to_variant());
    spawn.set("owner_entity", &owner.to_variant());
    spawn.set("tick", &tick.to_variant());
    spawn.set("fuse_ticks", &left.to_variant());
    for key in [
        "damage",
        "damage_type",
        "radius",
        "splash_radius",
        "splash_damage",
    ] {
        spawn.set(key, &ballistics.get(key));
    }
    let gravity = super::float(&ballistics.get("gravity_scale")).max(1.0);
    spawn.set("gravity_scale", &gravity.to_variant());
    let life = ticks(int(&ballistics.get("life_ticks"))).max(left + 1);
    spawn.set("life_ticks", &life.to_variant());
    spawn
        .get("meta")
        .to::<VarDictionary>()
        .set(&StringName::from("dropped"), true);
    if !PROJECTILES.extends(layer) || PROJECTILES.own(layer) != 0 {
        layer.call("launch", &vslice![spawn]);
    } else if let Some(mut flying) =
        launch::flying(layer).and_then(|mut class| as_object(&class.call("new", &[])))
    {
        launch::launch(layer, &mut spawn, &mut flying);
    }
    Some(uses_ammo && carry::counts(arsenal, &pool).0 < cost)
}
