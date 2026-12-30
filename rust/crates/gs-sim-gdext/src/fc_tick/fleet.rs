//! The vehicles of `FcVehicles` as a tick asks for them. A game's own class that overrides a question is asked in script.

use godot::prelude::*;

use super::{as_object, int, object, who};
use crate::stock::Stock;

static FLEET: Stock = Stock::new(
    "fc_vehicles.gd",
    &["all_vehicles", "find", "vehicle_of_player", "is_bot"],
);
const ALL: u32 = 1;
const FIND: u32 = 2;
const OF_PLAYER: u32 = 4;
const IS_BOT: u32 = 8;

/// Every vehicle on the map: the spawner's, or a client's mirrors of them.
pub(super) fn all(owner: &mut Gd<Object>) -> Variant {
    if FLEET.own(owner) & ALL != 0 {
        return owner.call("all_vehicles", &[]);
    }
    match object(owner, "spawner") {
        Some(mut spawner) => spawner.call("all_vehicles", &[]),
        None => owner.get("mirrors").call("values", &[]),
    }
}

/// The vehicle numbered `instance`.
pub(super) fn find(owner: &mut Gd<Object>, instance: &Variant) -> Option<Gd<Object>> {
    let args = std::slice::from_ref(instance);
    if FLEET.own(owner) & FIND != 0 {
        return as_object(&owner.call("find", args));
    }
    as_object(&match object(owner, "spawner") {
        Some(mut spawner) => spawner.call("get_vehicle", args),
        None => owner.get("mirrors").call("get", args),
    })
}

/// The vehicle player `id` sits in.
pub(crate) fn of_player(owner: &mut Gd<Object>, id: i64) -> Option<Gd<Object>> {
    if FLEET.own(owner) & OF_PLAYER != 0 {
        return as_object(&owner.call("vehicle_of_player", &[id.to_variant()]));
    }
    let held = owner.get("seated").call("get", &[id.to_variant()]);
    let instance = held.try_to::<VarDictionary>().ok()?.get("vehicle")?;
    find(owner, &instance)
}

/// Whether `id` is a bot: a server's have ids from `BOT_SESSION_BASE`, a solo client's carry a meta.
pub(super) fn is_bot(owner: &mut Gd<Object>, game: &mut Gd<Object>, id: i64) -> bool {
    if FLEET.own(owner) & IS_BOT != 0 {
        return owner.call("is_bot", &[id.to_variant()]).booleanize();
    }
    id >= int(&game.get("BOT_SESSION_BASE"))
        || who::player_of(game, id)
            .is_some_and(|player| player.has_meta("bot") || player.has_meta("offline_bot"))
}
