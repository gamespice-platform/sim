//! Inventory traversal, weight limits and forced removals for GSWeaponArsenal.
use super::arsenal::GSSimArsenalTurn;
use crate::any_dict::AnyPush as _;
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::prelude::*;

type Obj = Gd<Object>;
static CARRY: Stock = Stock::new(
    "gs_weapon_carry.gd",
    &[
        "weight_of",
        "weight_factor",
        "limit_for",
        "backpack_bonus",
        "speed_scale",
    ],
);
static ARSENAL: Stock = Stock::new(
    "gs_weapon_arsenal.gd",
    &[
        "enforce_limit",
        "take",
        "current",
        "weapons_in",
        "carried_weight",
        "capacity",
        "over_by",
        "_force_select",
        "_cancel_transient",
        "slots",
        "cycle_slot",
    ],
);
static SLOT: Stock = Stock::new("gs_weapon_slot.gd", &["id"]);

struct Limit {
    carry: Obj,
    factor: f64,
    limit: f64,
    custom: u32,
}

impl Limit {
    fn of(arsenal: &Obj) -> Option<Self> {
        let mut carry = arsenal.get("carry").try_to::<Obj>().ok()?;
        if !carry.get("enabled").booleanize() {
            return None;
        }
        let custom = CARRY.own(&carry);
        let tier = arsenal.get("backpack_tier").to::<i64>();
        let tiers = carry.get("backpack_tiers").to::<PackedFloat32Array>();
        let bonus = if custom & 8 != 0 {
            carry.call("backpack_bonus", &[tier.to_variant()]).to()
        } else if tier > 0 && !tiers.is_empty() {
            f64::from(tiers.as_slice()[(tier as usize).min(tiers.len()) - 1])
        } else {
            0.0
        };
        let mut factor = carry.get("multiplier").to::<f64>();
        let mut limit = carry.get("base_limit").to::<f64>() + bonus;
        let mut added = 0.0;
        let mods = carry.get("_mods").to::<VarDictionary>();
        for (_, modifier) in mods.iter_shared() {
            let row = modifier.to::<VarDictionary>();
            factor *= row.at("weight").to::<f64>();
            limit *= row.at("limit").to::<f64>();
            added += row.at("add").to::<f64>();
        }
        if custom & 2 != 0 {
            factor = carry.call("weight_factor", &[]).to();
        }
        let limit = if custom & 4 != 0 {
            carry.call("limit_for", &[tier.to_variant()]).to()
        } else {
            (limit + added).max(0.0)
        };
        Some(Self {
            carry,
            factor,
            limit,
            custom,
        })
    }

    fn weight(&self, slot: &Obj) -> f64 {
        let def = slot.get("def");
        if self.custom & 1 != 0 {
            return self.carry.clone().call("weight_of", &[def]).to();
        }
        def.try_to::<Obj>()
            .map_or(0.0, |d| d.get("weight").to::<f64>() * self.factor)
    }
}

pub(crate) fn visit(arsenal: &Obj, mut each: impl FnMut(i64, Obj)) {
    let slots = arsenal.get("_slots").to::<VarDictionary>();
    if ARSENAL.own(arsenal) & 8 != 0 {
        for key in slots.keys_array().iter_shared() {
            let list = arsenal
                .clone()
                .call("weapons_in", std::slice::from_ref(&key))
                .to::<AnyArray>();
            for item in list.iter_shared() {
                if let Ok(slot) = item.try_to::<Obj>() {
                    each(key.to(), slot);
                }
            }
        }
        return;
    }
    let shelves = arsenal.get("_shelf").to::<VarDictionary>();
    for (key, front) in slots.iter_shared() {
        let number = key.to::<i64>();
        if let Ok(slot) = front.try_to::<Obj>() {
            each(number, slot);
        }
        if let Some(back) = shelves
            .get(number)
            .and_then(|v| v.try_to::<AnyArray>().ok())
        {
            for item in back.iter_shared() {
                if let Ok(slot) = item.try_to::<Obj>() {
                    each(number, slot);
                }
            }
        }
    }
}

