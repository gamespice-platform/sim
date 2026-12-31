//! The phone's auto-fire: whether the touch controls may act, and what the crosshair is on. Both are asked every frame.

use godot::classes::{Camera3D, Node3D, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;

use super::map::{alive, child, flag, num, real};
use super::view::GSSimWipeoutView;
use crate::stock::Stock;

type Obj = Gd<Object>;
static GAME: Stock = Stock::new("wo_game.gd", &["team_of"]);
static CONFIG: Stock = Stock::new("wo_config.gd", &["teams"]);

/// `GSMobileAutoFire`'s TARGET_NONE, TARGET_ENEMY and TARGET_FRIEND.
const NONE: i64 = 0;
const ENEMY: i64 = 1;
const FRIEND: i64 = 2;
/// A body's width for the crosshair test, metres.
const BODY_RADIUS: f32 = 0.45;

/// Whether the ray from `from` along `dir` (unit) passes within `radius` of the upright body whose feet are at `feet`,
/// `height` tall, in front of the eye.
fn ray_hits_body(from: Vector3, dir: Vector3, feet: Vector3, height: f32, radius: f32) -> bool {
    let w = from - feet;
    let denom = height * (dir.y * dir.y - 1.0);
    let share = if denom.abs() < 0.0001 {
        0.5
    } else {
        (dir.y * dir.dot(w) - w.y) / denom
    };
    let on_segment = feet + Vector3::new(0.0, height * share.clamp(0.0, 1.0), 0.0);
    let t = dir.dot(on_segment - from);
    t > 0.0 && (from + dir * t).distance_to(on_segment) <= radius
}

fn height(body: &Obj) -> f32 {
    child(body, "controller")
        .and_then(|controller| child(&controller, "tunables"))
        .map_or(1.8, |tunables| real(&tunables, "stand_height") as f32)
}

fn team_of(game: &mut Obj, body: &Obj) -> i64 {
    let id = StringName::from(&body.get("player_id").stringify());
    if !GAME.extends(game) || GAME.own(game) != 0 {
        return game
            .call("team_of", vslice![id])
            .try_to()
            .unwrap_or_default();
    }
    game.get("sides")
        .to::<VarDictionary>()
        .get(&id)
        .and_then(|side| side.try_to().ok())
        .unwrap_or_default()
}

fn teams(game: &Obj) -> bool {
    let Some(mut config) = child(game, "config") else {
        return false;
    };
    if !CONFIG.extends(&config) || CONFIG.own(&config) != 0 {
        return config.call("teams", &[]).booleanize();
    }
    num(&config, "team_count") >= 2
}

/// A living player on another side. Solo, every side is its own, so everyone else is one; the dead and the watchers are
/// never shot.
fn is_enemy(game: &mut Obj, me: &Obj, other: &Obj) -> bool {
    if !alive(other) || flag(other, "watching") {
        return false;
    }
    let mine = team_of(game, me);
    let theirs = team_of(game, other);
    !(mine > 0 && mine == theirs && teams(game))
}

#[godot_api(secondary)]
impl GSSimWipeoutView {
    /// `GSMobileControls.live_fn`: alive, playing, not under the cover.
    #[func]
    fn touch_live(client: Variant) -> bool {
        crate::calls::hit("GSSimWipeoutView.touch_live");
        let Ok(mut client) = client.try_to::<Obj>() else {
            return false;
        };
        child(&client, "player").is_some_and(|player| alive(&player))
            && super::camera::mode(&mut client) == 0
            && !super::client::covered(&mut client)
    }

    /// `GSMobileControls.crosshair_fn`: what the drawn camera looks at.
    #[func]
    fn touch_crosshair(client: Variant) -> i64 {
        crate::calls::hit("GSSimWipeoutView.touch_crosshair");
        let Ok(client) = client.try_to::<Gd<Node>>() else {
            return NONE;
        };
        if !client.is_inside_tree() {
            return NONE;
        }
        let client = client.upcast::<Object>();
        let (Some(camera), Some(me), Some(game)) = (
            child(&client, "camera").and_then(|camera| camera.try_cast::<Camera3D>().ok()),
            child(&client, "player"),
            child(&client, "game"),
        ) else {
            return NONE;
        };
        let mask = child(&game, "physics").map_or(0, |physics| super::listen::mask(physics, true));
        let space = camera
            .get_world_3d()
            .and_then(|world| world.get_direct_space_state());
        let at = camera.get_global_transform();
        Self::crosshair_kind(at.origin, -at.basis.col_c(), me, game, space, mask)
    }

    /// What a ray is on: the nearest body it passes through. ENEMY for a living opponent, FRIEND for a team-mate or the
    /// dead (never shot), NONE when nothing is or a wall or prop is in front. One analytic test a body and at most one
    /// physics ray.
    #[func]
    fn crosshair_kind(
        eye: Vector3,
        forward: Vector3,
        me: Obj,
        mut game: Obj,
        space: Option<Gd<PhysicsDirectSpaceState3D>>,
        mask: i64,
    ) -> i64 {
        let mut best: Option<(Obj, Vector3)> = None;
        let mut best_t = f32::INFINITY;
        for player in game
            .get("players")
            .to::<godot::builtin::AnyDictionary>()
            .iter_shared()
            .filter_map(|(_, player)| player.try_to::<Gd<Node3D>>().ok())
        {
            if player.instance_id() == me.instance_id() || !player.is_inside_tree() {
                continue;
            }
            let feet = player.get_global_position();
            let body = player.upcast::<Object>();
            let tall = height(&body);
            let t = forward.dot(feet - eye);
            if t < -tall || t >= best_t || !ray_hits_body(eye, forward, feet, tall, BODY_RADIUS) {
                continue;
            }
            best_t = t;
            best = Some((body, feet + Vector3::new(0.0, tall * 0.6, 0.0)));
        }
        let Some((other, aim)) = best else {
            return NONE;
        };
        if !is_enemy(&mut game, &me, &other) {
            return FRIEND;
        }
        if mask != 0
            && let Some(mut space) = space
            && let Some(mut ray) = PhysicsRayQueryParameters3D::create(eye, aim)
        {
            ray.set_collision_mask(mask as u32);
            if !space.intersect_ray(&ray).is_empty() {
                return NONE;
            }
        }
        ENEMY
    }
}
