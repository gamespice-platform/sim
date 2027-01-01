//! Fatal Contact player respawn. A match spawn is the fallback when the director
//! cannot choose a site. The director still grants its own protection on a choice.
use super::{asks, who};
use crate::game_frame::{num, obj};
use crate::net_glue::{flag, int, whole};
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
static GAME: Stock = Stock::new(
    "fc_game_tick.gd",
    &["_on_respawn_due", "_apply_loadout_deferred"],
);
static PLAYER: Stock = Stock::new("fc_player_build.gd", &["spawn", "_forget_drawn", "hold"]);
static POINT: Stock = Stock::new("gs_spawn_point.gd", &["spawn_transform"]);
static MATCH: Stock = Stock::new("gs_match.gd", &["spawn_protection_ticks"]);
static QUEUE: Stock = Stock::new("gs_respawn_queue.gd", &["cancel"]);
static DROP: Stock = Stock::new("gs_weapon_drop_key.gd", &["reset"]);
static HOLD: Stock = Stock::new("gs_weapon_use_hold.gd", &["cancel"]);

fn stock(rule: &Stock, of: &Obj) -> bool {
    rule.extends(of) && rule.own(of) == 0
}

pub(super) fn reset_drop(game: &mut Obj, id: i64) {
    if game.has_meta("drop_keys")
        && let Some(mut key) = game
            .get_meta("drop_keys")
            .to::<VarDictionary>()
            .get(id)
            .and_then(|v| v.try_to::<Obj>().ok())
    {
        if stock(&DROP, &key) {
            if let Some(mut hold) = obj(&key, "hold") {
                if stock(&HOLD, &hold) {
                    hold.set("_down", &(-1.0).to_variant());
                    hold.set("_fired", &false.to_variant());
                    hold.set("progress", &0.0.to_variant());
                } else {
                    hold.call("cancel", &[]);
                }
            }
            key.set("_was_down", &false.to_variant());
            key.set("_holding", &false.to_variant());
            key.set("_held_id", &StringName::default().to_variant());
        } else {
            key.call("reset", &[]);
        }
    }
    if game.has_meta("drop_swallowed") {
        game.get_meta("drop_swallowed")
            .to::<VarDictionary>()
            .remove(id);
    }
}

pub(crate) fn player(game: &mut Obj, id: i64) -> Option<Obj> {
    let member = who::player_of(game, id)?;
    let key = GString::from(&id.to_string());
    reset_drop(game, id);
    let matched = obj(game, "match_node")?;
    if let Some(mut queue) = obj(&matched, "respawns") {
        if stock(&QUEUE, &queue) {
            queue.get("_waiting").to::<VarDictionary>().remove(&key);
        } else {
            queue.call("cancel", vslice![key]);
        }
    }
    let tick = who::tick(game);
    let point = crate::match_tick::spawn::choose(&matched, &key, tick, StringName::default());
    due(game, key, point, tick);
    Some(member)
}

pub(super) fn due(game: &mut Obj, key: GString, point: Option<Obj>, tick: i64) {
    if !GAME.extends(game) || GAME.own(game) & 1 != 0 {
        game.call("_on_respawn_due", vslice![key, point, tick]);
    } else {
        due_stock(game, key, point, tick);
    }
}

pub(super) fn due_stock(game: &mut Obj, key: GString, point: Option<Obj>, tick: i64) {
    let id = key.to_string().parse().unwrap_or_default();
    let Some(mut player) = who::player_of(game, id) else {
        return;
    };
    let mut at = Transform3D::new(Basis::IDENTITY, Vector3::UP);
    if let Some(mut p) = point.clone() {
        if stock(&POINT, &p) {
            let pose = p.get("global_transform").to::<Transform3D>();
            at = Transform3D::new(pose.basis.orthonormalized(), pose.origin);
        } else {
            at = p.call("spawn_transform", &[]).to();
        }
    }
    if let Some(mut stack) = obj(game, "player_stack") {
        #[cfg(feature = "spawn")]
        let choice = super::director::choose(&mut stack, id);
        #[cfg(not(feature = "spawn"))]
        let choice = stack
            .call("choose_spawn", vslice![id])
            .try_to::<Obj>()
            .ok()
            .filter(|c| flag(c, "ok"))
            .and_then(|c| obj(&c, "value"))
            .map(|c| c.get("transform").to());
        if let Some(pose) = choice {
            at = pose;
        } else if point.is_none() {
            godot_warn!("No usable spawn point for player {id}");
        }
    }
    if let Some(mut hitboxes) = obj(&player, "hitboxes") {
        hitboxes.set("enabled", &true.to_variant());
    }
    let protection = obj(game, "match_node").map_or(0, |mut m| {
        if !stock(&MATCH, &m) {
            return int(&m.call("spawn_protection_ticks", &[]));
        }
        let seconds = obj(&m, "rules").map_or(0.0, |r| num(&r, "spawn_protection_sec"));
        let rate = obj(&m, "config").map_or(0.0, |c| num(&c, "tick_rate"));
        (seconds * rate).round() as i64
    });
    if !PLAYER.extends(&player) || PLAYER.own(&player) & 1 != 0 {
        player.call("spawn", vslice![at, tick, protection]);
    } else {
        spawn(&mut player, at, tick, protection);
    }
    game.get("_spawned_tick")
        .to::<Dictionary<i64, i64>>()
        .set(id, whole(game, "_tick"));
    game.get("_protect_anchor")
        .to::<Dictionary<i64, Vector3>>()
        .remove(id);
    game.get("_fired_tick")
        .to::<Dictionary<i64, i64>>()
        .remove(id);
    if game
        .get("_round_frozen_ids")
        .to::<Dictionary<i64, bool>>()
        .contains_key(id)
    {
        who::hold(game, id, &player, false);
    }
    static FREEZE: Stock = Stock::new("fc_game_input.gd", &["round_frozen", "_sync_round_freeze"]);
    let want = if FREEZE.own(game) & 1 != 0 {
        game.call("round_frozen", &[]).booleanize()
    } else {
        asks::frozen(game)
    };
    if want != flag(game, "_round_frozen_want") {
        if FREEZE.own(game) & 2 != 0 {
            game.call("_sync_round_freeze", &[]);
        } else {
            super::game::GSSimFcTickGame {}.sync_round_freeze(game.clone());
        }
    } else if want && who::living(&mut player) {
        who::hold(game, id, &player, true);
    }
    if let Some(mut effects) = obj(game, "effects") {
        effects.call("on_spawn", vslice![id]);
    }
    if GAME.own(game) & 2 != 0 {
        game.call("_apply_loadout_deferred", vslice![id]);
    } else {
        loadout(game, id);
    }
    game.emit_signal("player_spawned", vslice![player]);
}

