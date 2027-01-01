//! Inventory hand-offs on weapon pickups and drops.
use super::{arsenal::GSSimArsenalTurn, carry, lanes};
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::prelude::*;
type Obj = Gd<Object>;

static ARSENAL: Stock = Stock::new(
    "gs_weapon_arsenal.gd",
    &[
        "give",
        "_behaviour_for",
        "drop_current",
        "drop_from_slot",
        "apply_dropped",
        "bring_to_hand",
        "take",
        "weapons_in",
        "slot_capacity",
        "_shelf_of",
        "_shelf_has",
        "_shelf_drop",
        "current",
        "carried_weight",
        "capacity",
    ],
);
static SLOT: Stock = Stock::new("gs_weapon_slot.gd", &["id"]);
static CATALOGUE: Stock = Stock::new(
    "gs_weapon_catalogue.gd",
    &["get_def", "_ensure_indexed", "instantiate", "_script_for"],
);
static AMMO: Stock = Stock::new(
    "gs_weapon_ammo.gd",
    &["cap", "count", "set_cap", "take", "add", "_bump"],
);
static DEF: Stock = Stock::new("gs_weapon_def.gd", &["reserve_cap"]);
static FIT: Stock = Stock::new("gs_weapon_fitting.gd", &["is_empty", "to_dictionary"]);

fn custom(arsenal: &Obj, mask: u32) -> bool {
    !ARSENAL.extends(arsenal) || ARSENAL.own(arsenal) & mask != 0
}

pub(crate) fn slot_id(slot: &Obj) -> StringName {
    if !SLOT.extends(slot) || SLOT.own(slot) != 0 {
        return slot.clone().call("id", &[]).to();
    }
    slot.get("def")
        .try_to::<Obj>()
        .map_or_else(|_| StringName::default(), |def| def.get("id").to())
}

pub(crate) fn definition(arsenal: &Obj, weapon: &StringName) -> Option<Obj> {
    let mut cat = arsenal.get("catalogue").try_to::<Obj>().ok()?;
    catalogue_def(&mut cat, weapon)
}

pub(crate) fn catalogue_def(cat: &mut Obj, weapon: &StringName) -> Option<Obj> {
    if CATALOGUE.extends(cat) && CATALOGUE.own(cat) & 3 == 0 && cat.get("_indexed").booleanize() {
        return cat
            .get("_by_id")
            .to::<VarDictionary>()
            .get(weapon)?
            .try_to()
            .ok();
    }
    cat.call("get_def", vslice![*weapon]).try_to().ok()
}

pub(crate) fn carries(arsenal: &mut Obj, id: &StringName) -> bool {
    static CARRIES: Stock = Stock::new("gs_weapon_arsenal.gd", &["carries", "_shelf_has"]);
    if !CARRIES.extends(arsenal) || CARRIES.own(arsenal) != 0 {
        return arsenal.call("carries", vslice![*id]).booleanize();
    }
    let mut has = false;
    carry::visit(arsenal, |_, slot| {
        has |= slot_id(&slot) == *id;
    });
    has
}

pub(crate) fn front(arsenal: &Obj, number: i64) -> Option<Obj> {
    arsenal
        .get("_slots")
        .to::<VarDictionary>()
        .get(number)?
        .try_to()
        .ok()
}

pub(super) fn shelf(arsenal: &mut Obj, number: i64) -> AnyArray {
    if custom(arsenal, 512) {
        return arsenal.call("_shelf_of", vslice![number]).to();
    }
    let mut shelves = arsenal.get("_shelf").to::<VarDictionary>();
    if let Some(back) = shelves.get(number) {
        return back.to();
    }
    let back = VarArray::new();
    shelves.set(number, &back);
    back.upcast_any_array()
}

pub(crate) fn fit_state(slot: &Obj) -> Option<VarDictionary> {
    let mut fit = slot.get("fitting").try_to::<Obj>().ok()?;
    if !FIT.extends(&fit) || FIT.own(&fit) != 0 {
        if fit.call("is_empty", &[]).booleanize() {
            return None;
        }
        return Some(fit.call("to_dictionary", &[]).to());
    }
    let mounts = fit.get("_fitted").to::<VarDictionary>();
    if mounts.is_empty() {
        return None;
    }
    let mut pairs: Vec<_> = mounts
        .iter_shared()
        .map(|(key, value)| (key.stringify(), value.stringify()))
        .collect();
    pairs.sort_by(|(a, _), (b, _)| a.to_string().cmp(&b.to_string()));
    let mut mounted = VarDictionary::new();
    for (key, value) in pairs {
        mounted.set(&key, &value)
    }
    let mut data = VarDictionary::new();
    data.set("weapon", &fit.get("weapon_id").stringify());
    data.set("mounts", &mounted);
    Some(data)
}

