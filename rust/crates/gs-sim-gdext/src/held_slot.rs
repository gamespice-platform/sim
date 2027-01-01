//! `GSWeaponArsenal`'s one-line questions (what is in hand, what is carried, what is reloading), answered from its own
//! fields. An arsenal whose class overrides one, or that is no `GSWeaponArsenal`, is asked in script.
#![allow(dead_code)] // A build with few features asks fewer of them.

use godot::builtin::AnyDictionary;
use godot::prelude::*;

use crate::names::{names, read, read_dict};
use crate::stock::Stock;

names!(Keys {
    _slots,
    _current,
    _switch_done_tick,
    _reloading,
    _pools,
    def,
    current,
    current_slot,
    has_slot,
    is_switching,
    slots,
    is_reloading,
    current_def,
    count,
    _ammo,
    ammo,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

static ARSENAL: Stock = Stock::new(
    "gs_weapon_arsenal.gd",
    &[
        "current",
        "current_slot",
        "has_slot",
        "is_switching",
        "slots",
        "is_reloading",
        "current_def",
        "ammo",
    ],
);
static STORE: Stock = Stock::new("gs_weapon_ammo.gd", &["count"]);
const CURRENT: u32 = 1;
const CURRENT_SLOT: u32 = 1 << 1;
const HAS_SLOT: u32 = 1 << 2;
const IS_SWITCHING: u32 = 1 << 3;
const SLOTS: u32 = 1 << 4;
const IS_RELOADING: u32 = 1 << 5;
const CURRENT_DEF: u32 = 1 << 6;
const AMMO: u32 = 1 << 7;

fn stock(arsenal: &Gd<Object>, hook: u32) -> bool {
    ARSENAL.extends(arsenal) && ARSENAL.own(arsenal) & hook == 0
}

fn held(arsenal: &Gd<Object>, k: &Keys) -> AnyDictionary {
    read_dict(arsenal, &k._slots)
}

/// `arsenal.current()`: the slot in hand, nil for none.
pub(crate) fn current(arsenal: &Gd<Object>) -> Variant {
    KEYS.with(|k| {
        if stock(arsenal, CURRENT) {
            held(arsenal, k)
                .get(&arsenal.get(&k._current))
                .unwrap_or_default()
        } else {
            arsenal.clone().call(&k.current, &[])
        }
    })
}

static AT: Stock = Stock::new("gs_weapon_arsenal.gd", &["slot_at"]);

/// `arsenal.slot_at(slot)`: what is carried in `slot`, nil for nothing.
pub(crate) fn slot_at(arsenal: &Gd<Object>, slot: i64) -> Variant {
    let slot = slot.to_variant();
    if AT.extends(arsenal) && AT.own(arsenal) == 0 {
        KEYS.with(|k| held(arsenal, k).get(&slot).unwrap_or_default())
    } else {
        arsenal.clone().call("slot_at", &[slot])
    }
}

/// `arsenal.current_slot()`.
pub(crate) fn current_slot(arsenal: &Gd<Object>) -> Variant {
    KEYS.with(|k| {
        if stock(arsenal, CURRENT_SLOT) {
            arsenal.get(&k._current)
        } else {
            arsenal.clone().call(&k.current_slot, &[])
        }
    })
}

/// `arsenal.has_slot(slot)`.
pub(crate) fn has_slot(arsenal: &Gd<Object>, slot: i64) -> bool {
    KEYS.with(|k| {
        if stock(arsenal, HAS_SLOT) {
            held(arsenal, k).contains_key(&slot.to_variant())
        } else {
            arsenal
                .clone()
                .call(&k.has_slot, &[slot.to_variant()])
                .booleanize()
        }
    })
}

/// `arsenal.is_switching()`.
pub(crate) fn is_switching(arsenal: &Gd<Object>) -> bool {
    KEYS.with(|k| {
        if stock(arsenal, IS_SWITCHING) {
            read::<i64>(arsenal, &k._switch_done_tick) >= 0
        } else {
            arsenal.clone().call(&k.is_switching, &[]).booleanize()
        }
    })
}

/// `arsenal.slots()`: the slots carried, ascending.
pub(crate) fn slots(arsenal: &Gd<Object>) -> Vec<i64> {
    KEYS.with(|k| {
        if stock(arsenal, SLOTS) {
            let mut out: Vec<i64> = held(arsenal, k)
                .keys_array()
                .iter_shared()
                .filter_map(|slot| slot.try_to().ok())
                .collect();
            out.sort_unstable();
            return out;
        }
        arsenal
            .clone()
            .call(&k.slots, &[])
            .try_to::<godot::builtin::AnyArray>()
            .map(|all| {
                all.iter_shared()
                    .filter_map(|slot| slot.try_to().ok())
                    .collect()
            })
            .unwrap_or_default()
    })
}

/// `arsenal.is_reloading()`.
pub(crate) fn is_reloading(arsenal: &Gd<Object>) -> bool {
    KEYS.with(|k| {
        if stock(arsenal, IS_RELOADING) {
            read(arsenal, &k._reloading)
        } else {
            arsenal.clone().call(&k.is_reloading, &[]).booleanize()
        }
    })
}

/// `arsenal.current_def()`: the definition of the weapon in hand, nil for none.
pub(crate) fn current_def(arsenal: &Gd<Object>) -> Variant {
    KEYS.with(|k| {
        if stock(arsenal, CURRENT | CURRENT_DEF) {
            current(arsenal)
                .try_to::<Gd<Object>>()
                .map_or_else(|_| Variant::nil(), |slot| slot.get(&k.def))
        } else {
            arsenal.clone().call(&k.current_def, &[])
        }
    })
}

/// `arsenal.ammo().count(kind)`: the rounds in reserve, `None` without an ammo store.
pub(crate) fn reserve(arsenal: &Gd<Object>, kind: &Variant) -> Option<i64> {
    KEYS.with(|k| {
        let store = if stock(arsenal, AMMO) {
            arsenal.get(&k._ammo)
        } else {
            arsenal.clone().call(&k.ammo, &[])
        };
        let mut store: Gd<Object> = store.try_to().ok()?;
        if STORE.extends(&store) && STORE.own(&store) == 0 {
            let kind = kind.try_to_relaxed::<StringName>().ok()?.to_variant();
            return read_dict(&store, &k._pools)
                .get(&kind)
                .map_or(Some(0), |n| n.try_to().ok());
        }
        store
            .call(&k.count, std::slice::from_ref(kind))
            .try_to()
            .ok()
    })
}