fn total(arsenal: &Obj, rules: &Limit) -> f64 {
    let mut sum = 0.0;
    visit(arsenal, |_, slot| sum += rules.weight(&slot));
    sum
}

pub(super) fn definition_weight(rules: &mut Obj, def: &Variant) -> f64 {
    if CARRY.own(rules) & 1 != 0 {
        return rules.call("weight_of", std::slice::from_ref(def)).to();
    }
    let Ok(def) = def.try_to::<Obj>() else {
        return 0.0;
    };
    let factor = if CARRY.own(rules) & 2 != 0 {
        rules.call("weight_factor", &[]).to::<f64>()
    } else {
        let mut factor = rules.get("multiplier").to::<f64>();
        let mods = rules.get("_mods").to::<VarDictionary>();
        for (_, modifier) in mods.iter_shared() {
            factor *= modifier.to::<VarDictionary>().at("weight").to::<f64>();
        }
        factor
    };
    def.get("weight").to::<f64>() * factor
}

pub(crate) fn weight(arsenal: &Obj) -> f64 {
    if ARSENAL.own(arsenal) & 16 != 0 {
        return arsenal.clone().call("carried_weight", &[]).to();
    }
    Limit::of(arsenal).map_or(0.0, |rules| total(arsenal, &rules))
}

pub(crate) fn capacity(arsenal: &Obj) -> f64 {
    if ARSENAL.own(arsenal) & 32 != 0 {
        return arsenal.clone().call("capacity", &[]).to();
    }
    Limit::of(arsenal).map_or(f64::INFINITY, |rules| rules.limit)
}

pub(super) fn cancel(arsenal: &mut Obj) {
    if ARSENAL.own(arsenal) & 256 != 0 {
        arsenal.call("_cancel_transient", &[]);
        return;
    }
    arsenal.set("_reloading", &false.to_variant());
    arsenal.set("_reload_done_tick", &(-1i64).to_variant());
    arsenal.set("_burst_left", &0i64.to_variant());
    arsenal.set("_charge_started", &(-1i64).to_variant());
    arsenal.set("_charge_announced", &false.to_variant());
    arsenal.set("_held_ticks", &0i64.to_variant());
    arsenal.set("_buffer_until", &(-1i64).to_variant());
}

pub(crate) fn cycle_slot(arsenal: &mut Obj, tick: i64) -> bool {
    if !ARSENAL.extends(arsenal) || ARSENAL.own(arsenal) & 1024 != 0 {
        return arsenal.call("cycle_slot", vslice![tick]).booleanize();
    }
    stock_cycle(arsenal, tick)
}

pub(crate) fn behind(arsenal: &mut Obj, number: i64) -> usize {
    if !ARSENAL.extends(arsenal) || ARSENAL.own(arsenal) & 8 != 0 {
        return arsenal
            .call("weapons_in", vslice![number])
            .to::<AnyArray>()
            .len()
            .saturating_sub(1);
    }
    if super::inventory::front(arsenal, number).is_none() {
        return 0;
    }
    super::inventory::shelf(arsenal, number).len()
}

fn stock_cycle(arsenal: &mut Obj, tick: i64) -> bool {
    let number = arsenal.get("_current").to::<i64>();
    let mut behind = super::inventory::shelf(arsenal, number);
    if arsenal.get("disabled").booleanize() || behind.is_empty() {
        return false;
    }
    let mut slots = arsenal.get("_slots").to::<VarDictionary>();
    let Some(held) = slots.get(number) else {
        return false;
    };
    cancel(arsenal);
    behind.push(&held);
    let Some(next) = behind.pop_front() else {
        return false;
    };
    slots.set(number, &next);
    let Some(next) = crate::held_slot::current_def(arsenal).try_to::<Obj>().ok() else {
        return false;
    };
    let duration = ticks_for(arsenal, &next, next.get("deploy_ticks").to());
    arsenal.set("_switch_to", &number.to_variant());
    arsenal.set("_holstering", &false.to_variant());
    arsenal.set("_switch_done_tick", &(tick + duration).to_variant());
    arsenal.emit_signal("switched", vslice![number, number]);
    arsenal.emit_signal("carried_changed", &[]);
    true
}

