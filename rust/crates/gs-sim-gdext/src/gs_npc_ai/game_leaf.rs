//! The leaves of a game's own behaviour tree, run natively by the walk (`GSNpcAiNativeLeaf`).
//! A method a subclass defines for a leaf, or over a stock brain method the leaf stands for, is called instead.

use godot::prelude::*;
use gs_sim_npcai::steer;

use super::tactics::{self, FAILURE, NOWHERE, RUNNING};
use super::{leaves, motion, npc, soldier_leaf, think};
use crate::names::{held, names, read};
use crate::npc_steer::wandered;
use crate::stock::Stock;

names!(Keys {
    angle,
    blackboard,
    brain,
    claim_attack_slot,
    delta,
    has_method,
    npc,
    now,
    patrol_hot,
    remembers_target,
    search,
    seed,
    surround,
    target_position_of = "_target_position",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

const CLAIM: u32 = 1;
const REMEMBERS_TARGET: u32 = 1 << 1;
const SURROUND_OWN: u32 = 1 << 2;
const SEARCH_OWN: u32 = 1 << 3;
const PATROL_OWN: u32 = 1 << 4;

static BRAIN: Stock = Stock::new(
    "gs_npc_ai_brain.gd",
    &[
        "claim_attack_slot",
        "remembers_target",
        "surround",
        "search",
        "patrol_hot",
    ],
);

// `GSNpcAiNativeLeaf.Op`, in its order.
const SEES: i64 = 0;
const ATTACK_SLOT: i64 = 1;
const REMEMBERS: i64 = 2;
const ADVANCE: i64 = 3;
const SURROUND: i64 = 4;
const SEARCH: i64 = 5;
const PATROL: i64 = 6;
const WANDER: i64 = 7;

/// How far a wander turns in one think, in radians.
const WANDER_JITTER: f64 = 0.3;

/// One leaf as planned: what it does and its numbers.
pub(crate) struct Leaf {
    pub(crate) op: i64,
    /// Times the brain's speed ([`soldier_leaf::base_speed`]), read each think.
    pub(crate) speed_scale: f64,
    /// Metres: the surround ring, the patrol's search, how far ahead a wander aims.
    /// Not metres for `BADLY_HURT`, `CLOSE_ON` and `STRIKE`: see `GSNpcAiNativeLeaf.Op`.
    pub(crate) radius: f64,
    pub(crate) spacing: f64,
}

/// The leaf's answer for `ctx`: a condition or a behaviour result.
pub(crate) enum Said {
    Yes(bool),
    Status(i64),
}

pub(crate) fn run(leaf: &Leaf, ctx: &Variant) -> Said {
    let Ok(ctx) = ctx.try_to::<Gd<Object>>() else {
        return Said::Status(FAILURE);
    };
    KEYS.with(|k| match held::<Object>(&ctx, &k.brain) {
        Some(brain) => act(k, leaf, &brain, &ctx),
        None => Said::Status(FAILURE),
    })
}

fn act(k: &Keys, leaf: &Leaf, b: &Gd<Object>, ctx: &Gd<Object>) -> Said {
    let speed = soldier_leaf::base_speed(b) * leaf.speed_scale;
    let own = BRAIN.own(b);
    let script = |method: &StringName, with: &[Variant]| b.clone().call(method, with);
    let result = |said: Variant| Said::Status(said.try_to_relaxed().unwrap_or(FAILURE));
    match leaf.op {
        SEES => Said::Yes(
            held::<Object>(b, &k.npc)
                .is_some_and(|n| npc::has_target(&n) && leaves::reacted(b, &n)),
        ),
        ATTACK_SLOT if own & CLAIM != 0 => {
            Said::Yes(script(&k.claim_attack_slot, &[]).booleanize())
        }
        ATTACK_SLOT => Said::Yes(tactics::claim_attack_slot(b)),
        REMEMBERS if own & REMEMBERS_TARGET != 0 => {
            Said::Yes(script(&k.remembers_target, &[]).booleanize())
        }
        REMEMBERS => Said::Yes(tactics::remembers(b)),
        ADVANCE => Said::Status(advance(k, leaf, b, ctx, speed)),
        SURROUND if own & SURROUND_OWN != 0 => result(script(
            &k.surround,
            &[
                ctx.to_variant(),
                speed.to_variant(),
                leaf.radius.to_variant(),
                leaf.spacing.to_variant(),
            ],
        )),
        SURROUND => Said::Status(leaves::ring_round(b, ctx, speed, leaf.radius, leaf.spacing)),
        SEARCH if own & SEARCH_OWN != 0 => result(script(
            &k.search,
            &[
                ctx.to_variant(),
                speed.to_variant(),
                leaf.spacing.to_variant(),
            ],
        )),
        SEARCH => Said::Status(tactics::search_for(b, ctx, speed, leaf.spacing)),
        PATROL if own & PATROL_OWN != 0 => result(script(
            &k.patrol_hot,
            &[
                ctx.to_variant(),
                speed.to_variant(),
                leaf.radius.to_variant(),
            ],
        )),
        PATROL => Said::Status(leaves::hot_round(b, ctx, speed, leaf.radius)),
        WANDER => Said::Status(wander(k, leaf, b, ctx, speed)),
        op if op >= soldier_leaf::FIRST => soldier_leaf::run(leaf, b, ctx, speed),
        _ => Said::Status(FAILURE),
    }
}

/// Straight at the target, keeping `spacing` from the others.
fn advance(k: &Keys, leaf: &Leaf, b: &Gd<Object>, ctx: &Gd<Object>, speed: f64) -> i64 {
    let goal = if b
        .clone()
        .call(&k.has_method, &[k.target_position_of.to_variant()])
        .booleanize()
    {
        let said = b.clone().call(&k.target_position_of, &[]);
        said.try_to::<Vector3>().unwrap_or(NOWHERE)
    } else {
        think::target_position(b, NOWHERE)
    };
    if goal == NOWHERE {
        return FAILURE;
    }
    motion::steer_with_spacing(b, goal, speed, read(ctx, &k.delta), leaf.spacing);
    RUNNING
}

/// A drifting walk; the heading is kept on the blackboard as `angle`.
fn wander(k: &Keys, leaf: &Leaf, b: &Gd<Object>, ctx: &Gd<Object>, speed: f64) -> i64 {
    let (Some(npc), Some(board)) = (held::<Object>(b, &k.npc), held::<Object>(b, &k.blackboard))
    else {
        return FAILURE;
    };
    let now: f64 = read(ctx, &k.now);
    let angle = tactics::board_get(&board, &k.angle, now)
        .and_then(|v| v.try_to_relaxed::<f64>().ok())
        .unwrap_or(0.0);
    let next = wandered(
        angle,
        WANDER_JITTER,
        read::<i64>(&npc, &k.seed) + (now * 2.0) as i64,
    );
    tactics::board_put(&board, &k.angle, next.to_variant(), now);
    let d = steer::angle_to_direction(next);
    let ahead = Vector3::new(d.x, 0.0, d.z) * leaf.radius as f32;
    motion::steer_toward(b, npc::position(&npc) + ahead, speed, read(ctx, &k.delta));
    RUNNING
}
