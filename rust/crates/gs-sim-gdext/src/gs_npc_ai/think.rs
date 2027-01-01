//! One thought of the stock AI brain, `GSNpcAiBrain._npc_think`: the scheduler's gate, the senses, the memory, the squad's
//! radio, the sounds, then the brain's tree and machine. Script is called only for a hook the brain's own class overrides.

use godot::prelude::*;

use super::{character, machine, motion, npc, tactics};
use crate::gs_npc::director;
use crate::names::{held, names, read, write};
use crate::npc_ai_senses::{GSSimNpcAiSenses, v3};
use crate::npc_ai_tree::GSSimNpcAiTree;
use crate::npc_ai_world::GSSimNpcSounds;
use crate::stock::Stock;
use gs_sim_npcai::damage::DamageSense;

use super::sched::GSSimNpcAiSched;
use super::squad::{GSSimNpcAiSquad, Report};

names!(Keys {
    alertness,
    bits,
    board = "_board",
    character,
    conditions,
    connect_scheduler = "_join_scheduler",
    context,
    danger_at = "_danger_at",
    danger_extent = "_danger_extent",
    danger_until = "_danger_until",
    def,
    delta,
    director,
    enabled,
    expires_at,
    extent,
    facing_at_tick = "_facing_at_tick",
    find_scheduler = "_find_scheduler",
    finish,
    admit,
    forget_after,
    had_target = "_had_target",
    health,
    heavy_damage_fraction,
    heavy_damage_window,
    hurt_look_at = "_hurt_look_at",
    hurt_look_due = "_hurt_look_due",
    informed_pending = "_informed_pending",
    kind,
    last_heard_id = "_last_heard_id",
    last_report = "_last_report",
    last_status,
    last_target = "_last_target",
    listen = "_listen",
    low_health_fraction,
    machine,
    max_health,
    memory,
    memory_time,
    native = "_native",
    mind = "native",
    next_id = "_next_id",
    now,
    npc,
    owner,
    pending_damage = "_pending_damage",
    previous,
    pull_reports,
    pulled_at = "_pulled_at",
    refresh_character = "_refresh_character",
    release_roles_on = "_release_roles_on",
    report = "_report",
    report_interval,
    report_seq = "_report_seq",
    sched_probe = "_sched_probe",
    scheduler,
    sense = "_sense",
    sounds,
    squad,
    squad_pull_interval,
    pull,
    step_delta = "_step_delta",
    tactics,
    target_id,
    target_position,
    target_seen_at,
    thinking = "_thinking",
    tick,
    tick_index,
    tokens,
    track_lag,
    tree,
    tree_walker = "_tree_walker",
    walk = "_walk",
    is_enemy = "_is_enemy",
    holds_attack_slot,
    in_danger,
    health_fraction,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

const THINK: u32 = 1;
const SENSE: u32 = 1 << 1;
const LISTEN: u32 = 1 << 2;
const REPORT: u32 = 1 << 3;
const REFRESH: u32 = 1 << 4;
const MEMORY_TIME: u32 = 1 << 5;
const TACTICS: u32 = 1 << 6;
const TARGET_POSITION: u32 = 1 << 7;
const IS_ENEMY: u32 = 1 << 8;
const HOLDS_SLOT: u32 = 1 << 9;
const IN_DANGER: u32 = 1 << 10;
const TOLD: u32 = 1 << 11;
const RELEASE_ON: u32 = 1 << 12;

static BRAIN: Stock = Stock::new(
    "gs_npc_ai_brain.gd",
    &[
        "_npc_think",
        "_sense",
        "_listen",
        "_report",
        "_refresh_character",
        "memory_time",
        "tactics",
        "target_position",
        "_is_enemy",
        "holds_attack_slot",
        "in_danger",
        "_squad_report",
        "_release_roles_on",
    ],
);

static SCHED: Stock = Stock::new("gs_npc_ai_scheduler.gd", &["admit", "finish"]);
pub(super) static WALKER: Stock = Stock::new("gs_npc_ai_tree_walker.gd", &["tick", "release"]);
static MACHINE: Stock = Stock::new("gs_npc_ai_machine.gd", &["tick"]);
static SQUAD_PULL: Stock = Stock::new("gs_npc_ai_squad.gd", &["pull"]);
static NPCS: Stock = Stock::new("gs_npc_instance.gd", &["health_fraction"]);

const SEE_ENEMY: i64 = 1;
const NEW_ENEMY: i64 = 1 << 1;
const ENEMY_OCCLUDED: i64 = 1 << 2;
const LOST_ENEMY: i64 = 1 << 3;
const LOW_HEALTH: i64 = 1 << 6;
const HEAR_COMBAT: i64 = 1 << 7;
const HEAR_DANGER: i64 = 1 << 8;
const HEAR_ENEMY: i64 = 1 << 9;
const SQUAD_INFORMED: i64 = 1 << 10;
const HAS_ATTACK_SLOT: i64 = 1 << 11;

const KIND_MOVEMENT: i64 = 1;
const KIND_COMBAT: i64 = 2;
const KIND_DANGER: i64 = 3;

/// How much of the crew skill a brain needs before it calls out what it sees.
const CALLOUT_TACTICS: f64 = 0.2;
/// Thinks between two looks for a scheduler.
const PROBE_EVERY: i64 = 60;

const NOWHERE: Vector3 = director::NOWHERE;

/// Whether `brain` thinks as the stock AI does. A class that does not extend it declares `_npc_think` itself.
pub(crate) fn is_stock(brain: &Gd<Object>) -> bool {
    BRAIN.own(brain) & THINK == 0
}

/// Whether `script` or a base under the stock AI declares its own `_npc_think`.
pub(crate) fn script_thinks_itself(script: Gd<godot::classes::Script>) -> bool {
    BRAIN.own_script(script) & THINK != 0
}

/// `_npc_think(delta)`.
pub(crate) fn run(b: &Gd<Object>, delta: f64) {
    KEYS.with(|k| run_with(k, b, delta));
}

fn run_with(k: &Keys, b: &Gd<Object>, delta: f64) {
    let Some(mut context) = held::<Object>(b, &k.context) else {
        return;
    };
    let mut me = b.clone();
    let mut delta = delta;
    write(&mut me, &k.thinking, false);
    let sched = scheduler(k, b);
    if let Some(s) = &sched {
        let owed = admit(k, s, b, delta);
        if owed < 0.0 {
            motion::cruise(b, delta);
            return;
        }
        write(&mut me, &k.step_delta, delta);
        write(&mut me, &k.thinking, true);
        delta = owed;
    }
    motion::stop_cruise(b);
    advance(k, &mut context, delta);
    let now: f64 = read(&context, &k.now);

    let own = BRAIN.own(b);
    refresh_character(k, b, own);
    if own & SENSE != 0 {
        me.call(&k.sense, &[]);
    } else {
        sense(b);
    }
    if let Some(npc) = held::<Object>(b, &k.npc) {
        write(&mut me, &k.facing_at_tick, npc::facing(&npc));
        look_where_hurt(k, b, &npc, now);
        track(k, b, &npc, now);
    }
    if let Some(tree) = held::<Object>(b, &k.tree) {
        let status = walk(k, b, &tree, &context);
        write(&mut me, &k.last_status, status);
    }
    if let Some(m) = held::<RefCounted>(b, &k.machine) {
        if MACHINE.own(&m) != 0 {
            m.upcast::<Object>().call(&k.tick, &[context.to_variant()]);
        } else if let Ok(context) = context.clone().try_cast::<RefCounted>() {
            machine::step(m, &context);
        }
    }
    write(&mut me, &k.thinking, false);
    if let Some(s) = sched.filter(|s| s.is_instance_valid()) {
        finish(k, &s, b);
    }
}

/// The brain's scheduler while it lives; every so often a brain without one looks for it.
pub(super) fn schedule(brain: &Gd<Object>) -> Option<Gd<Object>> {
    KEYS.with(|k| scheduler(k, brain))
}

pub(super) fn service(id: &str, expected: &Stock) -> Variant {
    use godot::classes::{ResourceLoader, Script};
    thread_local! {
        static REGISTRY:Option<Gd<Script>>=ResourceLoader::singleton()
            .load("res://addons/gs_core/core/gs_registry.gd")
            .and_then(|raw|raw.try_cast::<Script>().ok());
    }
    REGISTRY.with(|registry| {
        let Some(registry) = registry else {
            return Variant::nil();
        };
        let mut services = registry.get("_services").to::<VarDictionary>();
        let name = StringName::from(id);
        let Some(raw) = services.get(&name) else {
            return Variant::nil();
        };
        let Some(object) = raw
            .try_to::<Gd<Object>>()
            .ok()
            .filter(|object| object.is_instance_valid())
        else {
            services.remove(&name);
            return Variant::nil();
        };
        if expected.extends(&object) {
            raw
        } else {
            Variant::nil()
        }
    })
}

fn scheduler(k: &Keys, b: &Gd<Object>) -> Option<Gd<Object>> {
    if let Some(s) = held::<Object>(b, &k.scheduler) {
        return Some(s);
    }
    let mut me = b.clone();
    let left = read::<i64>(b, &k.sched_probe) - 1;
    if left > 0 {
        write(&mut me, &k.sched_probe, left);
        return None;
    }
    write(&mut me, &k.sched_probe, PROBE_EVERY);
    static FIND: Stock = Stock::new("gs_npc_ai_brain_motion.gd", &["_find_scheduler"]);
    let found = if FIND.extends(b) && FIND.own(b) == 0 {
        service("npc_ai_scheduler", &SCHED)
    } else {
        me.call(&k.find_scheduler, &[])
    };
    me.set(&k.scheduler, &found);
    let found = held::<Object>(b, &k.scheduler)?;
    static MOTION: Stock = Stock::new("gs_npc_ai_brain_motion.gd", &["_join_scheduler"]);
    #[cfg(feature = "npc_ai_sched")]
    if MOTION.own(b) == 0
        && SCHED.extends(&found)
        && SCHED.own(&found) == 0
        && let Some(gate) = held::<GSSimNpcAiSched>(&found, &k.walk)
    {
        gate.bind().register(b.clone());
        if let Some(mut director) = held::<Object>(b, &k.director)
            && director.has_signal("target_changed")
        {
            let callback = gate.callable("notice_target");
            if !director.is_connected("target_changed", &callback) {
                director.connect("target_changed", &callback);
            }
        }
        return Some(found);
    }
    me.call(&k.connect_scheduler, &[]);
    Some(found)
}

fn admit(k: &Keys, sched: &Gd<Object>, b: &Gd<Object>, delta: f64) -> f64 {
    if SCHED.own(sched) & 1 == 0
        && let Some(gate) = held::<GSSimNpcAiSched>(sched, &k.walk)
    {
        return gate.bind().admit(b.clone(), delta);
    }
    sched
        .clone()
        .call(&k.admit, &[b.to_variant(), delta.to_variant()])
        .try_to_relaxed()
        .unwrap_or(delta)
}

fn finish(k: &Keys, sched: &Gd<Object>, b: &Gd<Object>) {
    if SCHED.own(sched) & 2 == 0
        && let Some(gate) = held::<GSSimNpcAiSched>(sched, &k.walk)
    {
        gate.bind().finish(b.clone());
        return;
    }
    sched.clone().call(&k.finish, &[b.to_variant()]);
}

/// The character follows the director's skill; script builds it, and only when either changed.
fn refresh_character(k: &Keys, b: &Gd<Object>, own: u32) {
    if own & REFRESH != 0 {
        b.clone().call(&k.refresh_character, &[]);
        return;
    }
    character::refresh(b);
}

/// Hurt with nobody in sight: once the reaction is over, look where it came from.
fn look_where_hurt(k: &Keys, b: &Gd<Object>, npc: &Gd<Object>, now: f64) {
    let at: Vector3 = read(b, &k.hurt_look_at);
    if at == NOWHERE || now < read::<f64>(b, &k.hurt_look_due) {
        return;
    }
    if !npc::has_target(npc) {
        motion::face(b, at - npc::position(npc));
    }
    write(&mut b.clone(), &k.hurt_look_at, NOWHERE);
}

/// The aim's idea of how fast the target runs, which lags behind the truth.
fn track(k: &Keys, b: &Gd<Object>, npc: &Gd<Object>, now: f64) {
    let Some(who) = held::<Object>(b, &k.character) else {
        return;
    };
    if read::<f64>(&who, &k.track_lag) <= 0.0 || !npc::has_target(npc) {
        return;
    }
    let target: StringName = read(npc, &k.target_id);
    let velocity = mind(k, b).and_then(|mut m| {
        let mut m = m.bind_mut();
        m.mind.memory.get_entry(&target, now).map(|e| e.velocity)
    });
    if let Some(v) = velocity {
        character::track_velocity(&who, Vector3::new(v.x, v.y, v.z), now);
    }
}

fn walk(k: &Keys, b: &Gd<Object>, tree: &Gd<Object>, context: &Gd<Object>) -> i64 {
    let Some(mut walker) = held::<Object>(b, &k.tree_walker) else {
        return 0;
    };
    if WALKER.own(&walker) & 1 == 0
        && let Some(native) = held::<GSSimNpcAiTree>(&walker, &k.walk)
        && let Ok(tree) = tree.clone().try_cast::<RefCounted>()
    {
        return native.bind().run(tree, context.to_variant());
    }
    walker
        .call(&k.tick, &[tree.to_variant(), context.to_variant()])
        .try_to_relaxed()
        .unwrap_or(0)
}

/// The native mind behind the brain's `memory`.
pub(crate) fn mind_of(b: &Gd<Object>) -> Option<Gd<GSSimNpcAiSenses>> {
    KEYS.with(|k| mind(k, b))
}

fn mind(k: &Keys, b: &Gd<Object>) -> Option<Gd<GSSimNpcAiSenses>> {
    held(&held::<Object>(b, &k.memory)?, &k.mind)
}

/// The brain's own clock, which its memory is stamped with.
pub(crate) fn clock(b: &Gd<Object>) -> f64 {
    KEYS.with(|k| held::<Object>(b, &k.context).map_or(0.0, |c| read(&c, &k.now)))
}

pub(crate) fn squad(b: &Gd<Object>) -> Option<Gd<Object>> {
    KEYS.with(|k| held(b, &k.squad))
}

/// The native half of a script squad.
pub(crate) fn squad_native(squad: &Gd<Object>) -> Option<Gd<GSSimNpcAiSquad>> {
    KEYS.with(|k| held(squad, &k.native))
}

/// The squad's token config, while tokens are on.
pub(crate) fn tokens(squad: &Gd<Object>) -> Option<Gd<Object>> {
    KEYS.with(|k| held::<Object>(squad, &k.tokens).filter(|t| read::<bool>(t, &k.enabled)))
}

fn raise(k: &Keys, conditions: &mut Gd<Object>, bits: i64) {
    if bits != 0 {
        let had: i64 = read(conditions, &k.bits);
        write(conditions, &k.bits, had | bits);
    }
}

/// `_sense()`.
pub(crate) fn sense(b: &Gd<Object>) {
    KEYS.with(|k| sense_with(k, b));
}

fn sense_with(k: &Keys, b: &Gd<Object>) {
    let Some(context) = held::<Object>(b, &k.context) else {
        return;
    };
    let Some(mut c) = held::<Object>(&context, &k.conditions) else {
        return;
    };
    let last: i64 = read(&c, &k.bits);
    write(&mut c, &k.previous, last);
    write(&mut c, &k.bits, 0i64);
    let Some(npc) = held::<Object>(b, &k.npc).filter(npc::is_alive) else {
        return;
    };
    let Some(mut memory) = held::<Object>(b, &k.memory) else {
        return;
    };
    let Some(mut mind) = held::<GSSimNpcAiSenses>(&memory, &k.mind) else {
        return;
    };
    let own = BRAIN.own(b);
    let mut me = b.clone();
    let keep = memory_time(b);
    if read::<f64>(&memory, &k.forget_after) != keep {
        write(&mut memory, &k.forget_after, keep);
    }
    let now: f64 = read(&context, &k.now);
    let has_target = npc::has_target(&npc);
    let target: StringName = if has_target {
        read(&npc, &k.target_id)
    } else {
        StringName::default()
    };
    let at = if has_target {
        target_position(b, NOWHERE)
    } else {
        NOWHERE
    };

    let def = held::<Object>(&npc, &k.def);
    let hurt: f64 = read(b, &k.pending_damage);
    let (hurt_bits, seen_entry) = {
        let mut m = mind.bind_mut();
        let entry = (at != NOWHERE).then(|| {
            let e = m.mind.memory.sighted(&target, v3(at), now);
            (e.position, e.velocity)
        });
        let bits = m.mind.damage.sense(DamageSense {
            now,
            pending: hurt,
            window: read(b, &k.heavy_damage_window),
            max_health: def.as_ref().map_or(0.0, |d| read(d, &k.max_health)),
            fraction: read(b, &k.heavy_damage_fraction),
        });
        (bits, entry)
    };
    if hurt > 0.0 {
        write(&mut me, &k.pending_damage, 0.0);
    }
    raise(k, &mut c, hurt_bits);

    let before: StringName = read(b, &k.last_target);
    if has_target {
        let seen = (read::<f64>(&npc, &k.target_seen_at) - motion::world_now(b)).abs() < 0.0001;
        if seen && let Some((p, v)) = seen_entry {
            if own & REPORT != 0 {
                // The hook takes the memory's own entry.
                let entry = memory.call("get_entry", &[target.to_variant(), now.to_variant()]);
                me.call(&k.report, &[entry, now.to_variant()]);
            } else {
                report(k, b, &target, vector(p), vector(v), now);
            }
        }
        raise(k, &mut c, if seen { SEE_ENEMY } else { ENEMY_OCCLUDED });
        if target != before {
            raise(k, &mut c, NEW_ENEMY);
            release_roles_on(k, b, own, &before);
            tactics::end_search(b);
        }
    } else if read::<bool>(b, &k.had_target) {
        raise(k, &mut c, LOST_ENEMY);
        release_roles_on(k, b, own, &before);
    }
    write(&mut me, &k.had_target, has_target);
    if target != before {
        write(&mut me, &k.last_target, target);
    }
    if let Some(def) = &def
        && health_fraction(k, &npc, def) <= read::<f64>(b, &k.low_health_fraction)
    {
        raise(k, &mut c, LOW_HEALTH);
    }
    if own & LISTEN != 0 {
        me.call(&k.listen, &[c.to_variant()]);
    } else {
        listen(b, &mut c);
    }
    let squad = held::<Object>(b, &k.squad);
    let radio = squad
        .as_ref()
        .and_then(|s| held::<GSSimNpcAiSquad>(s, &k.native));
    if let (Some(squad), Some(radio)) = (&squad, &radio)
        && read::<bool>(squad, &k.pull_reports)
    {
        let every: f64 = read(b, &k.squad_pull_interval);
        if every <= 0.0 || now - read::<f64>(b, &k.pulled_at) >= every {
            write(&mut me, &k.pulled_at, now);
            let since: i64 = read(b, &k.report_seq);
            let upto = if SQUAD_PULL.own(squad) != 0 {
                let said = squad
                    .clone()
                    .call(&k.pull, &[b.to_variant(), since.to_variant()]);
                said.try_to::<i64>().unwrap_or(since)
            } else {
                GSSimNpcAiSquad::pull(radio.clone(), Some(b.clone()), since)
            };
            write(&mut me, &k.report_seq, upto);
        }
    }
    if read::<bool>(b, &k.informed_pending) {
        raise(k, &mut c, SQUAD_INFORMED);
        write(&mut me, &k.informed_pending, false);
    }
    if has_target {
        let holds = if own & HOLDS_SLOT != 0 {
            me.call(&k.holds_attack_slot, &[]).booleanize()
        } else {
            tactics::holds_attack_slot(b)
        };
        if holds {
            raise(k, &mut c, HAS_ATTACK_SLOT);
        }
    }
    if let (Some(squad), Some(mut radio)) = (squad, radio)
        && let Some(config) = tokens(&squad)
    {
        let world = motion::world_now(b);
        let sees = read::<i64>(&c, &k.bits) & SEE_ENEMY != 0;
        let mut radio = radio.bind_mut();
        radio.token_sight(Some(b.clone()), sees, world);
        radio.sweep(config, world);
    }
}

fn vector(v: gs_sim_math::Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

fn health_fraction(k: &Keys, npc: &Gd<Object>, def: &Gd<Object>) -> f64 {
    if NPCS.own(npc) != 0 {
        return npc
            .clone()
            .call(&k.health_fraction, &[])
            .try_to_relaxed()
            .unwrap_or(1.0);
    }
    let most: f64 = read(def, &k.max_health);
    if most <= 0.0 {
        0.0
    } else {
        (read::<f64>(npc, &k.health) / most).clamp(0.0, 1.0)
    }
}

/// `memory_time()`.
pub(crate) fn memory_time(b: &Gd<Object>) -> f64 {
    KEYS.with(|k| {
        if BRAIN.own(b) & MEMORY_TIME != 0 {
            return b
                .clone()
                .call(&k.memory_time, &[])
                .try_to_relaxed()
                .unwrap_or(5.0);
        }
        held::<Object>(b, &k.character).map_or(5.0, |c| read(&c, &k.memory_time))
    })
}

/// `tactics()`.
pub(crate) fn tactics(b: &Gd<Object>) -> f64 {
    KEYS.with(|k| {
        if BRAIN.own(b) & TACTICS != 0 {
            return b
                .clone()
                .call(&k.tactics, &[])
                .try_to_relaxed()
                .unwrap_or(0.5);
        }
        held::<Object>(b, &k.character).map_or(0.5, |c| read(&c, &k.tactics))
    })
}

/// `target_position(fallback)`.
pub(crate) fn target_position(b: &Gd<Object>, fallback: Vector3) -> Vector3 {
    KEYS.with(|k| {
        if BRAIN.own(b) & TARGET_POSITION != 0 {
            return b
                .clone()
                .call(&k.target_position, &[fallback.to_variant()])
                .try_to()
                .unwrap_or(fallback);
        }
        let Some(npc) = held::<Object>(b, &k.npc).filter(npc::has_target) else {
            return fallback;
        };
        held::<Object>(b, &k.director)
            .and_then(|d| director::candidate(&d, &read(&npc, &k.target_id)))
            .unwrap_or(fallback)
    })
}

fn release_roles_on(k: &Keys, b: &Gd<Object>, own: u32, target: &StringName) {
    if own & RELEASE_ON != 0 {
        b.clone().call(&k.release_roles_on, &[target.to_variant()]);
    } else {
        tactics::release_roles_on(b, target);
    }
}

/// `_report`: calls out a fresh sighting, at most once per `report_interval`.
pub(crate) fn report_seen(
    b: &Gd<Object>,
    id: &StringName,
    at: Vector3,
    velocity: Vector3,
    now: f64,
) {
    KEYS.with(|k| report(k, b, id, at, velocity, now));
}

fn report(k: &Keys, b: &Gd<Object>, id: &StringName, at: Vector3, velocity: Vector3, now: f64) {
    let Some(squad) = held::<Object>(b, &k.squad) else {
        return;
    };
    if now - read::<f64>(b, &k.last_report) < read::<f64>(b, &k.report_interval)
        || tactics(b) < CALLOUT_TACTICS
    {
        return;
    }
    write(&mut b.clone(), &k.last_report, now);
    let Some(radio) = held::<GSSimNpcAiSquad>(&squad, &k.native) else {
        return;
    };
    let keep: bool = read(&squad, &k.pull_reports);
    GSSimNpcAiSquad::report(radio, keep, Some(b.clone()), id.clone(), at, velocity, now);
}

/// A squad report for `member`, when it hears it here; `None` when its own class overrides `_squad_report`.
pub(crate) fn told(member: &Gd<Object>, r: &Report) -> Option<bool> {
    (BRAIN.own(member) & (THINK | TOLD) == 0)
        .then(|| informed(member, &r.enemy, r.position, r.velocity, r.at))
}

/// `_squad_report`: whether the report was news.
pub(crate) fn informed(
    b: &Gd<Object>,
    enemy: &StringName,
    at: Vector3,
    velocity: Vector3,
    seen_at: f64,
) -> bool {
    KEYS.with(|k| {
        let Some(context) = held::<Object>(b, &k.context) else {
            return false;
        };
        let Some(mut mind) = mind(k, b) else {
            return false;
        };
        let now: f64 = read(&context, &k.now);
        let news = mind
            .bind_mut()
            .mind
            .memory
            .informed(enemy, v3(at), v3(velocity), seen_at, now)
            .is_some();
        if news {
            write(&mut b.clone(), &k.informed_pending, true);
        }
        news
    })
}

/// `in_danger()`.
pub(crate) fn in_danger(b: &Gd<Object>) -> bool {
    KEYS.with(|k| {
        if BRAIN.own(b) & IN_DANGER != 0 {
            return b.clone().call(&k.in_danger, &[]).booleanize();
        }
        read::<f64>(b, &k.danger_until) >= motion::world_now(b)
    })
}

/// `_is_enemy(id)`.
pub(crate) fn is_enemy(b: &Gd<Object>, id: &StringName) -> bool {
    KEYS.with(|k| {
        if BRAIN.own(b) & IS_ENEMY != 0 {
            return b.clone().call(&k.is_enemy, &[id.to_variant()]).booleanize();
        }
        held::<Object>(b, &k.director).is_some_and(|d| director::candidate(&d, id).is_some())
    })
}

struct Heard {
    kind: i64,
    at: Vector3,
    extent: f64,
    until: f64,
    owner: StringName,
}

/// `_listen(conditions)`: what the brain heard since it last listened.
pub(crate) fn listen(b: &Gd<Object>, c: &mut Gd<Object>) {
    KEYS.with(|k| listen_with(k, b, c));
}

fn listen_with(k: &Keys, b: &Gd<Object>, c: &mut Gd<Object>) {
    let mut me = b.clone();
    let sounds = match held::<Object>(b, &k.sounds) {
        Some(s) => s,
        None => {
            let found =
                motion::director_service(b, "_find_sounds", "gs_npc_ai_sounds").to_variant();
            me.set(&k.sounds, &found);
            let Some(s) = held::<Object>(b, &k.sounds) else {
                return;
            };
            s
        }
    };
    let last = read::<i64>(&sounds, &k.next_id) - 1;
    let after: i64 = read(b, &k.last_heard_id);
    if last == after {
        if in_danger(b) {
            raise(k, c, HEAR_DANGER);
        }
        return;
    }
    let Some(npc) = held::<Object>(b, &k.npc) else {
        return;
    };
    let here = npc::position(&npc);
    let world = motion::world_now(b);
    let hearing = held::<Object>(b, &k.character).map_or(1.0, |w| read(&w, &k.alertness));
    let heard: Vec<Heard> =
        held::<GSSimNpcSounds>(&sounds, &k.board).map_or_else(Vec::new, |board| {
            let near = board.bind().audible(here, world, hearing, after);
            near.iter_shared()
                .filter_map(|v| v.try_to::<Gd<Object>>().ok())
                .map(|s| Heard {
                    kind: read(&s, &k.kind),
                    at: crate::fps_state::read(&s, "position"),
                    extent: read(&s, &k.extent),
                    until: read(&s, &k.expires_at),
                    owner: read(&s, &k.owner),
                })
                .collect()
        });
    let now = clock(b);
    let mut turn_to = NOWHERE;
    for s in heard {
        match s.kind {
            KIND_DANGER => {
                let known: Vector3 = read(b, &k.danger_at);
                if read::<f64>(b, &k.danger_until) < world
                    || here.distance_squared_to(s.at) < here.distance_squared_to(known)
                {
                    write(&mut me, &k.danger_at, s.at);
                    write(&mut me, &k.danger_extent, s.extent);
                    write(&mut me, &k.danger_until, s.until);
                }
            }
            KIND_COMBAT => {
                raise(k, c, HEAR_COMBAT);
                let id = if is_enemy(b, &s.owner) {
                    s.owner
                } else {
                    StringName::from("#noise")
                };
                remember_noise(k, b, &id, s.at, now);
                turn_to = s.at;
            }
            KIND_MOVEMENT if is_enemy(b, &s.owner) => {
                raise(k, c, HEAR_ENEMY);
                remember_noise(k, b, &s.owner, s.at, now);
                turn_to = s.at;
            }
            _ => {}
        }
    }
    write(&mut me, &k.last_heard_id, last);
    if in_danger(b) {
        raise(k, c, HEAR_DANGER);
    }
    if turn_to != NOWHERE && !npc::has_target(&npc) {
        motion::face(b, turn_to - here);
    }
}

fn remember_noise(k: &Keys, b: &Gd<Object>, id: &StringName, at: Vector3, now: f64) {
    if let Some(mut m) = mind(k, b) {
        m.bind_mut().mind.memory.heard(id, v3(at), now);
    }
}

/// The script methods of the stock brain, one call each, so an override's `super` runs the same code.
/// `GSNpcAiContext.advance`: the clock, before the tree runs.
fn advance(k: &Keys, context: &mut Gd<Object>, delta: f64) {
    write(context, &k.delta, delta);
    let now = read::<f64>(context, &k.now) + delta;
    write(context, &k.now, now);
    let index = read::<i64>(context, &k.tick_index) + 1;
    write(context, &k.tick_index, index);
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcAiThink {}

#[godot_api]
impl GSSimNpcAiThink {
    /// `GSNpcAiContext.advance`, for a host that runs a tree itself.
    #[func]
    fn advance(&self, mut context: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimNpcAiThink.advance");
        KEYS.with(|k| advance(k, &mut context, delta));
    }

    /// `_npc_think`.
    #[func]
    fn run(&self, brain: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimNpcAiThink.run");
        run(&brain, delta);
    }

    /// `_sense`.
    #[func]
    fn sense(&self, brain: Gd<Object>) {
        crate::calls::hit("GSSimNpcAiThink.sense");
        sense(&brain);
    }

    /// `_listen`.
    #[func]
    fn listen(&self, brain: Gd<Object>, conditions: Gd<Object>) {
        crate::calls::hit("GSSimNpcAiThink.listen");
        let mut conditions = conditions;
        listen(&brain, &mut conditions);
    }

    /// `_sched`: the live scheduler, looked for once a second while there is none.
    #[func]
    fn scheduler(&self, brain: Gd<Object>) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimNpcAiThink.scheduler");
        KEYS.with(|k| scheduler(k, &brain))
    }

    /// `_is_enemy`.
    #[func]
    fn is_enemy(&self, brain: Gd<Object>, id: StringName) -> bool {
        crate::calls::hit("GSSimNpcAiThink.is_enemy");
        KEYS.with(|k| {
            held::<Object>(&brain, &k.director)
                .is_some_and(|d| director::candidate(&d, &id).is_some())
        })
    }

    /// `_report`.
    #[func]
    fn report(&self, brain: Gd<Object>, id: StringName, at: Vector3, velocity: Vector3, now: f64) {
        crate::calls::hit("GSSimNpcAiThink.report");
        report_seen(&brain, &id, at, velocity, now);
    }

    /// `_squad_report`.
    #[func]
    fn informed(
        &self,
        brain: Gd<Object>,
        enemy: StringName,
        at: Vector3,
        velocity: Vector3,
        seen_at: f64,
    ) -> bool {
        crate::calls::hit("GSSimNpcAiThink.informed");
        informed(&brain, &enemy, at, velocity, seen_at)
    }
}