pub(crate) fn force(arsenal: &mut Obj, number: i64) {
    if ARSENAL.own(arsenal) & 128 != 0 {
        arsenal.call("_force_select", &[number.to_variant()]);
        return;
    }
    let from = arsenal.get("_current").to::<i64>();
    if from == number {
        return;
    }
    if from != 0 {
        arsenal.set("_previous", &from.to_variant());
    }
    arsenal.set("_current", &number.to_variant());
    arsenal.set("_switch_done_tick", &(-1i64).to_variant());
    arsenal.set("_holstering", &false.to_variant());
    cancel(arsenal);
    arsenal.emit_signal("switched", vslice![from, number]);
}

/// Puts `number` in hand ready to use now, ending the switch still pending on it. The use clock is kept. True when it
/// changed something.
pub(crate) fn settle_in_hand(arsenal: &mut Obj, number: i64) -> bool {
    if !arsenal
        .get("_slots")
        .to::<VarDictionary>()
        .contains_key(number)
    {
        return false;
    }
    if arsenal.get("_current").to::<i64>() != number {
        force(arsenal, number);
        return true;
    }
    if arsenal.get("_switch_done_tick").to::<i64>() < 0 {
        return false;
    }
    arsenal.set("_switch_done_tick", &(-1i64).to_variant());
    arsenal.set("_holstering", &false.to_variant());
    true
}

pub(crate) fn remove(arsenal: &mut Obj, number: i64) -> bool {
    let mut slots = arsenal.get("_slots").to::<VarDictionary>();
    if !slots.contains_key(number) {
        return false;
    }
    let mut shelves = arsenal.get("_shelf").to::<VarDictionary>();
    let mut back = shelves
        .get(number)
        .and_then(|v| v.try_to::<AnyArray>().ok());
    if arsenal.get("_current").to::<i64>() == number && back.as_ref().is_none_or(AnyArray::is_empty)
    {
        let keys = if ARSENAL.own(arsenal) & 512 != 0 {
            arsenal.call("slots", &[]).to::<AnyArray>()
        } else {
            slots.keys_array().upcast_any_array()
        };
        let next = keys
            .iter_shared()
            .filter_map(|s| s.try_to::<i64>().ok())
            .filter(|s| *s != number)
            .min()
            .unwrap_or(0);
        force(arsenal, next);
    }
    if let Some(next) = back.as_mut().and_then(AnyArray::pop_front) {
        slots.set(number, &next);
        if back.is_some_and(|items| items.is_empty()) {
            shelves.remove(number);
        }
    } else {
        slots.remove(number);
    }
    arsenal.emit_signal("carried_changed", &[]);
    true
}