fn empty_pool(arsenal: &mut Obj, pool: &StringName) -> i64 {
    let mut ammo = arsenal.get("_ammo").to::<Obj>();
    let have = carry::counts(arsenal, pool).0;
    if !AMMO.extends(&ammo) || AMMO.own(&ammo) != 0 {
        let taken = ammo.call("take", vslice![*pool, have]).to();
        let left = ammo.call("count", vslice![*pool]);
        arsenal.emit_signal("ammo_changed", vslice![*pool, left]);
        return taken;
    }
    ammo.get("_pools").to::<VarDictionary>().set(pool, 0);
    if have != 0 {
        lanes::bump(ammo.get("revision_box").to())
    }
    arsenal.emit_signal("ammo_changed", vslice![*pool, 0]);
    have
}

pub(crate) fn drop_slot(arsenal: &mut Obj, number: i64, keep: &AnyArray) -> VarDictionary {
    if custom(arsenal, 8) {
        return arsenal.call("drop_from_slot", vslice![number, *keep]).to();
    }
    let Some(held) = front(arsenal, number) else {
        return VarDictionary::new();
    };
    if keep.iter_shared().any(|value| value.to::<i64>() == number)
        || arsenal.get("disabled").booleanize()
    {
        return VarDictionary::new();
    }
    let mut state = VarDictionary::new();
    state.set("id", &slot_id(&held));
    state.set("magazine", &held.get("magazine"));
    state.set("reserve", 0);
    if let Some(fit) = fit_state(&held) {
        state.set("fit", &fit)
    }
    let mode = held.get("fire_mode_index").to::<i64>();
    if mode != 0 {
        state.set("fm", mode)
    }
    if arsenal.get("_current").to::<i64>() == number {
        carry::cancel(arsenal)
    }
    let mut back = shelf(arsenal, number);
    if let Some(next) = back.pop_front() {
        arsenal
            .get("_slots")
            .to::<VarDictionary>()
            .set(number, &next);
        if back.is_empty() {
            arsenal.get("_shelf").to::<VarDictionary>().remove(number);
        }
        if arsenal.get("_current").to::<i64>() == number {
            let to = if custom(arsenal, 4096) {
                arsenal.call("current", &[]).try_to::<Obj>().ok()
            } else {
                front(arsenal, number)
            };
            arsenal.set("_switch_to", &number.to_variant());
            arsenal.set("_holstering", &false.to_variant());
            arsenal.set("_switch_done_tick", &(-1i64).to_variant());
            if to.is_some() {
                arsenal.emit_signal("switched", vslice![number, number]);
            }
        }
        arsenal.emit_signal("carried_changed", &[]);
    } else if custom(arsenal, 64) {
        arsenal.call("take", vslice![number]);
    } else {
        carry::remove(arsenal, number);
    }
    let def = held.get("def").to::<Obj>();
    let pool = def.get("ammo_type").to::<StringName>();
    if !pool.is_empty() && !def.get("infinite_reserve").booleanize() {
        let mut shared = false;
        carry::visit(arsenal, |_, slot| {
            if slot
                .get("def")
                .to::<Obj>()
                .get("ammo_type")
                .to::<StringName>()
                == pool
            {
                shared = true
            }
        });
        if !shared {
            state.set("reserve", empty_pool(arsenal, &pool))
        }
    }
    state
}

pub(crate) fn drop_current(arsenal: &mut Obj, keep: &AnyArray) -> VarDictionary {
    if custom(arsenal, 4) {
        return arsenal.call("drop_current", vslice![*keep]).to();
    }
    let current = arsenal.get("_current").to();
    drop_slot(arsenal, current, keep)
}

pub(crate) fn bring_to_hand(arsenal: &mut Obj, number: i64) {
    if custom(arsenal, 32) {
        arsenal.call("bring_to_hand", vslice![number]);
    } else if front(arsenal, number).is_some() {
        carry::force(arsenal, number)
    }
}

