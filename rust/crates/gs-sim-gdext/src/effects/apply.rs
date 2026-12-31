//! The rules of putting an effect on an entity and of taking off what a tag, a death or a round clears.
use super::aggregate;
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use std::cell::RefCell;

type Obj = Gd<Object>;
#[cfg(feature = "motor")]
static EFFECTS: Stock = Stock::new("fc_effects.gd", &["apply"]);
static MANAGER: Stock = Stock::new("gs_effect_manager.gd", &["apply", "state_of"]);
static DEF: Stock = Stock::new("gs_effect_def.gd", &["has_tag", "is_periodic"]);

/// Why an effect was not put on, as `GSEffectManager.apply` words it.
pub(super) const MIRROR: i64 = 1;
pub(super) const UNKNOWN: i64 = 2;
pub(super) const IMMUNE: i64 = 3;
pub(super) const IGNORED: i64 = 4;
pub(super) const FULL: i64 = 5;

const EXTEND: i64 = 1;
const STACK: i64 = 2;
const IGNORE: i64 = 3;

/// An effect awarded on an FC kill.
#[cfg(feature = "motor")]
pub(crate) fn reward(effects: &mut Obj, name: &str, entity: i64) {
    let id = StringName::from(name);
    if !EFFECTS.extends(effects) || EFFECTS.own(effects) != 0 {
        effects.call("apply", &vslice![id, entity]);
        return;
    }
    let Some(mut manager) = obj(effects, "manager") else {
        return;
    };
    if !MANAGER.extends(&manager) || MANAGER.own(&manager) & 1 != 0 {
        manager.call("apply", &vslice![id, entity, 0]);
        return;
    }
    // A refusal is the rule at work: nobody reads it here.
    let _ = give(&mut manager, &id, entity, 0);
}

