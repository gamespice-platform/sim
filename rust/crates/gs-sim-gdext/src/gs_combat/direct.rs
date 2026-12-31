//! Direct damage from a map, a landing, or another game rule. The same
//! health, immunity and death decisions apply as for damage from a shot.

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
    if MANAGER.own(manager) & 2 != 0 {
        manager.call("_rebuild_set_list", &[]);
        return;
    }
    let revision = manager.get("sets_revision").to::<i64>() + 1;
    manager.set("sets_revision", &revision.to_variant());
    let mut list = manager.get("_set_list").to::<godot::builtin::AnyArray>();
    list.clear();
    for node in sets.values_array().iter_shared() {
        if node
            .try_to::<Obj>()
            .is_ok_and(|obj| obj.is_instance_valid())
        {
            list.push(&node);
        }
    }
}
