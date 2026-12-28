//! The nodes of a behaviour tree that are neither composite nor leaf: every decorator, the parallel, the random selector
//! and the utility gate. A rule's settings and its own state stay on the script node, read and written by name, so a game
//! reads a tree as before.

use godot::prelude::*;
use gs_sim_npcai::chance;
use gs_sim_npcai::tree::{Status, Tree};

use super::{Walk, passed};
use crate::names::{held, names, read, write};

/// Which rule a node is. The codes are `GSNpcAiNode.Kind`'s.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Rule {
    Inverter,
    Succeeder,
    Failer,
    UntilFail,
    Cooldown,
    Repeat,
    Wait,
    TimeLimit,
    Limit,
    RandomChance,
    Interrupt,
    Parallel,
    RandomSelector,
    UtilityGate,
}

impl Rule {
    pub(super) fn from_code(code: i32) -> Option<Self> {
        Some(match code {
            5 => Self::Inverter,
            6 => Self::Succeeder,
            7 => Self::Failer,
            8 => Self::UntilFail,
            9 => Self::Cooldown,
            10 => Self::Repeat,
            11 => Self::Wait,
            12 => Self::TimeLimit,
            13 => Self::Limit,
            14 => Self::RandomChance,
            15 => Self::Interrupt,
            16 => Self::Parallel,
            17 => Self::RandomSelector,
            18 => Self::UtilityGate,
            _ => return None,
        })
    }

    /// Whether it keeps its children in `_children`, as a composite does.
    pub(super) fn composite(self) -> bool {
        matches!(self, Self::Parallel | Self::RandomSelector)
    }
}

