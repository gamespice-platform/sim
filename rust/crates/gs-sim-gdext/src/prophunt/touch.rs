//! The phone's auto-fire in Prop Hunt: what the crosshair is on, asked every frame by gs-mobile's overlay. A living prop's
//! hull is an enemy; real furniture never is, a hunter pays health for it.
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Node, Node3D, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;

type Obj = Gd<Object>;

/// `GSMobileAutoFire`'s TARGET_NONE, TARGET_ENEMY and TARGET_FRIEND.
const NONE: i64 = 0;
const ENEMY: i64 = 1;
const FRIEND: i64 = 2;
/// `PhTouch.MAX_RANGE`: a prop further off is nothing.
const MAX_RANGE: f32 = 60.0;
/// A standing player's height without a controller.
const TALL: f64 = 1.8;

static TOUCH: Stock = Stock::new("ph_touch.gd", &["_crosshair"]);
static GAME: Stock = Stock::new("ph_game.gd", &["team_of"]);
static PLAYER: Stock = Stock::new("ph_player.gd", &["hull_height"]);
static PHYSICS: Stock = Stock::new("gs_physics_layout.gd", &["mask_of"]);

/// One living player the ray may pass through.
struct Hull {
    feet: Vector3,
    height: f32,
    radius: f32,
    friend: bool,
}

/// How far along `dir` (unit) the ray comes closest to the hull's upright line; `None` when it misses or is behind the eye.
fn along(eye: Vector3, dir: Vector3, hull: &Hull) -> Option<f32> {
    let w = eye - hull.feet;
    let denom = hull.height * (dir.y * dir.y - 1.0);
    let share = if denom.abs() < 0.0001 {
        0.5
    } else {
        (dir.y * dir.dot(w) - w.y) / denom
    };
    let line = hull.feet + Vector3::UP * (hull.height * share.clamp(0.0, 1.0));
    let t = dir.dot(line - eye);
    (t > 0.0 && (eye + dir * t).distance_to(line) <= hull.radius).then_some(t)
}

/// The nearest hull the ray passes through: a fellow's holds fire, a prop's is an enemy unless it is too far or a wall is
/// in front.
fn kind(
    eye: Vector3,
    dir: Vector3,
    hulls: impl Iterator<Item = Hull>,
    space: Option<Gd<PhysicsDirectSpaceState3D>>,
    mask: i64,
) -> i64 {
    let mut best: Option<(f32, Hull)> = None;
    for hull in hulls {
        if let Some(t) = along(eye, dir, &hull)
            && best.as_ref().is_none_or(|(nearest, _)| t < *nearest)
        {
            best = Some((t, hull));
        }
    }
    let Some((t, hull)) = best else {
        return NONE;
    };
    if hull.friend {
        return FRIEND;
    }
    if t > MAX_RANGE {
        return NONE;
    }
    if mask != 0
        && let Some(mut space) = space
        && let Some(mut ray) =
            PhysicsRayQueryParameters3D::create(eye, hull.feet + Vector3::UP * (hull.height * 0.5))
    {
        ray.set_collision_mask(mask as u32);
        if !space.intersect_ray(&ray).is_empty() {
            return NONE;
        }
    }
    ENEMY
}

/// `PhGame.team_of`, asked of a game that answers it itself.
fn team(game: &mut Obj, own: bool, sides: &AnyDictionary, player: &Obj) -> i64 {
    let id = player.get("player_id");
    let side = if own {
        game.call("team_of", &[id])
    } else {
        sides.get(&id).unwrap_or_default()
    };
    side.try_to_relaxed().unwrap_or(0)
}

/// The physics layer the map's walls are on, as a mask.
fn walls(game: &Obj) -> i64 {
    let Some(mut physics) = obj(game, "physics") else {
        return 0;
    };
    let id = StringName::from("world");
    if !PHYSICS.extends(&physics) || PHYSICS.own(&physics) != 0 {
        let ids = Array::from(&[id][..]);
        return physics
            .call("mask_of", vslice![ids])
            .try_to()
            .unwrap_or_default();
    }
    let layers: AnyDictionary = physics.get("_by_id").to();
    layers
        .get(&id)
        .and_then(|layer| layer.try_to::<Obj>().ok())
        .map(|layer| num(&layer, "bit") as i64)
        .filter(|bit| (0..63).contains(bit))
        .map_or(0, |bit| 1 << bit)
}