fn loadout(game: &mut Obj, id: i64) {
    let Some(mut player) = who::player_of(game, id) else {
        return;
    };
    if let Some(mut arsenal) = obj(&player, "arsenal") {
        static ARSENAL: Stock = Stock::new("gs_weapon_arsenal_state.gd", &["slots"]);
        let empty = if stock(&ARSENAL, &arsenal) {
            arsenal.get("_slots").to::<VarDictionary>().is_empty()
        } else {
            arsenal
                .call("slots", &[])
                .call("is_empty", &[])
                .booleanize()
        };
        if empty {
            if obj(game, "player_stack").is_some_and(|mut stack| {
                stack
                    .call("give_class_loadout", vslice![player])
                    .booleanize()
            }) {
                #[cfg(feature = "weapon")]
                super::kit::hold(&mut player, 3);
                #[cfg(not(feature = "weapon"))]
                player.call("hold", vslice![3i64]);
            } else {
                #[cfg(feature = "weapon")]
                super::kit::default_for(&mut player);
                #[cfg(not(feature = "weapon"))]
                player.call("give_default_loadout", &[]);
            }
        }
    }
    #[cfg(feature = "weapon")]
    if super::kit::bot_spawn(game, &mut player, id) {
        return;
    }
    game.call("apply_loadout", vslice![id, true]);
}

pub(super) fn spawn(player: &mut Obj, at: Transform3D, tick: i64, protection: i64) {
    let Some(mut controller) = obj(player, "controller") else {
        return;
    };
    let yaw = f64::from(at.basis.get_euler().y).to_degrees();
    crate::map_warp::teleport(&mut controller, at.origin, yaw, 0.0);
    if PLAYER.own(player) & 2 != 0 {
        player.call("_forget_drawn", &[]);
    } else {
        crate::map_warp::forget(player);
    }
    if let Some(mut health) = obj(player, "health") {
        health.set("spawn_protection_ticks", &protection.to_variant());
        reset_health(&mut health, tick, protection);
    }
    if let Some(mut arsenal) = obj(player, "arsenal") {
        arsenal.set("disabled", &false.to_variant());
    }
    player.set("global_transform", &at.to_variant());
    if let Some(mut rig) = obj(player, "weapons") {
        rig.call("on_reset", &[]);
    }
    if let Some(mut combat) = obj(player, "_combat") {
        let muzzle = who::muzzle(player);
        crate::gs_combat::set_origin(&mut combat, whole(player, "player_id"), muzzle);
    }
    if let Some(mut hull) = obj(player, "hull_world") {
        let feet =
            obj(&controller, "state").map_or(at.origin, |s| s.get("position").to::<Vector3>());
        let slot = whole(player, "hull_slot");
        let alive = who::living(player);
        if let Ok(mut world) = hull.clone().try_cast::<crate::hulls::GSSimHullWorld>() {
            let mut world = world.bind_mut();
            world.moved(slot, feet.x as f64, feet.y as f64, feet.z as f64);
            world.set_alive(slot, alive);
        } else {
            hull.call("moved", vslice![slot, feet.x, feet.y, feet.z]);
            hull.call("set_alive", vslice![slot, alive]);
        }
    }
    player.emit_signal("spawned", vslice![at]);
}

fn reset_health(health: &mut Obj, tick: i64, protection: i64) {
    static HEALTH: Stock = Stock::new("gs_health.gd", &["reset", "regen_delay_ticks"]);
    if !HEALTH.extends(health) || HEALTH.own(health) & 1 != 0 {
        health.call("reset", vslice![tick]);
        return;
    }
    let health_now = health.get("max_health");
    health.set("health", &health_now);
    health.set("armour", &0.0.to_variant());
    health.set("alive", &true.to_variant());
    health.set("damage_taken", &0.0.to_variant());
    health.set("last_fatal", &Variant::nil());
    let delay = if HEALTH.own(health) & 2 != 0 {
        int(&health.call("regen_delay_ticks", &[]))
    } else {
        (num(health, "regen_delay_sec") * num(health, "_tick_rate")).round() as i64
    };
    health.set("last_damage_tick", &(tick - delay - 1).to_variant());
    let until = if protection > 0 {
        tick + protection - 1
    } else {
        -1
    };
    health.set("invulnerable_until_tick", &until.to_variant());
    health.emit_signal("armour_changed", vslice![0.0]);
}