/// A new object of the addon's class `name`; the script is looked up once a thread.
fn made(name: &'static str, args: &[Variant]) -> Option<Obj> {
    thread_local! {
        static SCRIPTS: RefCell<Vec<(&'static str, Obj)>> = const { RefCell::new(Vec::new()) };
    }
    let known = SCRIPTS.with_borrow(|all| all.iter().find(|s| s.0 == name).map(|s| s.1.clone()));
    let mut script = match known {
        Some(script) => script,
        None => {
            let script = crate::zz_tick::global(name)?;
            SCRIPTS.with_borrow_mut(|all| all.push((name, script.clone())));
            script
        }
    };
    script.call("new", args).try_to().ok()
}

fn state(manager: &mut Obj, entity: i64) -> Option<Obj> {
    if MANAGER.own(manager) & 2 != 0 {
        return manager.call("state_of", &vslice![entity]).try_to().ok();
    }
    let states = manager.get("_states");
    // Typed in the script: read as any dictionary and written through the engine.
    if let Some(state) = states.to::<AnyDictionary>().get(entity) {
        return state.try_to().ok();
    }
    let state = made("GSEffectState", &vslice![entity])?;
    states.call("set", &vslice![entity, state]);
    Some(state)
}

fn tagged(def: &Obj, tag: &GString) -> bool {
    if !DEF.extends(def) || DEF.own(def) & 1 != 0 {
        return def.clone().call("has_tag", &vslice![tag]).booleanize();
    }
    def.get("tags")
        .to::<PackedStringArray>()
        .as_slice()
        .contains(tag)
}

fn periodic(def: &Obj) -> bool {
    if !DEF.extends(def) || DEF.own(def) & 2 != 0 {
        return def.clone().call("is_periodic", &[]).booleanize();
    }
    num(def, "damage_per_tick") > 0.0 || num(def, "heal_per_tick") > 0.0
}

/// Takes off every instance `goes` answers true for, newest first, one `removed` each. How many went.
fn strip(
    manager: &mut Obj,
    state: &Obj,
    reason: &StringName,
    goes: impl Fn(Option<&Obj>) -> bool,
) -> i64 {
    let mut instances = state.get("instances").to::<AnyArray>();
    let entity = state.get("entity");
    let mut taken = 0;
    for i in (0..instances.len()).rev() {
        // A listener of an earlier one may have taken others off.
        let Some(Ok(inst)) = instances.get(i).map(|v| v.try_to::<Obj>()) else {
            continue;
        };
        if !goes(obj(&inst, "def").as_ref()) {
            continue;
        }
        instances.remove(i);
        taken += 1;
        manager.emit_signal(
            "removed",
            &vslice![entity, aggregate::id(&inst), reason],
        );
    }
    taken
}

/// Everything with `tag` comes off.
pub(super) fn cleanse(manager: &mut Obj, state: &Obj, tag: &GString, reason: &StringName) -> i64 {
    let taken = strip(manager, state, reason, |def| {
        def.is_some_and(|def| tagged(def, tag))
    });
    if taken > 0 {
        aggregate::recompute(manager, state.to_variant());
    }
    taken
}

/// Everything whose definition does not say it outlives this: `flag` is `clear_on_death` or `clear_on_round`.
pub(super) fn clear_marked(manager: &mut Obj, state: &Obj, flag: &str, reason: &StringName) {
    strip(manager, state, reason, |def| {
        def.is_none_or(|def| def.get(flag).booleanize())
    });
    aggregate::recompute(manager, state.to_variant());
}

/// Keeps the manager's `_next_due` at or before the tick `inst` next expires or pulses on.
pub(super) fn note_due(manager: &mut Obj, inst: &Obj) {
    let mut due = manager.get("_next_due").to::<i64>();
    let expires = inst.get("expires_at").to::<i64>();
    if expires >= 0 {
        due = due.min(expires);
    }
    if obj(inst, "def").is_some_and(|def| periodic(&def)) {
        due = due.min(inst.get("next_periodic").to::<i64>());
    }
    manager.set("_next_due", &due.to_variant());
}

/// The same effect again on an entity that carries it: its clock is put back to full, or longer by one duration up to the
/// definition's ceiling.
fn again(inst: &mut Obj, def: &Obj, stacking: i64, tick: i64) {
    let duration = def.get("duration_ticks").to::<i64>();
    if stacking != EXTEND {
        inst.set("applied_at", &tick.to_variant());
        if duration > 0 {
            inst.set("expires_at", &(tick + duration).to_variant());
        }
        return;
    }
    if duration <= 0 {
        return;
    }
    let expires = inst.get("expires_at").to::<i64>();
    let mut until = tick + duration;
    if expires >= 0 {
        until = expires + duration;
        let limit = def.get("max_duration_ticks").to::<i64>();
        if limit > 0 {
            until = until.min(tick + limit);
        }
    }
    inst.set("expires_at", &until.to_variant());
}

/// The stock `apply`: the instance now on `entity`, or why there is none.
pub(super) fn give(
    manager: &mut Obj,
    id: &StringName,
    entity: i64,
    source: i64,
) -> Result<Obj, i64> {
    if !manager.get("authoritative").booleanize() {
        return Err(MIRROR);
    }
    let def = manager
        .get("_defs")
        .to::<VarDictionary>()
        .get(id)
        .and_then(|def| def.try_to::<Obj>().ok())
        .ok_or(UNKNOWN)?;
    let state = state(manager, entity).ok_or(UNKNOWN)?;
    let immune = state.get("_immune").to::<VarDictionary>();
    let tags = def.get("tags").to::<PackedStringArray>();
    if tags.as_slice().iter().any(|tag| immune.contains_key(tag)) {
        return Err(IMMUNE);
    }
    // Before the cap: an effect that cures fire and is refused for being one too many would leave the fire burning.
    let cured = StringName::from("cured");
    for tag in def.get("cures").to::<PackedStringArray>().as_slice() {
        cleanse(manager, &state, tag, &cured);
    }
    let tick = manager.get("_tick").to::<i64>();
    let rules = obj(manager, "rules").ok_or(UNKNOWN)?;
    let instances = state.get("instances");
    let list = instances.to::<AnyArray>();
    let own_only = def.get("per_source").booleanize() && source >= 0;
    let existing = list
        .iter_shared()
        .filter_map(|v| v.try_to::<Obj>().ok())
        .find(|inst| {
            aggregate::id(inst) == id.to_variant()
                && (!own_only || inst.get("source").to::<i64>() == source)
        });
    let (inst, changed) = if let Some(mut inst) = existing {
        let stacking = def.get("stacking").to::<i64>();
        if stacking == IGNORE {
            return Err(IGNORED);
        }
        let stacks = inst.get("stacks").to::<i64>();
        let grows = stacking == STACK
            && rules.get("allow_stacking").booleanize()
            && stacks < def.get("max_stacks").to::<i64>();
        again(&mut inst, &def, stacking, tick);
        if grows {
            inst.set("stacks", &(stacks + 1).to_variant());
        }
        (inst, grows)
    } else {
        let cap = rules.get("max_per_entity").to::<i64>();
        if cap > 0 && list.len() as i64 >= cap {
            return Err(FULL);
        }
        let mut inst = made("GSEffectInstance", &[]).ok_or(UNKNOWN)?;
        let duration = def.get("duration_ticks").to::<i64>();
        let expires = if duration > 0 { tick + duration } else { -1 };
        let interval = def.get("tick_interval").to::<i64>().max(1);
        inst.set("def", &def.to_variant());
        inst.set("source", &source.to_variant());
        inst.set("applied_at", &tick.to_variant());
        inst.set("expires_at", &expires.to_variant());
        inst.set("next_periodic", &(tick + interval).to_variant());
        instances.call("append", &[inst.to_variant()]);
        (inst, true)
    };
    note_due(manager, &inst);
    if changed {
        aggregate::recompute(manager, state.to_variant());
    }
    manager.emit_signal("applied", &vslice![entity, id, source, inst.get("stacks")]);
    Ok(inst)
}