pub(crate) fn apply_dropped(arsenal: &mut Obj, state: &VarDictionary) {
    if custom(arsenal, 16) {
        arsenal.call("apply_dropped", vslice![*state]);
        return;
    }
    let id = state
        .get("id")
        .map_or_else(StringName::default, |v| StringName::from(&v.stringify()));
    let Some(def) = definition(arsenal, &id) else {
        return;
    };
    let number = def.get("slot").to::<i64>();
    if !arsenal.get("attachments").is_nil()
        && let Some(fit) = state
            .get("fit")
            .and_then(|v| v.try_to::<VarDictionary>().ok())
    {
        let mut script = arsenal.get("_fitting_type").to::<Obj>();
        if let Some(parsed) = super::fitting::from_state(&mut script, &fit) {
            super::fitting::apply(arsenal, number, &parsed);
        }
    }
    let rounds = state.get("magazine").map_or(0, |v| v.to::<i64>());
    let mode = state.get("fm").map(|v| v.to::<i64>());
    carry::visit(arsenal, |slot, mut item| {
        if slot != number || slot_id(&item) != id {
            return;
        }
        let def = item.get("def").to::<Obj>();
        let cap = def.get("magazine").to::<i64>().max(0);
        item.set("magazine", &rounds.clamp(0, cap).to_variant());
        if let Some(mode) = mode {
            let count = carry::modes_count(arsenal, &def);
            item.set(
                "fire_mode_index",
                &mode.clamp(0, count.saturating_sub(1) as i64).to_variant(),
            );
        }
    });
    let pool = def.get("ammo_type").to::<StringName>();
    let reserve = state.get("reserve").map_or(0, |v| v.to::<i64>());
    if !pool.is_empty() && reserve > 0 {
        carry::add_ammo(arsenal, &pool, reserve);
    }
    arsenal.emit_signal("carried_changed", &[]);
}

#[godot_api(secondary)]
impl GSSimArsenalTurn {
    #[func]
    fn drop_slot(mut arsenal: Obj, number: i64, keep: AnyArray) -> VarDictionary {
        let _entered = crate::stock::entered(&arsenal, "drop_from_slot");
        drop_slot(&mut arsenal, number, &keep)
    }
    #[func]
    fn drop_current(mut arsenal: Obj, keep: AnyArray) -> VarDictionary {
        let _entered = crate::stock::entered(&arsenal, "drop_current");
        drop_current(&mut arsenal, &keep)
    }
    #[func]
    fn apply_dropped(mut arsenal: Obj, state: VarDictionary) {
        let _entered = crate::stock::entered(&arsenal, "apply_dropped");
        apply_dropped(&mut arsenal, &state)
    }
    #[func]
    fn bring_to_hand(mut arsenal: Obj, number: i64) {
        let _entered = crate::stock::entered(&arsenal, "bring_to_hand");
        bring_to_hand(&mut arsenal, number)
    }
}

fn result(arsenal: &Obj) -> Obj {
    arsenal.get("_result_type").to()
}

fn success(arsenal: &Obj, value: &Obj) -> Obj {
    let mut out = result(arsenal).call("new", &[]).to::<Obj>();
    out.set("ok", &true.to_variant());
    out.set("_value", &value.to_variant());
    out
}

fn fail(arsenal: &Obj, code: &str, message: &str, detail: &str) -> Obj {
    result(arsenal)
        .call("fail", vslice![code, message, detail])
        .to()
}

static BEHAVIOUR: Stock = Stock::new("gs_weapon_behaviour.gd", &["setup", "_setup"]);

fn reset_hitscan(behaviour: &mut Obj) {
    for key in ["_class_key", "_class", "_native_class"] {
        behaviour.set(key, &GString::new().to_variant());
    }
    behaviour.set("_class_id", &StringName::default().to_variant());
    for key in [
        "_class_key_set",
        "_shown_stale",
        "_native_framed",
        "_native_cone",
        "_gate_ok",
    ] {
        behaviour.set(key, &false.to_variant());
    }
    for key in ["_pre_hip", "_pre_flinch", "_pre_delay", "_pre_settle"] {
        behaviour.set(key, &0.0f64.to_variant());
    }
    for key in [
        "_pre_slide",
        "_pre_sprint",
        "_pre_crouch",
        "_pre_aim",
        "_pre_recoil_aim",
        "_pre_recoil_crouch",
        "_pre_recoil_move",
    ] {
        behaviour.set(key, &1.0f64.to_variant());
    }
    for key in [
        "_settled",
        "_native",
        "_native_b",
        "_native_def",
        "_native_rules",
    ] {
        behaviour.set(key, &Variant::nil());
    }
    for key in [
        "_native_b_rev",
        "_native_rules_rev",
        "_gate_def_rev",
        "_gate_class_gen",
        "_plain",
    ] {
        behaviour.set(key, &(-1i64).to_variant());
    }
    for key in [
        "_native_interval",
        "_native_authored",
        "_native_rate",
        "_native_frame_rate",
        "_class_gen",
    ] {
        behaviour.set(key, &0i64.to_variant());
    }
    behaviour.set("_shown", &(-1.0f64).to_variant());
    behaviour.set(
        "_native_row",
        &PackedFloat64Array::from(&[0.0; 9][..]).to_variant(),
    );
}

