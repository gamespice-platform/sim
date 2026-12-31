//! gs-combat's tick code ported on rust-all.

pub(crate) mod body_ray;
pub(crate) mod direct;
pub(crate) mod glass;
pub(crate) mod healths;
pub(crate) mod resolve;
pub(crate) mod seats;
pub(crate) mod shot_rows;
pub(crate) mod trace;

use crate::stock::Stock;
use godot::prelude::*;

/// The manager's lookups a game may say again; each is a plain read of its tables otherwise.
static TABLES: Stock = Stock::new(
    "gs_combat_base.gd",
    &["hitboxes_of", "hitbox_sets", "set_authoritative_origin"],
);
const HITBOXES_OF: u32 = 1;
const HITBOX_SETS: u32 = 1 << 1;
const SET_ORIGIN: u32 = 1 << 2;

/// `combat.hitboxes_of(entity_id)`, nil without a set.
pub(crate) fn hitboxes_of(combat: &mut Gd<Object>, entity_id: i64) -> Variant {
    let id = [entity_id.to_variant()];
    if TABLES.own(combat) & HITBOXES_OF != 0 {
        return combat.call("hitboxes_of", &id);
    }
    combat.get("_sets").call("get", &id)
}

/// `combat.hitbox_sets()`.
pub(crate) fn hitbox_sets(combat: &mut Gd<Object>) -> Variant {
    if TABLES.own(combat) & HITBOX_SETS != 0 {
        return combat.call("hitbox_sets", &[]);
    }
    combat.get("_set_list")
}

/// `combat.set_authoritative_origin(entity_id, position)`.
pub(crate) fn set_origin(combat: &mut Gd<Object>, entity_id: i64, position: Vector3) {
    if TABLES.own(combat) & SET_ORIGIN == 0
        && let Ok(mut origins) = combat.get("_origins").try_to::<Dictionary<i64, Vector3>>()
    {
        origins.set(entity_id, position);
        return;
    }
    let args = [entity_id.to_variant(), position.to_variant()];
    combat.call("set_authoritative_origin", &args);
}
