//! Effects awarded on an FC kill. Apply the manager's stacking and expiry rules before sending its callbacks.
use super::aggregate;
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::prelude::*;

type Obj = Gd<Object>;
static EFFECTS: Stock = Stock::new("fc_effects.gd", &["apply"]);
static MANAGER: Stock = Stock::new(
    "gs_effect_manager.gd",
    &[
        "apply",
        "state_of",
        "_reapply",
        "_remove_tagged",
        "_note_due",
    ],
);
static STATE: Stock = Stock::new("gs_effect_state.gd", &["is_immune_to", "find", "count"]);
static INSTANCE: Stock = Stock::new("gs_effect_instance.gd", &["refresh", "extend"]);
static DEF: Stock = Stock::new("gs_effect_def.gd", &["has_tag", "is_periodic"]);

pub(crate) fn reward(effects: &mut Obj, name: &str, entity: i64) {
    let id = StringName::from(name);
    if !EFFECTS.extends(effects) || EFFECTS.own(effects) != 0 {
        effects.call("apply", &vslice![id, entity]);
        return;
    }
    let Some(mut manager) = obj(effects, "manager") else {
        return;
    };
    if !MANAGER.extends(&manager) || MANAGER.own(&manager) != 0 {
        manager.call("apply", &vslice![id, entity, 0]);
        return;
    }
    give(&mut manager, id, entity, 0);
}

fn state(manager: &Obj, entity: i64) -> Option<Obj> {
    let mut states = manager.get("_states").to::<VarDictionary>();
    if let Some(state) = states.get(entity) {
        return state.try_to().ok();
    }
    let state = crate::fc_tick::global("GSEffectState")?
        .call("new", &vslice![entity])
        .try_to::<Obj>()
        .ok()?;
    states.set(entity, &state);
    Some(state)
}

fn cure(manager: &mut Obj, state: &Obj, instances: &mut AnyArray, tag: &GString, entity: i64) {
    let before = instances.len();
    for i in (0..before).rev() {
        let Ok(inst) = instances.at(i).try_to::<Obj>() else {
            continue;
        };
        let Some(mut def) = obj(&inst, "def") else {
            continue;
        };
        let has = if !DEF.extends(&def) || DEF.own(&def) & 1 != 0 {
            def.call("has_tag", &vslice![tag]).booleanize()
        } else {
            def.get("tags")
                .to::<PackedStringArray>()
                .as_slice()
                .contains(tag)
        };
        if has {
            instances.remove(i);
            manager.emit_signal(
                "removed",
                &vslice![entity, aggregate::id(&inst), StringName::from("cured")],
            );
        }
    }
    if before != instances.len() {
        aggregate::recompute(manager, state.to_variant());
    }
}

fn give(manager: &mut Obj, id: StringName, entity: i64, source: i64) -> Option<()> {
    if !manager.get("authoritative").booleanize() {
        return None;
    }
    let def = manager
        .get("_defs")
        .to::<VarDictionary>()
        .get(&id)?
        .try_to::<Obj>()
        .ok()?;
    let state = state(manager, entity)?;
    if !STATE.extends(&state) || STATE.own(&state) != 0 || !DEF.extends(&def) || DEF.own(&def) != 0
    {
        manager.call("apply", &vslice![id, entity, source]);
        return None;
    }
    let immune = state.get("_immune").to::<VarDictionary>();
    if def
        .get("tags")
        .to::<PackedStringArray>()
        .as_slice()
        .iter()
        .any(|tag| immune.contains_key(tag))
    {
        return None;
    }
    let mut instances = state.get("instances").to::<AnyArray>();
    for tag in def.get("cures").to::<PackedStringArray>().as_slice() {
        cure(manager, &state, &mut instances, tag, entity);
    }
    let tick = manager.get("_tick").to::<i64>();
    let rules = obj(manager, "rules")?;
    let stacking = def.get("stacking").to::<i64>();
    let duration = def.get("duration_ticks").to::<i64>();
    let instance = instances
        .iter_shared()
        .filter_map(|v| v.try_to::<Obj>().ok())
        .find(|inst| {
            aggregate::id(inst) == id.to_variant()
                && (!def.get("per_source").booleanize() || inst.get("source").to::<i64>() == source)
        });
    let mut changed = false;
    let inst = if let Some(mut inst) = instance {
        if stacking == 3 {
            return None;
        }
        if !INSTANCE.extends(&inst) || INSTANCE.own(&inst) != 0 {
            inst.call(
                if stacking == 1 { "extend" } else { "refresh" },
                &vslice![tick],
            );
        } else if stacking == 1 {
            let expires = inst.get("expires_at").to::<i64>();
            if duration > 0 {
                let limit = def.get("max_duration_ticks").to::<i64>();
                let mut until = if expires < 0 {
                    tick + duration
                } else {
                    expires + duration
                };
                if expires >= 0 && limit > 0 {
                    until = until.min(tick + limit);
                }
                inst.set("expires_at", &until.to_variant());
            }
        } else {
            inst.set("applied_at", &tick.to_variant());
            if duration > 0 {
                inst.set("expires_at", &(tick + duration).to_variant());
            }
        }
        let stacks = inst.get("stacks").to::<i64>();
        if stacking == 2
            && rules.get("allow_stacking").booleanize()
            && stacks < def.get("max_stacks").to::<i64>()
        {
            inst.set("stacks", &(stacks + 1).to_variant());
            changed = true;
        }
        inst
    } else {
        let cap = rules.get("max_per_entity").to::<i64>();
        if cap > 0 && instances.len() as i64 >= cap {
            return None;
        }
        let mut inst = crate::fc_tick::global("GSEffectInstance")?
            .call("new", &[])
            .try_to::<Obj>()
            .ok()?;
        inst.set("def", &def.to_variant());
        inst.set("source", &source.to_variant());
        inst.set("applied_at", &tick.to_variant());
        let expires = if duration > 0 { tick + duration } else { -1 };
        inst.set("expires_at", &expires.to_variant());
        let interval = def.get("tick_interval").to::<i64>().max(1);
        inst.set("next_periodic", &(tick + interval).to_variant());
        instances.push(&inst.to_variant());
        changed = true;
        inst
    };
    let mut due = manager.get("_next_due").to::<i64>();
    let expires = inst.get("expires_at").to::<i64>();
    if expires >= 0 {
        due = due.min(expires);
    }
    if num(&def, "damage_per_tick") > 0.0 || num(&def, "heal_per_tick") > 0.0 {
        due = due.min(inst.get("next_periodic").to::<i64>());
    }
    manager.set("_next_due", &due.to_variant());
    if changed {
        aggregate::recompute(manager, state.to_variant());
    }
    manager.emit_signal("applied", &vslice![entity, id, source, inst.get("stacks")]);
    Some(())
}