fn renew(behaviour: &mut Obj) -> bool {
    static RENEW: Stock = Stock::new("gs_weapon_behaviour.gd", &["renew", "_renew"]);
    static HITSCAN: Stock = Stock::new("gs_weapon_hitscan.gd", &["_renew"]);
    if !RENEW.extends(behaviour) || RENEW.own(behaviour) & 1 != 0 {
        return behaviour.call("renew", &[]).booleanize();
    }
    behaviour.set("_loan", &Variant::nil());
    behaviour.set("_loan_ran", &0i64.to_variant());
    let Some(script) = behaviour.get_script() else {
        return false;
    };
    let path = script.get_path().to_string();
    let renewed = if HITSCAN.extends(behaviour) && HITSCAN.own(behaviour) == 0 {
        if !path.ends_with("/gs_weapon_hitscan.gd") {
            return false;
        }
        reset_hitscan(behaviour);
        true
    } else if RENEW.own(behaviour) & 2 != 0 {
        behaviour.call("_renew", &[]).booleanize()
    } else {
        matches!(
            path.as_str(),
            "res://addons/gs_weapon/behaviour/gs_weapon_beam.gd"
                | "res://addons/gs_weapon/behaviour/gs_weapon_melee.gd"
                | "res://addons/gs_weapon/behaviour/gs_weapon_projectile.gd"
                | "res://addons/gs_weapon/behaviour/gs_weapon_thrown.gd"
        )
    };
    if renewed {
        behaviour.set("def", &Variant::nil());
        behaviour.set("arsenal", &Variant::nil());
        behaviour.set("_state_store", &VarDictionary::new().to_variant());
        behaviour.set("_needs_context", &(-1i64).to_variant());
    }
    renewed
}

/// A respawn or a kit change. Recall the active spread before deciding
/// which behaviours can be renewed and reuse only one for each weapon.
pub(crate) fn clear(arsenal: &mut Obj) {
    static CARRY: Stock = Stock::new(
        "gs_weapon_arsenal_carry.gd",
        &["clear", "_keep_behaviours", "_keep_behaviour"],
    );
    if !CARRY.extends(arsenal) || CARRY.own(arsenal) != 0 {
        arsenal.call("clear", &[]);
        return;
    }
    clear_stock(arsenal);
}

fn clear_stock(arsenal: &mut Obj) {
    if arsenal.get("reuse_behaviours").booleanize() {
        super::loan::back(arsenal);
        let mut kept = arsenal.get("_kept").to::<VarDictionary>();
        carry::visit(arsenal, |_, slot| {
            let id = slot_id(&slot);
            if !id.is_empty()
                && !kept.contains_key(&id)
                && let Ok(mut behaviour) = slot.get("behaviour").try_to::<Obj>()
                && renew(&mut behaviour)
            {
                kept.set(&id, &behaviour);
            }
        });
    }
    for key in ["_slots", "_shelf"] {
        arsenal.get(key).to::<VarDictionary>().clear();
    }
    for (field, value) in [
        ("_current", 0i64),
        ("_previous", 0),
        ("_switch_done_tick", -1),
        ("_burst_left", 0),
        ("_charge_started", -1),
    ] {
        arsenal.set(field, &value.to_variant());
    }
    arsenal.set("_reloading", &false.to_variant());
    arsenal.emit_signal("carried_changed", &[]);
}

#[godot_api(secondary)]
impl GSSimArsenalTurn {
    #[func]
    fn clear_inventory(mut arsenal: Obj) {
        clear_stock(&mut arsenal)
    }
}

