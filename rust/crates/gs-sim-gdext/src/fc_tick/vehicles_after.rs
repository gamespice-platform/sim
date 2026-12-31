//! The vehicles' tick after the players moved: riders carried, mounts turned, the shots that met a hull, the run-over,
//! the sky's edge and the strays, then the spawner's own tick.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

use super::vehicles::GSSimFcTickVehicles;
use super::{as_object, float, global, int, object};
use crate::vehicle_match::GSSimVehicleMatch;
use godot::classes::CollisionObject3D;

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
    #[cfg(feature = "figure")]
    if people
        .as_ref()
        .is_some_and(|people| object(people, "_foot").is_some())
        && let Ok(mounts) = owner.get("mounts").try_to()
    {
        crate::fc_vehicles::on_foot::GSSimFcVehicleFoot::turn(mounts, delta);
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
    let (Some(mut rides), Some(game)) = (
        object(owner, "_rides").and_then(|r| r.try_cast::<GSSimVehicleMatch>().ok()),
        object(owner, "game"),
    ) else {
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
    let walls = if owner.get("sky_open").booleanize() {
        super::path(owner, &["_air", "_world"])
            .and_then(|world| world.try_cast::<CollisionObject3D>().ok())
            .map_or(Rid::Invalid, |world| world.get_rid())
    } else {
        Rid::Invalid
    };
    let vehicles = super::fleet::all(&mut owner.clone());
    if let (Ok(shots), Ok(vehicles)) = (shots.try_to(), vehicles.try_to()) {
        let met = rides.bind_mut().cast_all(space, shots, vehicles, walls);
        for pair in met.iter_shared() {
            if let Ok(pair) = pair.try_to::<VarArray>() {
                struck(&mut owner.clone(), pair.at(0), pair.at(1));
            }
        }
    }
}

static HITS: crate::stock::Stock =
    crate::stock::Stock::new("fc_vehicles.gd", &["_struck", "hurt", "_is_friendly"]);
static LOOKUP: crate::stock::Stock =
    crate::stock::Stock::new("gs_vehicle_lookup.gd", &["vehicle_for_node"]);

fn hull(spawner: &mut Gd<Object>, collider: Variant) -> Option<Gd<Object>> {
    if !LOOKUP.extends(spawner) || LOOKUP.own(spawner) != 0 {
        return as_object(&spawner.call("vehicle_for_node", &[collider]));
    }
    let rows = spawner.get("_vehicles").try_to::<AnyDictionary>().ok()?;
    let mut node = collider.try_to::<Gd<Node>>().ok()?;
    loop {
        if let Some(vehicle) = rows
            .get(node.instance_id().to_i64())
            .and_then(|v| as_object(&v))
        {
            return Some(vehicle);
        }
        node = node.get_parent()?;
    }
}

fn struck(owner: &mut Gd<Object>, shot: Variant, collider: Variant) {
    let hooks = HITS.own(owner);
    if hooks & 1 != 0 {
        owner.call("_struck", &[shot, collider]);
        return;
    }
    let (Some(shot), Some(mut spawner)) = (as_object(&shot), object(owner, "spawner")) else {
        return;
    };
    let Some(vehicle) = hull(&mut spawner, collider) else {
        return;
    };
    let attacker = int(&shot.get("attacker"));
    let id = int(&vehicle.get("instance_id"));
    let seat = owner.get("seated").call("get", &[attacker.to_variant()]);
    if crate::any_dict::element(&seat)
        .get("vehicle")
        .is_some_and(|v| int(&v) == id)
    {
        return;
    }
    let Some(def) = object(&vehicle, "def") else {
        return;
    };
    let fallback = if def.get("id").to_string() == "tank" {
        0.1
    } else {
        0.5
    };
    let scale = def
        .get("meta")
        .try_to::<AnyDictionary>()
        .ok()
        .and_then(|meta| meta.get("bullet_scale"))
        .map_or(fallback, |v| float(&v));
    let amount = float(&shot.get("damage")) * scale;
    let weapon = shot.get("weapon_id");
    if hooks & 2 != 0 {
        owner.call(
            "hurt",
            &[
                vehicle.to_variant(),
                amount.to_variant(),
                attacker.to_variant(),
                weapon,
            ],
        );
        return;
    }
    let friendly = if hooks & 4 != 0 {
        owner
            .call(
                "_is_friendly",
                &[vehicle.to_variant(), attacker.to_variant()],
            )
            .booleanize()
    } else {
        friendly(owner, &vehicle, attacker)
    };
    if friendly {
        return;
    }
    let mut hit = VarArray::new();
    hit.push(&attacker.to_variant());
    hit.push(&weapon);
    owner
        .get("_last_hit")
        .call("set", &[id.to_variant(), hit.to_variant()]);
    crate::vehicle_fleet::damage(
        &mut spawner,
        id,
        amount,
        StringName::from(&attacker.to_string()),
    );
}

fn friendly(owner: &Gd<Object>, vehicle: &Gd<Object>, attacker: i64) -> bool {
    let Some(mut game) = object(owner, "game") else {
        return false;
    };
    let side = super::who::side(&mut game, attacker);
    if side <= 0
        || super::path(&game, &["combat", "rules"])
            .is_some_and(|rules| rules.get("friendly_fire").booleanize())
    {
        return false;
    }
    let Ok(occupants) = vehicle.get("occupants").try_to::<AnyDictionary>() else {
        return false;
    };
    for rider in occupants.values_array().iter_shared() {
        let id = rider.to_string().parse().unwrap_or_default();
        if id == attacker {
            return false;
        }
        if super::who::side(&mut game, id) == side {
            return true;
        }
    }
    false
}

/// Sky walls stay solid to shots and ground rays until an aircraft is out of the box; server and mirror alike.
pub(super) fn watch_sky(owner: &mut Gd<Object>) {
    let (Some(air), true) = (object(owner, "_air"), object(owner, "_rides").is_some()) else {
        return;
    };
    let mut open = false;
    if as_object(&air.get("_copy")).is_some()
        && let (Ok(vehicles), Ok(sky)) = (
            super::fleet::all(owner).try_to::<AnyArray>(),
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
