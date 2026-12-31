//! Cached effect scales and flags. Rebuild only on changes to the set of instances.
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

type Obj = Gd<Object>;
static MANAGER: Stock = Stock::new("gs_effect_manager.gd", &["remove", "_recompute"]);
static STATE: Stock = Stock::new("gs_effect_state.gd", &["recompute"]);
static INSTANCE: Stock = Stock::new("gs_effect_instance.gd", &["id"]);

pub(super) fn id(instance: &Obj) -> Variant {
    if !INSTANCE.extends(instance) || INSTANCE.own(instance) != 0 {
        return instance.clone().call("id", &[]);
    }
    instance
        .get("def")
        .try_to::<Obj>()
        .map_or_else(|_| StringName::default().to_variant(), |def| def.get("id"))
}

/// An expiry or a removal commits the full aggregate before telling listeners.
pub(super) fn recompute(manager: &mut Obj, state: Variant) {
    let Ok(mut state) = state.try_to::<Obj>() else {
        return;
    };
    if !MANAGER.extends(manager) || MANAGER.own(manager) & 2 != 0 {
        manager.call("_recompute", &vslice![state]);
        return;
    }
    committed(manager, &mut state);
}

/// The stock `_recompute`: the aggregate again, then the listeners. The script's own method forwards here, so this never
/// asks for it.
pub(super) fn committed(manager: &mut Obj, state: &mut Obj) {
    if STATE.extends(state) && STATE.own(state) == 0 {
        stock(state);
    } else {
        state.call("recompute", &[]);
    }
    manager.emit_signal("scales_changed", &[state.get("entity")]);
}

/// Scales and flags multiply and combine over every instance, stacks included: two 0.5 slows are 0.25, never zero.
pub(super) fn stock(state: &mut Obj) {
    const SCALES: [(&str, &str); 5] = [
        ("_damage_taken", "damage_taken_scale"),
        ("_damage_dealt", "damage_dealt_scale"),
        ("_move_speed", "move_speed_scale"),
        ("_jump", "jump_scale"),
        ("_fire_rate", "fire_rate_scale"),
    ];
    const FLAGS: [(&str, &str); 6] = [
        ("_invulnerable", "invulnerable"),
        ("_no_attack", "no_attack"),
        ("_no_move", "no_move"),
        ("_no_jump", "no_jump"),
        ("_no_capture", "no_capture"),
        ("_ignores_falloff", "ignores_falloff"),
    ];
    let mut scales = [1.0f64; SCALES.len()];
    let mut flags = [false; FLAGS.len()];
    let mut immune = state.get("_immune").to::<VarDictionary>();
    immune.clear();
    let instances = state.get("instances").to::<AnyArray>();
    for instance in instances
        .iter_shared()
        .filter_map(|v| v.try_to::<Obj>().ok())
    {
        let Ok(def) = instance.get("def").try_to::<Obj>() else {
            continue;
        };
        let stacks = instance.get("stacks").to::<i64>().max(1) as f64;
        for (value, (_, name)) in scales.iter_mut().zip(SCALES) {
            *value *= def.get(name).to::<f64>().powf(stacks);
        }
        for (value, (_, name)) in flags.iter_mut().zip(FLAGS) {
            *value |= def.get(name).booleanize();
        }
        for tag in def.get("immune_to").to::<PackedStringArray>().as_slice() {
            immune.set(tag, true);
        }
    }
    for (value, (field, _)) in scales.into_iter().zip(SCALES) {
        state.set(field, &value.to_variant());
    }
    for (value, (field, _)) in flags.into_iter().zip(FLAGS) {
        state.set(field, &value.to_variant());
    }
}

/// Remove all sources of one named effect. The caller does not retain a GSResult.
pub(crate) fn remove(manager: &mut Obj, name: &StringName, entity: i64) {
    if !MANAGER.extends(manager) || MANAGER.own(manager) & 1 != 0 {
        manager.call("remove", &vslice![name, entity]);
        return;
    }
    take(manager, name, entity, -1);
}

/// The stock `remove`: how many of `name` were taken off, those of `source` only when it is not negative; -1 for an
/// entity that never had an effect.
pub(super) fn take(manager: &mut Obj, name: &StringName, entity: i64, source: i64) -> i64 {
    let Some(state) = manager.get("_states").to::<AnyDictionary>().get(entity) else {
        return -1;
    };
    let Ok(of) = state.try_to::<Obj>() else {
        return -1;
    };
    let mut list = of.get("instances").to::<AnyArray>();
    let before = list.len();
    for i in (0..before).rev() {
        if let Ok(instance) = list.at(i).try_to::<Obj>()
            && id(&instance) == name.to_variant()
            && (source < 0 || instance.get("source").to::<i64>() == source)
        {
            list.remove(i);
        }
    }
    let taken = (before - list.len()) as i64;
    if taken > 0 {
        recompute(manager, state);
        manager.emit_signal(
            "removed",
            &vslice![entity, name, StringName::from("removed")],
        );
    }
    taken
}
