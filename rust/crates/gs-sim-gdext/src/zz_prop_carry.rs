//! `ZzPropCarry`'s tick: every loose prop in a survivor's hands moved to their hold point, and the look over the toys
//! for one held there.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Node3D, PhysicsRayQueryParameters3D, RigidBody3D};
use godot::prelude::*;

use crate::names::{alive, names, read, write};
use crate::zz_own::says_again;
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
            let now = toy_box.get(&k._now);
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
    if game.has_method(&k._carrier_of) {
        return game
            .clone()
            .call(&k._carrier_of, std::slice::from_ref(id))
            .try_to()
            .ok();
    }
    let found = if says_again(game, &["player_by_id"]) {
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
    let (living, down) = if says_again(&player, &["is_alive", "is_down"]) {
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
    if says_again(player, &["eye_position", "aim_direction"]) {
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