fn hull_of(player: &Gd<Node3D>, friend: bool) -> Hull {
    let feet = player.get_global_position();
    let mut body = player.clone().upcast::<Object>();
    let tunables = obj(&body, "controller").and_then(|c| obj(&c, "tunables"));
    let height = if PLAYER.own(&body) != 0 {
        crate::game_frame::float(&body.call("hull_height", &[]))
    } else {
        tunables.as_ref().map_or(TALL, |t| num(t, "stand_height"))
    };
    Hull {
        feet,
        height: height as f32,
        radius: tunables.map_or(0.0, |t| num(&t, "radius")) as f32,
        friend,
    }
}

/// Whether `node`, the overlay's parent, is Prop Hunt's touch layer with a client behind it.
pub(crate) fn asks(node: &Obj) -> bool {
    TOUCH.extends(node) && obj(node, "owner_client").is_some()
}

/// What the drawn camera's crosshair is on, for the touch layer `touch`. A script's own `_crosshair` answers instead.
pub(crate) fn crosshair(touch: &mut Obj) -> i64 {
    if TOUCH.own(touch) != 0 {
        return touch
            .call("_crosshair", &[])
            .try_to_relaxed()
            .unwrap_or(NONE);
    }
    crate::calls::hit("GSSimPhTouch.crosshair");
    let Some(host) = obj(touch, "owner_client").and_then(|host| host.try_cast::<Node>().ok())
    else {
        return NONE;
    };
    if !host.is_inside_tree() {
        return NONE;
    }
    let camera = host.get_viewport().and_then(|view| view.get_camera_3d());
    let host = host.upcast::<Object>();
    let (Some(camera), Some(mut game), Some(me)) =
        (camera, obj(&host, "game"), obj(&host, "player"))
    else {
        return NONE;
    };
    let own = GAME.own(&game) != 0;
    let sides: AnyDictionary = game.get("sides").to();
    let mine = team(&mut game, own, &sides, &me);
    let players: AnyDictionary = game.get("players").to();
    let mut hulls = Vec::new();
    for (_, player) in players.iter_shared() {
        let Ok(player) = player.try_to::<Gd<Node3D>>() else {
            continue;
        };
        let body = player.clone().upcast::<Object>();
        if body == me || !super::world::requests::alive(&body) {
            continue;
        }
        let friend = team(&mut game, own, &sides, &body) == mine;
        hulls.push(hull_of(&player, friend));
    }
    let space = camera
        .get_world_3d()
        .and_then(|world| world.get_direct_space_state());
    kind(
        camera.get_global_position(),
        -camera.get_global_basis().col_c(),
        hulls.into_iter(),
        space,
        walls(&game),
    )
}

/// The crosshair test on its own, for the suite.
#[derive(GodotClass)]
#[class(no_init, base = RefCounted)]
pub struct GSSimPhTouch {}

#[godot_api]
impl GSSimPhTouch {
    /// What the ray is on, from `hulls` (`{feet, height, radius, friend}`): `GSMobileAutoFire`'s target kinds.
    #[func]
    fn crosshair_kind(
        eye: Vector3,
        forward: Vector3,
        hulls: AnyArray,
        space: Option<Gd<PhysicsDirectSpaceState3D>>,
        mask: i64,
    ) -> i64 {
        let read = |hull: &VarDictionary, key: &str| {
            crate::game_frame::float(&hull.get(key).unwrap_or_default()) as f32
        };
        let rows = hulls
            .iter_shared()
            .map(|row| crate::any_dict::element(&row))
            .map(|hull| Hull {
                feet: hull
                    .get("feet")
                    .and_then(|feet| feet.try_to().ok())
                    .unwrap_or_default(),
                height: read(&hull, "height"),
                radius: read(&hull, "radius"),
                friend: hull.get("friend").is_some_and(|friend| friend.booleanize()),
            });
        kind(eye, forward, rows, space, mask)
    }
}
