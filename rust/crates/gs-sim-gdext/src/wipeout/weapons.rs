//! A fighter takes a floor gun only in the finale. Record the difference
//! between the arsenal's hands and shelves before and after the pickup.

use super::map::{child, flag, num};
use super::watch::GSSimWipeoutWatch;
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::prelude::*;

type Obj = Gd<Object>;
static LAYER: Stock = Stock::new(
    "wo_weapon_layer.gd",
    &["tick", "_may_carry", "_held", "_entity"],
);
static BOX: Stock = Stock::new("gs_prop_toy_box.gd", &["count"]);
static DROPS: Stock = Stock::new("gs_weapon_drops.gd", &["count"]);
static ARSENAL: Stock = Stock::new("gs_weapon_arsenal_state.gd", &["weapons_in", "_shelf_of"]);
static SLOT: Stock = Stock::new("gs_weapon_slot.gd", &["id"]);

pub(super) fn toys_live(toys: &Obj) -> bool {
    if BOX.own(toys) != 0 || !BOX.extends(toys) {
        return toys
            .clone()
            .call("count", &[])
            .try_to_relaxed::<i64>()
            .unwrap_or_default()
            > 0;
    }
    toys.get("toys")
        .try_to::<AnyArray>()
        .is_ok_and(|a| !a.is_empty())
}

fn weapon(slot: &Obj) -> StringName {
    if SLOT.own(slot) != 0 || !SLOT.extends(slot) {
        return slot
            .clone()
            .call("id", &[])
            .try_to_relaxed()
            .unwrap_or_default();
    }
    child(slot, "def")
        .and_then(|def| def.get("id").try_to().ok())
        .unwrap_or_default()
}

fn held(layer: &Obj, player: &Obj, arsenal: &Obj) -> Vec<StringName> {
    if LAYER.own(layer) & 4 != 0 {
        return layer
            .clone()
            .call("_held", &[player.to_variant()])
            .try_to::<Array<StringName>>()
            .map(|a| a.iter_shared().collect())
            .unwrap_or_default();
    }
    let mut out = Vec::new();
    let slots = arsenal.get("_slots").to::<VarDictionary>();
    let shelves = arsenal.get("_shelf").to::<VarDictionary>();
    for i in 1..16i64 {
        if ARSENAL.own(arsenal) != 0 || !ARSENAL.extends(arsenal) {
            if let Ok(entries) = arsenal
                .clone()
                .call("weapons_in", &[i.to_variant()])
                .try_to::<AnyArray>()
            {
                out.extend(
                    entries
                        .iter_shared()
                        .filter_map(|v| v.try_to::<Obj>().ok())
                        .map(|s| weapon(&s)),
                );
            }
            continue;
        }
        let Some(slot) = slots.get(i).and_then(|v| v.try_to::<Obj>().ok()) else {
            continue;
        };
        out.push(weapon(&slot));
        if let Some(shelf) = shelves.get(i).and_then(|v| v.try_to::<AnyArray>().ok()) {
            out.extend(
                shelf
                    .iter_shared()
                    .filter_map(|v| v.try_to::<Obj>().ok())
                    .map(|s| weapon(&s)),
            );
        }
    }
    out
}

pub(super) fn floor(layer: &mut Obj, game: &Obj) {
    if LAYER.own(layer) & 1 != 0 || !LAYER.extends(layer) {
        layer.call("tick", &[]);
        return;
    }
    stock_floor(layer, game);
}

fn stock_floor(layer: &mut Obj, game: &Obj) {
    let Some(mut drops) = child(layer, "drops") else {
        return;
    };
    if !flag(&drops, "is_authority") {
        return;
    }
    let exists = if DROPS.own(&drops) != 0 {
        drops
            .call("count", &[])
            .try_to_relaxed::<i64>()
            .unwrap_or_default()
            > 0
    } else {
        !drops.get("_entries").to::<VarDictionary>().is_empty()
    };
    if !exists {
        return;
    }
    let Some(rules) = child(&drops, "rules") else {
        return;
    };
    let players = game.get("players").to::<VarDictionary>();
    #[cfg(feature = "weapon")]
    let near = crate::drop_reach::players_in_reach(
        &mut drops,
        &rules,
        players.clone().upcast_any_dictionary(),
        0.5,
    );
    #[cfg(not(feature = "weapon"))]
    let near = drops
        .call(
            "players_in_reach",
            vslice![players, 0.5, super::map::real(&rules, "pickup_radius")],
        )
        .to::<AnyArray>();
    for id in near.iter_shared() {
        let Some(player) = players.get(&id).and_then(|v| v.try_to::<Obj>().ok()) else {
            continue;
        };
        let Some(arsenal) = child(&player, "weapons").and_then(|w| child(&w, "arsenal")) else {
            continue;
        };
        let allowed = if LAYER.own(layer) & 2 != 0 {
            layer
                .call("_may_carry", &[player.to_variant()])
                .booleanize()
        } else {
            num(game, "phase") == 4 && super::map::alive(&player) && !flag(&player, "watching")
        };
        if !allowed {
            continue;
        }
        let Some(state) = child(&player, "controller").and_then(|c| child(&c, "state")) else {
            continue;
        };
        let at = state.get("position").to::<Vector3>() + Vector3::UP * 0.5;
        let before = held(layer, &player, &arsenal);
        let entity = if LAYER.own(layer) & 8 != 0 {
            layer
                .call("_entity", std::slice::from_ref(&id))
                .try_to()
                .unwrap_or_default()
        } else {
            num(&player, "entity_id")
        };
        #[cfg(feature = "weapon")]
        let count = crate::weapon_ticks::pickup::take_for(
            &mut drops,
            Some(arsenal.clone()),
            at,
            entity,
            &Variant::nil(),
        );
        #[cfg(not(feature = "weapon"))]
        let count = drops
            .call("take_for", vslice![arsenal, at, entity])
            .try_to_relaxed::<i64>()
            .unwrap_or_default();
        if count != 0 {
            for weapon in held(layer, &player, &arsenal) {
                if !before.contains(&weapon) {
                    layer.emit_signal("picked", &[id.clone(), weapon.to_variant()]);
                }
            }
        }
    }
}

#[godot_api(secondary)]
impl GSSimWipeoutWatch {
    #[func]
    fn floor_weapons(mut layer: Obj, game: Obj) {
        stock_floor(&mut layer, &game);
    }
}
