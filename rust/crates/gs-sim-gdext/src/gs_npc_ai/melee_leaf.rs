//! The leaves of a horde monster or a course hunter (`GSNpcAiNativeLeaf.Op` from `CLOSE_ON` on): walk up until in reach,
//! strike on an interval, and drift or walk the course when there is nobody. Only a landed strike calls the brain.

use godot::prelude::*;
use gs_sim_npcai::steer;

use super::game_leaf::{Leaf, Said};
use super::soldier_leaf::tuned;
use super::tactics::{FAILURE, RUNNING, SUCCESS, flat};
use super::{leaves, motion, npc, think};
use crate::names::{held, names, read, write};
use crate::npc_steer::wandered;
use crate::stock::Stock;

names!(Keys {
    character,
    deal_damage = "_deal_damage",
    def,
    delta,
    distance = "_distance",
    flow,
    has_route,
    health,
    health_fraction,
    last_attack = "_last_attack",
    max_health,
    now,
    npc,
    patrol_flow = "_patrol_flow",
    patrol_point,
    points,
    position_at,
    seed,
    self_preservation,
    target_id,
    wander_angle = "_wander_angle",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

static NPCS: Stock = Stock::new("gs_npc_instance.gd", &["health_fraction"]);
static HUNTERS: Stock = Stock::new("airdrift_hunters.gd", &["patrol_point"]);
static FLOW: Stock = Stock::new("gs_npc_director_flow.gd", &["has_route", "position_at"]);

// `GSNpcAiNativeLeaf.Op`, in its order.
const CLOSE_ON: i64 = 20;
const STRIKE: i64 = 21;
const DRIFT: i64 = 22;
const COURSE: i64 = 23;

const REACH: f64 = 2.0;
/// The slowest a wound makes a monster press.
const LEAST_URGENCY: f64 = 0.35;
/// How far a drift turns in a second, in radians.
const DRIFT_JITTER: f64 = 0.6;
/// How near the point on the course counts as there, and how far along the next one is.
const COURSE_ARRIVE: f32 = 3.0;
const COURSE_STEP: f64 = 0.2;

pub(super) fn run(leaf: &Leaf, b: &Gd<Object>, ctx: &Gd<Object>, speed: f64) -> Said {
    KEYS.with(|k| {
        let Some(npc) = held::<Object>(b, &k.npc).filter(npc::is_alive) else {
            return Said::Status(FAILURE);
        };
        Said::Status(match leaf.op {
            CLOSE_ON => close_on(k, leaf, b, &npc, ctx, speed),
            STRIKE => strike(k, leaf, b, &npc, ctx),
            DRIFT => drift(k, leaf, b, &npc, ctx, speed),
            COURSE => course(k, leaf, b, &npc, ctx, speed),
            _ => FAILURE,
        })
    })
}

/// The flat way from the NPC to its target.
fn to_target(b: &Gd<Object>, npc: &Gd<Object>) -> Vector3 {
    let here = npc::position(npc);
    think::target_position(b, here) - here
}

/// How hard it presses: a wound slows a careful one, by `radius` at the most.
fn urgency(k: &Keys, leaf: &Leaf, b: &Gd<Object>, npc: &Gd<Object>) -> f64 {
    if leaf.radius <= 0.0 {
        return 1.0;
    }
    let Some(character) = held::<Object>(b, &k.character) else {
        return 1.0;
    };
    let health: f64 = if NPCS.own(npc) != 0 {
        npc.clone()
            .call(&k.health_fraction, &[])
            .try_to_relaxed()
            .unwrap_or(0.0)
    } else {
        let max = held::<Object>(npc, &k.def).map_or(0.0, |d| read::<f64>(&d, &k.max_health));
        if max > 0.0 {
            (read::<f64>(npc, &k.health) / max).clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    let careful: f64 = read(&character, &k.self_preservation);
    (1.0 - (1.0 - health) * careful * leaf.radius).clamp(LEAST_URGENCY, 1.0)
}

/// Walks at the target once it has reacted; `SUCCESS` in reach, so a sequence goes on to the strike.
fn close_on(
    k: &Keys,
    leaf: &Leaf,
    b: &Gd<Object>,
    npc: &Gd<Object>,
    ctx: &Gd<Object>,
    speed: f64,
) -> i64 {
    let way = to_target(b, npc);
    if f64::from(flat(way).length()) <= tuned(b, "reach", REACH) {
        motion::halt(b);
        return SUCCESS;
    }
    if !leaves::reacted(b, npc) {
        motion::halt(b);
        return RUNNING;
    }
    motion::steer_with_spacing(
        b,
        npc::position(npc) + way,
        speed * urgency(k, leaf, b, npc),
        read(ctx, &k.delta),
        leaf.spacing,
    );
    RUNNING
}

/// One blow per `attack_interval`, `radius` times the reach away at the most. Between blows it stands and faces.
fn strike(k: &Keys, leaf: &Leaf, b: &Gd<Object>, npc: &Gd<Object>, ctx: &Gd<Object>) -> i64 {
    if !npc::has_target(npc) {
        return FAILURE;
    }
    let now: f64 = read(ctx, &k.now);
    let way = to_target(b, npc);
    if now - read::<f64>(b, &k.last_attack) < tuned(b, "attack_interval", 1.0) {
        motion::halt(b);
        motion::face(b, way);
        return RUNNING;
    }
    if f64::from(flat(way).length()) > tuned(b, "reach", REACH) * leaf.radius {
        return FAILURE;
    }
    let mut brain = b.clone();
    write(&mut brain, &k.last_attack, now);
    let victim: StringName = read(npc, &k.target_id);
    let amount = tuned(b, "damage", 10.0);
    brain.call(&k.deal_damage, &[victim.to_variant(), amount.to_variant()]);
    SUCCESS
}

/// A drifting walk toward a point `radius` ahead; the heading is the brain's `_wander_angle`.
fn drift(
    k: &Keys,
    leaf: &Leaf,
    b: &Gd<Object>,
    npc: &Gd<Object>,
    ctx: &Gd<Object>,
    speed: f64,
) -> i64 {
    let delta: f64 = read(ctx, &k.delta);
    let angle = wandered(
        read(b, &k.wander_angle),
        DRIFT_JITTER * delta,
        read::<i64>(npc, &k.seed) + read::<f64>(ctx, &k.now) as i64,
    );
    write(&mut b.clone(), &k.wander_angle, angle);
    let d = steer::angle_to_direction(angle);
    let goal = npc::position(npc) + Vector3::new(d.x, 0.0, d.z) * leaf.radius as f32;
    motion::steer_with_spacing(b, goal, speed, delta, leaf.spacing);
    RUNNING
}

/// Walks the map's critical path: toward the brain's `_patrol_flow` on it, which moves on at arrival and wraps.
fn course(
    k: &Keys,
    leaf: &Leaf,
    b: &Gd<Object>,
    npc: &Gd<Object>,
    ctx: &Gd<Object>,
    speed: f64,
) -> i64 {
    let here = npc::position(npc);
    let at: f64 = read(b, &k.patrol_flow);
    let goal = think::service("airdrift_hunters", &HUNTERS)
        .try_to::<Gd<Object>>()
        .ok()
        .and_then(|hunters| patrol_point(k, &hunters, at))
        .unwrap_or(here);
    if goal.distance_to(here) < COURSE_ARRIVE {
        write(&mut b.clone(), &k.patrol_flow, (at + COURSE_STEP) % 1.0);
        return RUNNING;
    }
    motion::steer_with_spacing(b, goal, speed, read(ctx, &k.delta), leaf.spacing);
    RUNNING
}

/// `AirdriftHunters.patrol_point`.
fn patrol_point(k: &Keys, hunters: &Gd<Object>, fraction: f64) -> Option<Vector3> {
    if HUNTERS.own(hunters) != 0 {
        return hunters
            .clone()
            .call(&k.patrol_point, &[fraction.to_variant()])
            .try_to()
            .ok();
    }
    Some(
        held::<Object>(hunters, &k.flow).map_or(Vector3::ZERO, |mut flow| {
            flow_point(k, &mut flow, fraction.clamp(0.0, 1.0))
        }),
    )
}

/// `GSNpcDirectorFlow.position_at`; zero without a route.
fn flow_point(k: &Keys, flow: &mut Gd<Object>, wanted: f64) -> Vector3 {
    let own = FLOW.own(flow);
    let points: PackedVector3Array = read(flow, &k.points);
    let points = points.as_slice();
    let has_route = if own & 1 != 0 {
        flow.call(&k.has_route, &[]).booleanize()
    } else {
        points.len() >= 2
    };
    if !has_route {
        return Vector3::ZERO;
    }
    if own & 2 != 0 {
        return flow
            .call(&k.position_at, &[wanted.to_variant()])
            .try_to()
            .unwrap_or_default();
    }
    let distance: PackedFloat32Array = read(flow, &k.distance);
    let distance = distance.as_slice();
    let wanted = wanted.clamp(0.0, distance.last().map_or(0.0, |d| f64::from(*d)));
    for (leg, ends) in points.windows(2).zip(distance.windows(2)) {
        let (from, to) = (f64::from(ends[0]), f64::from(ends[1]));
        if wanted <= to {
            let span = to - from;
            if span < 0.0001 {
                return leg[0];
            }
            return leg[0].lerp(leg[1], ((wanted - from) / span) as f32);
        }
    }
    points.last().copied().unwrap_or_default()
}
