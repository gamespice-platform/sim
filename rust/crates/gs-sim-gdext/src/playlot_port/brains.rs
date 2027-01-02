//! What Playlot's simple entities do a tick (`playlot_entity.gd`'s helpers, `npc_wanderer.gd`, `npc_chaser.gd`,
//! `npc_spinner.gd`, `spawn_point.gd`, `weapon_pickup.gd`). The script is called only for a method a class of its own overrides.

use godot::builtin::{AnyDictionary, Array, Rid, VarArray};
use godot::classes::{Node3D, PhysicsRayQueryParameters3D, RandomNumberGenerator, RigidBody3D};
use godot::prelude::*;

use super::{child, number, object, tick::extent_of};
use crate::names::{alive, held, names, read, read_array, read_dict, write};
use crate::stock::Stock;

type Obj = Gd<Object>;

static ENTITY: Stock = Stock::new(
    "playlot_entity.gd",
    &[
        "drive",
        "look_at_direction",
        "tune",
        "target",
        "hop",
        "is_on_ground",
    ],
);
const DRIVE: u32 = 1;
const LOOK: u32 = 2;
const TUNE: u32 = 4;
const TARGET: u32 = 8;
const HOP: u32 = 16;
const ON_GROUND: u32 = 32;

static WANDERER: Stock = Stock::new(
    "npc_wanderer.gd",
    &["_entity_tick", "_reconsider", "_random_heading"],
);
static CHASER: Stock = Stock::new("npc_chaser.gd", &["_entity_tick"]);
static SPINNER: Stock = Stock::new("npc_spinner.gd", &["_entity_tick"]);
#[cfg(feature = "npc_ai_think")]
static HUNTER: Stock = Stock::new("npc_hunter.gd", &["_entity_tick"]);
static SPAWN_POINT: Stock = Stock::new("spawn_point.gd", &["_entity_tick"]);
static PICKUP: Stock = Stock::new("weapon_pickup.gd", &["_entity_tick"]);
const TICK: u32 = 1;
const RECONSIDER: u32 = 2;
const RANDOM_HEADING: u32 = 4;

/// Seconds before a weapon can be picked up, so whoever spawned it at their feet does not pick it straight back up and a
/// dropped one does not land in its killer's hands mid-fight; and how near a player has to be.
const ARM_SECONDS: f64 = 0.75;
const PICKUP_REACH: f64 = 1.4;

/// How hard a body is pulled to the speed it wants.
const GRIP: f64 = 8.0;
/// Degrees either way a wanderer turns, and the share of its speed under which it is stuck.
const TURN_SPREAD: f64 = 140.0;
const STUCK_FRACTION: f64 = 0.25;
/// How far under the feet the ground may be for a hop.
const GROUND_REACH: f64 = 0.25;

