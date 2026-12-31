//! The vehicles' tick after the players moved: riders carried, mounts turned, the shots that met a hull, the run-over,
//! the sky's edge and the strays, then the spawner's own tick.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

use super::vehicles::GSSimFcTickVehicles;
use super::{as_object, float, global, int, object};
use crate::vehicle_match::GSSimVehicleMatch;
use godot::classes::{CollisionObject3D, PhysicsRayQueryParameters3D, World3D};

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

static HITS: crate::stock::Stock = crate::stock::Stock::new(
    "fc_vehicles.gd",
    &[
        "_struck",
        "hurt",
        "_is_friendly",
        "_blast_reaches",
        "_open_shots",
    ],
);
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
    hurt(
        owner,
        &mut spawner,
        vehicle,
        amount,
        attacker,
        shot.get("weapon_id"),
    );
}

fn hurt(
    owner: &mut Gd<Object>,
    spawner: &mut Gd<Object>,
    vehicle: Gd<Object>,
    amount: f64,
    attacker: i64,
    weapon: Variant,
) {
    let hooks = HITS.own(owner);
    let id = int(&vehicle.get("instance_id"));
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
    crate::vehicle_fleet::damage(spawner, id, amount, StringName::from(&attacker.to_string()));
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
        if HITS.own(owner) & 16 != 0 {
            owner.call("_open_shots", &[open.to_variant()]);
            return;
        }
        owner.set("sky_open", &open.to_variant());
        if let Some(mut trace) = super::path(owner, &["game", "combat", "trace"]) {
            sky_pass(&air, &mut trace, open);
        }
    }
}

pub(crate) fn sky_pass(air: &Gd<Object>, trace: &mut Gd<Object>, open: bool) {
    static AIR: crate::stock::Stock = crate::stock::Stock::new("fc_air_space.gd", &["shots_pass"]);
    if !AIR.extends(air) || AIR.own(air) != 0 {
        air.clone()
            .call("shots_pass", &[trace.to_variant(), open.to_variant()]);
        return;
    }
    if object(air, "_copy").is_none() {
        return;
    }
    let Some(world) = object(air, "_world").and_then(|w| w.try_cast::<CollisionObject3D>().ok())
    else {
        return;
    };
    let Ok(excluded) = trace.get("exclude_rids").try_to::<Array<Rid>>() else {
        return;
    };
    let mut excluded = excluded.duplicate_shallow();
    let rid = world.get_rid();
    excluded.erase(rid);
    let layer = 1i64 << 22;
    let mask = int(&trace.get("collision_mask"));
    if open {
        excluded.push(rid)
    }
    trace.set(
        "collision_mask",
        &(if open { mask | layer } else { mask & !layer }).to_variant(),
    );
    trace.set("exclude_rids", &excluded.to_variant());
}

pub(super) fn blast(mut owner: Gd<Object>, at: Vector3, spawn: Gd<Object>) {
    let Some(mut spawner) = object(&owner, "spawner") else {
        return;
    };
    let radius = float(&spawn.get("splash_radius"));
    if radius <= 0.0 {
        return;
    }
    let amount = float(&spawn.get("splash_damage")).max(float(&spawn.get("damage")));
    let attacker = int(&spawn.get("owner_entity"));
    let weapon = spawn.get("id");
    let Ok(vehicles) = super::fleet::all(&mut owner).try_to::<AnyArray>() else {
        return;
    };
    for row in vehicles.iter_shared() {
        let Some(vehicle) = as_object(&row) else {
            continue;
        };
        let Some(node) = object(&vehicle, "node").and_then(|n| n.try_cast::<Node3D>().ok()) else {
            continue;
        };
        let (reach, dist) = if let Some(dist) = crate::vehicle_people::reach(&vehicle, &node, at) {
            (radius, dist)
        } else {
            (
                radius + 1.5,
                at.distance_to(node.get_global_position()) as f64,
            )
        };
        if dist < reach && reaches(&mut owner, at, &vehicle, &node) {
            hurt(
                &mut owner,
                &mut spawner,
                vehicle,
                amount * (1.0 - dist / reach),
                attacker,
                weapon.clone(),
            );
        }
    }
}

fn reaches(owner: &mut Gd<Object>, at: Vector3, vehicle: &Gd<Object>, node: &Gd<Node3D>) -> bool {
    if HITS.own(owner) & 8 != 0 {
        return owner
            .call("_blast_reaches", &[at.to_variant(), vehicle.to_variant()])
            .booleanize();
    }
    let Some(mut trace) = super::path(owner, &["game", "combat", "trace"]) else {
        return true;
    };
    let kept = trace.get("exclude_rids");
    let mut without = kept
        .try_to::<Array<Rid>>()
        .unwrap_or_default()
        .duplicate_shallow();
    if let Ok(rows) = super::fleet::all(owner).try_to::<AnyArray>() {
        for row in rows.iter_shared() {
            if let Some(body) = as_object(&row).and_then(|v| crate::vehicle_people::body(&v)) {
                without.push(body.get_rid());
            }
        }
    }
    let (near, centre) = if vehicle.has_method("hull_centre") {
        let bounds = crate::vehicle_people::hull(vehicle);
        let frame = node.get_global_transform();
        let edge =
            (frame.affine_inverse() * at).clamp(bounds.position, bounds.position + bounds.size);
        (frame * edge, frame * (bounds.position + bounds.size * 0.5))
    } else {
        let centre = node.get_global_position();
        (centre, centre)
    };
    static TRACE: crate::stock::Stock =
        crate::stock::Stock::new("gs_trace_physics.gd", &["line_of_sight", "_world_ray"]);
    if TRACE.extends(&trace) && TRACE.own(&trace) == 0 {
        let Some(mut space) = object(&trace, "_world")
            .and_then(|w| w.try_cast::<World3D>().ok())
            .and_then(|w| w.get_direct_space_state())
        else {
            return true;
        };
        let mut ray = PhysicsRayQueryParameters3D::new_gd();
        ray.set_exclude(&without);
        ray.set_collision_mask(int(&trace.get("collision_mask")) as u32);
        ray.set_from(at);
        return [near, centre].into_iter().any(|to| {
            if to.distance_to(at) <= 0.0001 {
                return true;
            }
            ray.set_to(to);
            space.intersect_ray(&ray).is_empty()
        });
    }
    trace.set("exclude_rids", &without.to_variant());
    let reached = [near, centre].into_iter().any(|to| {
        trace
            .call("line_of_sight", &[at.to_variant(), to.to_variant()])
            .booleanize()
    });
    trace.set("exclude_rids", &kept);
    reached
}
