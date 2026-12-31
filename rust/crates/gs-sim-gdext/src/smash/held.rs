//! What a crew member has in hand, asked as each audible step plays.

use super::game::{Obj, flag, int};
use crate::copter::GSSimCopter;
use crate::game_frame::obj;
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::classes::{Node, Script};
use godot::prelude::*;
use godot::tools::try_load;
use std::cell::RefCell;
use std::collections::HashMap;

static PLAYER: Stock = Stock::new("sc_player.gd", &["held_id", "_rig"]);

thread_local! {
    /// Weapon id to (slot, gear class): neither changes in a process.
    static KNOWN: RefCell<HashMap<StringName, (i64, StringName)>> = RefCell::default();
}

fn known(player: &mut Obj, id: &StringName) -> (i64, StringName) {
    if let Some(found) = KNOWN.with_borrow(|k| k.get(id).cloned()) {
        return found;
    }
    let slot = player
        .call("weapon_catalogue", &[])
        .try_to::<Obj>()
        .ok()
        .and_then(|mut all| all.call("get_def", vslice![*id]).try_to::<Obj>().ok())
        .map_or(-1, |def| int(&def, "slot"));
    let gear = try_load::<Script>("res://addons/gs_audio/core/gs_audio_stock.gd")
        .ok()
        .map(|mut stock| stock.call("gear_of_weapon", vslice![*id]).stringify())
        .unwrap_or_default();
    let found = (slot, StringName::from(&gear));
    KNOWN.with_borrow_mut(|k| k.insert(id.clone(), found.clone()));
    found
}

/// The rig this process simulates them with, else the first dealt weapon in the mirrored slot.
fn held(player: &mut Obj) -> StringName {
    if PLAYER.own(player) != 0 && player.has_method("held_id") {
        return StringName::from(&player.call("held_id", &[]).stringify());
    }
    let rig = obj(player, "weapons").or_else(|| {
        player
            .clone()
            .try_cast::<Node>()
            .ok()?
            .get_node_or_null("Weapons")
            .map(|node| node.upcast())
    });
    if let Some(arsenal) = rig.and_then(|rig| obj(&rig, "arsenal")) {
        return crate::held_slot::current_def(&arsenal)
            .try_to::<Obj>()
            .map(|def| StringName::from(&def.get("id").stringify()))
            .unwrap_or_default();
    }
    let slot = int(player, "mirror_slot");
    if slot <= 0 || !flag(player, "mirrored") {
        return StringName::default();
    }
    for id in player.get("dealt").to::<AnyArray>().iter_shared() {
        let id = StringName::from(&id.stringify());
        if known(player, &id).0 == slot {
            return id;
        }
    }
    StringName::default()
}

#[godot_api(secondary)]
impl GSSimCopter {
    /// `GSAudioFootsteps.gear_of`: which gear class rattles as this body steps.
    #[func]
    fn gear_of(body: Variant) -> StringName {
        static CREW: Stock = Stock::new("sc_player.gd", &[]);
        let Some(mut player) = body.try_to::<Obj>().ok().filter(|b| CREW.extends(b)) else {
            return StringName::default();
        };
        let id = held(&mut player);
        if id.is_empty() {
            return id;
        }
        known(&mut player, &id).1
    }
}
