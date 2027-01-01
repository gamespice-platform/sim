//! Direct damage from a map, a landing, or another game rule. The same
//! health, immunity and death decisions apply as for damage from a shot.

use crate::any_dict::AnyPush as _;
use super::resolve::{DAMAGE, GSSimCombatShots};
use crate::stock::Stock;
use godot::classes::GDScript;
use godot::prelude::*;

type Obj = Gd<Object>;
static MANAGER: Stock = Stock::new("gs_combat_manager.gd", &["apply_damage"]);
static BASE: Stock = Stock::new("gs_combat_base.gd", &["damage_type"]);

pub(crate) fn kind(manager: &mut Obj, id: StringName) -> Variant {
    if BASE.own(manager) != 0 || !BASE.extends(manager) {
        return manager.call("damage_type", &[id.to_variant()]);
    }
    let types = manager.get("damage_types").to::<VarDictionary>();
    let selected = types.get(&id).unwrap_or_default();
    if !selected.is_nil() {
        return selected;
    }
    let Some(config) = manager.get("config").try_to::<Obj>().ok() else {
        return Variant::nil();
    };
    types
        .get(&config.get("default_damage_type"))
        .unwrap_or_default()
}

pub(crate) fn make(by: i64, to: i64, amount: f64, kind: Variant) -> Option<Obj> {
    let mut script = godot::tools::try_load::<GDScript>(DAMAGE).ok()?;
    let mut damage = script.call("new", &[]).try_to::<Obj>().ok()?;
    damage.set("attacker", &by.to_variant());
    damage.set("victim", &to.to_variant());
    damage.set("base_amount", &amount.to_variant());
    damage.set("amount", &amount.to_variant());
    damage.set("type", &kind);
    Some(damage)
}

pub(crate) fn apply(manager: &mut Obj, damage: Obj) {
    if MANAGER.own(manager) != 0 || !MANAGER.extends(manager) {
        manager.call("apply_damage", &[damage.to_variant()]);
    } else if let Ok(shots) = manager.get("_shots").try_to::<Gd<GSSimCombatShots>>() {
        shots.bind().apply_damage(manager.clone(), damage);
    }
}

pub(crate) fn world(manager: &mut Obj, to: i64, amount: f64, tick: i64) {
    let kind = kind(manager, "world".into());
    if let Some(mut damage) = make(0, to, amount, kind) {
        damage.set("tick", &tick.to_variant());
        apply(manager, damage);
    }
}

#[godot_api(secondary)]
impl GSSimCombatShots {
    #[func]
    fn make_damage(by: i64, to: i64, amount: f64, kind: Variant) -> Option<Obj> {
        make(by, to, amount, kind)
    }
}

pub(crate) fn rate(health: &mut Obj, rate: i64) {
    static HEALTH: Stock = Stock::new("gs_health.gd", &["set_tick_rate"]);
    if !HEALTH.extends(health) || HEALTH.own(health) != 0 {
        health.call("set_tick_rate", vslice![rate]);
        return;
    }
    let rate = rate.max(1);
    if health.get("_tick_rate").to::<i64>() == rate {
        return;
    }
    health.set("_tick_rate", &rate.to_variant());
    let guard_revision = (health.get("guard_revision").to::<i64>() + 1).to_variant();
    health.set(
        "guard_revision",
        &guard_revision,
    );
    health.emit_signal("regen_changed", &[]);
}

pub(crate) fn register(manager: &mut Obj, id: i64, owner: &Obj, set: &mut Obj, health: &Obj) {
    static COMBAT: Stock = Stock::new(
        "gs_combat_base.gd",
        &["register_hitboxes", "_rebuild_set_list", "register_health"],
    );
    let own = COMBAT.own(manager);
    set.set("_manager", &manager.to_variant());
    if !COMBAT.extends(manager) || own & 1 != 0 {
        manager.call("register_hitboxes", vslice![*set, id]);
    } else {
        manager.get("_sets").call("set", vslice![id, *set]);
        manager
            .get("_owner_ids")
            .call("set", vslice![owner.instance_id().to_i64(), id]);
        rebuild(manager, own);
    }
    if !COMBAT.extends(manager) || own & 4 != 0 {
        manager.call("register_health", vslice![id, *health]);
    } else {
        manager.get("_healths").call("set", vslice![id, *health]);
        let revision = manager.get("healths_revision").to::<i64>() + 1;
        manager.set("healths_revision", &revision.to_variant());
        if let Some(config) = crate::game_frame::obj(manager, "config") {
            rate(&mut health.clone(), config.get("tick_rate").to());
        }
    }
}

pub(crate) fn forget(manager: &mut Obj, id: i64) {
    static MANAGER: Stock = Stock::new("gs_combat_base.gd", &["forget", "_rebuild_set_list"]);
    if !MANAGER.extends(manager) || MANAGER.own(manager) & 1 != 0 {
        manager.call("forget", vslice![id]);
        return;
    }
    let mut owners = manager
        .get("_owner_ids")
        .to::<godot::builtin::AnyDictionary>();
    for key in owners.keys_array().iter_shared() {
        if owners
            .get(&key)
            .is_some_and(|v| v.try_to::<i64>().ok() == Some(id))
        {
            owners.remove(&key);
        }
    }
    let mut sets = manager.get("_sets").to::<godot::builtin::AnyDictionary>();
    sets.remove(id);
    manager
        .get("_healths")
        .to::<godot::builtin::AnyDictionary>()
        .remove(id);
    let revision = manager.get("healths_revision").to::<i64>() + 1;
    manager.set("healths_revision", &revision.to_variant());
    manager
        .get("_origins")
        .to::<godot::builtin::AnyDictionary>()
        .remove(id);
    if let Some(mut limiter) = crate::game_frame::obj(manager, "_shot_limiter") {
        static LIMIT: Stock = Stock::new("gs_rate_limiter.gd", &["reset"]);
        if LIMIT.extends(&limiter) && LIMIT.own(&limiter) == 0 {
            limiter
                .get("_buckets")
                .to::<godot::builtin::AnyDictionary>()
                .remove(id);
        } else {
            limiter.call("reset", vslice![id]);
        }
    }
    rebuild(manager, MANAGER.own(manager));
}

fn rebuild(manager: &mut Obj, hooks: u32) {
    if hooks & 2 != 0 {
        manager.call("_rebuild_set_list", &[]);
        return;
    }
    let revision = manager.get("sets_revision").to::<i64>() + 1;
    manager.set("sets_revision", &revision.to_variant());
    let mut list = manager.get("_set_list").to::<godot::builtin::AnyArray>();
    list.clear();
    let sets = manager.get("_sets").to::<godot::builtin::AnyDictionary>();
    for node in sets.values_array().iter_shared() {
        if node
            .try_to::<Obj>()
            .is_ok_and(|obj| obj.is_instance_valid())
        {
            list.push(&node);
        }
    }
}
