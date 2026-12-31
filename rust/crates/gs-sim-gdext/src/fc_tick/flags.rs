//! Fatal Contact's flags after they advanced: a dropped flag's flight and the carriers who hold one-handed items only.

use godot::builtin::AnyArray;
use godot::prelude::*;

use super::{as_object, float, int, path, player, vec3};
use crate::fatal_contact::move_speed;
use crate::flag_flight::GSSimFlagFlight;
use crate::flat_trace::GSSimFlatBvh;
use crate::flight_sweep::FlatWorld;
use crate::stock::Stock;

/// `GSObjectiveFlag.State.DROPPED`.
const DROPPED: i64 = 2;

static GLASS_TRACE: Stock = Stock::new("fc_glass_trace.gd", &["flag_flight"]);
/// The one glass rule the flight knows; a game's own keeps the flag where it was let go.
const GLASS_SIGHT: &str = "/gs_map_glass_sight.gd";
static FLAG: Stock = Stock::new("gs_objective_flag.gd", &["home_team"]);

/// The drop key gets first refusal while a player carries a flag.
pub(super) fn try_drop(
    carry: &Gd<Object>,
    game: &Gd<Object>,
    id: i64,
    player: &Gd<Object>,
) -> bool {
    static CARRY: Stock = Stock::new("fc_flag_carry.gd", &["try_drop", "carried"]);
    if !carry
        .clone()
        .try_cast::<godot::classes::Script>()
        .is_ok_and(|script| {
            script.get_path().to_string().ends_with("/fc_flag_carry.gd")
                && CARRY.own_script(script) == 0
        })
    {
        return carry
            .clone()
            .call("try_drop", &vslice![game, id, player])
            .booleanize();
    }
    if !carry.get("drop_key").booleanize() || !game.get("is_authority").booleanize() {
        return false;
    }
    let Some(objectives) = path(game, &["objectives"]) else {
        return false;
    };
    let Some(mut ctf) = path(&objectives, &["ctf"]) else {
        return false;
    };
    let key = GString::from(&id.to_string());
    static CTF: Stock = Stock::new("gs_objective_ctf.gd", &["carried_by"]);
    let held = if CTF.extends(&ctf) && CTF.own(&ctf) == 0 {
        crate::gs_objective::drive::flags_of(&mut ctf).and_then(|flags| {
            flags
                .iter_shared()
                .filter_map(|v| as_object(&v))
                .find(|flag| {
                    int(&flag.get("state")) == 1 && flag.get("carrier").to::<GString>() == key
                })
        })
    } else {
        as_object(&ctf.call("carried_by", &vslice![key]))
    };
    let Some(mut flag) = held else { return false };
    let eye = super::who::muzzle(&mut player.clone());
    let aim = super::who::player_aim(player);
    let trace = path(game, &["combat", "trace"]);
    let ray = |from: Vector3, dir: Vector3, limit: f64| {
        let trace = trace.as_ref()?;
        #[cfg(feature = "weapon")]
        return crate::gs_combat::resolve::bullets::world_hit(trace, from, dir, limit);
        #[cfg(not(feature = "weapon"))]
        {
            let hit = as_object(&trace.clone().call("_world_ray", &vslice![from, dir, limit]))?;
            (float(&hit.get("distance")) >= 0.0).then(|| vec3(&hit.get("point")))
        }
    };
    let reach = float(&carry.get("REACH")) as f32;
    let radius = float(&carry.get("RADIUS")) as f32;
    let up = Vector3::UP * float(&carry.get("BODY_UP")) as f32;
    let distance = ray(eye, aim, f64::from(reach + radius))
        .map_or(reach, |point| (eye.distance_to(point) - radius).max(0.0));
    let mut at = eye + aim * distance - up;
    let physics = carry.get("physics").booleanize();
    if !physics && let Some(floor) = ray(at + up, Vector3::DOWN, 50.0) {
        at.y = floor.y;
    }
    static DROP: Stock = Stock::new("gs_objective_flag.gd", &["drop"]);
    if DROP.extends(&flag) && DROP.own(&flag) == 0 {
        if int(&flag.get("state")) != 1 || path(&flag, &["def"]).is_none() {
            return false;
        }
        crate::gs_objective::drive::drop_flag(&mut flag, at);
    } else if !as_object(&flag.call("drop", &vslice![at]))
        .is_some_and(|result| result.get("ok").booleanize())
    {
        return false;
    }
    let velocity = if physics {
        let speed = path(player, &["controller", "state"])
            .map_or(Vector3::ZERO, |state| vec3(&state.get("velocity")));
        aim * float(&carry.get("drop_speed")) as f32 + speed
    } else {
        Vector3::INF
    };
    let team = home_team(&mut flag);
    objectives
        .get("flag_motion")
        .call("set", &vslice![team, velocity]);
    true
}

