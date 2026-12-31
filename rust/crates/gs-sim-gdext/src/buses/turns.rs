//! What Buses from Hell's buses drive into this tick, read from the game's own nodes: whom each hits, and which props it
//! breaks. What a hit does is the game's `_bus_hit`; what a prop does is gs-props'.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{BoxShape3D, CollisionShape3D, Node3D, RigidBody3D};
use godot::global::is_same;
use godot::prelude::*;

use super::{GSSimBuses, placed};
use crate::names::{held, names, read, read_array, read_dict};
use crate::stock::Stock;

/// The steps of a bus's turn a game may write itself, asked only when it does.
static STEPS: Stock = Stock::new(
    "bfh_game.gd",
    &[
        "driver_of",
        "_hit_runners",
        "_roof_of",
        "_touch",
        "_break_props_under",
    ],
);
const OWN_DRIVER: u32 = 1;
const OWN_HITS: u32 = 1 << 1;
const OWN_ROOF: u32 = 1 << 2;
const OWN_TOUCH: u32 = 1 << 3;
const OWN_BREAKS: u32 = 1 << 4;

names!(Keys {
    alive,
    break_now,
    break_props_under = "_break_props_under",
    bus_hit = "_bus_hit",
    bus_ids = "_bus_ids",
    bus_struck,
    buses = "_vehicles",
    controller,
    driver_of,
    health,
    hit_runners = "_hit_runners",
    impact,
    instance_id,
    live_props,
    node,
    players,
    prop_damage,
    props,
    ride,
    riders = "_rider_vehicle",
    riding,
    roof_of = "_roof_of",
    sides,
    state,
    touch = "_touch",
    vehicles,
    velocity,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// How the game measures a bus: half its box, how near its centre a runner is touched, the slowest it breaks a prop at,
/// how far above its roof a runner's feet can be and still be hit, and the side that is never hit.
#[derive(Clone, Copy, Default)]
pub(super) struct Shape {
    half: Vector3,
    reach: f32,
    break_speed: f64,
    roof_margin: f32,
    drivers: i64,
}

/// The slowest a bus and a runner close at and touch.
const TOUCH_SPEED: f64 = 1.0;
/// Where the roof is taken to be over a body with no box to read it from.
const ROOF: f32 = 3.0;

/// The top of a bus's hull in world height, from its own collider.
fn roof_of(body: &Gd<RigidBody3D>) -> f32 {
    let hull = body
        .get_node_or_null(&NodePath::from("Collision"))
        .and_then(|hull| hull.try_cast::<CollisionShape3D>().ok());
    let size = hull.as_ref().and_then(|hull| {
        let shape = hull.get_shape()?.try_cast::<BoxShape3D>().ok()?;
        Some(shape.get_size())
    });
    match (hull, size) {
        (Some(hull), Some(size)) => {
            let top = hull.get_position() + Vector3::new(0.0, size.y * 0.5, 0.0);
            (body.get_global_transform() * top).y
        }
        _ => body.get_global_position().y + ROOF,
    }
}

/// The first player aboard `bus`, or an empty name.
fn driver(players: &AnyDictionary, riders: &AnyDictionary, bus: &Variant) -> StringName {
    players
        .keys_shared()
        .find(|id| riders.get(id).is_some_and(|aboard| aboard == *bus))
        .map(|id| StringName::from(&id.to_string()))
        .unwrap_or_default()
}

/// The speed one player and the bus close at, and the way from the bus to them, when it hits them.
fn touch(
    k: &Keys,
    shape: Shape,
    player: &Gd<Node3D>,
    side: i64,
    body: &Gd<RigidBody3D>,
    roof: f32,
    velocity: Vector3,
) -> Option<(f64, Vector3)> {
    let up = held::<Object>(player, &k.health).is_some_and(|health| read(&health, &k.alive));
    if !up || read::<bool>(player, &k.riding) || side == shape.drivers {
        return None;
    }
    let feet = player.get_global_position();
    let offset = feet - body.get_global_position();
    // The sphere round a box wider than it is tall reaches over its top: nobody standing above the roof is hit.
    if offset.length() > shape.reach || feet.y > roof + shape.roof_margin {
        return None;
    }
    let state = held::<Object>(&held::<Object>(player, &k.controller)?, &k.state)?;
    let own: Vector3 = read(&state, &k.velocity);
    // Along the offset, which runs from the bus to the player: a bus coming at them closes at a positive speed.
    let closing = f64::from((velocity - own).dot(offset.try_normalized().unwrap_or_default()));
    (closing >= TOUCH_SPEED).then_some((closing, offset))
}

/// Every player against one bus, each read when their turn comes: a hit can kill, throw or unseat somebody.
fn runners(
    k: &Keys,
    shape: Shape,
    game: &Gd<Object>,
    body: &Gd<RigidBody3D>,
    velocity: Vector3,
    by: &StringName,
) {
    let own = STEPS.own(game);
    let roof = if own & OWN_ROOF == 0 {
        roof_of(body)
    } else {
        let answer = game.clone().call(&k.roof_of, &[body.to_variant()]);
        answer.try_to_relaxed::<f32>().unwrap_or_default()
    };
    let everybody: Vec<Variant> = read_dict(game, &k.players).keys_shared().collect();
    for who in everybody {
        if own & OWN_TOUCH == 0 {
            let _hit = hit(k, shape, game, &who, body, roof, velocity, by);
            continue;
        }
        let with = [
            who,
            body.to_variant(),
            roof.to_variant(),
            velocity.to_variant(),
            by.to_variant(),
        ];
        game.clone().call(&k.touch, &with);
    }
}

/// One player against one bus: the game's `_bus_hit` when it hits them, and whether it did.
#[allow(clippy::too_many_arguments)]
fn hit(
    k: &Keys,
    shape: Shape,
    game: &Gd<Object>,
    who: &Variant,
    body: &Gd<RigidBody3D>,
    roof: f32,
    velocity: Vector3,
    by: &StringName,
) -> bool {
    let player = read_dict(game, &k.players)
        .get(who)
        .and_then(|player| player.try_to::<Gd<Node3D>>().ok());
    let Some(player) = player else {
        return false;
    };
    let side = read_dict(game, &k.sides)
        .get(who)
        .and_then(|side| side.try_to_relaxed::<i64>().ok())
        .unwrap_or(0);
    let touched = touch(k, shape, &player, side, body, roof, velocity);
    let Some((closing, offset)) = touched else {
        return false;
    };
    let with = [
        player.to_variant(),
        by.to_variant(),
        closing.to_variant(),
        offset.to_variant(),
    ];
    static GAME: Stock = Stock::new("bfh_game.gd", &["_bus_hit"]);
    if GAME.extends(game) && GAME.own(game) == 0 {
        bus_hit(game, &player, by, closing, offset);
    } else {
        game.clone().call(&k.bus_hit, &with);
    }
    true
}

pub(crate) fn loading(game: &mut Gd<Object>, body: &Gd<Object>) -> bool {
    let key = body.get("player_id");
    static LOADING: Stock = Stock::new("bfh_game.gd", &["is_loading"]);
    if LOADING.own(game) != 0 {
        game.call("is_loading", vslice![body]).booleanize()
    } else {
        game.get("loading_fn")
            .try_to::<Callable>()
            .ok()
            .is_some_and(|f| f.is_valid() && f.call(std::slice::from_ref(&key)).booleanize())
    }
}

fn bus_hit(game: &Gd<Object>, player: &Gd<Node3D>, by: &StringName, closing: f64, offset: Vector3) {
    use crate::game_frame::{num, obj};
    let mut game = game.clone();
    let body = player.clone().upcast::<Object>();
    let key = body.get("player_id");
    if loading(&mut game, &body) {
        return;
    }
    let (Some(config), Some(mut combat)) = (obj(&game, "config"), obj(&game, "combat")) else {
        return;
    };
    let amount = if closing >= num(&config, "bus_lethal_speed") {
        num(&config, "runner_health") * 2.0
    } else {
        closing * num(&config, "bus_bump_damage")
    };
    let attacker = game
        .get("players")
        .to::<AnyDictionary>()
        .get(by)
        .and_then(|v| v.try_to::<Gd<Object>>().ok())
        .map_or(0, |a| a.get("entity_id").to::<i64>());
    let Some(mut hit) = crate::gs_combat::direct::make(
        attacker,
        body.get("entity_id").to(),
        amount,
        Variant::nil(),
    ) else {
        return;
    };
    let direction = offset.normalized();
    hit.set("point", &player.get_global_position().to_variant());
    hit.set("direction", &direction.to_variant());
    hit.set(
        "context",
        &vdict! {"why":StringName::from("bus")}.to_variant(),
    );
    crate::gs_combat::direct::apply(&mut combat, hit);
    let down = obj(&body, "health").is_some_and(|health| !health.get("alive").booleanize());
    game.emit_signal("run_over", vslice![key, by, down]);
    let sound = StringName::from(if down { "runner_down" } else { "runner_hit" });
    game.emit_signal("noise", vslice![sound, player.get_global_position()]);
    if let Some(mut state) = obj(&body, "controller").and_then(|c| obj(&c, "state")) {
        let velocity = state.get("velocity").to::<Vector3>() + direction * closing as f32 * 0.6;
        state.set("velocity", &velocity.to_variant());
    }
}

#[godot_api(secondary)]
impl GSSimBuses {
    #[func]
    fn bus_hit(
        game: Gd<Object>,
        player: Gd<Node3D>,
        by: StringName,
        closing: f64,
        offset: Vector3,
    ) {
        bus_hit(&game, &player, &by, closing, offset);
    }

    /// How the game measures a bus, for [method take_turns], [method break_under] and [method clear_under].
    #[func]
    fn set_shape(
        &mut self,
        half: Vector3,
        reach: f32,
        break_speed: f64,
        roof_margin: f32,
        drivers: i64,
    ) {
        crate::calls::hit("GSSimBuses.set_shape");
        self.shape = Shape {
            half,
            reach,
            break_speed,
            roof_margin,
            drivers,
        };
    }

    /// One tick of every living bus of `game`, in the order of its `_bus_ids`: `game._bus_hit(player, by, closing, offset)`
    /// for each runner it hits, then every prop in its box is told of the impact. A step the game's own class overrides
    /// ([`STEPS`]) is called instead of done here.
    #[func(gd_self)]
    pub(crate) fn take_turns(this: Gd<Self>, mut game: Gd<Object>) {
        crate::calls::hit("GSSimBuses.take_turns");
        KEYS.with(|k| {
            let (Some(vehicles), Some(ride)) = (
                held::<Object>(&game, &k.vehicles),
                held::<Object>(&game, &k.ride),
            ) else {
                return;
            };
            let shape = this.bind().shape;
            let own = STEPS.own(&game);
            let buses = read_dict(&vehicles, &k.buses);
            let ids: Vec<Variant> = read_array(&game, &k.bus_ids).iter_shared().collect();
            for id in ids {
                let Some(bus) = buses
                    .get(&id)
                    .and_then(|bus| bus.try_to::<Gd<Object>>().ok())
                    .filter(|bus| read::<bool>(bus, &k.alive))
                else {
                    continue;
                };
                let Some(body) = held::<RigidBody3D>(&bus, &k.node) else {
                    continue;
                };
                let velocity = body.get_linear_velocity();
                let by = if own & OWN_DRIVER == 0 {
                    let players = read_dict(&game, &k.players);
                    driver(&players, &read_dict(&ride, &k.riders), &id)
                } else {
                    let answer = game.call(&k.driver_of, std::slice::from_ref(&id));
                    StringName::from(&answer.stringify())
                };
                if own & OWN_HITS == 0 {
                    runners(k, shape, &game, &body, velocity, &by);
                } else {
                    let with = [body.to_variant(), velocity.to_variant(), by.to_variant()];
                    game.call(&k.hit_runners, &with);
                }
                let speed = f64::from(velocity.length());
                if own & OWN_BREAKS == 0 {
                    Self::break_under(this.clone(), game.clone(), bus, speed, by);
                } else {
                    let with = [bus.to_variant(), speed.to_variant(), by.to_variant()];
                    game.call(&k.break_props_under, &with);
                }
            }
        });
    }

    /// Every runner against one bus: the stock `_hit_runners`.
    #[func(gd_self)]
    fn hit_runners(
        this: Gd<Self>,
        game: Gd<Object>,
        body: Gd<RigidBody3D>,
        velocity: Vector3,
        by: StringName,
    ) {
        crate::calls::hit("GSSimBuses.hit_runners");
        let shape = this.bind().shape;
        KEYS.with(|k| runners(k, shape, &game, &body, velocity, &by));
    }

    /// One player against one bus, and whether it hit them: the stock `_touch`.
    #[func(gd_self)]
    fn touch_runner(
        this: Gd<Self>,
        game: Gd<Object>,
        who: Variant,
        body: Gd<RigidBody3D>,
        roof: f32,
        velocity: Vector3,
        by: StringName,
    ) -> bool {
        crate::calls::hit("GSSimBuses.touch_runner");
        let shape = this.bind().shape;
        KEYS.with(|k| hit(k, shape, &game, &who, &body, roof, velocity, &by))
    }

    /// The top of a bus's hull in world height: the stock `_roof_of`.
    #[func]
    fn roof_of(&self, body: Gd<RigidBody3D>) -> f32 {
        crate::calls::hit("GSSimBuses.roof_of");
        roof_of(&body)
    }

    /// Every prop in one bus's box hit at `speed`; none for a bus slower than the shape's break speed.
    #[func(gd_self)]
    fn break_under(this: Gd<Self>, game: Gd<Object>, bus: Gd<Object>, speed: f64, by: StringName) {
        crate::calls::hit("GSSimBuses.break_under");
        if speed >= this.bind().shape.break_speed {
            KEYS.with(|k| strike(k, this, game, &bus, &by, Some(speed)));
        }
    }

    /// Every prop in one bus's box broken, at any speed.
    #[func(gd_self)]
    pub(crate) fn clear_under(this: Gd<Self>, game: Gd<Object>, bus: Gd<Object>, by: StringName) {
        crate::calls::hit("GSSimBuses.clear_under");
        KEYS.with(|k| strike(k, this, game, &bus, &by, None));
    }
}

impl GSSimBuses {
    /// The rows of the held props whose bodies are in the box of a bus at `into`'s inverse.
    fn under(&self, into: Transform3D) -> Vec<usize> {
        let half = self.shape.half;
        let inside = |body: &Gd<Node3D>| {
            placed(body).is_some_and(|at| {
                let local = (into * at.origin).abs();
                local.x <= half.x && local.y <= half.y && local.z <= half.z
            })
        };
        self.props
            .iter()
            .enumerate()
            .filter(|(_, body)| body.as_ref().is_some_and(inside))
            .map(|(at, _)| at)
            .collect()
    }
}

/// Tells of each prop under `bus` (`bus_struck`), then hits it at `speed`, or breaks it outright without one.
fn strike(
    k: &Keys,
    mut this: Gd<GSSimBuses>,
    mut game: Gd<Object>,
    bus: &Gd<Object>,
    by: &StringName,
    speed: Option<f64>,
) {
    let (Some(mut damage), Some(mut spawner), Some(body)) = (
        held::<Object>(&game, &k.prop_damage),
        held::<Object>(&game, &k.props),
        held::<RigidBody3D>(bus, &k.node),
    ) else {
        return;
    };
    #[cfg(all(
        feature = "buses",
        feature = "vehicle",
        feature = "playlot",
        feature = "motor",
        feature = "volumes",
        feature = "events",
        feature = "players",
        feature = "weapon",
        feature = "present",
        feature = "killview",
        feature = "hull_view",
        feature = "rank"
    ))]
    let live = crate::buses_port::hazards::live(&mut spawner);
    #[cfg(not(all(
        feature = "buses",
        feature = "vehicle",
        feature = "playlot",
        feature = "motor",
        feature = "volumes",
        feature = "events",
        feature = "players",
        feature = "weapon",
        feature = "present",
        feature = "killview",
        feature = "hull_view",
        feature = "rank"
    )))]
    let live = spawner.call(&k.live_props, &[]);
    let Ok(props) = live.try_to::<AnyArray>() else {
        return;
    };
    if !is_same(&live, &this.bind().live) {
        let mut me = this.bind_mut();
        me.set_props(props.clone());
        me.live = live;
    }
    // The props themselves: breaking one may change the live list.
    let under: Vec<Gd<Object>> = this
        .bind()
        .under(body.get_global_transform().affine_inverse())
        .into_iter()
        .filter_map(|at| props.get(at)?.try_to().ok())
        .collect();
    for prop in under {
        if !prop.is_instance_valid() || !read::<bool>(&prop, &k.alive) {
            continue;
        }
        let id = prop.get(&k.instance_id);
        // Before the impact, which may break it: whoever put it here is credited with the bus finding it.
        game.emit_signal(&k.bus_struck, &[id.clone(), by.to_variant()]);
        match speed {
            Some(speed) => damage.call(&k.impact, &[id, speed.to_variant(), by.to_variant()]),
            None => damage.call(&k.break_now, &[id, by.to_variant()]),
        };
    }
}
