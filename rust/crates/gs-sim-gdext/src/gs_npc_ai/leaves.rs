//! The stock AI brain's leaves: what a behaviour tree has it do, one call from the tree each.

use std::f64::consts::{PI, TAU};

use godot::prelude::*;
use gs_sim_npcai::{chance, ring};

use super::tactics::{self, FAILURE, NOWHERE, RUNNING, flat};
use super::{character, motion, npc, think};
use crate::gs_npc::director;
use crate::names::{held, names, read, write};
use crate::npc_ai_senses::v3;
use crate::npc_ai_world::GSSimNpcHeat;
use crate::stock::Stock;

names!(Keys {
    bits,
    blackboard,
    camper,
    cell_size,
    character,
    conditions,
    context,
    danger_at = "_danger_at",
    danger_extent = "_danger_extent",
    delta,
    director,
    enemy_facing = "_enemy_facing",
    engaged_at,
    find_heatmap = "_find_heatmap",
    fire_lane_clear,
    flank_ally_radius,
    flank_angle_weight,
    flank_candidates,
    flank_lead,
    flank_spread_weight,
    flank_travel_weight,
    half_life,
    has_reacted,
    heat = "_heat",
    heatmap,
    hurt_look_at = "_hurt_look_at",
    hurt_look_due = "_hurt_look_due",
    now,
    npc,
    patrol_arrived = "ai.patrol_arrived",
    patrol_goal = "ai.patrol_goal",
    patrol_visits = "ai.patrol_visits",
    pending_damage = "_pending_damage",
    seed,
    shots_fired,
    surround,
    target_id,
    target_seen_at,
    target_since,
    tick_index,
    traffic,
    vengefulness,
    waiting_with = "_waiting_with",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

const LANE: u32 = 1;
const WAITING: u32 = 1 << 1;
const FACING: u32 = 1 << 2;
const REACTED: u32 = 1 << 3;
const SURROUND: u32 = 1 << 4;

static BRAIN: Stock = Stock::new(
    "gs_npc_ai_brain.gd",
    &[
        "fire_lane_clear",
        "_waiting_with",
        "_enemy_facing",
        "has_reacted",
        "surround",
    ],
);

const SEE_ENEMY: i64 = 1;

/// How far from its place on the ring an NPC counts as standing on it.
const ON_PLACE: f64 = 0.6;

fn character(k: &Keys, b: &Gd<Object>) -> Option<Gd<Object>> {
    held(b, &k.character)
}

/// The living NPC, when it has a target.
fn hunting(b: &Gd<Object>) -> Option<Gd<Object>> {
    tactics::living(b).filter(npc::has_target)
}

fn step(k: &Keys, ctx: &Gd<Object>) -> f64 {
    read(ctx, &k.delta)
}

/// Whether it still freezes at the sight of its target.
fn hesitating(k: &Keys, b: &Gd<Object>, npc: &Gd<Object>, now: f64) -> bool {
    character(k, b).is_some_and(|c| character::is_hesitating(&c, read(npc, &k.target_since), now))
}

fn patrol_hot(k: &Keys, b: &Gd<Object>, ctx: &Gd<Object>, speed: f64, radius: f64) -> i64 {
    let (Some(npc), Some(board)) = (tactics::living(b), held::<Object>(b, &k.blackboard)) else {
        return FAILURE;
    };
    let map = held::<Object>(b, &k.heatmap).or_else(|| {
        let found = b
            .clone()
            .call(&k.find_heatmap, &[])
            .try_to::<Option<Gd<Object>>>()
            .ok()??;
        write(&mut b.clone(), &k.heatmap, found.clone());
        Some(found)
    });
    let Some(map) = map.filter(|_| think::tactics(b) >= 0.3) else {
        return FAILURE;
    };
    let Some(heat) = held::<GSSimNpcHeat>(&map, &k.heat) else {
        return FAILURE;
    };

    let cell: f64 = read(&map, &k.cell_size);
    let half_life: f64 = read(&map, &k.half_life);
    let here = npc::position(&npc);
    let world = motion::world_now(b);
    let clock = think::clock(b);
    let visits = || {
        tactics::board_get(&board, &k.patrol_visits, clock)
            .and_then(|v| v.try_to_relaxed::<i64>().ok())
            .unwrap_or(0)
    };

    let kept =
        tactics::board_get(&board, &k.patrol_goal, clock).and_then(|v| v.try_to::<Vector3>().ok());
    let goal = if let Some(goal) = kept {
        goal
    } else {
        let shape = PackedFloat64Array::from([cell, half_life, radius, 0.5].as_slice());
        let hot = heat
            .bind()
            .hottest(k.traffic.clone(), here, world, 4, shape);
        if hot.is_empty() {
            return FAILURE;
        }
        let pick = chance::unit(read::<i64>(&npc, &k.seed), visits() + 1) * hot.len() as f64;
        let at = hot.as_slice()[(pick as usize).min(hot.len() - 1)];
        let goal = Vector3::new(at.x, here.y, at.z);
        tactics::board_put(&board, &k.patrol_goal, goal.to_variant(), clock);
        tactics::board_erase(&board, &k.patrol_arrived);
        goal
    };

    let arrived = tactics::board_get(&board, &k.patrol_arrived, clock)
        .and_then(|v| v.try_to_relaxed::<f64>().ok());
    if arrived.is_none() && motion::flat_length(goal - here) > cell * 0.5 {
        motion::steer_with_spacing(b, goal, speed, step(k, ctx), 1.6);
        return RUNNING;
    }
    let now: f64 = read(ctx, &k.now);
    let arrived = arrived.unwrap_or_else(|| {
        tactics::board_put(&board, &k.patrol_arrived, now.to_variant(), clock);
        now
    });

    motion::halt(b);
    let who = character(k, b);
    let flow = heat
        .bind()
        .flow_at(k.traffic.clone(), here, world, cell, half_life);
    if flow.length_squared() > 0.0001 {
        let glance = who
            .as_ref()
            .map_or(0.0, |c| character::glance_offset(c, now));
        motion::face(b, flow.rotated(Vector3::UP, glance as f32));
    }

    let camper = who.map_or(0.2, |c| read::<f64>(&c, &k.camper));
    if now - arrived >= 2.0 + (20.0 - 2.0) * camper {
        tactics::board_erase(&board, &k.patrol_goal);
        tactics::board_erase(&board, &k.patrol_arrived);
        tactics::board_put(&board, &k.patrol_visits, (visits() + 1).to_variant(), clock);
    }
    RUNNING
}

fn flee_danger(k: &Keys, b: &Gd<Object>, ctx: &Gd<Object>, speed: f64) -> i64 {
    let Some(npc) = tactics::living(b).filter(|_| think::in_danger(b)) else {
        return FAILURE;
    };
    let here = npc::position(&npc);
    let mut away = flat(here - read::<Vector3>(b, &k.danger_at));
    if f64::from(away.length()) > read::<f64>(b, &k.danger_extent) + 1.5 {
        motion::halt(b);
        return RUNNING;
    }
    if away.length_squared() < 0.0001 {
        away = -npc::facing(&npc);
    }
    motion::steer_with_spacing(
        b,
        here + away.normalized_or_zero() * 6.0,
        speed,
        step(k, ctx),
        1.6,
    );
    RUNNING
}

fn aim_solution(k: &Keys, b: &Gd<Object>, muzzle: Vector3, travel_speed: f64) -> Vector3 {
    let at = think::target_position(b, NOWHERE);
    let npc = held::<Object>(b, &k.npc).filter(npc::has_target);
    let (Some(npc), Some(who)) = (npc, character(k, b)) else {
        return at;
    };
    if at == NOWHERE {
        return at;
    }
    let now = think::clock(b);
    let velocity = tactics::remembered_velocity(b, &read(&npc, &k.target_id), now);
    let shot = read::<i64>(b, &k.shots_fired) + 1;
    write(&mut b.clone(), &k.shots_fired, shot);
    character::track_velocity(&who, velocity, now);
    character::aim_point(&who, muzzle, at, velocity, travel_speed, shot)
}

// The stock leaves for another native leaf of this crate; the caller asks an override itself.

pub(crate) fn flee(b: &Gd<Object>, ctx: &Gd<Object>, speed: f64) -> i64 {
    KEYS.with(|k| flee_danger(k, b, ctx, speed))
}

pub(crate) fn aim(b: &Gd<Object>, muzzle: Vector3, travel_speed: f64) -> Vector3 {
    KEYS.with(|k| aim_solution(k, b, muzzle, travel_speed))
}

pub(crate) fn trigger(b: &Gd<Object>, muzzle: Vector3, tolerance_deg: f64) -> bool {
    KEYS.with(|k| ready_to_fire(k, b, muzzle, tolerance_deg))
}

pub(crate) fn hold(
    b: &Gd<Object>,
    ctx: &Gd<Object>,
    speed: f64,
    near: f64,
    far: f64,
    spacing: f64,
) -> i64 {
    KEYS.with(|k| hold_range(k, b, ctx, speed, near, far, spacing))
}

/// `_enemy_facing(center)`, an override included.
pub(crate) fn facing_of(b: &Gd<Object>, center: Vector3) -> Vector3 {
    KEYS.with(|k| enemy_facing(k, b, center))
}

/// `has_reacted` for `npc`, the brain's own.
pub(crate) fn reacted(b: &Gd<Object>, npc: &Gd<Object>) -> bool {
    KEYS.with(|k| has_reacted(k, b, npc))
}

fn has_reacted(k: &Keys, b: &Gd<Object>, npc: &Gd<Object>) -> bool {
    if BRAIN.own(b) & REACTED != 0 {
        return b.clone().call(&k.has_reacted, &[]).booleanize();
    }
    character(k, b)
        .is_none_or(|c| character::has_reacted(&c, read(npc, &k.target_since), think::clock(b)))
}

fn ready_to_fire(k: &Keys, b: &Gd<Object>, muzzle: Vector3, tolerance_deg: f64) -> bool {
    let (Some(npc), Some(context)) = (hunting(b), held::<Object>(b, &k.context)) else {
        return false;
    };
    let sees = held::<Object>(&context, &k.conditions)
        .is_some_and(|c| read::<i64>(&c, &k.bits) & SEE_ENEMY != 0);
    if !sees || !has_reacted(k, b, &npc) {
        return false;
    }
    let at = think::target_position(b, NOWHERE);
    if at == NOWHERE {
        return false;
    }
    let to = flat(at - npc::position(&npc));
    if to.length_squared() < 0.0001 {
        return true;
    }
    if f64::from(flat(npc::facing(&npc)).angle_to(to)) > tolerance_deg.to_radians() {
        return false;
    }
    let clear = if BRAIN.own(b) & LANE != 0 {
        b.clone()
            .call(&k.fire_lane_clear, &[muzzle.to_variant(), at.to_variant()])
            .booleanize()
    } else {
        fire_lane_clear(b, muzzle, at, 0.8)
    };
    clear
        && character(k, b).is_none_or(|c| character::should_fire(&c, read(&context, &k.tick_index)))
}

fn fire_lane_clear(b: &Gd<Object>, from: Vector3, to: Vector3, clearance: f64) -> bool {
    if think::squad(b).is_none() || think::tactics(b) < 0.2 {
        return true;
    }
    let along = to - from;
    let length = along.length();
    if length < 0.001 {
        return true;
    }
    let along = along / length;
    others(b).iter().all(|(_, npc)| {
        let at = npc::position(npc);
        let t = (at - from).dot(along);
        t <= 0.0 || t >= length || motion::flat_length(at - (from + along * t)) >= clearance
    })
}

/// The living squad members but `b`, with their NPCs.
fn others(b: &Gd<Object>) -> Vec<(Gd<Object>, Gd<Object>)> {
    tactics::members(b)
        .into_iter()
        .filter(|m| m != b)
        .filter_map(|m| tactics::living(&m).map(|npc| (m, npc)))
        .collect()
}

fn hold_range(
    k: &Keys,
    b: &Gd<Object>,
    ctx: &Gd<Object>,
    speed: f64,
    near: f64,
    far: f64,
    spacing: f64,
) -> i64 {
    let Some(npc) = hunting(b) else {
        return FAILURE;
    };
    let at = think::target_position(b, NOWHERE);
    if at == NOWHERE {
        return FAILURE;
    }
    let here = npc::position(&npc);
    let to = flat(at - here);
    let distance = f64::from(to.length());
    if distance < 0.001 {
        return RUNNING;
    }
    let now: f64 = read(ctx, &k.now);
    if hesitating(k, b, &npc, now) {
        motion::halt(b);
        motion::face(b, to);
        return RUNNING;
    }
    let toward = to / distance as f32;
    let period = motion::strafe_period(b);
    let drift = match character(k, b) {
        Some(c) => character::strafe_drift(&c, now, period),
        None if (now / period) % 2.0 < 1.0 => 1.0,
        None => -1.0,
    };
    let mut wanted = Vector3::new(-toward.z, 0.0, toward.x) * (drift * 0.6) as f32;
    if distance > far {
        wanted += toward;
    } else if distance < near {
        wanted -= toward;
    }
    motion::steer_with_spacing(
        b,
        here + wanted.normalized_or_zero() * 4.0,
        speed,
        step(k, ctx),
        spacing,
    );
    motion::face(b, to);
    RUNNING
}

pub(super) fn hurt(brain: &Gd<Object>, by: &StringName, amount: f64) {
    KEYS.with(|k| hurt_by(k, brain, by, amount));
}

fn hurt_by(k: &Keys, b: &Gd<Object>, by: &StringName, amount: f64) {
    let mut brain = b.clone();
    write(
        &mut brain,
        &k.pending_damage,
        read::<f64>(b, &k.pending_damage) + amount.max(0.0),
    );
    if by.is_empty() {
        return;
    }
    let (Some(mut npc), Some(context), Some(director)) = (
        tactics::living(b),
        held::<Object>(b, &k.context),
        held::<Object>(b, &k.director),
    ) else {
        return;
    };
    let Some(at) = director::candidate(&director, by) else {
        return;
    };
    let now: f64 = read(&context, &k.now);
    if !tactics::remember_hurt(b, by, at, amount, now)
        || read::<StringName>(&npc, &k.target_id) == *by
    {
        return;
    }

    let tick: i64 = read(&context, &k.tick_index);
    let id = i64::from(by.hash_u32());
    let who = character(k, b);
    if !npc::has_target(&npc) {
        let delay = who.map_or(0.0, |c| character::hurt_turn_delay(&c, tick * 17 + id));
        if delay > 0.0 {
            write(&mut brain, &k.hurt_look_at, at);
            write(&mut brain, &k.hurt_look_due, now + delay);
        } else {
            motion::face(b, at - npc::position(&npc));
        }
        return;
    }
    let Some(who) = who else { return };
    let vengeful: f64 = read(&who, &k.vengefulness);
    if vengeful > 0.0 && character::roll_of(&who, tick * 31 + id) < vengeful {
        let world = motion::world_now(b);
        write(&mut npc, &k.target_id, by.clone());
        write(&mut npc, &k.target_since, world);
        write(&mut npc, &k.target_seen_at, world);
        write(&mut npc, &k.engaged_at, world);
    }
}

/// The brains waiting for the same target that hold no attack slot on it, `b` among them.
fn waiting_with(k: &Keys, b: &Gd<Object>) -> Vec<Gd<Object>> {
    if BRAIN.own(b) & WAITING != 0 {
        let said: VarArray = b
            .clone()
            .call(&k.waiting_with, &[])
            .try_to()
            .unwrap_or_default();
        return said.iter_shared().filter_map(|v| v.try_to().ok()).collect();
    }
    waiting_here(k, b)
}

fn waiting_here(k: &Keys, b: &Gd<Object>) -> Vec<Gd<Object>> {
    let Some(npc) = held::<Object>(b, &k.npc).filter(npc::has_target) else {
        return vec![b.clone()];
    };
    let target: StringName = read(&npc, &k.target_id);
    let holding = tactics::attackers(b);
    let mut out: Vec<Gd<Object>> = tactics::members(b)
        .into_iter()
        .filter(|m| !holding.contains(&m.instance_id().to_i64()))
        .filter(|m| {
            tactics::living(m).is_some_and(|n| read::<StringName>(&n, &k.target_id) == target)
        })
        .collect();
    if !out.contains(b) {
        out.push(b.clone());
    }
    out
}

/// The way the target looks: to the nearest of the squad that attack it, else the way it walks. Zero for unknown.
fn enemy_facing(k: &Keys, b: &Gd<Object>, center: Vector3) -> Vector3 {
    if BRAIN.own(b) & FACING != 0 {
        return b
            .clone()
            .call(&k.enemy_facing, &[center.to_variant()])
            .try_to()
            .unwrap_or_default();
    }
    facing_here(k, b, center)
}

fn facing_here(k: &Keys, b: &Gd<Object>, center: Vector3) -> Vector3 {
    let Some(npc) = held::<Object>(b, &k.npc).filter(npc::has_target) else {
        return Vector3::ZERO;
    };
    let holding = tactics::attackers(b);
    if !holding.is_empty() {
        let look = others(b)
            .iter()
            .filter(|(m, _)| holding.contains(&m.instance_id().to_i64()))
            .map(|(_, n)| npc::position(n) - center)
            .min_by(|x, y| x.length_squared().total_cmp(&y.length_squared()))
            .map(flat);
        if let Some(look) = look.filter(|l| l.length_squared() > 0.0001) {
            return look.normalized();
        }
    }
    let moving = flat(tactics::remembered_velocity(
        b,
        &read(&npc, &k.target_id),
        think::clock(b),
    ));
    if moving.length() > 0.5 {
        moving.normalized()
    } else {
        Vector3::ZERO
    }
}

/// Stands on `point` round `center`, or walks there.
#[allow(clippy::too_many_arguments)]
fn settle(
    b: &Gd<Object>,
    npc: &Gd<Object>,
    here: Vector3,
    point: Vector3,
    center: Vector3,
    speed: f64,
    delta: f64,
    spacing: f64,
) -> i64 {
    if motion::flat_length(point - here) >= ON_PLACE {
        motion::steer_with_spacing(b, point, speed, delta, spacing);
        return RUNNING;
    }
    let apart = motion::separation(b, here, spacing, motion::right_of(npc::facing(npc)));
    if apart.length() > 0.05 {
        motion::steer_toward(b, here + apart * 2.0, speed * 0.5, delta);
    } else {
        motion::halt(b);
    }
    motion::face(b, center - here);
    RUNNING
}

/// The brains round a target, where each stands and the way the target looks: worked out once a tick for a squad.
struct Group {
    positions: Vec<Vector3>,
    mine: Option<usize>,
    facing: Vector3,
}

fn group(k: &Keys, b: &Gd<Object>, npc: &Gd<Object>, center: Vector3) -> Group {
    let mut native = think::squad(b).and_then(|s| think::squad_native(&s));
    let now = motion::world_now(b);
    let key = StringName::from(&format!(
        "surround:{}",
        read::<StringName>(npc, &k.target_id)
    ))
    .to_variant();
    let id = b.instance_id().to_i64();
    if let Some(native) = &mut native
        && let Ok(kept) = native
            .bind_mut()
            .memo(key.clone(), now)
            .try_to::<VarArray>()
        && let Some(ids) = kept
            .get(0)
            .and_then(|v| v.try_to::<PackedInt64Array>().ok())
        && let Some(mine) = ids.as_slice().iter().position(|i| *i == id)
    {
        let positions: PackedVector3Array = kept
            .get(1)
            .and_then(|v| v.try_to().ok())
            .unwrap_or_default();
        return Group {
            positions: positions.to_vec(),
            mine: Some(mine),
            facing: kept
                .get(2)
                .and_then(|v| v.try_to().ok())
                .unwrap_or_default(),
        };
    }

    let (ids, positions): (Vec<i64>, Vec<Vector3>) = waiting_with(k, b)
        .iter()
        .filter_map(|m| {
            Some((
                m.instance_id().to_i64(),
                npc::position(&held::<Object>(m, &k.npc)?),
            ))
        })
        .unzip();
    let facing = enemy_facing(k, b, center);
    if let Some(native) = &mut native {
        let mut kept = VarArray::new();
        kept.push(&PackedInt64Array::from(ids.as_slice()).to_variant());
        kept.push(&PackedVector3Array::from(positions.as_slice()).to_variant());
        kept.push(&facing.to_variant());
        native.bind_mut().remember(key, now, kept.to_variant());
    }
    Group {
        mine: ids.iter().position(|i| *i == id),
        positions,
        facing,
    }
}

/// `patrol_hot`, a behaviour result.
pub(crate) fn hot_round(b: &Gd<Object>, ctx: &Gd<Object>, speed: f64, radius: f64) -> i64 {
    KEYS.with(|k| patrol_hot(k, b, ctx, speed, radius))
}

/// `surround`, a behaviour result.
pub(crate) fn ring_round(
    b: &Gd<Object>,
    ctx: &Gd<Object>,
    speed: f64,
    radius: f64,
    spacing: f64,
) -> i64 {
    KEYS.with(|k| surround(k, b, ctx, speed, radius, spacing))
}

fn surround(
    k: &Keys,
    b: &Gd<Object>,
    ctx: &Gd<Object>,
    speed: f64,
    radius: f64,
    spacing: f64,
) -> i64 {
    let Some(npc) = hunting(b) else {
        return FAILURE;
    };
    let center = think::target_position(b, NOWHERE);
    if center == NOWHERE {
        return FAILURE;
    }
    if hesitating(k, b, &npc, think::clock(b)) {
        motion::halt(b);
        return RUNNING;
    }
    let here = npc::position(&npc);
    let group = group(k, b, &npc, center);
    let positions: Vec<_> = group.positions.iter().map(|p| v3(*p)).collect();
    let ask = ring::Ask {
        center: v3(center),
        here: v3(here),
        facing: v3(group.facing),
        tactics: think::tactics(b),
        radius,
        step: (spacing * 1.4 / radius.max(0.5)).clamp(0.2, PI),
        lead: read(b, &k.flank_lead),
    };
    let point = tactics::godot_at(ring::place(&ask, &positions, group.mine));
    settle(b, &npc, here, point, center, speed, step(k, ctx), spacing)
}

fn hold_off(
    k: &Keys,
    b: &Gd<Object>,
    ctx: &Gd<Object>,
    speed: f64,
    radius: f64,
    spacing: f64,
) -> i64 {
    let Some(cfg) = think::squad(b).and_then(|s| think::tokens(&s)) else {
        if BRAIN.own(b) & SURROUND != 0 {
            return b
                .clone()
                .call(
                    &k.surround,
                    &[
                        ctx.to_variant(),
                        speed.to_variant(),
                        radius.to_variant(),
                        spacing.to_variant(),
                    ],
                )
                .try_to_relaxed()
                .unwrap_or(FAILURE);
        }
        return surround(k, b, ctx, speed, radius, spacing);
    };
    let Some(npc) = hunting(b) else {
        return FAILURE;
    };
    let center = think::target_position(b, NOWHERE);
    if center == NOWHERE {
        return FAILURE;
    }
    if hesitating(k, b, &npc, read(ctx, &k.now)) {
        motion::halt(b);
        return RUNNING;
    }
    let here = npc::position(&npc);
    let allies: Vec<Vector3> = waiting_with(k, b)
        .iter()
        .filter(|m| *m != b)
        .filter_map(|m| held::<Object>(m, &k.npc))
        .map(|n| npc::position(&n))
        .collect();
    let point = best_flank(
        k,
        center,
        enemy_facing(k, b, center),
        here,
        radius,
        &allies,
        &cfg,
    );
    settle(b, &npc, here, point, center, speed, step(k, ctx), spacing)
}

/// Radians between `at` and the spot right behind the target; 0 when the way it looks is unknown.
fn angle_from_behind(center: Vector3, facing: Vector3, at: Vector3) -> f64 {
    let offset = flat(at - center);
    let behind = -flat(facing);
    if offset.length_squared() < 0.0001 || behind.length_squared() < 0.0001 {
        return 0.0;
    }
    f64::from(offset.angle_to(behind))
}

/// The best place on the ring to wait on: behind the target, off the allies and not far to walk.
fn best_flank(
    k: &Keys,
    center: Vector3,
    facing: Vector3,
    from: Vector3,
    radius: f64,
    allies: &[Vector3],
    cfg: &Gd<Object>,
) -> Vector3 {
    let count = read::<i64>(cfg, &k.flank_candidates).max(3);
    let near: f64 = read(cfg, &k.flank_ally_radius);
    let by_angle: f64 = read(cfg, &k.flank_angle_weight);
    let by_spread: f64 = read(cfg, &k.flank_spread_weight);
    let by_travel: f64 = read(cfg, &k.flank_travel_weight);
    let half_ring = (PI * radius).max(0.001);
    let mut best = (f64::NEG_INFINITY, NOWHERE);
    for i in 0..count {
        let bearing = TAU * i as f64 / count as f64;
        let at =
            center + Vector3::new(bearing.cos() as f32, 0.0, bearing.sin() as f32) * radius as f32;
        let crowded = allies
            .iter()
            .filter(|a| f64::from(a.distance_to(at)) < near)
            .count();
        let score = by_angle * (1.0 - angle_from_behind(center, facing, at) / PI)
            - by_spread * crowded as f64
            - by_travel * f64::from(from.distance_to(at)) / half_ring;
        if score > best.0 {
            best = (score, at);
        }
    }
    best.1
}

/// The leaves of `GSNpcAiBrain`, each a whole one.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcAiLeaves {}

#[godot_api]
impl GSSimNpcAiLeaves {
    #[func]
    fn patrol_hot(&self, brain: Gd<Object>, ctx: Gd<Object>, speed: f64, radius: f64) -> i64 {
        crate::calls::hit("GSSimNpcAiLeaves.patrol_hot");
        KEYS.with(|k| patrol_hot(k, &brain, &ctx, speed, radius))
    }

    #[func]
    fn flee_danger(&self, brain: Gd<Object>, ctx: Gd<Object>, speed: f64) -> i64 {
        crate::calls::hit("GSSimNpcAiLeaves.flee_danger");
        KEYS.with(|k| flee_danger(k, &brain, &ctx, speed))
    }

    #[func]
    fn aim_solution(&self, brain: Gd<Object>, muzzle: Vector3, travel_speed: f64) -> Vector3 {
        crate::calls::hit("GSSimNpcAiLeaves.aim_solution");
        KEYS.with(|k| aim_solution(k, &brain, muzzle, travel_speed))
    }

    #[func]
    fn ready_to_fire(&self, brain: Gd<Object>, muzzle: Vector3, tolerance_deg: f64) -> bool {
        crate::calls::hit("GSSimNpcAiLeaves.ready_to_fire");
        KEYS.with(|k| ready_to_fire(k, &brain, muzzle, tolerance_deg))
    }

    #[func]
    fn fire_lane_clear(
        &self,
        brain: Gd<Object>,
        from: Vector3,
        to: Vector3,
        clearance: f64,
    ) -> bool {
        crate::calls::hit("GSSimNpcAiLeaves.fire_lane_clear");
        fire_lane_clear(&brain, from, to, clearance)
    }

    #[func]
    #[allow(clippy::too_many_arguments)]
    fn hold_range(
        &self,
        brain: Gd<Object>,
        ctx: Gd<Object>,
        speed: f64,
        near: f64,
        far: f64,
        spacing: f64,
    ) -> i64 {
        crate::calls::hit("GSSimNpcAiLeaves.hold_range");
        KEYS.with(|k| hold_range(k, &brain, &ctx, speed, near, far, spacing))
    }

    #[func]
    fn hurt_by(&self, brain: Gd<Object>, by: StringName, amount: f64) {
        crate::calls::hit("GSSimNpcAiLeaves.hurt_by");
        KEYS.with(|k| hurt_by(k, &brain, &by, amount));
    }

    #[func]
    fn surround(
        &self,
        brain: Gd<Object>,
        ctx: Gd<Object>,
        speed: f64,
        radius: f64,
        spacing: f64,
    ) -> i64 {
        crate::calls::hit("GSSimNpcAiLeaves.surround");
        KEYS.with(|k| surround(k, &brain, &ctx, speed, radius, spacing))
    }

    #[func]
    fn hold_off(
        &self,
        brain: Gd<Object>,
        ctx: Gd<Object>,
        speed: f64,
        radius: f64,
        spacing: f64,
    ) -> i64 {
        crate::calls::hit("GSSimNpcAiLeaves.hold_off");
        KEYS.with(|k| hold_off(k, &brain, &ctx, speed, radius, spacing))
    }

    #[func]
    fn waiting_with(&self, brain: Gd<Object>) -> VarArray {
        crate::calls::hit("GSSimNpcAiLeaves.waiting_with");
        KEYS.with(|k| waiting_here(k, &brain))
            .iter()
            .map(|b| b.to_variant())
            .collect()
    }

    #[func]
    fn enemy_facing(&self, brain: Gd<Object>, center: Vector3) -> Vector3 {
        crate::calls::hit("GSSimNpcAiLeaves.enemy_facing");
        KEYS.with(|k| facing_here(k, &brain, center))
    }
}
