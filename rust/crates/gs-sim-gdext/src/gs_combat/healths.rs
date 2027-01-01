//! `GSSimHealths`: regeneration of every `GSHealth` a manager or a game holds, and where the server says each of a
//! game's players stands, one call a tick.

use godot::builtin::{AnyDictionary, Dictionary};
use godot::prelude::*;

use crate::names::{held, names, read, write};
use crate::stock::Stock;

names!(Keys {
    alive,
    by_key = "_by_key",
    controller,
    healed,
    health,
    id_for_key,
    last_damage_tick,
    max_health,
    origins = "_origins",
    position,
    regen_ceiling,
    regen_delay_sec,
    regen_delay_ticks,
    regen_per_second,
    set_origin = "set_authoritative_origin",
    state,
    tick,
    tick_rate = "_tick_rate",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

const TICK: u32 = 1;
const DELAY: u32 = 2;
static HEALTHS: Stock = Stock::new("gs_health.gd", &["tick", "regen_delay_ticks"]);
static COMBATS: Stock = Stock::new("gs_combat_base.gd", &["set_authoritative_origin"]);
static TABLES: Stock = Stock::new("gs_entity_table.gd", &["id_for_key"]);

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimHealths {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimHealths {
    /// Regenerates every health in `healths` (any key to `GSHealth`) by one tick. A health whose class overrides `tick`
    /// is ticked by it.
    #[func]
    fn tick(&self, healths: AnyDictionary, tick: i64, delta: f64) {
        crate::calls::hit("GSSimHealths.tick");
        tick_all(healths, tick, delta);
    }

    /// One health's tick, asked by the stock `tick` itself.
    #[func]
    fn tick_one(&self, health: Gd<Object>, tick: i64, delta: f64) {
        let _entered = crate::stock::entered(&health, "tick");
        crate::calls::hit("GSSimHealths.tick_one");
        let mut health = health;
        KEYS.with(|k| step(k, &mut health, tick, delta, true));
    }

    /// Ticks every health in `healths` (player key to `GSHealth`) and tells `combat` where that player's movement state in
    /// `players` stands, under the id `table` (a `GSEntityTable`) has for the key.
    #[func]
    pub(crate) fn tick_players(
        &self,
        healths: AnyDictionary,
        players: AnyDictionary,
        combat: Gd<Object>,
        table: Gd<Object>,
        tick: i64,
        delta: f64,
    ) {
        crate::calls::hit("GSSimHealths.tick_players");
        let (mut combat, mut table) = (combat, table);
        KEYS.with(|k| {
            let ids =
                (TABLES.own(&table) == 0).then(|| crate::any_dict::element(&table.get(&k.by_key)));
            let mut origins = (COMBATS.own(&combat) == 0)
                .then(|| {
                    combat
                        .get(&k.origins)
                        .try_to::<Dictionary<i64, Vector3>>()
                        .ok()
                })
                .flatten();
            for (key, mut health) in living(&healths) {
                step(k, &mut health, tick, delta, false);
                let Some(at) = players.get(&key).and_then(|p| stands(k, &p)) else {
                    continue;
                };
                let id = match &ids {
                    Some(ids) => ids.get(&key).and_then(|id| id.try_to::<i64>().ok()),
                    None => table.call(&k.id_for_key, &[key]).try_to::<i64>().ok(),
                }
                .unwrap_or(0);
                match &mut origins {
                    Some(origins) => origins.set(id, at),
                    None => {
                        combat.call(&k.set_origin, &[id.to_variant(), at.to_variant()]);
                    }
                }
            }
        });
    }
}

/// `GSCombatManager.tick`, unless its class has another.
pub(crate) fn tick_manager(combat: &mut Gd<Object>, tick: i64, delta: f64) {
    static COMBAT: crate::stock::Stock =
        crate::stock::Stock::new("gs_combat_manager.gd", &["tick"]);
    if COMBAT.extends(combat)
        && COMBAT.own(combat) == 0
        && let Ok(healths) = combat.get("_healths").try_to()
    {
        tick_all(healths, tick, delta);
    } else {
        combat.call("tick", &[tick.to_variant(), delta.to_variant()]);
    }
}

/// The healths of `healths` that are still there. Collected first: a `healed` listener may take one out.
pub(crate) fn tick_all(healths: AnyDictionary, tick: i64, delta: f64) {
    KEYS.with(|k| {
        for (_, mut health) in living(&healths) {
            step(k, &mut health, tick, delta, false);
        }
    });
}

fn living(healths: &AnyDictionary) -> Vec<(Variant, Gd<Object>)> {
    healths
        .iter_shared()
        .filter_map(|(key, value)| Some((key, live(&value)?)))
        .collect()
}

fn live(value: &Variant) -> Option<Gd<Object>> {
    value
        .try_to::<Gd<Object>>()
        .ok()
        .filter(Gd::is_instance_valid)
}

/// Where the movement state of `player` stands; None without a controller or a state.
fn stands(k: &Keys, player: &Variant) -> Option<Vector3> {
    let controller = held::<Object>(&live(player)?, &k.controller)?;
    let state = held::<Object>(&controller, &k.state)?;
    state.get(&k.position).try_to().ok()
}

/// `GSHealth.tick`: `stock` when the stock method is the one asking, so an override that calls it does not come back.
fn step(k: &Keys, health: &mut Gd<Object>, tick: i64, delta: f64, stock: bool) {
    if !health.is_instance_valid() {
        return;
    }
    let own = HEALTHS.own(health);
    if !stock && own & TICK != 0 {
        health.call(&k.tick, &[tick.to_variant(), delta.to_variant()]);
        return;
    }
    let per_second: f64 = read(health, &k.regen_per_second);
    if per_second <= 0.0 || !read::<bool>(health, &k.alive) {
        return;
    }
    let delay = if own & DELAY != 0 {
        health
            .call(&k.regen_delay_ticks, &[])
            .try_to_relaxed::<i64>()
            .unwrap_or(0)
    } else {
        delay_ticks(read(health, &k.regen_delay_sec), read(health, &k.tick_rate))
    };
    if tick - read::<i64>(health, &k.last_damage_tick) < delay {
        return;
    }
    let cap: f64 = read(health, &k.regen_ceiling);
    let ceiling = if cap > 0.0 {
        cap
    } else {
        read(health, &k.max_health)
    };
    let before: f64 = read(health, &k.health);
    if before >= ceiling {
        return;
    }
    write(health, &k.health, ceiling.min(before + per_second * delta));
    let now: f64 = read(health, &k.health);
    if now > before {
        health.emit_signal(
            &k.healed,
            &[(now - before).to_variant(), 0_i64.to_variant()],
        );
    }
}

/// `GSHealth.regen_delay_ticks`.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)] // what the script's conversions do
fn delay_ticks(seconds: f64, rate: i64) -> i64 {
    (seconds * rate as f64).round() as i64
}

pub(crate) fn heal(health: &mut Gd<Object>, amount: f64, source: i64) {
    static HEALTH: Stock = Stock::new("gs_health.gd", &["heal"]);
    if !HEALTH.extends(health) || HEALTH.own(health) != 0 {
        health.call("heal", &[amount.to_variant(), source.to_variant()]);
        return;
    }
    if !health.get("alive").booleanize() || amount <= 0.0 {
        return;
    }
    let value = |name: &str| health.get(name).try_to_relaxed::<f64>().unwrap_or_default();
    let current = value("health");
    let landed = amount.min(value("max_health").max(value("overheal_cap")) - current);
    if landed > 0.0 {
        health.set("health", &(current + landed).to_variant());
        health.emit_signal("healed", &[landed.to_variant(), source.to_variant()]);
    }
}

pub(crate) fn armour(health: &mut Gd<Object>, amount: f64) {
    static HEALTH: Stock = Stock::new("gs_health.gd", &["add_armour"]);
    if !HEALTH.extends(health) || HEALTH.own(health) != 0 {
        health.call("add_armour", vslice![amount]);
        return;
    }
    if !health.get("alive").booleanize() || amount <= 0.0 {
        return;
    }
    let current = health.get("armour").to::<f64>();
    let landed = amount.min(health.get("max_armour").to::<f64>() - current);
    if landed > 0.0 {
        let next = (current + landed).to_variant();
        health.set("armour", &next);
        health.emit_signal("armour_changed", &[next]);
    }
}
