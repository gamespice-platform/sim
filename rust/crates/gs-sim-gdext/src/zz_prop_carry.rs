//! `ZzPropCarry`'s tick: every loose prop in a survivor's hands moved to their hold point, and the look over the toys
//! for one held there.

#[cfg(feature = "zombie")]
pub(crate) mod actions;
#[cfg(feature = "zombie")]
mod explosion;
use crate::any_dict::AnySet as _;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Node3D, PhysicsRayQueryParameters3D, RigidBody3D};
use godot::prelude::*;

use crate::game_frame::{num, obj};
use crate::names::{alive, names, read, write};
use crate::stock::Stock;
use crate::zz_tick::{Obj, flag, int};
use godot::classes::rigid_body_3d::FreezeMode;

static CARRY: Stock = Stock::new(
    "zz_prop_carry.gd",
    &["put_down", "pick_up", "throw_held", "advance", "carrying"],
);
static TOYS: Stock = Stock::new("gs_prop_toy_box.gd", &["toy"]);
static GAME: Stock = Stock::new("zz_game.gd", &["_carrier_of", "player_by_id"]);
static PLAYER: Stock = Stock::new(
    "zz_player.gd",
    &["is_alive", "is_down", "eye_position", "aim_direction"],
);

fn clock(box_: &Obj) -> Variant {
    #[cfg(feature = "present")]
    if let Ok(native) = box_
        .get("_native")
        .try_to::<Gd<crate::toy_box::GSSimToyBox>>()
    {
        return native.bind().clock().to_variant();
    }
    box_.get("_now")
}

fn body_at(box_: &Obj, index: i64) -> Option<(Obj, Gd<RigidBody3D>)> {
    if !TOYS.extends(box_) || TOYS.own(box_) != 0 {
        let toy = box_
            .clone()
            .call("toy", vslice![index])
            .try_to::<Obj>()
            .ok()?;
        let body = alive::<RigidBody3D>(&toy, &StringName::from("body"))?;
        return Some((toy, body));
    }
    let toys = box_.get("toys").try_to::<AnyArray>().ok()?;
    KEYS.with(|keys| toy(keys, &toys, &index.to_variant()))
}

fn mass(toy: &Obj) -> f64 {
    toy.get("def")
        .try_to::<AnyDictionary>()
        .ok()
        .and_then(|d| d.get("mass"))
        .map_or(1.0, |mass| crate::game_frame::float(&mass))
}

pub(crate) fn carrying(carry: &mut Obj, id: &Variant) -> bool {
    if !CARRY.extends(carry) || CARRY.own(carry) & 16 != 0 {
        return carry
            .call("carrying", std::slice::from_ref(id))
            .booleanize();
    }
    carry.get("held").to::<AnyDictionary>().contains_key(id)
}

pub(crate) fn pick_up(
    carry: &mut Obj,
    box_: &Obj,
    id: &Variant,
    eye: Vector3,
    direction: Vector3,
    mask: i64,
) -> i64 {
    if !CARRY.extends(carry) || CARRY.own(carry) & 2 != 0 {
        return carry
            .call("pick_up", vslice![*box_, *id, eye, direction, mask])
            .to();
    }
    let Some(rules) = obj(box_, "rules") else {
        return -1;
    };
    let Ok(node) = box_.clone().try_cast::<Node3D>() else {
        return -1;
    };
    let mut held = carry.get("held").to::<AnyDictionary>();
    if !flag(box_, "authoritative")
        || !flag(&rules, "enabled")
        || !node.is_inside_tree()
        || held.contains_key(id)
    {
        return -1;
    }
    let Some(mut ray) =
        PhysicsRayQueryParameters3D::create(eye, eye + direction.normalized_or_zero() * 2.2)
    else {
        return -1;
    };
    ray.set_collision_mask((mask | int(box_, "loose_layer")) as u32);
    ray.set_collide_with_areas(false);
    let Some(mut space) = node
        .get_world_3d()
        .and_then(|world| world.get_direct_space_state())
    else {
        return -1;
    };
    let Some(collider) = space
        .intersect_ray(&ray)
        .get("collider")
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return -1;
    };
    if !collider.has_meta("gs_prop_toy") {
        return -1;
    }
    let Ok(mut toy) = collider.get_meta("gs_prop_toy").try_to::<Obj>() else {
        return -1;
    };
    let Some(mut body) = alive::<RigidBody3D>(&toy, &StringName::from("body")) else {
        return -1;
    };
    let kind = toy.get("kind").stringify().to_string();
    let index = int(&toy, "index");
    if !matches!(kind.as_str(), "ball" | "pin" | "barrel" | "crate" | "tyre")
        || mass(&toy) > num(carry, "max_mass")
        || held
            .iter_shared()
            .any(|(_, value)| value.try_to::<i64>().ok() == Some(index))
    {
        return -1;
    }
    carry.set("_box_id", &box_.instance_id().to_i64().to_variant());
    held.set(id, &index.to_variant());
    body.set_linear_velocity(Vector3::ZERO);
    body.set_angular_velocity(Vector3::ZERO);
    body.set_freeze_mode(FreezeMode::KINEMATIC);
    body.set_freeze_enabled(true);
    toy.set("touched_at", &clock(box_));
    index
}

