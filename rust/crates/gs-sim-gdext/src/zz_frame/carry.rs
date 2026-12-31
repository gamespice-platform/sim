//! A carry message may remove a weapon or deliver one the client missed.
//! Keep fire modes when rebuilding the mirrored slots.
use super::{GSSimZzFrame, Obj, gear, obj};
use crate::{
    gs_weapon::{carry, inventory},
    zz_asks::dict,
};
use godot::{classes::Json, prelude::*};

fn grant(game: &Obj, arsenal: &mut Obj, id: &StringName, full: bool) {
    let wider =
        if inventory::definition(arsenal, id).is_some_and(|d| d.get("slot").to::<i64>() == 5) {
            game.get("hands")
                .try_to::<Gd<crate::zz_hands::GSSimZzHands>>()
                .ok()
                .and_then(|hands| hands.bind().widen(arsenal))
        } else {
            None
        };
    inventory::give(arsenal, id, full);
    if let Some((mut rules, capacity)) = wider {
        rules.set("slot_capacity", &capacity.to_variant());
    }
}

fn reconcile(game: &Obj, arsenal: &mut Obj, slots: &VarDictionary) {
    let mut told = Vec::new();
    for row in slots.values_array().iter_shared() {
        for id in row.to::<VarArray>().iter_shared() {
            told.push(StringName::from(&id.stringify()));
        }
    }
    let mut dropped = false;
    let mut modes = VarDictionary::new();
    let mut numbers = Vec::new();
    carry::visit(arsenal, |number, slot| {
        let id = inventory::slot_id(&slot);
        dropped |= !told.contains(&id);
        modes.set(&id, &slot.get("fire_mode_index"));
        numbers.push(number);
    });
    if dropped {
        numbers.sort_unstable();
        for number in numbers {
            if crate::zz_own::says_again(arsenal, &["take"]) {
                if !arsenal
                    .call("take", vslice![number])
                    .try_to::<Obj>()
                    .is_ok_and(|res| res.get("ok").booleanize())
                {
                    break;
                }
            } else {
                carry::remove(arsenal, number);
            }
        }
        for row in slots.values_array().iter_shared() {
            let ids = row.to::<VarArray>();
            for i in (0..ids.len()).rev() {
                grant(
                    game,
                    arsenal,
                    &StringName::from(&ids.at(i).stringify()),
                    false,
                );
            }
        }
        carry::visit(arsenal, |_, mut slot| {
            if let Some(index) = modes.get(&inventory::slot_id(&slot)) {
                slot.set("fire_mode_index", &index);
            }
        });
    }
    for id in told {
        if !inventory::carries(arsenal, &id) {
            grant(game, arsenal, &id, true);
        }
    }
}

fn hud(client: &Obj, state: &VarDictionary) {
    if let Some(mut hud) = obj(client, "hud") {
        if crate::zz_own::says_again(&hud, &["set_carry"]) {
            hud.call("set_carry", vslice![*state]);
        } else {
            hud.set("_weight_state", &state.to_variant());
        }
    }
}

#[godot_api(secondary)]
impl GSSimZzFrame {
    #[func]
    fn local_carry(id: StringName, client: Obj) {
        if id != "local" || obj(&client, "hud").is_none() {
            return;
        }
        let Some(game) = obj(&client, "game") else {
            return;
        };
        let (Some(player), Some(mut layer)) = (
            crate::zz_asks::player(&game, &id.to_variant()),
            obj(&game, "carry"),
        ) else {
            return;
        };
        let state = crate::zz_carry_watch::wire::state(&mut layer, &player);
        hud(&client, &state);
    }
    #[func]
    fn carry_received(json: GString, mut client: Obj) {
        let Ok(state) = Json::parse_string(&json).try_to::<VarDictionary>() else {
            return;
        };
        client.set("_carry_state", &state.to_variant());
        hud(&client, &state);
        let Some(game) = obj(&client, "game") else {
            return;
        };
        if let Some(mut controller) = obj(&client, "player").and_then(|p| obj(&p, "controller")) {
            let scale = state
                .get("scale")
                .map_or(1., |v| crate::game_frame::float(&v));
            if crate::zz_own::says_again(&controller, &["set_weight_scale"]) {
                controller.call("set_weight_scale", vslice![scale]);
            } else {
                crate::zz_modifiers::ZzModifiers::default().weight(&controller, scale);
            }
            if let Some(mut motor) = obj(&controller, "motor") {
                let on = state.get("on").is_some_and(|v| v.booleanize());
                let limit = state
                    .get("l")
                    .map_or(1., |v| crate::game_frame::float(&v))
                    .max(0.1);
                let mass = state.get("w").map_or(0., |v| crate::game_frame::float(&v));
                motor.set(
                    "load_fraction",
                    &(if on { mass / limit } else { 0. }).to_variant(),
                );
            }
        }
        let Some(mut arsenal) = obj(&client, "weapons").and_then(|w| obj(&w, "arsenal")) else {
            return;
        };
        gear::mirror(&client, &game, &mut arsenal);
        let slots = state
            .get("slots")
            .map_or_else(VarDictionary::new, |v| v.to());
        reconcile(&game, &mut arsenal, &slots);
    }
}