/// The side a flag belongs to.
fn home_team(flag: &mut Gd<Object>) -> Variant {
    if FLAG.own(flag) != 0 || !FLAG.extends(flag) {
        return flag.call("home_team", &[]);
    }
    let def = path(flag, &["def"]);
    def.map_or(0, |def| int(&def.get("initial_team")))
        .to_variant()
}

/// `fc_glass_trace.gd`'s flight, bound to this tick's space, shots' mask and jail cell. The script makes it once.
fn glass_flight(trace: &mut Gd<Object>, ball: &PackedFloat64Array) -> Option<Gd<Object>> {
    let world = as_object(&trace.get("_world"))?;
    if trace.get("_flight_missing").booleanize() {
        return None;
    }
    let glass = as_object(&trace.get("glass"));
    if let Some(glass) = &glass {
        let script = glass.get_script()?;
        if !script.get_path().to_string().ends_with(GLASS_SIGHT) {
            return None;
        }
    }
    let Ok(mut flight) = trace.get("_flight").try_to::<Gd<GSSimFlagFlight>>() else {
        return as_object(&trace.call("flag_flight", &[ball.to_variant()]));
    };
    let space = world.get("direct_space_state").try_to().ok()?;
    let mask = int(&trace.get("collision_mask")) as u32;
    let exclude = trace.get("exclude_rids").try_to().unwrap_or_default();
    let mut bound = flight.bind_mut();
    bound.begin(space, mask, exclude);
    if let Some(glass) = glass {
        bound.cell(
            int(&glass.get("glass_mask")) as u32,
            int(&glass.get("world_mask")) as u32,
            vec3(&glass.get("centre")),
            float(&glass.get("radius")),
            glass.get("block_shots").booleanize(),
        );
    }
    drop(bound);
    Some(flight.upcast())
}

/// The flags' flight for this tick: the trace's own (`fc_glass_trace.gd`), else one over a `GSTraceFlat`.
fn flight_of(trace: &mut Gd<Object>, ball: &PackedFloat64Array) -> Option<Gd<Object>> {
    if GLASS_TRACE.extends(trace) && GLASS_TRACE.own(trace) == 0 {
        return glass_flight(trace, ball);
    }
    if trace.has_method("flag_flight") {
        return as_object(&trace.call("flag_flight", &[ball.to_variant()]));
    }
    crate::flat_trace::prepare(trace);
    let corners = trace.get("_corners").try_to::<PackedVector3Array>().ok()?;
    let world = FlatWorld {
        bvh: trace.get("_bvh").try_to::<Gd<GSSimFlatBvh>>().ok(),
        corners,
        floor_y: float(&trace.get("floor_y")),
    };
    GSSimFlagFlight::flat(ball.as_slice(), world).map(Gd::upcast)
}

/// How a flag leaves its dropper's hand when nothing threw it: with half the dropper's speed.
fn let_go(carry: &Gd<Object>, players: &Variant, flag: &Gd<Object>) -> Vector3 {
    if !carry.get("physics").booleanize() {
        return Vector3::INF;
    }
    let dropper = flag.get("dropper").to_string().parse::<i64>().ok();
    dropper
        .and_then(|id| player(players, id))
        .and_then(|by| path(&by, &["controller", "state"]))
        .map_or(Vector3::ZERO, |state| vec3(&state.get("velocity")) * 0.5)
}

