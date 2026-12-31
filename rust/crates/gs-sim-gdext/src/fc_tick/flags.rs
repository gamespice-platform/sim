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

static CTF: Stock = Stock::new("gs_objective_ctf.gd", &["flags"]);
static SET: Stock = Stock::new("gs_objective_set.gd", &["flags"]);
static GLASS_TRACE: Stock = Stock::new("fc_glass_trace.gd", &["flag_flight"]);
/// The one glass rule the flight knows; a game's own keeps the flag where it was let go.
const GLASS_SIGHT: &str = "/gs_map_glass_sight.gd";
static FLAG: Stock = Stock::new("gs_objective_flag.gd", &["home_team"]);

/// The flags in play: the set's own list while it is current.
fn flags_of(ctf: &mut Gd<Object>) -> Variant {
    if CTF.extends(ctf)
        && CTF.own(ctf) == 0
        && let Some(set) = path(ctf, &["manager", "objectives"])
        && SET.extends(&set)
        && SET.own(&set) == 0
        && let Ok(all) = set.get("objectives").try_to::<AnyArray>()
        && int(&set.get("_flags_of")) == all.len() as i64
    {
        return set.get("_flags");
    }
    ctf.call("flags", &[])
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
    let flags = flags_of(ctf).try_to::<AnyArray>().ok()?;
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