fn make(arsenal: &mut Obj, id: &StringName) -> Obj {
    if custom(arsenal, 2) {
        return arsenal.call("_behaviour_for", vslice![*id]).to();
    }
    let mut cat = arsenal.get("catalogue").to::<Obj>();
    let kept = if arsenal.get("reuse_behaviours").booleanize() {
        arsenal
            .get("_kept")
            .to::<VarDictionary>()
            .remove(id)
            .and_then(|v| v.try_to::<Obj>().ok())
    } else {
        None
    };
    let Some(def) = definition(arsenal, id) else {
        return cat.call("instantiate", vslice![*id, *arsenal]).to();
    };
    instantiate(arsenal, id, &def, kept)
}

/// Build against the fitted row when an attachment changed the behaviour.
pub(super) fn instantiate(arsenal: &mut Obj, id: &StringName, def: &Obj, kept: Option<Obj>) -> Obj {
    let mut cat = arsenal.get("catalogue").to::<Obj>();
    let path = def.get("behaviour_path");
    let script = if CATALOGUE.extends(&cat) && CATALOGUE.own(&cat) & 8 == 0 {
        cat.get("_scripts").to::<VarDictionary>().get(&path)
    } else {
        None
    };
    let script = match script {
        Some(script) => script,
        None if CATALOGUE.extends(&cat) && CATALOGUE.own(&cat) & 8 == 0 => {
            let name = path.stringify();
            let Ok(script) = godot::tools::try_load::<godot::classes::Script>(&name) else {
                return fail(
                    arsenal,
                    "io",
                    &format!(
                        "No script at {name}. A weapon delivered in a content pack needs that pack mounted before the weapon can be built."
                    ),
                    &id.to_string(),
                );
            };
            cat.get("_scripts")
                .to::<VarDictionary>()
                .set(&path, &script);
            script.to_variant()
        }
        None => {
            let res = cat.call("_script_for", vslice![*def]).to::<Obj>();
            if !res.get("ok").booleanize() {
                return res;
            }
            res.get("value")
        }
    };
    let reuse = kept.filter(|b| {
        b.get_script()
            .is_some_and(|kept| kept.to_variant() == script)
    });
    let mut behaviour = if let Some(kept) = reuse {
        let count = arsenal.get("behaviours_reused").to::<i64>();
        arsenal.set("behaviours_reused", &(count + 1).to_variant());
        kept
    } else {
        if !CATALOGUE.extends(&cat) || CATALOGUE.own(&cat) & 4 != 0 {
            return cat.call("instantiate", vslice![*id, *arsenal, *def]).to();
        }
        let made = script.to::<Obj>().call("new", &[]);
        let Some(b) = made.try_to::<Obj>().ok().filter(|b| BEHAVIOUR.extends(b)) else {
            return fail(
                arsenal,
                "invalid",
                &format!("{} does not extend GSWeaponBehaviour.", path.stringify()),
                &id.to_string(),
            );
        };
        b
    };
    if BEHAVIOUR.own(&behaviour) != 0 {
        behaviour.call("setup", vslice![*def, *arsenal]);
    } else {
        behaviour.set("def", &def.to_variant());
        behaviour.set("arsenal", &arsenal.to_variant());
    }
    success(arsenal, &behaviour)
}

fn set_cap(arsenal: &Obj, pool: &StringName, cap: i64) {
    let mut ammo = arsenal.get("_ammo").to::<Obj>();
    if AMMO.own(&ammo) != 0 || !AMMO.extends(&ammo) {
        ammo.call("set_cap", vslice![*pool, cap]);
        return;
    }
    let (have, old) = carry::counts(arsenal, pool);
    let mut caps = ammo.get("_caps").to::<VarDictionary>();
    if old != cap || !caps.contains_key(pool) {
        lanes::bump(ammo.get("revision_box").to())
    }
    caps.set(pool, cap);
    if have > cap {
        ammo.get("_pools").to::<VarDictionary>().set(pool, cap);
        lanes::bump(ammo.get("revision_box").to());
    }
}

fn stow(arsenal: &mut Obj, number: i64, id: &StringName, held: &Obj) -> bool {
    if slot_id(held) == *id {
        return false;
    }
    let cap = if custom(arsenal, 256) {
        arsenal.call("slot_capacity", &[]).to()
    } else {
        arsenal
            .get("carry")
            .try_to::<Obj>()
            .map_or(1, |c| c.get("slot_capacity").to::<i64>())
    };
    let count = if custom(arsenal, 128) {
        arsenal
            .call("weapons_in", vslice![number])
            .to::<AnyArray>()
            .len()
    } else {
        1 + shelf(arsenal, number).len()
    };
    if count as i64 >= cap {
        return false;
    }
    if custom(arsenal, 1024) {
        return !arsenal
            .call("_shelf_has", vslice![number, *id])
            .booleanize();
    }
    !shelf(arsenal, number)
        .iter_shared()
        .any(|v| slot_id(&v.to()) == *id)
}

