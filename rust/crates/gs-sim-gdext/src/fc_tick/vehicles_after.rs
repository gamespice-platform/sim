//! The vehicles' tick after the players moved: riders carried, mounts turned, the shots that met a hull, the run-over,
//! the sky's edge and the strays, then the spawner's own tick.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

use super::vehicles::GSSimFcTickVehicles;
use super::{as_object, float, global, int, object};
use crate::vehicle_match::GSSimVehicleMatch;

/// Ticks between two looks at the sky's edge, and between two at who left the map.
const SKY_TICKS: i64 = 4;
const STRAY_TICKS: i64 = 16;

/// `owner` is the game's `FcVehicles`.
pub(super) fn run(walk: &GSSimFcTickVehicles, owner: &Gd<Object>, delta: f64, shots: &Variant) {
    let (Some(mut game), Some(mut spawner)) = (object(owner, "game"), object(owner, "spawner"))
    else {
        return;
    };
    if !game.get("is_authority").booleanize() || object(owner, "_rides").is_none() {
        return;
    }
    let mut owner = owner.clone();
    let vehicles = super::fleet::all(&mut owner);
    let players = super::who::players(&mut game);
    if let (Ok(seated), Ok(players), Ok(rows)) = (
        owner.get("seated").try_to::<AnyDictionary>(),
        players.try_to::<AnyArray>(),
        vehicles.try_to::<AnyArray>(),
    ) {
        GSSimVehicleMatch::seat(seated, players, rows);
    }
    let people = object(&owner, "people");
    if let Some(mut foot) = people.as_ref().and_then(|people| object(people, "_foot")) {
        foot.call("turn", &[owner.get("mounts"), delta.to_variant()]);
    }
    if !shots.call("is_empty", &[]).booleanize() {
        shoot(&owner, shots.clone());
    }
    let kinds = damage_kinds(&owner);
    if let (Some(people), Some((script, world))) = (people, &kinds) {
        walk.run_over(people, delta, script.clone(), world.clone());
    }
    let tick = super::who::tick(&mut game);
    if tick % SKY_TICKS == 0 && object(&owner, "_air").is_some() {
        watch_sky(&mut owner);
        if tick % STRAY_TICKS == 0
            && let Some((script, world)) = kinds
        {
            walk.lose_the_strays(owner.clone(), script, world);
        }
    }
    crate::vehicle_fleet::spawner_tick(&mut spawner, delta);
}

/// gs-combat's damage script and the world's damage kind.
fn damage_kinds(owner: &Gd<Object>) -> Option<(Variant, Variant)> {
    let world = object(owner, "FcContent")?.get("DAMAGE_WORLD");
    Some((global("GSDamage")?.to_variant(), world))
}

/// Casts every pellet of `shots` at the hulls; the owner's `_struck` hurts what each met.
pub(super) fn shoot(owner: &Gd<Object>, shots: Variant) {
    let (Some(mut rides), Some(game)) = (object(owner, "_rides"), object(owner, "game")) else {
        return;
    };
    let space = game
        .try_cast::<Node>()
        .ok()
        .and_then(|game| game.get_viewport())
        .and_then(|view| view.find_world_3d())
        .and_then(|world| world.get_direct_space_state());
    let Some(space) = space else {
        return;
    };
    let mut walls = Rid::Invalid.to_variant();
    if owner.get("sky_open").booleanize()
        && let Some(mut air) = object(owner, "_air")
    {
        walls = air.call("world_rid", &[]);
    }
    let vehicles = super::fleet::all(&mut owner.clone());
    let struck = Callable::from_object_method(owner, "_struck");
    rides.call(
        "shoot",
        &[
            space.to_variant(),
            shots,
            vehicles,
            walls,
            struck.to_variant(),
        ],
    );
}

/// Sky walls stay solid to shots and ground rays until an aircraft is out of the box; server and mirror alike.
pub(super) fn watch_sky(owner: &mut Gd<Object>) {
    let (Some(air), true) = (object(owner, "_air"), object(owner, "_rides").is_some()) else {
        return;
    };
    let mut open = false;
    if as_object(&air.get("_copy")).is_some()
        && let (Ok(vehicles), Ok(sky)) = (
            owner.call("all_vehicles", &[]).try_to::<AnyArray>(),
            air.get("_sky").try_to::<Aabb>(),
        )
    {
        let edge = float(&air.get("EDGE"));
        open = GSSimVehicleMatch::watch_sky(vehicles, sky, edge, int(&air.get("LAYER")));
    }
    if open != owner.get("sky_open").booleanize() {
        owner.call("_open_shots", &[open.to_variant()]);
    }
}