names!(Keys {
    now,
    tick_index,
    conditions,
    bits,
    previous,
    brain,
    cooldown,
    last_finished = "_last_finished",
    times,
    done = "_done",
    seconds,
    started_at = "_started_at",
    used = "_used",
    chance,
    salt,
    rolled = "_rolled",
    mask,
    only_new,
    interrupt_count,
    success_threshold,
    failure_threshold,
    weights,
    retry_on_failure,
    chosen = "_chosen",
    tried = "_tried",
    action,
    is_ready,
    weight_of,
    utility_choose,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

fn number(of: &Gd<RefCounted>, name: &StringName) -> f64 {
    of.get(name).try_to_relaxed::<f64>().unwrap_or(0.0)
}

/// `GSNpcAiContext.now`.
fn now(ctx: &Variant, k: &Keys) -> f64 {
    let ctx = ctx.try_to::<Gd<RefCounted>>();
    ctx.map_or(0.0, |ctx| number(&ctx, &k.now))
}

fn tick_index(ctx: &Variant, k: &Keys) -> i64 {
    let ctx = ctx.try_to::<Gd<RefCounted>>();
    ctx.map_or(0, |ctx| read::<i64>(&ctx, &k.tick_index))
}

/// Whether any condition of `mask` holds, or with `fresh` has only just begun to.
fn condition(ctx: &Variant, k: &Keys, mask: i64, fresh: bool) -> bool {
    let Some(of) = ctx
        .try_to::<Gd<RefCounted>>()
        .ok()
        .and_then(|ctx| held::<RefCounted>(&ctx, &k.conditions))
    else {
        return false;
    };
    let bits = read::<i64>(&of, &k.bits) & mask;
    if fresh {
        bits & !read::<i64>(&of, &k.previous) != 0
    } else {
        bits != 0
    }
}

/// `GSNpcAiRandomSelector`'s draw among the children not in `excluded`, or -1.
fn roll(walk: &Walk<'_>, at: usize, count: usize, excluded: &[i64], k: &Keys) -> i64 {
    let mut node = walk.plan.bound[at].node.clone();
    let set: PackedFloat32Array = read(&node, &k.weights);
    let weights: Vec<f64> = (0..count)
        .map(|i| {
            if walk.slow {
                let said = node.call(&k.weight_of, &[(i as i64).to_variant()]);
                return said.try_to_relaxed::<f64>().unwrap_or(1.0);
            }
            set.get(i).map_or(1.0, f64::from)
        })
        .collect();
    let salt = read::<i64>(&node, &k.salt);
    let unit = chance::unit(
        tick_index(&walk.ctx, k).wrapping_add(salt),
        salt ^ 0x1b87_3593,
    );
    chance::pick(&weights, excluded, unit).map_or(-1, |i| i as i64)
}

pub(super) fn enter(walk: &Walk<'_>, tree: &Tree, at: usize) {
    let bound = &walk.plan.bound[at];
    let Some(rule) = bound.rule else {
        return;
    };
    let mut node = bound.node.clone();
    KEYS.with(|k| match rule {
        Rule::Repeat => write(&mut node, &k.done, 0_i64),
        Rule::Wait | Rule::TimeLimit => {
            let now = now(&walk.ctx, k);
            write(&mut node, &k.started_at, now);
        }
        Rule::RandomChance => {
            let unit = chance::unit(tick_index(&walk.ctx, k), read(&node, &k.salt));
            let rolled = unit < number(&node, &k.chance);
            write(&mut node, &k.rolled, rolled);
        }
        Rule::RandomSelector => {
            if let Ok(mut tried) = node.get(&k.tried).try_to::<Array<i64>>() {
                tried.clear();
            }
            let chosen = roll(walk, at, tree.nodes[at].kids.len(), &[], k);
            write(&mut node, &k.chosen, chosen);
        }
        _ => {}
    });
}

pub(super) fn tick(walk: &Walk<'_>, tree: &Tree, at: usize) -> Status {
    let bound = &walk.plan.bound[at];
    let Some(rule) = bound.rule else {
        return Status::Failure;
    };
    let mut node = bound.node.clone();
    let step = &tree.nodes[at];
    let resumed = step.running.get();
    KEYS.with(|k| {
        match rule {
            Rule::Wait => {
                let passed_by = now(&walk.ctx, k) - number(&node, &k.started_at);
                return if passed_by >= number(&node, &k.seconds) {
                    Status::Success
                } else {
                    Status::Running
                };
            }
            Rule::UtilityGate => return gate(walk, &node, k),
            Rule::Parallel => return parallel(walk, tree, at, &node, k),
            Rule::RandomSelector => return random(walk, tree, at, node, k),
            _ => {}
        }
        let Some(&kid) = step.kids.first() else {
            return passed(matches!(rule, Rule::Succeeder | Rule::UntilFail));
        };
        match rule {
            Rule::Cooldown if !resumed => {
                let ready = if walk.slow {
                    node.call(&k.is_ready, &[now(&walk.ctx, k).to_variant()])
                        .booleanize()
                } else {
                    let since = now(&walk.ctx, k) - number(&node, &k.last_finished);
                    since >= number(&node, &k.cooldown)
                };
                if !ready {
                    return Status::Failure;
                }
            }
            Rule::Limit if !resumed => {
                let times = read::<i64>(&node, &k.times);
                if times > 0 && read::<i64>(&node, &k.used) >= times {
                    return Status::Failure;
                }
            }
            Rule::RandomChance if !read::<bool>(&node, &k.rolled) => return Status::Failure,
            Rule::Interrupt => {
                let mask = read(&node, &k.mask);
                if condition(&walk.ctx, k, mask, read(&node, &k.only_new)) {
                    let count = read::<i64>(&node, &k.interrupt_count) + 1;
                    write(&mut node, &k.interrupt_count, count);
                    tree.drop_running(walk, kid);
                    return Status::Failure;
                }
            }
            _ => {}
        }
        let status = tree.tick(walk, kid);
        let running = status == Status::Running;
        match rule {
            Rule::Inverter => match status {
                Status::Success => Status::Failure,
                Status::Failure => Status::Success,
                Status::Running => status,
            },
            Rule::Succeeder if !running => Status::Success,
            Rule::Failer if !running => Status::Failure,
            Rule::UntilFail if status == Status::Failure => Status::Success,
            Rule::UntilFail => Status::Running,
            Rule::Cooldown if !running => {
                let now = now(&walk.ctx, k);
                write(&mut node, &k.last_finished, now);
                status
            }
            Rule::Limit if !running => {
                let used = read::<i64>(&node, &k.used) + 1;
                write(&mut node, &k.used, used);
                status
            }
            Rule::Repeat if status == Status::Success => {
                let done = read::<i64>(&node, &k.done) + 1;
                write(&mut node, &k.done, done);
                let times = read::<i64>(&node, &k.times);
                if times > 0 && done >= times {
                    Status::Success
                } else {
                    Status::Running
                }
            }
            Rule::TimeLimit if running => {
                let limit = number(&node, &k.seconds);
                let since = now(&walk.ctx, k) - number(&node, &k.started_at);
                if limit > 0.0 && since >= limit {
                    tree.drop_running(walk, kid);
                    return Status::Failure;
                }
                status
            }
            _ => status,
        }
    })
}

/// Succeeds while the brain's utility says this node's action.
fn gate(walk: &Walk<'_>, node: &Gd<RefCounted>, k: &Keys) -> Status {
    let brain = walk
        .ctx
        .try_to::<Gd<RefCounted>>()
        .ok()
        .and_then(|ctx| held::<Object>(&ctx, &k.brain));
    let Some(mut brain) = brain.filter(|b| b.has_method(&k.utility_choose)) else {
        return Status::Failure;
    };
    let said = walk.script(|_| brain.call(&k.utility_choose, &[]));
    passed(said.stringify() == node.get(&k.action).stringify())
}

/// Every child each tick; how many must succeed or fail is the node's.
fn parallel(walk: &Walk<'_>, tree: &Tree, at: usize, node: &Gd<RefCounted>, k: &Keys) -> Status {
    let kids = &tree.nodes[at].kids;
    let (mut won, mut lost) = (0, 0);
    for &kid in kids {
        match tree.tick(walk, kid) {
            Status::Success => won += 1,
            Status::Failure => lost += 1,
            Status::Running => {}
        }
    }
    let all = kids.len() as i64;
    let of = |name| match read::<i64>(node, name) {
        n if n <= 0 => all,
        n => n,
    };
    let status = if lost >= of(&k.failure_threshold) {
        Status::Failure
    } else if won >= of(&k.success_threshold) {
        Status::Success
    } else {
        return Status::Running;
    };
    for &kid in kids {
        tree.drop_running(walk, kid);
    }
    status
}

/// The child drawn on entry, and another one after a failure when the node retries.
fn random(walk: &Walk<'_>, tree: &Tree, at: usize, mut node: Gd<RefCounted>, k: &Keys) -> Status {
    let step = &tree.nodes[at];
    let count = step.kids.len();
    if count == 0 {
        return Status::Failure;
    }
    let valid = |i: i64| usize::try_from(i).ok().filter(|&i| i < count);
    let resume = step.child.replace(-1);
    let mut chosen = read::<i64>(&node, &k.chosen);
    if valid(resume).is_some() {
        chosen = resume;
        write(&mut node, &k.chosen, chosen);
    }
    let Some(kid) = valid(chosen) else {
        return Status::Failure;
    };
    let status = tree.tick(walk, step.kids[kid]);
    if status == Status::Running {
        step.child.set(chosen);
        return status;
    }
    if status == Status::Success || !read::<bool>(&node, &k.retry_on_failure) {
        return status;
    }
    let Ok(mut tried) = node.get(&k.tried).try_to::<Array<i64>>() else {
        return Status::Failure;
    };
    tried.push(chosen);
    if tried.len() >= count {
        return Status::Failure;
    }
    let excluded: Vec<i64> = tried.iter_shared().collect();
    let next = roll(walk, at, count, &excluded, k);
    write(&mut node, &k.chosen, next);
    if next >= 0 {
        Status::Running
    } else {
        Status::Failure
    }
}