fn swap(arsenal: &mut Obj, number: i64, id: &StringName, held: Obj, stow: bool) {
    if stow {
        let mut back = shelf(arsenal, number).to_variant().to::<VarArray>();
        back.push(&held.to_variant());
    } else if custom(arsenal, 2048) {
        arsenal.call("_shelf_drop", vslice![number, *id]);
    } else {
        let mut back = shelf(arsenal, number);
        let old = back.iter_shared().find(|v| slot_id(&v.to()) == *id);
        if let Some(old) = old {
            back.erase(&old);
        }
    }
}

pub(crate) fn give(arsenal: &mut Obj, id: &StringName, full: bool) -> Obj {
    if custom(arsenal, 1) {
        return arsenal.call("give", vslice![*id, full]).to();
    }
    if !arsenal.get("_ready_for_use").booleanize() {
        return fail(arsenal, "state", "setup() has not been called.", "");
    }
    let made = make(arsenal, id);
    if !made.get("ok").booleanize() {
        return made;
    }
    let Some(def) = definition(arsenal, id) else {
        return fail(arsenal, "invalid", &format!("No weapon called {id}."), "");
    };
    let number = def.get("slot").to::<i64>();
    let max = arsenal.get("max_slots").to::<i64>();
    if number > max {
        return fail(
            arsenal,
            "invalid",
            &format!("{id} wants slot {number} but this arsenal has {max}."),
            &id.to_string(),
        );
    }
    let mut slot = arsenal
        .get("_slot_type")
        .to::<Obj>()
        .call("new", &[])
        .to::<Obj>();
    slot.set("def", &def.to_variant());
    slot.set("behaviour", &made.get("_value"));
    slot.set("magazine", &def.get("magazine"));
    slot.set("revision_box", &arsenal.get("_revision_box"));
    if !full {
        slot.set("magazine", &0i64.to_variant())
    }
    let held = front(arsenal, number);
    let stow = held
        .as_ref()
        .is_some_and(|held| stow(arsenal, number, id, held));
    if let Ok(mut rules) = arsenal.get("carry").try_to::<Obj>()
        && rules.get("enabled").booleanize()
    {
        let current = carry::weight(arsenal);
        let limit = carry::capacity(arsenal);
        let gone = if stow { None } else { held.as_ref() };
        let weight = carry::definition_weight(&mut rules, &def.to_variant());
        let old = carry::definition_weight(
            &mut rules,
            &gone.map_or_else(Variant::nil, |slot| slot.get("def")),
        );
        if current + weight - old > limit && weight > old {
            let name = def.get("display_name").stringify().to_string();
            let name = if name.is_empty() {
                id.to_string()
            } else {
                name
            };
            return fail(
                arsenal,
                "quota",
                &format!(
                    "Too heavy: {name} weighs {weight:.1} and you carry {current:.1} of {limit:.1}."
                ),
                &id.to_string(),
            );
        }
    }
    if let Some(held) = held {
        swap(arsenal, number, id, held, stow)
    }
    arsenal
        .get("_slots")
        .to::<VarDictionary>()
        .set(number, &slot);
    let pool = def.get("ammo_type").to::<StringName>();
    if !pool.is_empty() {
        let reserve = def.get("reserve").to::<i64>();
        let max = def.get("reserve_max").to::<i64>();
        let cap = if DEF.own(&def) != 0 {
            def.clone().call("reserve_cap", &[]).to()
        } else if max > 0 {
            max
        } else {
            reserve
        };
        if carry::counts(arsenal, &pool).1 <= 0 && cap > 0 {
            set_cap(arsenal, &pool, cap)
        }
        if full && reserve > 0 {
            carry::add_ammo(arsenal, &pool, reserve);
        }
    }
    arsenal.emit_signal("carried_changed", &[]);
    if arsenal.get("_current").to::<i64>() == 0 {
        carry::force(arsenal, number)
    }
    success(arsenal, &slot)
}

#[godot_api(secondary)]
impl GSSimArsenalTurn {
    #[func]
    fn give(mut arsenal: Obj, id: StringName, full: bool) -> Obj {
        let _entered = crate::stock::entered(&arsenal, "give");
        give(&mut arsenal, &id, full)
    }
}
