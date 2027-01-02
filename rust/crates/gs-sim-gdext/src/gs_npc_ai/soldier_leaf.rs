//! The armed NPC's leaves (`GSNpcAiNativeLeaf.Op` from `FLEE` on): fight with what is in its hands, else follow, walk a
//! waypoint route or hold. A brain says `body`, `armed`, `melee`, `wants_fire` and `aim_at`; an override of a helper or of
//! a stock brain method is still the one called. A brain with a `_last_shot` clock shoots on its own interval instead.

use std::f64::consts::{PI, TAU};

use godot::prelude::*;
use gs_sim_npcai::chance;

use super::game_leaf::{Leaf, Said};
use super::tactics::{self, FAILURE, NOWHERE, RUNNING, SUCCESS, flat};
use super::{leaves, melee_leaf, motion, npc, think};
use crate::gs_npc::director;
use crate::names::{held, names, read, write};
use crate::stock::Stock;

names!(Keys {
    aim_at,
    aim_solution,
    armed,
    body,
    character,
    conditions,
    bits,
    consider_firing = "_consider_firing",
    cover_until = "_cover_until",
    def,
    delta,
    director,
    flank_lead,
    flee_danger,
    game,
    hands = "_hands",
    hold_range,
    instance,
    is_melee = "_is_melee",
    last_shot = "_last_shot",
    links,
    melee,
    meta,
    muzzle,
    muzzle_of = "_muzzle",
    nearest_waypoint,
    neighbours,
    next_waypoint = "_next_waypoint",
    npc,
    now,
    owner_id,
    ready_to_fire,
    seed,
    self_preservation,
    speed,
    speed_of = "_speed",
    take_cover,
    target_position_of,
    tune,
    visited = "_visited",
    wants_fire,
    waypoints,
    wp = "_wp",
    wp_prev = "_wp_prev",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

const FLEE_OWN: u32 = 1;
const READY_OWN: u32 = 1 << 1;
const AIM_OWN: u32 = 1 << 2;
const HOLD_OWN: u32 = 1 << 3;
const COVER_OWN: u32 = 1 << 4;
const SPEED_OWN: u32 = 1 << 5;
const FIRING_OWN: u32 = 1 << 6;
const NEXT_OWN: u32 = 1 << 7;
const MUZZLE_OWN: u32 = 1 << 8;
const MELEE_OWN: u32 = 1 << 9;
const POSITION_OF_OWN: u32 = 1 << 10;

static BRAIN: Stock = Stock::new(
    "gs_npc_ai_brain.gd",
    &[
        "flee_danger",
        "ready_to_fire",
        "aim_solution",
        "hold_range",
        "take_cover",
        "_speed",
        "_consider_firing",
        "_next_waypoint",
        "_muzzle",
        "_is_melee",
        "target_position_of",
    ],
);
static TUNED: Stock = Stock::new("gs_npc_brain.gd", &["tune"]);
static BODY: Stock = Stock::new("npc_soldier.gd", &["muzzle"]);
static GAME: Stock = Stock::new("playlot_tick.gd", &["nearest_waypoint"]);
static WAYPOINT: Stock = Stock::new("waypoint.gd", &["neighbours"]);

// `GSNpcAiNativeLeaf.Op`, in its order.
pub(crate) const FIRST: i64 = 8;
const FLEE: i64 = 8;
const HAS_TARGET: i64 = 9;
const MELEE_SLOT: i64 = 10;
const CLOSE_IN: i64 = 11;
const BADLY_HURT: i64 = 12;
const TO_COVER: i64 = 13;
const FLANK_ROLE: i64 = 14;
const FLANK: i64 = 15;
const SUPPRESS: i64 = 16;
const FOLLOW: i64 = 17;
const ROUTE: i64 = 18;
const HOLD: i64 = 19;

const DEFAULT_SPEED: f64 = 4.5;
const SPACING: f64 = 1.6;
/// The leaf's own spacing, or the soldier's.
fn spacing_of(leaf: &Leaf) -> f64 {
    if leaf.spacing > 0.0 {
        leaf.spacing
    } else {
        SPACING
    }
}
/// The squad tactics from which an NPC goes round a side.
const FLANK_TACTICS: f64 = 0.5;
/// `GSNpcAiConditions.HEAVY_DAMAGE`.
const HEAVY_DAMAGE: i64 = 1 << 5;
/// `GSNpcAiConditions.LOW_HEALTH`.
const LOW_HEALTH: i64 = 1 << 6;
const COVER_HELD: f64 = 3.0;
/// How far off the aim the trigger still opens, in degrees.
const TRIGGER_DEG: f64 = 14.0;
/// The same for a brain that shoots on its own clock (`ready_to_fire`'s default).
const CLOCKED_DEG: f64 = 12.0;
/// Where that brain's muzzle is above its feet, in metres.
const CLOCKED_MUZZLE: f32 = 1.4;
/// How near, horizontally, counts as at a waypoint.
const WAYPOINT_ARRIVE: f32 = 1.4;
/// How far away the route is looked for when none is being walked.
const WAYPOINT_SEARCH: f64 = 80.0;

/// `tune(key, fallback)`: a number out of the definition's meta.
fn tune(k: &Keys, b: &Gd<Object>, key: &str, fallback: f64) -> f64 {
    if TUNED.own(b) != 0 {
        return b
            .clone()
            .call(
                &k.tune,
                &[StringName::from(key).to_variant(), fallback.to_variant()],
            )
            .try_to_relaxed()
            .unwrap_or(fallback);
    }
    held::<Object>(b, &k.npc)
        .and_then(|n| held::<Object>(&n, &k.def))
        .map(|d| read::<VarDictionary>(&d, &k.meta))
        .and_then(|m| m.get(key))
        .filter(|v| matches!(v.get_type(), VariantType::INT | VariantType::FLOAT))
        .and_then(|v| v.try_to_relaxed().ok())
        .unwrap_or(fallback)
}

/// [`tune`] for the other leaves.
pub(super) fn tuned(b: &Gd<Object>, key: &str, fallback: f64) -> f64 {
    KEYS.with(|k| tune(k, b, key, fallback))
}

/// The brain's speed: its `_speed()`, else its `speed` property, else the definition's.
pub(crate) fn base_speed(b: &Gd<Object>) -> f64 {
    KEYS.with(|k| {
        if BRAIN.own(b) & SPEED_OWN != 0 {
            return b
                .clone()
                .call(&k.speed_of, &[])
                .try_to_relaxed()
                .unwrap_or(DEFAULT_SPEED);
        }
        b.get(&k.speed)
            .try_to_relaxed()
            .unwrap_or_else(|_| tune(k, b, "speed", DEFAULT_SPEED))
    })
}

pub(crate) fn run(leaf: &Leaf, b: &Gd<Object>, ctx: &Gd<Object>, speed: f64) -> Said {
    KEYS.with(|k| {
        let status = |s: i64| Said::Status(s);
        match leaf.op {
            FLEE if BRAIN.own(b) & FLEE_OWN != 0 => status(
                b.clone()
                    .call(&k.flee_danger, &[ctx.to_variant(), speed.to_variant()])
                    .try_to_relaxed()
                    .unwrap_or(FAILURE),
            ),
            FLEE => status(leaves::flee(b, ctx, speed)),
            HAS_TARGET => Said::Yes(held::<Object>(b, &k.npc).is_some_and(|n| npc::has_target(&n))),
            MELEE_SLOT => Said::Yes(is_melee(k, b) && tactics::claim_attack_slot(b)),
            CLOSE_IN => status(close_in(k, b, ctx, speed)),
            BADLY_HURT => Said::Yes(badly_hurt(k, leaf, b, ctx)),
            TO_COVER => status(to_cover(k, b, ctx, speed)),
            FLANK_ROLE => Said::Yes(
                !is_melee(k, b)
                    && think::tactics(b) >= FLANK_TACTICS
                    && tactics::claim_role_of(b, "flank", 1),
            ),
            FLANK => status(flank(k, leaf, b, ctx, speed)),
            SUPPRESS => status(suppress(k, leaf, b, ctx, speed)),
            FOLLOW => status(follow(k, b, ctx, speed)),
            ROUTE => status(route(k, b, ctx, speed)),
            HOLD => {
                motion::halt(b);
                status(RUNNING)
            }
            _ => melee_leaf::run(leaf, b, ctx, speed),
        }
    })
}

fn is_melee(k: &Keys, b: &Gd<Object>) -> bool {
    if BRAIN.own(b) & MELEE_OWN != 0 {
        return b.clone().call(&k.is_melee, &[]).booleanize();
    }
    held::<Object>(b, &k.body).is_some() && read::<bool>(b, &k.melee)
}

fn muzzle(k: &Keys, b: &Gd<Object>, body: &Gd<Node3D>) -> Vector3 {
    if BRAIN.own(b) & MUZZLE_OWN != 0 {
        return b
            .clone()
            .call(&k.muzzle_of, &[])
            .try_to()
            .unwrap_or_default();
    }
    if BODY.own(body) != 0 {
        return body
            .clone()
            .call(&k.muzzle, &[])
            .try_to()
            .unwrap_or_default();
    }
    match held::<Node3D>(body, &k.hands) {
        Some(hands) => hands.get_global_position(),
        None => body.get_global_position() + Vector3::UP * 0.4,
    }
}

/// `ready_to_fire`.
fn ready(k: &Keys, b: &Gd<Object>, from: Vector3, tolerance_deg: f64) -> bool {
    if BRAIN.own(b) & READY_OWN != 0 {
        return b
            .clone()
            .call(
                &k.ready_to_fire,
                &[from.to_variant(), tolerance_deg.to_variant()],
            )
            .booleanize();
    }
    leaves::trigger(b, from, tolerance_deg)
}

/// `aim_solution` for a hitscan.
fn aimed(k: &Keys, b: &Gd<Object>, from: Vector3) -> Vector3 {
    if BRAIN.own(b) & AIM_OWN != 0 {
        return b
            .clone()
            .call(&k.aim_solution, &[from.to_variant(), 0.0.to_variant()])
            .try_to()
            .unwrap_or_default();
    }
    leaves::aim(b, from, 0.0)
}

/// A shot straight from the game's horde, once per `fire_interval`.
fn shoot_clocked(k: &Keys, b: &Gd<Object>, ctx: &Gd<Object>, last: f64) {
    let now: f64 = read(ctx, &k.now);
    if now - last < tune(k, b, "fire_interval", 0.35) {
        return;
    }
    let Some(npc) = held::<Object>(b, &k.npc) else {
        return;
    };
    let from = npc::position(&npc) + Vector3::UP * CLOCKED_MUZZLE;
    if !ready(k, b, from, CLOCKED_DEG) {
        return;
    }
    write(&mut b.clone(), &k.last_shot, now);
    #[cfg(all(feature = "present", feature = "motor"))]
    {
        use crate::fatal_contact::npc_shot;
        if let Ok(mut horde) =
            think::service(npc_shot::SERVICE, &npc_shot::HORDE).try_to::<Gd<Object>>()
        {
            let damage = tune(k, b, "range_damage", 6.0);
            npc_shot::fire(&mut horde, &npc, from, aimed(k, b, from), damage);
        }
    }
}

/// Opens the trigger for this tick if every gate in `ready_to_fire` is open.
fn consider_firing(k: &Keys, b: &Gd<Object>, ctx: &Gd<Object>) {
    let own = BRAIN.own(b);
    if own & FIRING_OWN != 0 {
        b.clone().call(&k.consider_firing, &[]);
        return;
    }
    if let Ok(last) = b.get(&k.last_shot).try_to::<f64>() {
        shoot_clocked(k, b, ctx, last);
        return;
    }
    let Some(body) = held::<Node3D>(b, &k.body).filter(|_| read::<bool>(b, &k.armed)) else {
        return;
    };
    let from = muzzle(k, b, &body);
    if !ready(k, b, from, TRIGGER_DEG) {
        return;
    }
    let at = aimed(k, b, from);
    let mut brain = b.clone();
    write(&mut brain, &k.wants_fire, true);
    write(&mut brain, &k.aim_at, at);
}

fn close_in(k: &Keys, b: &Gd<Object>, ctx: &Gd<Object>, speed: f64) -> i64 {
    let at = think::target_position(b, NOWHERE);
    let Some(npc) = held::<Object>(b, &k.npc).filter(|_| at != NOWHERE) else {
        return FAILURE;
    };
    let here = npc::position(&npc);
    let distance = f64::from(flat(at - here).length());
    let reach = tune(k, b, "reach", 1.6);
    if distance > reach && leaves::reacted(b, &npc) {
        motion::steer_with_spacing(b, at, speed, read(ctx, &k.delta), SPACING);
    } else {
        motion::halt(b);
    }
    motion::face(b, at - npc::position(&npc));
    if distance <= reach + 0.4 {
        consider_firing(k, b, ctx);
    }
    RUNNING
}

/// A careful NPC breaks off for a while after a heavy hit; on low health too from a self-preservation of `radius`, when
/// the leaf gives one.
fn badly_hurt(k: &Keys, leaf: &Leaf, b: &Gd<Object>, ctx: &Gd<Object>) -> bool {
    let careful =
        held::<Object>(b, &k.character).map_or(0.5, |c| read::<f64>(&c, &k.self_preservation));
    let bits = held::<Object>(ctx, &k.conditions).map_or(0, |c| read::<i64>(&c, &k.bits));
    let heavy = bits & HEAVY_DAMAGE != 0;
    let low = leaf.radius > 0.0 && bits & LOW_HEALTH != 0 && careful >= leaf.radius;
    let now: f64 = read(ctx, &k.now);
    if (heavy && careful >= 0.3) || low {
        write(&mut b.clone(), &k.cover_until, now + COVER_HELD);
    }
    now < b
        .get(&k.cover_until)
        .try_to_relaxed()
        .unwrap_or(f64::NEG_INFINITY)
}

fn to_cover(k: &Keys, b: &Gd<Object>, ctx: &Gd<Object>, speed: f64) -> i64 {
    let status = if BRAIN.own(b) & COVER_OWN != 0 {
        b.clone()
            .call(&k.take_cover, &[ctx.to_variant(), speed.to_variant()])
            .try_to_relaxed()
            .unwrap_or(FAILURE)
    } else {
        tactics::cover(b, ctx, speed)
    };
    consider_firing(k, b, ctx);
    if status == SUCCESS { RUNNING } else { status }
}

/// Round the ring toward the side the target is not looking at.
fn flank(k: &Keys, leaf: &Leaf, b: &Gd<Object>, ctx: &Gd<Object>, speed: f64) -> i64 {
    let center = think::target_position(b, NOWHERE);
    let Some(npc) = held::<Object>(b, &k.npc).filter(|_| center != NOWHERE) else {
        return FAILURE;
    };
    let here = npc::position(&npc);
    let radius = (tune(k, b, "near", 8.0) + tune(k, b, "far", 16.0)) * 0.5;
    let facing = leaves::facing_of(b, center);
    let point = ring_point(center, here, radius, facing, read(b, &k.flank_lead));
    if flat(point - here).length() > 1.0 {
        motion::steer_with_spacing(b, point, speed, read(ctx, &k.delta), spacing_of(leaf));
    } else {
        motion::halt(b);
    }
    motion::face(b, center - here);
    consider_firing(k, b, ctx);
    RUNNING
}

/// `GSNpcAiTactics.ring_point`.
fn ring_point(
    center: Vector3,
    from: Vector3,
    radius: f64,
    enemy_facing: Vector3,
    lead: f64,
) -> Vector3 {
    let mut offset = flat(from - center);
    if offset.length_squared() < 0.0001 {
        offset = if enemy_facing.length_squared() > 0.0001 {
            -enemy_facing
        } else {
            Vector3::FORWARD
        };
    }
    let mut bearing = f64::from(offset.z).atan2(f64::from(offset.x));
    let facing = flat(enemy_facing);
    if lead > 0.0 && facing.length_squared() > 0.0001 {
        let behind = f64::from(-facing.z).atan2(f64::from(-facing.x));
        let gap = (behind - bearing + PI).rem_euclid(TAU) - PI;
        bearing += gap.clamp(-lead, lead);
    }
    center + Vector3::new(bearing.cos() as f32, 0.0, bearing.sin() as f32) * radius as f32
}

/// Holds the range band, shooting.
fn suppress(k: &Keys, leaf: &Leaf, b: &Gd<Object>, ctx: &Gd<Object>, speed: f64) -> i64 {
    let (near, far) = (tune(k, b, "near", 8.0), tune(k, b, "far", 16.0));
    let status = if BRAIN.own(b) & HOLD_OWN != 0 {
        let with = [
            ctx.to_variant(),
            speed.to_variant(),
            near.to_variant(),
            far.to_variant(),
            spacing_of(leaf).to_variant(),
        ];
        b.clone()
            .call(&k.hold_range, &with)
            .try_to_relaxed()
            .unwrap_or(FAILURE)
    } else {
        leaves::hold(b, ctx, speed, near, far, spacing_of(leaf))
    };
    consider_firing(k, b, ctx);
    status
}

/// Where the player `id` is, or `NOWHERE`.
fn position_of(k: &Keys, b: &Gd<Object>, id: &StringName) -> Vector3 {
    if BRAIN.own(b) & POSITION_OF_OWN != 0 {
        return b
            .clone()
            .call(&k.target_position_of, &[id.to_variant()])
            .try_to()
            .unwrap_or(NOWHERE);
    }
    held::<Object>(b, &k.director)
        .and_then(|d| director::candidate(&d, id))
        .unwrap_or(NOWHERE)
}

/// A friendly NPC keeps near the player who spawned it.
fn follow(k: &Keys, b: &Gd<Object>, ctx: &Gd<Object>, speed: f64) -> i64 {
    let Some(npc) = held::<Object>(b, &k.npc) else {
        return FAILURE;
    };
    let owner: StringName = read(&npc, &k.owner_id);
    if tune(k, b, "follow", 0.0) <= 0.0 || owner.is_empty() {
        return FAILURE;
    }
    let at = position_of(k, b, &owner);
    if at == NOWHERE {
        return FAILURE;
    }
    let toward = flat(at - npc::position(&npc));
    if toward.length() > 4.0 {
        motion::steer_with_spacing(b, at, speed, read(ctx, &k.delta), SPACING);
    } else {
        motion::halt(b);
        motion::face(b, toward);
    }
    RUNNING
}

/// The owner's waypoint nearest to `here`, within reach (`nearest_waypoint`).
fn nearest_waypoint(
    k: &Keys,
    game: &Gd<Object>,
    owner: &StringName,
    here: Vector3,
) -> Option<Gd<Node3D>> {
    if GAME.own(game) != 0 {
        let with = [
            owner.to_variant(),
            here.to_variant(),
            WAYPOINT_SEARCH.to_variant(),
        ];
        return game
            .clone()
            .call(&k.nearest_waypoint, &with)
            .try_to::<Option<Gd<Node3D>>>()
            .ok()
            .flatten();
    }
    let points: VarArray = read(game, &k.waypoints);
    let mut best = None;
    let mut best_distance = WAYPOINT_SEARCH as f32;
    for point in points.iter_shared() {
        let Ok(node) = point.try_to::<Gd<Node3D>>() else {
            continue;
        };
        if held::<Object>(&node, &k.instance)
            .is_none_or(|i| read::<StringName>(&i, &k.owner_id) != *owner)
        {
            continue;
        }
        let distance = node.get_global_position().distance_to(here);
        if distance < best_distance {
            best_distance = distance;
            best = Some(node);
        }
    }
    best
}

/// The waypoint after `from`: a linked one that is not the one just left, drawn by the NPC's seed when there are several,
/// else back the way it came.
fn next_waypoint(k: &Keys, b: &Gd<Object>, from: &Gd<Node3D>, seed: i64) -> Option<Gd<Node3D>> {
    if BRAIN.own(b) & NEXT_OWN != 0 {
        return b
            .clone()
            .call(&k.next_waypoint, &[])
            .try_to::<Option<Gd<Node3D>>>()
            .ok()
            .flatten();
    }
    let previous = held::<Node3D>(b, &k.wp_prev);
    let own = WAYPOINT.own(from) != 0;
    let links: VarArray = if own {
        from.clone()
            .call(&k.neighbours, &[])
            .try_to()
            .unwrap_or_default()
    } else {
        read(from, &k.links)
    };
    let options: Vec<Gd<Node3D>> = links
        .iter_shared()
        .filter_map(|v| v.try_to::<Gd<Node3D>>().ok())
        .filter(|n| (own || n.is_inside_tree()) && previous.as_ref() != Some(n))
        .collect();
    let mut brain = b.clone();
    let chosen = if options.is_empty() {
        previous
    } else {
        let visited = read::<i64>(b, &k.visited) + 1;
        write(&mut brain, &k.visited, visited);
        let index = (chance::unit(seed, visited) * options.len() as f64) as usize % options.len();
        options.get(index).cloned()
    };
    write(&mut brain, &k.wp_prev, from.clone());
    chosen.or_else(|| Some(from.clone()))
}

/// Walks the waypoints the owner laid: to the nearest, then on along its links.
fn route(k: &Keys, b: &Gd<Object>, ctx: &Gd<Object>, speed: f64) -> i64 {
    let Some(game) = held::<Object>(b, &k.body).and_then(|body| held::<Object>(&body, &k.game))
    else {
        return FAILURE;
    };
    let Some(npc) = held::<Object>(b, &k.npc).filter(|_| game.has_method(&k.nearest_waypoint))
    else {
        return FAILURE;
    };
    let here = npc::position(&npc);
    let mut brain = b.clone();
    let mut point = match held::<Node3D>(b, &k.wp).filter(|p| p.is_inside_tree()) {
        Some(point) => point,
        None => {
            let found = nearest_waypoint(k, &game, &read(&npc, &k.owner_id), here);
            write(&mut brain, &k.wp, found.clone());
            write(&mut brain, &k.wp_prev, Variant::nil());
            let Some(found) = found else { return FAILURE };
            found
        }
    };
    if flat(point.get_global_position() - here).length() <= WAYPOINT_ARRIVE {
        let next = next_waypoint(k, b, &point, read(&npc, &k.seed));
        write(&mut brain, &k.wp, next.clone());
        let Some(next) = next else { return FAILURE };
        point = next;
    }
    motion::steer_with_spacing(
        b,
        point.get_global_position(),
        speed * 0.6,
        read(ctx, &k.delta),
        SPACING,
    );
    RUNNING
}