pub(crate) fn put_down(carry: &mut Obj, box_: Option<&Obj>, id: &Variant) -> i64 {
    if !CARRY.extends(carry) || CARRY.own(carry) & 1 != 0 {
        return carry
            .call(
                "put_down",
                vslice![box_.map_or_else(Variant::nil, ToGodot::to_variant), *id],
            )
            .to();
    }
    let mut held = carry.get("held").to::<AnyDictionary>();
    let Some(index) = held.get(id).and_then(|v| v.try_to::<i64>().ok()) else {
        return -1;
    };
    held.remove(id);
    if let Some(box_) = box_.filter(|node| node.is_instance_valid())
        && let Some((mut toy, mut body)) = body_at(box_, index)
    {
        body.set_freeze_enabled(false);
        body.set_linear_velocity(Vector3::ZERO);
        body.set_angular_velocity(Vector3::ZERO);
        body.set_sleeping(false);
        toy.set("touched_at", &clock(box_));
    }
    index
}

pub(crate) fn throw_held(
    carry: &mut Obj,
    box_: &Obj,
    id: &Variant,
    direction: Vector3,
    scale: f64,
) -> i64 {
    if !CARRY.extends(carry) || CARRY.own(carry) & 4 != 0 {
        return carry
            .call("throw_held", vslice![*box_, *id, direction, scale])
            .to();
    }
    let index = put_down(carry, Some(box_), id);
    if index >= 0
        && let Some((toy, mut body)) = body_at(box_, index)
    {
        let speed = (90. * scale.max(0.) / mass(&toy).max(0.25)).min(14.);
        let heading = (direction.normalized_or_zero() + Vector3::UP * 0.15).normalized_or_zero();
        body.set_linear_velocity(heading * speed as f32);
        body.set_sleeping(false);
    }
    index
}

pub(crate) fn move_held(game: &Obj, box_: &Obj, mask: i64) {
    let Some(mut carry) = obj(game, "prop_carry") else {
        return;
    };
    if !CARRY.extends(&carry) || CARRY.own(&carry) & 8 != 0 {
        carry.call("advance", vslice![*box_, *game, mask]);
        return;
    }
    let Ok(mut held) = carry.get("held").try_to::<AnyDictionary>() else {
        return;
    };
    if held.is_empty() {
        return;
    }
    if int(&carry, "_box_id") != box_.instance_id().to_i64() {
        held.clear();
        return;
    }
    let (Ok(native), Ok(node)) = (
        carry.get("_native").try_to::<Gd<GSSimZzPropCarry>>(),
        box_.clone().try_cast::<Node3D>(),
    ) else {
        return;
    };
    let dropped = native.bind().advance(held, node, game.clone(), mask);
    for id in dropped.iter_shared() {
        put_down(&mut carry, Some(box_), &id);
    }
}
use crate::zz_survivor::{aim, is_alive, stand};

/// Metres a held prop is from the eye, kept off a wall, and moved back from one it would touch (`ZzPropCarry`).
const HOLD_DISTANCE: f32 = 1.3;
const WALL_GAP: f32 = 0.15;
const WALL_BACK: f32 = WALL_GAP + 0.1;
/// Metres from the hold point a prop still counts as held there.
const AT_HOLD: f32 = 0.6;
/// `ZzPlayer.Life.DOWN`.
const DOWN: i64 = 1;