/// Server, after the flags advance: a dropped flag in flight falls, slides to a stop and bounces off walls. Only its
/// foot moves, so it stays upright. `carry` is fc_flag_carry.gd.
pub(super) fn fly(
    carry: &mut Gd<Object>,
    game: &Gd<Object>,
    ctf: &mut Gd<Object>,
    motion: &Variant,
    delta: f64,
) -> Option<()> {
    let players = game.get("_players");
    let trace = path(game, &["combat", "trace"]);
    let mut ball = PackedFloat64Array::new();
    for name in ["GRAVITY", "FRICTION", "BOUNCE", "RADIUS", "BODY_UP"] {
        ball.push(float(&carry.get(name)));
    }
    let mut flight: Option<Option<Gd<Object>>> = None;
    let mut flown = 0;
    let flags = crate::gs_objective::drive::flags_of(ctf)?;
    for mut flag in flags.iter_shared().filter_map(|flag| as_object(&flag)) {
        let team = home_team(&mut flag);
        if int(&flag.get("state")) != DROPPED {
            motion.call("erase", std::slice::from_ref(&team));
            continue;
        }
        if !motion.call("has", std::slice::from_ref(&team)).booleanize() {
            let started = let_go(carry, &players, &flag);
            motion.call("set", &[team.clone(), started.to_variant()]);
        }
        let velocity = vec3(&motion.call("get", std::slice::from_ref(&team)));
        let Some(mut trace) = trace.clone().filter(|_| velocity != Vector3::INF) else {
            continue;
        };
        let flight = flight.get_or_insert_with(|| flight_of(&mut trace, &ball));
        let Some(flight) = flight.as_mut() else {
            // Without a flight (a game's own glass rule), the flag lies where it was let go.
            motion.call("set", &[team, Vector3::INF.to_variant()]);
            continue;
        };
        let moved = flight.call(
            "fly",
            &[flag.get("at"), velocity.to_variant(), delta.to_variant()],
        );
        let Ok(moved) = moved.try_to::<PackedVector3Array>() else {
            continue;
        };
        let &[at, velocity, rest, ..] = moved.as_slice() else {
            continue;
        };
        flag.set("at", &at.to_variant());
        flown += 1;
        let kept = if rest.x != 0.0 {
            Vector3::INF
        } else {
            velocity
        };
        motion.call("set", &[team.clone(), kept.to_variant()]);
        if f64::from(velocity.y) < -float(&carry.get("LOST_SPEED")) {
            crate::gs_objective::drive::return_flag(&mut flag, GString::new());
            motion.call("erase", std::slice::from_ref(&team));
        }
    }
    if flown > 0 {
        let had = int(&carry.get("flown"));
        carry.set("flown", &(had + flown).to_variant());
    }
    Some(())
}

/// Unmarks last tick's one-handed carriers and marks this tick's.
pub(super) fn mark_carriers(carry: &Gd<Object>, objectives: &mut Gd<Object>, game: &Gd<Object>) {
    let now = if carry.get("one_hand").booleanize() {
        move_speed::carriers(game)
    } else {
        Vec::new()
    };
    let players = game.get("_players");
    let mark = |id: i64, on: bool| {
        if let Some(mut player) = player(&players, id) {
            player.set("flag_one_hand", &on.to_variant());
        }
    };
    if let Ok(before) = objectives.get("one_hand_ids").try_to::<AnyArray>() {
        for id in before.iter_shared().map(|id| int(&id)) {
            if !now.contains(&id) {
                mark(id, false);
            }
        }
    }
    for id in &now {
        mark(*id, true);
    }
    objectives.set("one_hand_ids", &Array::<i64>::from_iter(now).to_variant());
}