/// Re-read the inventory after each signal. Listeners can alter the limit or replace a slot.
pub(crate) fn enforce(arsenal: &mut Obj) -> Array<StringName> {
    let mut dropped = Array::<StringName>::new();
    let hooks = ARSENAL.own(arsenal);
    if hooks & 1 != 0 {
        return arsenal.call("enforce_limit", &[]).to();
    }
    while let Some(rules) = Limit::of(arsenal) {
        let current = crate::held_slot::current(arsenal);
        let mut sum = 0.0;
        let mut worst: Option<(i64, Obj, f64)> = None;
        visit(arsenal, |number, slot| {
            let weight = rules.weight(&slot);
            sum += weight;
            if current != slot.to_variant()
                && worst.as_ref().is_none_or(|(_, _, old)| weight > *old)
            {
                worst = Some((number, slot, weight));
            }
        });
        let excess = if hooks & 64 != 0 {
            arsenal.call("over_by", &[]).to::<f64>()
        } else {
            let weight = if hooks & 16 != 0 {
                arsenal.call("carried_weight", &[]).to()
            } else {
                sum
            };
            let limit = if hooks & 32 != 0 {
                capacity(arsenal)
            } else {
                rules.limit
            };
            weight - limit
        };
        if excess <= 0.0001 || excess.is_nan() {
            break;
        }
        let Some((number, mut slot, _)) = worst else {
            break;
        };
        let id = if SLOT.own(&slot) != 0 {
            slot.call("id", &[]).to()
        } else {
            slot.get("def")
                .try_to::<Obj>()
                .map_or_else(|_| StringName::default(), |d| d.get("id").to())
        };
        let front = arsenal.get("_slots").to::<VarDictionary>().get(number);
        if front.as_ref() == Some(&slot.to_variant()) {
            if hooks & 2 != 0 {
                arsenal.call("take", &[number.to_variant()]);
            } else {
                remove(arsenal, number);
            }
        } else {
            let shelves = arsenal.get("_shelf").to::<VarDictionary>();
            let Some(mut back) = shelves
                .get(number)
                .and_then(|v| v.try_to::<AnyArray>().ok())
            else {
                break;
            };
            back.erase(&slot.to_variant());
            arsenal.emit_signal("carried_changed", &[]);
        }
        dropped.push(&id);
    }
    dropped
}

#[godot_api(secondary)]
impl GSSimArsenalTurn {
    #[func]
    fn enforce_limit(mut arsenal: Obj) -> Array<StringName> {
        let _entered = crate::stock::entered(&arsenal, "enforce_limit");
        enforce(&mut arsenal)
    }

    #[func]
    fn carried_weight(arsenal: Obj) -> f64 {
        Limit::of(&arsenal).map_or(0.0, |rules| total(&arsenal, &rules))
    }

    #[func]
    fn capacity(arsenal: Obj) -> f64 {
        Limit::of(&arsenal).map_or(f64::INFINITY, |rules| rules.limit)
    }

    #[func]
    fn speed_scale(arsenal: Obj) -> f64 {
        let Some(mut rules) = Limit::of(&arsenal) else {
            return 1.0;
        };
        let weight = total(&arsenal, &rules);
        if rules.custom & 16 != 0 {
            return rules
                .carry
                .call("speed_scale", vslice![weight, rules.limit])
                .to();
        }
        if rules.carry.get("over_limit").to::<i64>() != 0 || weight <= rules.limit || weight <= 0.0
        {
            return 1.0;
        }
        let floor = rules.carry.get("slow_floor").to::<f64>().clamp(0.05, 1.0);
        (1.0 - (weight - rules.limit) / weight.max(0.001)).clamp(floor, 1.0)
    }

    #[func]
    fn remove_slot(mut arsenal: Obj, number: i64) -> bool {
        remove(&mut arsenal, number)
    }

    #[func]
    fn force_slot(mut arsenal: Obj, number: i64) {
        let _entered = crate::stock::entered(&arsenal, "_force_select");
        force(&mut arsenal, number);
    }

    #[func]
    fn cycle_slot(mut arsenal: Obj, tick: i64) -> bool {
        stock_cycle(&mut arsenal, tick)
    }
    #[func]
    fn cancel_transient(mut arsenal: Obj) {
        let _entered = crate::stock::entered(&arsenal, "_cancel_transient");
        cancel(&mut arsenal);
    }
}

pub(crate) fn ticks_for(arsenal: &Obj, def: &Obj, duration: i64) -> i64 {
    super::turn::with(arsenal.clone(), |turn| turn.ticks(def, duration))
}

pub(crate) fn modes_count(arsenal: &Obj, def: &Obj) -> usize {
    super::turn::with(arsenal.clone(), |turn| turn.modes(def).len())
}

static AMMO: Stock = Stock::new(
    "gs_weapon_ammo.gd",
    &["count", "cap", "add", "_bump", "set_count", "set_cap"],
);
static RESERVE: Stock = Stock::new("gs_weapon_arsenal.gd", &["ammo", "add_ammo"]);

