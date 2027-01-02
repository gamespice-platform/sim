//! Fatal Contact's tick and frame code: each call walks what a script walked. A game's override hooks and rules are
//! still asked, by their own method names.

mod activity;
pub(crate) mod asks;
pub(crate) mod awards;
#[cfg(feature = "vehicle")]
pub(crate) mod boarding;
mod bot_beat;
mod bot_build;
mod bot_commands;
pub(crate) mod bot_nav;
mod bot_probe;
mod bot_refresh;
#[cfg(all(feature = "brain", feature = "pvs"))]
pub(crate) mod bot_sight;
pub(crate) mod bot_world;
mod bots;
pub(crate) mod bridge;
mod bridge_commands;
pub(crate) mod bullets;
pub(crate) mod class_spawn;
pub(crate) mod client_bits;
#[cfg(feature = "spawn")]
mod director;
pub(crate) mod driver;
mod driver_parts;
pub(crate) mod drop_input;
pub(crate) mod drops;
mod falls_air;
pub(crate) mod feet;
mod flags;
pub(crate) mod fleet;
mod follow;
#[cfg(all(feature = "weapon", feature = "net_core"))]
pub(crate) mod gadgets;
mod game;
pub(crate) mod glow;
pub(crate) mod gun_turn;
mod horde;
pub(crate) mod hulls;
pub(crate) mod input;
pub(crate) mod killview;
pub(crate) mod killview_clips;
pub(crate) mod killview_solo;
mod killview_tick;
#[cfg(feature = "weapon")]
mod kit;
pub(crate) mod late;
pub(crate) mod launch;
mod map_clock;
mod map_props;
mod net;
mod objectives;
pub(crate) mod paths;
#[cfg(feature = "volumes")]
pub(crate) mod places;
pub(crate) mod player_net;
#[cfg(all(feature = "players", feature = "events"))]
pub(crate) mod player_row;
mod players_call;
pub(crate) mod posture;
pub(crate) mod probe;
mod respawn;
pub(crate) mod rides;
mod rocket_jump;
mod roles;
pub(crate) mod roster_passes;
mod side_bits;
mod systems;
mod tick_rescale;
mod turn_start;
mod vehicle_sky;
pub(crate) mod vehicle_view;
mod vehicles;
mod vehicles_after;
pub(crate) mod view;
pub(crate) mod weapon_names;
pub(crate) mod who;
mod world;
mod world_bits;
mod world_pass;

use std::cell::RefCell;
use std::collections::HashMap;

use godot::classes::{ClassDb, ProjectSettings, ResourceLoader};
use godot::prelude::*;

type Globals = HashMap<&'static str, Option<Gd<Object>>>;

thread_local! {
    /// What [`global`] found, and the mount it was found under.
    static GLOBALS: RefCell<(u64, Globals)> = RefCell::default();
}

/// `FcWeaponRoles.wire_ids()`: every weapon in wire order.
pub(crate) fn weapon_wire_ids(roles: &mut Gd<Object>) -> Array<StringName> {
    player_net::wire_ids(roles)
}

/// The object in property `name`, `None` when unset or freed.
pub(super) fn object(of: &Gd<Object>, name: &str) -> Option<Gd<Object>> {
    of.get(name).try_to::<Option<Gd<Object>>>().ok().flatten()
}

/// The object a variant holds, if any.
pub(super) fn as_object(value: &Variant) -> Option<Gd<Object>> {
    value.try_to::<Option<Gd<Object>>>().ok().flatten()
}

/// `of.a.b...` as an object.
pub(super) fn path(of: &Gd<Object>, names: &[&str]) -> Option<Gd<Object>> {
    let mut at = of.clone();
    for name in names {
        at = object(&at, name)?;
    }
    Some(at)
}

pub(super) fn int(value: &Variant) -> i64 {
    value.try_to_relaxed::<i64>().unwrap_or(0)
}

pub(super) fn float(value: &Variant) -> f64 {
    value.try_to::<f64>().unwrap_or_else(|_| int(value) as f64)
}

pub(super) fn vec3(value: &Variant) -> Vector3 {
    value.try_to::<Vector3>().unwrap_or(Vector3::ZERO)
}

/// The player `id` of a game's `_players`.
pub(super) fn player(players: &Variant, id: i64) -> Option<Gd<Object>> {
    as_object(&players.call("get", &[id.to_variant()]))
}

/// `player.health.alive`.
pub(super) fn alive(player: &Gd<Object>) -> bool {
    object(player, "health").is_some_and(|health| health.get("alive").booleanize())
}