names!(Keys {
    age,
    def,
    drive,
    frozen,
    game,
    heading = "_heading",
    held_by,
    hop,
    instance,
    instance_id,
    interval,
    is_on_ground,
    lifetime,
    limit,
    look = "look_at_direction",
    made = "_made",
    meta,
    next_at = "_next_at",
    next_turn = "_next_turn",
    node,
    npc,
    npc_candidates,
    npc_senses,
    pick_up_weapon,
    players,
    prop_alive = "alive",
    props,
    random_heading = "_random_heading",
    reconsider = "_reconsider",
    rng = "_rng",
    spawn_one,
    target,
    target_id,
    target_known = "_target_id",
    targeted = "_targeted",
    ticking = "_ticking",
    tune,
    update_target,
    wander = "_wander",
    weapon_id,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

type Brain = fn(&mut Obj, f64, u32, &Keys);

/// Which brain `entity` runs, and whether its tick is the stock one.
fn brain_of(entity: &Obj) -> Option<(Brain, bool)> {
    #[cfg(feature = "npc_ai_think")]
    if HUNTER.extends(entity) {
        return Some((hunt as Brain, HUNTER.own(entity) & TICK == 0));
    }
    let (brain, stock): (Brain, &Stock) = if WANDERER.extends(entity) {
        (wander, &WANDERER)
    } else if CHASER.extends(entity) {
        (chase, &CHASER)
    } else if SPINNER.extends(entity) {
        (spin, &SPINNER)
    } else if SPAWN_POINT.extends(entity) {
        (make_due, &SPAWN_POINT)
    } else if PICKUP.extends(entity) {
        (pick_up, &PICKUP)
    } else {
        return None;
    };
    Some((brain, stock.own(entity) & TICK == 0))
}

/// Ticks `entity` when it is one of these with the stock tick; false when its script has to.
pub(super) fn stock_tick(entity: &Obj, delta: f64) -> bool {
    let Some((brain, true)) = brain_of(entity) else {
        return false;
    };
    KEYS.with(|k| brain(&mut entity.clone(), delta, ENTITY.own(entity), k));
    true
}

/// The stock tick of `entity`, for a subclass's own tick that calls it.
pub(super) fn tick(mut entity: Obj, delta: f64) {
    if let Some((brain, _)) = brain_of(&entity) {
        let own = ENTITY.own(&entity);
        KEYS.with(|k| brain(&mut entity, delta, own, k));
    }
}

#[cfg(feature = "npc_ai_think")]
fn hunt(entity: &mut Obj, delta: f64, _own: u32, _k: &Keys) {
    super::hunter::tick(entity, delta);
}

/// `PlaylotEntity.drive`, `look_at_direction` and `target` of an entity, its own when it has them.
#[cfg(feature = "npc_ai_think")]
pub(super) fn drive_entity(entity: &mut Obj, direction: Vector3, speed: f64, delta: f64) {
    let own = ENTITY.own(entity);
    KEYS.with(|k| drive(entity, own, direction, speed, delta, k));
}

#[cfg(feature = "npc_ai_think")]
pub(super) fn look_entity(entity: &mut Obj, direction: Vector3) {
    let own = ENTITY.own(entity);
    KEYS.with(|k| look(entity, own, direction, k));
}

#[cfg(feature = "npc_ai_think")]
pub(super) fn target_entity(entity: &mut Obj) -> Option<Gd<Node3D>> {
    let own = ENTITY.own(entity);
    KEYS.with(|k| target(entity, own, k))
}

fn target(entity: &mut Obj, own: u32, k: &Keys) -> Option<Gd<Node3D>> {
    if own & TARGET != 0 {
        object(&entity.call(&k.target, &[])).and_then(|player| player.try_cast::<Node3D>().ok())
    } else {
        stock_target(entity)
    }
}

/// `spawn_point.gd`'s tick: one more every `interval`, while fewer than `limit` of its own are about. `spawn_one` is the
/// script's, and runs only when one is due.
fn make_due(entity: &mut Obj, _delta: f64, _own: u32, k: &Keys) {
    let age: f64 = read(entity, &k.age);
    if age < read::<f64>(entity, &k.next_at)
        || alive::<Object>(entity, &k.game).is_none()
        || held::<Object>(entity, &k.instance).is_none()
    {
        return;
    }
    let next = age + read::<f64>(entity, &k.interval);
    write(entity, &k.next_at, next);
    let mut made: VarArray = read_array(entity, &k.made)
        .iter_shared()
        .filter(|one| {
            object(one)
                .and_then(|node| node.try_cast::<Node>().ok())
                .is_some_and(|node| node.is_inside_tree())
        })
        .collect();
    write(entity, &k.made, made.clone());
    if made.len() as i64 >= read::<i64>(entity, &k.limit) {
        return;
    }
    let one = entity.call(&k.spawn_one, &[]);
    if object(&one).is_some() {
        made.push(&one);
    }
}

/// `weapon_pickup.gd`'s tick: cleaned up when its time is over, else the first player in reach takes it.
fn pick_up(entity: &mut Obj, _delta: f64, _own: u32, k: &Keys) {
    let Some(mut game) = alive::<Object>(entity, &k.game) else {
        return;
    };
    let Some(instance) = held::<Object>(entity, &k.instance) else {
        return;
    };
    let weapon: StringName = read(entity, &k.weapon_id);
    if weapon.is_empty() {
        return;
    }
    let id: i64 = read(&instance, &k.instance_id);
    let age: f64 = read(entity, &k.age);
    let lifetime: f64 = read(entity, &k.lifetime);
    if lifetime > 0.0 && age >= lifetime {
        if let Some(mut props) = alive::<Object>(&game, &k.props) {
            crate::gs_props::take_away(&mut props, id, StringName::from("cleanup"));
        }
        return;
    }
    if age < ARM_SECONDS {
        return;
    }
    let Some(at) = entity
        .clone()
        .try_cast::<Node3D>()
        .ok()
        .map(|node| node.get_global_position())
    else {
        return;
    };
    let taker = read_dict(&game, &k.players)
        .iter_shared()
        .find(|(_, player)| {
            object(player)
                .and_then(|player| player.try_cast::<Node3D>().ok())
                .is_some_and(|body| {
                    f64::from(body.get_global_position().distance_to(at)) <= PICKUP_REACH
                })
        });
    let Some((taker, _)) = taker else {
        return;
    };
    game.call(&k.pick_up_weapon, &[taker, weapon.to_variant()]);
    if let Some(mut props) = alive::<Object>(&game, &k.props) {
        crate::gs_props::take_away(&mut props, id, StringName::from("player"));
    }
}

/// `PlaylotEntity.tune`: a number from the definition's `meta`.
fn tune(entity: &mut Obj, own: u32, name: &str, fallback: f64, k: &Keys) -> f64 {
    if own & TUNE != 0 {
        let with = [StringName::from(name).to_variant(), fallback.to_variant()];
        return number(&entity.call(&k.tune, &with)).unwrap_or(fallback);
    }
    held::<Object>(entity, &k.def)
        .and_then(|def| def.get(&k.meta).try_to::<AnyDictionary>().ok())
        .and_then(|meta| meta.get(name))
        .and_then(|value| number(&value))
        .unwrap_or(fallback)
}

fn body_of(entity: &Obj) -> Option<Gd<RigidBody3D>> {
    entity.clone().try_cast::<RigidBody3D>().ok()
}

fn look(entity: &mut Obj, own: u32, direction: Vector3, k: &Keys) {
    if own & LOOK != 0 {
        entity.call(&k.look, &[direction.to_variant()]);
    } else if let Some(mut body) = body_of(entity) {
        crate::playlot::turn_to(&mut body, direction);
    }
}

/// `PlaylotEntity.drive`.
fn drive(entity: &mut Obj, own: u32, direction: Vector3, speed: f64, delta: f64, k: &Keys) {
    if own & DRIVE != 0 {
        let with = [
            direction.to_variant(),
            speed.to_variant(),
            delta.to_variant(),
        ];
        entity.call(&k.drive, &with);
        return;
    }
    let Some(mut body) = body_of(entity) else {
        return;
    };
    if crate::playlot::steer(&mut body, direction, speed, delta, GRIP) {
        look(entity, own, Vector3::new(direction.x, 0.0, direction.z), k);
    }
}

/// `PlaylotEntity.target`: the player this entity has committed to. While it ticks the candidates stand still, so it looks
/// once a tick.
pub(super) fn stock_target(entity: &mut Obj) -> Option<Gd<Node3D>> {
    KEYS.with(|k| {
        let game = alive::<Object>(entity, &k.game)?;
        let mut npc = held::<Object>(entity, &k.npc)?;
        let mut senses = alive::<Object>(&game, &k.npc_senses)?;
        let mut id: StringName = read(entity, &k.target_known);
        let looked = read::<bool>(entity, &k.ticking)
            && read::<bool>(entity, &k.targeted)
            && crate::gs_npc_ai::npc::is_alive(&npc)
            && read::<StringName>(&npc, &k.target_id) == id;
        if !looked {
            let candidates = game.get(&k.npc_candidates);
            let count = candidates.call("size", &[]);
            let with = [npc.to_variant(), candidates, entity.get(&k.age), count];
            id = StringName::from(&senses.call(&k.update_target, &with).stringify());
            write(entity, &k.target_known, id.clone());
            write(entity, &k.targeted, true);
        }
        if id.is_empty() {
            return None;
        }
        let found = game
            .get(&k.players)
            .try_to::<AnyDictionary>()
            .ok()
            .and_then(|players| players.get(&id))
            .and_then(|player| object(&player))
            .and_then(|player| player.try_cast::<Node3D>().ok());
        if found.is_none() {
            // One that left has no position; its last one is an empty corner.
            write(&mut npc, &k.target_id, StringName::default());
        }
        found
    })
}

/// `PlaylotEntity.is_on_ground`.
pub(super) fn stock_on_ground(entity: &Obj, reach: f64) -> bool {
    let Some(body) = body_of(entity) else {
        return false;
    };
    let Some(mut space) = body
        .get_world_3d()
        .and_then(|world| world.get_direct_space_state())
    else {
        return false;
    };
    let half = child(entity, "def").map_or(0.5, |def| extent_of(&def).y * 0.5);
    let feet = body.get_global_position() - Vector3::UP * half;
    let mut query = PhysicsRayQueryParameters3D::new_gd();
    query.set_from(feet + Vector3::UP * 0.05);
    query.set_to(feet - Vector3::UP * reach as f32);
    let mut skip: Array<Rid> = Array::new();
    skip.push(body.get_rid());
    query.set_exclude(&skip);
    !space.intersect_ray(&query).is_empty()
}

/// `PlaylotEntity.hop`.
pub(super) fn stock_hop(entity: &mut Obj, speed: f64) -> bool {
    let grounded = if ENTITY.own(entity) & ON_GROUND != 0 {
        KEYS.with(|k| entity.call(&k.is_on_ground, &[]).booleanize())
    } else {
        stock_on_ground(entity, GROUND_REACH)
    };
    if !grounded {
        return false;
    }
    let Some(mut body) = body_of(entity) else {
        return false;
    };
    let mut velocity = body.get_linear_velocity();
    velocity.y = speed as f32;
    body.set_linear_velocity(velocity);
    true
}

/// `npc_wanderer.gd` `_random_heading`.
fn random_heading(entity: &mut Obj, k: &Keys) -> Vector3 {
    if WANDERER.own(entity) & RANDOM_HEADING != 0 {
        return entity
            .call(&k.random_heading, &[])
            .try_to()
            .unwrap_or(Vector3::FORWARD);
    }
    stock_heading(entity)
}

/// The heading a wanderer turns to, drawn from its own stream.
pub(super) fn stock_heading(entity: &Obj) -> Vector3 {
    KEYS.with(|k| {
        let heading: Vector3 = read(entity, &k.heading);
        let Some(mut rng) = held::<RandomNumberGenerator>(entity, &k.rng) else {
            return heading;
        };
        let turn = rng.randf_range(-TURN_SPREAD as f32, TURN_SPREAD as f32);
        heading.rotated(Vector3::UP, turn.to_radians()).normalized()
    })
}

/// `npc_wanderer.gd` `_reconsider`: a stuck one turns round, since a nudge against a wall walks back into it.
pub(super) fn reconsider(entity: &mut Obj, speed: f64) {
    KEYS.with(|k| {
        let own = ENTITY.own(entity);
        let velocity = body_of(entity).map_or(Vector3::ZERO, |body| body.get_linear_velocity());
        let flat = Vector3::new(velocity.x, 0.0, velocity.z);
        let heading = if f64::from(flat.length()) < speed * STUCK_FRACTION {
            let turn = held::<RandomNumberGenerator>(entity, &k.rng)
                .map_or(0.0, |mut rng| rng.randf_range(-0.6, 0.6));
            -read::<Vector3>(entity, &k.heading).rotated(Vector3::UP, turn)
        } else {
            random_heading(entity, k)
        };
        write(entity, &k.heading, heading);
        let next = read::<f64>(entity, &k.age) + tune(entity, own, "turn_seconds", 3.0, k);
        write(entity, &k.next_turn, next);
    });
}

fn wander(entity: &mut Obj, delta: f64, own: u32, k: &Keys) {
    let speed = tune(entity, own, "speed", 3.0, k);
    if read::<f64>(entity, &k.age) >= read::<f64>(entity, &k.next_turn) {
        if WANDERER.own(entity) & RECONSIDER != 0 {
            entity.call(&k.reconsider, &[speed.to_variant()]);
        } else {
            reconsider(entity, speed);
        }
    }
    let heading: Vector3 = read(entity, &k.heading);
    drive(entity, own, heading, speed, delta, k);

    let hop = tune(entity, own, "hop", 0.0, k);
    if hop > 0.0
        && held::<RandomNumberGenerator>(entity, &k.rng)
            .is_some_and(|mut rng| f64::from(rng.randf()) < delta * 0.8)
    {
        if own & HOP != 0 {
            entity.call(&k.hop, &[hop.to_variant()]);
        } else {
            stock_hop(entity, hop);
        }
    }
}

fn chase(entity: &mut Obj, delta: f64, own: u32, k: &Keys) {
    let chasing = target(entity, own, k);
    let speed = tune(entity, own, "speed", 4.0, k);
    let Some(chasing) = chasing else {
        let wander: Vector3 = read(entity, &k.wander);
        drive(entity, own, wander, speed * 0.4, delta, k);
        return;
    };
    let Some(body) = body_of(entity) else {
        return;
    };
    let mut to = chasing.get_global_position() - body.get_global_position();
    to.y = 0.0;
    // Stops just short: a rigid body pressing on a player every tick pushes them round the map.
    if f64::from(to.length()) < tune(entity, own, "stand_off", 1.6, k) {
        look(entity, own, to, k);
    } else {
        drive(entity, own, to, speed, delta, k);
    }
}

fn spin(entity: &mut Obj, delta: f64, own: u32, k: &Keys) {
    let Some(mut body) = body_of(entity) else {
        return;
    };
    body.set_angular_velocity(Vector3::ZERO);
    let turn = (tune(entity, own, "rpm", 90.0, k) * 6.0).to_radians() * delta;
    body.rotate_y(turn as f32);

    let Some(mut props) =
        alive::<Object>(entity, &k.game).and_then(|game| alive::<Object>(&game, &k.props))
    else {
        return;
    };
    let reach = tune(entity, own, "reach", 4.0, k);
    let shove = tune(entity, own, "shove", 9.0, k);
    let mine = held::<Object>(entity, &k.instance);
    let centre = body.get_global_position();
    let Ok(live) = crate::gs_props::live(&mut props).try_to::<godot::builtin::AnyArray>() else {
        return;
    };
    for prop in live.iter_shared() {
        let Some(prop) = object(&prop) else {
            continue;
        };
        if mine.as_ref() == Some(&prop) || !read::<bool>(&prop, &k.prop_alive) {
            continue;
        }
        let Some(mut other) = alive::<RigidBody3D>(&prop, &k.node) else {
            continue;
        };
        if !other.is_inside_tree() {
            continue;
        }
        let mut away = other.get_global_position() - centre;
        away.y = 0.0;
        let distance = f64::from(away.length());
        if distance < 0.01
            || distance > reach
            || read::<bool>(&prop, &k.frozen)
            || !read::<StringName>(&prop, &k.held_by).is_empty()
        {
            continue;
        }
        let strength = shove * (1.0 - distance / reach) * f64::from(other.get_mass()) * delta;
        let push = (away / distance as f32 + Vector3::UP * 0.35) * strength as f32;
        other.apply_central_impulse(push);
    }
}