pub(crate) fn set_pool(ammo: &mut Obj, pool: &Variant, amount: i64, cap: bool) {
    if !AMMO.extends(ammo) || AMMO.own(ammo) != 0 {
        ammo.call(
            if cap { "set_cap" } else { "set_count" },
            vslice![*pool, amount],
        );
        return;
    }
    let mut values = ammo
        .get(if cap { "_caps" } else { "_pools" })
        .to::<VarDictionary>();
    let clamped = amount.max(0);
    if values
        .get(pool)
        .is_none_or(|old| old.to::<i64>() != clamped)
    {
        super::lanes::bump(ammo.get("revision_box").to())
    }
    values.set(pool, clamped);
    if cap && amount > 0 {
        let mut counts = ammo.get("_pools").to::<VarDictionary>();
        if counts
            .get(pool)
            .is_some_and(|have| have.to::<i64>() > amount)
        {
            counts.set(pool, amount);
            super::lanes::bump(ammo.get("revision_box").to());
        }
    }
}

/// Rounds in one pool of a GSWeaponAmmo.
pub(crate) fn pool_count(ammo: &mut Obj, pool: &Variant) -> i64 {
    if !AMMO.extends(ammo) || AMMO.own(ammo) & 1 != 0 {
        return ammo.call("count", std::slice::from_ref(pool)).to();
    }
    ammo.get("_pools")
        .to::<VarDictionary>()
        .get(pool)
        .map_or(0, |v| v.to())
}

pub(crate) fn counts(arsenal: &Obj, pool: &StringName) -> (i64, i64) {
    let ammo = if RESERVE.own(arsenal) & 1 != 0 || !RESERVE.extends(arsenal) {
        arsenal.clone().call("ammo", &[])
    } else {
        arsenal.get("_ammo")
    };
    let Ok(mut ammo) = ammo.try_to::<Obj>() else {
        return (0, 0);
    };
    if AMMO.own(&ammo) != 0 || !AMMO.extends(&ammo) {
        return (
            ammo.call("count", vslice![*pool]).to(),
            ammo.call("cap", vslice![*pool]).to(),
        );
    }
    let get = |key: &str| {
        ammo.get(key)
            .to::<VarDictionary>()
            .get(pool)
            .map_or(0, |v| v.to())
    };
    (get("_pools"), get("_caps"))
}

pub(crate) fn add_ammo(arsenal: &mut Obj, pool: &StringName, amount: i64) -> i64 {
    if RESERVE.own(arsenal) & 2 != 0 || !RESERVE.extends(arsenal) {
        return arsenal.call("add_ammo", vslice![*pool, amount]).to();
    }
    if pool.is_empty() || amount <= 0 {
        return 0;
    }
    let mut ammo = arsenal.get("_ammo").to::<Obj>();
    if AMMO.own(&ammo) != 0 || !AMMO.extends(&ammo) {
        let added = ammo.call("add", vslice![*pool, amount]).to::<i64>();
        if added > 0 {
            let count = ammo.call("count", vslice![*pool]);
            arsenal.emit_signal("ammo_changed", vslice![*pool, count]);
        }
        return added;
    }
    let (have, cap) = counts(arsenal, pool);
    let added = if cap > 0 {
        amount.min((cap - have).max(0))
    } else {
        amount
    };
    if added > 0 {
        ammo.get("_pools")
            .to::<VarDictionary>()
            .set(pool, have + added);
        super::lanes::bump(ammo.get("revision_box").to());
        arsenal.emit_signal("ammo_changed", vslice![*pool, have + added]);
    }
    added
}

#[godot_api(secondary)]
impl GSSimArsenalTurn {
    #[func]
    fn add_ammo(mut arsenal: Obj, pool: StringName, amount: i64) -> i64 {
        let _entered = crate::stock::entered(&arsenal, "add_ammo");
        add_ammo(&mut arsenal, &pool, amount)
    }
}