/// The script of the project's global class `name`, or the script at a `res://` path of the game as it
/// was authored, looked up once per mount.
pub(crate) fn global(name: &'static str) -> Option<Gd<Object>> {
    let mounts = paths::mounts();
    let known = GLOBALS.with(|all| {
        let all = all.borrow();
        (all.0 == mounts)
            .then(|| all.1.get(name).cloned())
            .flatten()
    });
    if let Some(known) = known {
        return known;
    }
    let mut file = name
        .starts_with("res://")
        .then(|| GString::from(&paths::rebase(name)));
    for row in ProjectSettings::singleton()
        .get_global_class_list()
        .iter_shared()
    {
        if row.get("class").is_some_and(|c| c.stringify() == name) {
            file = row.get("path").map(|path| path.stringify());
        }
    }
    let found = file
        .and_then(|file| ResourceLoader::singleton().load(&file))
        .map(|script| script.upcast::<Object>());
    let old = GLOBALS.with(|all| {
        let mut all = all.borrow_mut();
        let old = (all.0 != mounts).then(|| std::mem::take(&mut all.1));
        all.0 = mounts;
        all.1.insert(name, found.clone());
        old
    });
    drop(old);
    found
}

/// `AwWeaponIds.thrown_slot`: the slot grenades sit in, which a server may swap with the heavy one.
pub(super) fn thrown_slot() -> Option<Variant> {
    let ids = global("AwWeaponIds")?;
    let first = ids.get("_thrown_before_heavy").booleanize();
    let slot = ids.get(if first { "SLOT_HEAVY" } else { "SLOT_THROWN" });
    (!slot.is_nil()).then_some(slot)
}

/// The weapon `id` names in the players' shared catalogue, `None` when it has none. The script builds the catalogue the
/// first time and after a weapon pack changed it; every other ask reads the table it filled.
pub(crate) fn weapon_def(id: &Variant) -> Option<Gd<Object>> {
    let mut players = global("res://game/fc_player.gd")?;
    let fresh = players.get("_shared_warm").booleanize()
        && global("res://game/fc_weapon_roles.gd")
            .is_some_and(|roles| roles.get("generation") == players.get("_shared_generation"));
    let mut catalogue = fresh
        .then(|| object(&players, "_shared_catalogue"))
        .flatten()
        .or_else(|| as_object(&players.call("weapon_catalogue", &[])))?;
    if catalogue.get("_indexed").booleanize()
        && let Ok(rows) = catalogue.get("_by_id").try_to::<VarDictionary>()
    {
        return as_object(&rows.get(id)?);
    }
    as_object(&catalogue.call("get_def", std::slice::from_ref(id)))
}

/// The bots' world `FcBots.world_for` keeps on the game; `make` asks the script for it the first time.
pub(super) fn world_of(game: &Gd<Object>, make: impl FnOnce() -> Variant) -> Option<Gd<Object>> {
    if game.has_meta("fc_bot_world")
        && let Some(held) = as_object(&game.get_meta("fc_bot_world"))
    {
        return Some(held);
    }
    as_object(&make())
}

/// `GSBotDemoRecorder.is_on`: a server that records and has somewhere to put it.
pub(super) fn recording(recorder: &Gd<Object>) -> bool {
    recorder.get("is_server").booleanize()
        && object(recorder, "store").is_some()
        && object(recorder, "config").is_some_and(|config| config.get("record").booleanize())
}

/// The native tick's state table while it holds this roster, else nil: every walk then reads the players themselves.
pub(super) fn table(game: &Gd<Object>) -> Variant {
    if !game.get("_native_tick_on").booleanize() {
        return Variant::nil();
    }
    let Some(native) = object(game, "_native_tick") else {
        return Variant::nil();
    };
    if !native.get("_state_ok").booleanize()
        || int(&native.get("_state_gen")) != int(&game.get("_roster_gen"))
    {
        return Variant::nil();
    }
    native.get("state")
}

/// The game's rewind ring; the game makes it the first time.
pub(crate) fn unlag_ring(game: &Gd<Object>) -> Option<Gd<Object>> {
    if game.get("_unlag_asked").booleanize() {
        return object(game, "_unlag_native");
    }
    let ring = ClassDb::singleton()
        .instantiate("GSSimUnlagRing")
        .try_to::<Gd<Object>>()
        .ok();
    let mut game = game.clone();
    game.set("_unlag_asked", &true.to_variant());
    game.set("_unlag_native", &ring.to_variant());
    ring
}