names!(Keys {
    _carrier_of,
    _now,
    body,
    kind,
    life,
    player_by_id,
    players,
    touched_at,
    toys,
    watching
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// Moves what the survivors carry.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzPropCarry {}

#[godot_api]
impl GSSimZzPropCarry {
    #[func]
    fn pick(
        mut carry: Obj,
        box_: Option<Obj>,
        id: StringName,
        eye: Vector3,
        direction: Vector3,
        mask: i64,
    ) -> i64 {
        crate::calls::hit("GSSimZzPropCarry.pick");
        let _entered = crate::stock::entered(&carry, "pick_up");
        box_.map_or(-1, |node| {
            pick_up(&mut carry, &node, &id.to_variant(), eye, direction, mask)
        })
    }

    #[func]
    fn put(mut carry: Obj, box_: Option<Obj>, id: StringName) -> i64 {
        crate::calls::hit("GSSimZzPropCarry.put");
        let _entered = crate::stock::entered(&carry, "put_down");
        put_down(&mut carry, box_.as_ref(), &id.to_variant())
    }

    #[func]
    fn throw_prop(
        mut carry: Obj,
        box_: Obj,
        id: StringName,
        direction: Vector3,
        scale: f64,
    ) -> i64 {
        crate::calls::hit("GSSimZzPropCarry.throw_prop");
        let _entered = crate::stock::entered(&carry, "throw_held");
        throw_held(&mut carry, &box_, &id.to_variant(), direction, scale)
    }

    /// Moves every prop of [param held] (player id to toy index) in [param toy_box] to its carrier's hold point, short
    /// of what [param mask] stops. The ids whose prop is to be put down: the carrier is gone, dead, down or watching,
    /// or the prop is gone.
    #[func]
    pub(crate) fn advance(
        &self,
        held: AnyDictionary,
        toy_box: Gd<Node3D>,
        game: Gd<Object>,
        mask: i64,
    ) -> VarArray {
        crate::calls::hit("GSSimZzPropCarry.advance");
        let mut dropped = VarArray::new();
        KEYS.with(|k| {
            let toys: AnyArray = toy_box
                .get(&k.toys)
                .try_to()
                .unwrap_or_else(|_| crate::any_dict::no_array());
            let now = clock(&toy_box.clone().upcast());
            let mut space = toy_box
                .get_world_3d()
                .and_then(|w| w.clone().get_direct_space_state());
            for (id, index) in held.iter_shared().collect::<Vec<_>>() {
                let found = carrier(k, &game, &id)
                    .and_then(|p| sight(&p))
                    .zip(toy(k, &toys, &index));
                let Some(((eye, aim), (mut toy, mut body))) = found else {
                    dropped.push(&id);
                    continue;
                };
                let mut spot = eye + aim * HOLD_DISTANCE;
                let ray = PhysicsRayQueryParameters3D::create(eye, spot + aim * WALL_GAP);
                if let (Some(space), Some(mut ray)) = (space.as_mut(), ray) {
                    ray.set_collision_mask(mask as u32);
                    ray.set_collide_with_areas(false);
                    let wall = space.intersect_ray(&ray);
                    if let Some(at) = wall
                        .get("position")
                        .and_then(|at| at.try_to::<Vector3>().ok())
                    {
                        spot = at - aim * WALL_BACK;
                    }
                }
                let turned = Basis::from_axis_angle(Vector3::UP, (-aim.x).atan2(-aim.z));
                body.set_global_transform(Transform3D::new(turned, spot));
                write(&mut toy, &k.touched_at, now.clone());
            }
        });
        dropped
    }

    /// Whether one of [param toys] of a kind in [param kinds] is held (frozen) at [param spot].
    #[func]
    pub(crate) fn at_hold(&self, toys: AnyArray, spot: Vector3, kinds: Array<StringName>) -> bool {
        crate::calls::hit("GSSimZzPropCarry.at_hold");
        KEYS.with(|k| {
            toys.iter_shared().any(|toy| {
                let Some(toy) = toy
                    .try_to::<Gd<Object>>()
                    .ok()
                    .filter(|t| t.is_instance_valid())
                else {
                    return false;
                };
                alive::<RigidBody3D>(&toy, &k.body).is_some_and(|body| {
                    body.is_freeze_enabled()
                        && body.get_global_position().distance_to(spot) < AT_HOLD
                        && kinds.contains(&read::<StringName>(&toy, &k.kind))
                })
            })
        })
    }
}

/// The survivor `id` when they may still carry: alive, up and playing. A game with a `_carrier_of` of its own is asked.
fn carrier(k: &Keys, game: &Gd<Object>, id: &Variant) -> Option<Gd<Object>> {
    if (!GAME.extends(game) || GAME.own(game) & 1 != 0) && game.has_method(&k._carrier_of) {
        return game
            .clone()
            .call(&k._carrier_of, std::slice::from_ref(id))
            .try_to()
            .ok();
    }
    let found = if !GAME.extends(game) || GAME.own(game) & 2 != 0 {
        game.clone().call(&k.player_by_id, std::slice::from_ref(id))
    } else {
        game.get(&k.players)
            .try_to::<AnyDictionary>()
            .ok()?
            .get(id)?
    };
    let player = found
        .try_to::<Gd<Object>>()
        .ok()
        .filter(|p| p.is_instance_valid())?;
    let (living, down) = if !PLAYER.extends(&player) || PLAYER.own(&player) & 3 != 0 {
        let mut asked = player.clone();
        (
            asked.call("is_alive", &[]).booleanize(),
            asked.call("is_down", &[]).booleanize(),
        )
    } else {
        (is_alive(&player), read::<i64>(&player, &k.life) == DOWN)
    };
    (living && !down && !read::<bool>(&player, &k.watching)).then_some(player)
}

/// Where a survivor's eye is and looks.
fn sight(player: &Gd<Object>) -> Option<(Vector3, Vector3)> {
    if !PLAYER.extends(player) || PLAYER.own(player) & 12 != 0 {
        let mut asked = player.clone();
        let eye = asked.call("eye_position", &[]).try_to().ok()?;
        return Some((eye, asked.call("aim_direction", &[]).try_to().ok()?));
    }
    Some((stand(player)?.1, aim(player)?))
}

/// The toy at `index` and its body.
fn toy(k: &Keys, toys: &AnyArray, index: &Variant) -> Option<(Gd<Object>, Gd<RigidBody3D>)> {
    let index = usize::try_from(index.try_to::<i64>().ok()?).ok()?;
    let toy = toys
        .get(index)?
        .try_to::<Gd<Object>>()
        .ok()
        .filter(|t| t.is_instance_valid())?;
    let body = alive(&toy, &k.body)?;
    Some((toy, body))
}
