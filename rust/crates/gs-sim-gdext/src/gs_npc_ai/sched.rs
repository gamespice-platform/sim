//! `GSSimNpcAiSched`: `GSNpcAiScheduler`'s slots, tiers, grants, budget and answer caches ([`gs_sim_npcai::sched`]).
//!
//! The scheduler node binds itself once; its config, sources and clock are read from it live, and its counters are
//! written back on it. Its frame is one [method advance]; a granted brain makes one [method admit] and one
//! [method finish]. Nothing here is borrowed while script runs.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use godot::builtin::AnyArray;
use godot::classes::{Node, Node3D, Time};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_npcai::sched;

use super::npc;
use crate::names::{held, names, read, write};

names!(Keys {
    admitted,
    alert_ticks,
    budget_ms,
    clock,
    config,
    enabled,
    engaged_max_tier,
    far_range,
    full_range,
    hysteresis,
    idle_tier,
    los_cache_ticks,
    los_max_tier,
    max_catchup_s,
    max_paths_per_frame,
    mid_range,
    npc,
    path_cache_ticks,
    path_denied,
    peak_used_us,
    player_group,
    players_source,
    retier_interval,
    seed,
    stats,
    tick,
    tier1_interval,
    tier2_interval,
    tier3_interval,
    time = "_time",
    unseen_penalty,
    used_us,
    visibility_source,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// How often the answer caches are swept, and how long past its time an answer is kept, in ticks.
const SWEEP: i64 = 120;

/// A brain being gated. The variants keep a counted object alive, and answer an error for a freed one.
#[derive(Clone)]
struct Slot {
    brain: Variant,
    npc: Variant,
    brain_id: i64,
    npc_id: i64,
    tier: i32,
    alert_until: i64,
    thinks: i64,
}

/// The scheduler's walk, its level-of-detail tiers and what it remembers.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcAiSched {
    owner: RefCell<Option<Gd<Node>>>,
    gate: RefCell<sched::Gate>,
    /// Parallel to the gate's.
    slots: RefCell<Vec<Slot>>,
    by_brain: RefCell<HashMap<i64, usize>>,
    by_npc: RefCell<HashMap<i64, usize>>,
    players: RefCell<Vec<Vec3>>,
    #[init(val = Cell::new(-1))]
    players_tick: Cell<i64>,
    serial: Cell<i64>,
    active_from: Cell<f64>,
    was_enabled: Cell<bool>,
    admitted: Cell<i64>,
    used_us: Cell<i64>,
    paths_used: Cell<i64>,
    /// Key to `[expires, answer]`.
    los: RefCell<VarDictionary>,
    paths: RefCell<VarDictionary>,
}

#[godot_api]
impl GSSimNpcAiSched {
    /// Works for `owner`, a `GSNpcAiScheduler`, from now on.
    #[func]
    fn bind_owner(&self, owner: Gd<Node>) {
        crate::calls::hit("GSSimNpcAiSched.bind_owner");
        *self.owner.borrow_mut() = Some(owner);
    }

    #[func]
    fn set_est_cost(&self, us: f64) {
        crate::calls::hit("GSSimNpcAiSched.set_est_cost");
        self.gate.borrow_mut().est_cost_us = us;
    }

    #[func]
    fn est_cost(&self) -> f64 {
        crate::calls::hit("GSSimNpcAiSched.est_cost");
        self.gate.borrow().est_cost_us
    }

    /// How many brains wait for a turn the budget refused.
    #[func]
    fn owed(&self) -> i64 {
        crate::calls::hit("GSSimNpcAiSched.owed");
        self.gate.borrow().owed() as i64
    }

    #[func]
    fn brain_count(&self) -> i64 {
        crate::calls::hit("GSSimNpcAiSched.brain_count");
        self.slots.borrow().len() as i64
    }

    #[func]
    pub(super) fn register(&self, brain: Gd<Object>) {
        crate::calls::hit("GSSimNpcAiSched.register");
        let brain_id = brain.instance_id().to_i64();
        if self.by_brain.borrow().contains_key(&brain_id) {
            return;
        }
        KEYS.with(|k| {
            let Some(at) = self.at(k) else { return };
            let npc = held::<Object>(&brain, &k.npc);
            self.serial.set(self.serial.get() + 1);
            let mut seed: i64 = npc.as_ref().map_or(0, |n| read(n, &k.seed));
            if seed <= 0 {
                seed = self.serial.get();
            }
            self.see_players(k, &at);
            let npc_id = npc.as_ref().map_or(0, |n| n.instance_id().to_i64());
            let i = {
                let mut slots = self.slots.borrow_mut();
                slots.push(Slot {
                    brain: brain.to_variant(),
                    npc: npc.as_ref().map_or(Variant::nil(), |n| n.to_variant()),
                    brain_id,
                    npc_id,
                    tier: -1,
                    alert_until: -1,
                    thinks: 0,
                });
                slots.len() - 1
            };
            self.gate.borrow_mut().add(mix(seed), at.time);
            self.by_brain.borrow_mut().insert(brain_id, i);
            if npc_id != 0 {
                self.by_npc.borrow_mut().insert(npc_id, i);
            }
            self.retier(k, &at, &[i]);
        });
    }

    #[func]
    pub(super) fn unregister(&self, brain: Gd<Object>) {
        crate::calls::hit("GSSimNpcAiSched.unregister");
        let Some(i) = self
            .by_brain
            .borrow_mut()
            .remove(&brain.instance_id().to_i64())
        else {
            return;
        };
        self.gate.borrow_mut().remove(i);
        let mut slots = self.slots.borrow_mut();
        let gone = slots.swap_remove(i);
        let mut by_npc = self.by_npc.borrow_mut();
        by_npc.remove(&gone.npc_id);
        if let Some(moved) = slots.get(i) {
            self.by_brain.borrow_mut().insert(moved.brain_id, i);
            if moved.npc_id != 0 {
                by_npc.insert(moved.npc_id, i);
            }
        }
    }

    /// The frame before any brain thinks: the clock, the sweep's retiers, and who may think now.
    #[func]
    pub(super) fn advance(&self, delta: f64) {
        crate::calls::hit("GSSimNpcAiSched.advance");
        KEYS.with(|k| {
            let Some(mut at) = self.at(k) else { return };
            at.tick += 1;
            at.time += delta;
            write(&mut at.owner, &k.tick, at.tick);
            write(&mut at.owner, &k.time, at.time);
            let peak: i64 = read(&at.owner, &k.peak_used_us);
            write(&mut at.owner, &k.peak_used_us, peak.max(self.used_us.get()));
            self.used_us.set(0);
            write(&mut at.owner, &k.used_us, 0_i64);
            self.admitted.set(0);
            write(&mut at.owner, &k.admitted, 0_i64);
            self.paths_used.set(0);

            if at.tick % SWEEP == 0 {
                sweep(&self.los, at.tick);
                sweep(&self.paths, at.tick);
            }
            self.gate.borrow_mut().begin();
            if !read::<bool>(&at.config, &k.enabled) {
                self.was_enabled.set(false);
                self.gate.borrow_mut().forget_owed();
                return;
            }
            if !self.was_enabled.replace(true) {
                // Time that passed while off is not owed to anyone.
                self.active_from.set(at.time - delta);
            }

            self.players_tick.set(-1);
            self.see_players(k, &at);
            let every: i64 = read(&at.config, &k.retier_interval);
            let due: Vec<usize> = self.gate.borrow().due_retier(at.tick, every).collect();
            self.retier(k, &at, &due);

            let mut due = Vec::new();
            let (owed, skipped) = self.gate.borrow().candidates(at.tick, &mut due);
            bump(k, &at.owner, "skipped", skipped);
            // Asked in one go, before the grant: a slot may leave while script answers.
            let asked: Vec<(Variant, Variant)> = {
                let slots = self.slots.borrow();
                due.iter()
                    .map(|&i| (slots[i].brain.clone(), slots[i].npc.clone()))
                    .collect()
            };
            let alive: Vec<u8> = asked.iter().map(|(b, n)| u8::from(thinks(b, n))).collect();
            let budget = read::<f64>(&at.config, &k.budget_ms) * 1000.0;
            let deferred = self
                .gate
                .borrow_mut()
                .grant(&due, owed, &alive, budget, |_| ());
            bump(k, &at.owner, "deferred", deferred);
        });
    }

    /// The delta `brain` thinks with this tick, or -1 when it may not.
    #[func]
    pub(crate) fn admit(&self, brain: Gd<Object>, delta: f64) -> f64 {
        crate::calls::hit("GSSimNpcAiSched.admit");
        KEYS.with(|k| {
            let Some(mut at) = self.at(k) else {
                return delta;
            };
            if !read::<bool>(&at.config, &k.enabled) {
                return delta;
            }
            let Some(i) = self.of(&brain) else {
                return delta;
            };
            let catchup: f64 = read(&at.config, &k.max_catchup_s);
            let budget = read::<f64>(&at.config, &k.budget_ms) * 1000.0;
            let now = now_us(k, &at.owner);
            let asked = self.gate.borrow_mut().admit(
                i,
                at.time,
                self.active_from.get(),
                catchup,
                budget,
                now,
            );
            match asked {
                (Some(dt), _) => {
                    self.admitted.set(self.admitted.get() + 1);
                    write(&mut at.owner, &k.admitted, self.admitted.get());
                    if dt > 0.0 { dt } else { delta }
                }
                (None, full) => {
                    if full {
                        bump(k, &at.owner, "deferred", 1);
                    }
                    -1.0
                }
            }
        })
    }

    /// Ends a think that [method admit] allowed, charging its time to the frame.
    #[func]
    pub(crate) fn finish(&self, brain: Gd<Object>) {
        crate::calls::hit("GSSimNpcAiSched.finish");
        KEYS.with(|k| {
            let Some(mut at) = self.at(k) else { return };
            if !read::<bool>(&at.config, &k.enabled) {
                return;
            }
            let Some(i) = self.of(&brain) else { return };
            let now = now_us(k, &at.owner);
            let Some(total) = self.gate.borrow_mut().finish(i, now) else {
                return;
            };
            self.used_us.set(total);
            write(&mut at.owner, &k.used_us, total);
            self.slots.borrow_mut()[i].thinks += 1;
            bump(k, &at.owner, "thinks", 1);
            if total as f64 > read::<f64>(&at.config, &k.budget_ms) * 1000.0 {
                bump(k, &at.owner, "overruns", 1);
            }
        });
    }

    /// Retiers `brain` now, alert for the config's while, and lets it think this tick.
    #[func]
    pub(super) fn wake(&self, brain: Gd<Object>) {
        crate::calls::hit("GSSimNpcAiSched.wake");
        if let Some(i) = self.of(&brain) {
            self.woken(i);
        }
    }

    #[func]
    fn notice_target(&self, npc: Option<Gd<Object>>, target: StringName) {
        if target.is_empty() {
            return;
        }
        if let Some(npc) = npc
            && let Some(owner) = self.owner.borrow().as_ref()
            && crate::game_frame::obj(&owner.clone().upcast(), "config")
                .is_some_and(|cfg| cfg.get("enabled").booleanize())
        {
            self.wake_npc(npc);
        }
    }

    /// [method wake] for the brain of `npc`.
    #[func]
    pub(crate) fn wake_npc(&self, npc: Gd<Object>) {
        crate::calls::hit("GSSimNpcAiSched.wake_npc");
        let i = self
            .by_npc
            .borrow()
            .get(&npc.instance_id().to_i64())
            .copied();
        if let Some(i) = i {
            self.woken(i);
        }
    }

    /// The tier `brain` is in; 0 when it is not registered.
    #[func]
    pub(crate) fn tier_of(&self, brain: Gd<Object>) -> i64 {
        crate::calls::hit("GSSimNpcAiSched.tier_of");
        self.tier(&brain)
    }

    #[func]
    fn thinks_of(&self, brain: Gd<Object>) -> i64 {
        crate::calls::hit("GSSimNpcAiSched.thinks_of");
        self.of(&brain).map_or(0, |i| self.slots.borrow()[i].thinks)
    }

    #[func]
    fn tier_counts(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimNpcAiSched.tier_counts");
        let mut out = [0_i32; 4];
        for slot in self.slots.borrow().iter() {
            out[slot.tier.clamp(0, 3) as usize] += 1;
        }
        PackedInt32Array::from(out.to_vec())
    }

    /// `GSNpcAiScheduler.cached_los` with the scheduler enabled.
    #[func]
    fn cached_los(&self, brain: Gd<Object>, key: Variant, compute: Callable) -> bool {
        crate::calls::hit("GSSimNpcAiSched.cached_los");
        KEYS.with(|k| {
            let Some(at) = self.at(k) else { return false };
            if self.tier(&brain) > read::<i64>(&at.config, &k.los_max_tier) {
                bump(k, &at.owner, "los_blocked", 1);
                return false;
            }
            if let Some((until, answer)) = kept(&self.los, &key)
                && until > at.tick
            {
                bump(k, &at.owner, "cache_hits", 1);
                return answer.booleanize();
            }
            let answer = compute.call(&[]).booleanize();
            let until = at.tick + read::<i64>(&at.config, &k.los_cache_ticks);
            keep(&self.los, &key, until, &answer.to_variant());
            bump(k, &at.owner, "los_hits", 1);
            answer
        })
    }

    /// `GSNpcAiScheduler.cached_path` with the scheduler enabled.
    #[func]
    fn cached_path(&self, key: Variant, compute: Callable) -> Variant {
        crate::calls::hit("GSSimNpcAiSched.cached_path");
        KEYS.with(|k| {
            let Some(mut at) = self.at(k) else {
                return Variant::nil();
            };
            let kept = kept(&self.paths, &key);
            write(&mut at.owner, &k.path_denied, false);
            if let Some((until, answer)) = &kept
                && *until > at.tick
            {
                bump(k, &at.owner, "cache_hits", 1);
                return answer.clone();
            }
            if !self.take_path(k, &at) {
                write(&mut at.owner, &k.path_denied, kept.is_none());
                return kept.map_or(Variant::nil(), |(_, answer)| answer);
            }
            let answer = compute.call(&[]);
            let until = at.tick + read::<i64>(&at.config, &k.path_cache_ticks);
            keep(&self.paths, &key, until, &answer);
            answer
        })
    }

    /// Spends one of this frame's path computations; false when they are used up.
    #[func]
    pub(crate) fn take_path_slot(&self) -> bool {
        crate::calls::hit("GSSimNpcAiSched.take_path_slot");
        KEYS.with(|k| self.at(k).is_none_or(|at| self.take_path(k, &at)))
    }
}

/// The scheduler node as it stands at one call.
struct At {
    owner: Gd<Node>,
    config: Gd<Object>,
    tick: i64,
    time: f64,
}

impl GSSimNpcAiSched {
    fn at(&self, k: &Keys) -> Option<At> {
        let owner = self
            .owner
            .borrow()
            .clone()
            .filter(|o| o.is_instance_valid())?;
        Some(At {
            config: held(&owner, &k.config)?,
            tick: read(&owner, &k.tick),
            time: read(&owner, &k.time),
            owner,
        })
    }

    fn of(&self, brain: &Gd<Object>) -> Option<usize> {
        self.by_brain
            .borrow()
            .get(&brain.instance_id().to_i64())
            .copied()
    }

    fn tier(&self, brain: &Gd<Object>) -> i64 {
        self.of(brain)
            .map_or(0, |i| i64::from(self.slots.borrow()[i].tier))
    }

    fn woken(&self, i: usize) {
        KEYS.with(|k| {
            let Some(at) = self.at(k) else { return };
            if !read::<bool>(&at.config, &k.enabled) {
                return;
            }
            self.see_players(k, &at);
            let alert: i64 = read(&at.config, &k.alert_ticks);
            if let Some(slot) = self.slots.borrow_mut().get_mut(i) {
                slot.alert_until = at.tick + alert;
            }
            self.retier(k, &at, &[i]);
            self.gate.borrow_mut().wake(i);
        });
    }

    fn take_path(&self, k: &Keys, at: &At) -> bool {
        if self.paths_used.get() >= read::<i64>(&at.config, &k.max_paths_per_frame) {
            bump(k, &at.owner, "paths_denied", 1);
            return false;
        }
        self.paths_used.set(self.paths_used.get() + 1);
        bump(k, &at.owner, "paths_granted", 1);
        true
    }

    /// The players' positions, read once a tick.
    fn see_players(&self, k: &Keys, at: &At) {
        if self.players_tick.replace(at.tick) == at.tick {
            return;
        }
        let source: Callable = at
            .owner
            .get(&k.players_source)
            .try_to()
            .unwrap_or_else(|_| Callable::invalid());
        let mut out = Vec::new();
        if source.is_valid() {
            #[cfg(feature = "npc_ai_think")]
            if let Some(positions) = scheduler_positions(&source) {
                *self.players.borrow_mut() = positions.into_iter().map(v3).collect();
                return;
            }
            let found = source.call(&[]);
            if let Ok(points) = found.try_to::<PackedVector3Array>() {
                out.extend(points.as_slice().iter().map(|&p| v3(p)));
            } else if let Ok(points) = found.try_to::<AnyArray>() {
                out.extend(
                    points
                        .iter_shared()
                        .filter_map(|p| p.try_to::<Vector3>().ok())
                        .map(v3),
                );
            }
        } else if at.owner.is_inside_tree() {
            let group: StringName = read(&at.config, &k.player_group);
            let tree = at.owner.get_tree();
            for node in tree.get_nodes_in_group(&group).iter_shared() {
                if let Ok(body) = node.try_cast::<Node3D>() {
                    out.push(v3(body.get_global_position()));
                }
            }
        }
        *self.players.borrow_mut() = out;
    }

    /// Tiers the slots `due` by where their NPCs stand, whether they are engaged and whether a player sees them.
    fn retier(&self, k: &Keys, at: &At, due: &[usize]) {
        if due.is_empty() {
            return;
        }
        let bands = bands(k, &at.config);
        let source: Callable = at
            .owner
            .get(&k.visibility_source)
            .try_to()
            .unwrap_or_else(|_| Callable::invalid());
        let players = self.players.borrow().clone();
        let looks = !players.is_empty() && bands.unseen_penalty > 0 && source.is_valid();
        for &i in due {
            let Some(slot) = self.slots.borrow().get(i).cloned() else {
                continue;
            };
            let npc = slot.npc.try_to::<Gd<Object>>().ok();
            let pos = npc.as_ref().map_or(Vector3::ZERO, npc::position);
            let engaged = at.tick < slot.alert_until || npc.as_ref().is_some_and(npc::has_target);
            let unseen = looks && !visible(&source, pos);
            let near =
                (!players.is_empty()).then(|| sched::nearest(players.iter().copied(), v3(pos)));
            // Script may have unregistered it, moving another here.
            let mut slots = self.slots.borrow_mut();
            if let Some(kept) = slots.get_mut(i).filter(|s| s.brain_id == slot.brain_id) {
                kept.tier = self
                    .gate
                    .borrow_mut()
                    .retier(i, &bands, near, engaged, unseen);
            }
        }
    }
}

#[cfg(feature = "npc_ai_think")]
fn scheduler_positions(source: &Callable) -> Option<Vec<Vector3>> {
    if source.get_bound_arguments_count() != 0 {
        return None;
    }
    let owner = source.object()?;
    let spawner = match source.method_name()?.to_string().as_str() {
        "candidate_positions" => owner,
        "_spawner_positions" => {
            static LOD: crate::stock::Stock =
                crate::stock::Stock::new("gs_game_npc_lod.gd", &["_spawner_positions"]);
            if !LOD.extends(&owner) || LOD.own(&owner) != 0 {
                return None;
            }
            let Some(spawner) = owner.get("spawner").try_to::<Gd<Object>>().ok() else {
                return Some(Vec::new());
            };
            spawner
        }
        _ => return None,
    };
    crate::gs_npc::ticks::candidate_positions(&spawner)
}

fn visible(source: &Callable, pos: Vector3) -> bool {
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "survivors",
        feature = "threat",
        feature = "brain",
        feature = "crowd"
    ))]
    if source.get_bound_arguments_count() == 0
        && source
            .method_name()
            .is_some_and(|name| name == "seen_by_survivors")
        && let Some(horde) = source.object()
    {
        static HORDE: crate::stock::Stock =
            crate::stock::Stock::new("zz_horde.gd", &["seen_by_survivors"]);
        if HORDE.extends(&horde)
            && HORDE.own(&horde) == 0
            && let Ok(table) = horde
                .get("tables")
                .try_to::<Gd<crate::zz::horde::GSSimZzHorde>>()
        {
            let survivors = horde.get("_survivors").to();
            return crate::zz::horde::GSSimZzHorde::seen_by(
                table,
                horde,
                survivors,
                pos + Vector3::UP * 1.4,
            );
        }
    }
    source.call(&[pos.to_variant()]).booleanize()
}

fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn bands(k: &Keys, config: &Gd<Object>) -> sched::Bands {
    let real = |name| read::<f64>(config, name);
    let whole = |name| read::<i64>(config, name) as i32;
    sched::Bands {
        full: real(&k.full_range),
        mid: real(&k.mid_range),
        far: real(&k.far_range),
        hysteresis: real(&k.hysteresis),
        unseen_penalty: whole(&k.unseen_penalty),
        engaged_max: whole(&k.engaged_max_tier),
        idle: whole(&k.idle_tier),
        interval1: whole(&k.tier1_interval),
        interval2: whole(&k.tier2_interval),
        interval3: whole(&k.tier3_interval),
    }
}

/// The phase a seed gives: a hash, so neighbouring seeds do not think together.
fn mix(seed: i64) -> i64 {
    let h = seed.wrapping_mul(0x1E37_79B9_7F4A_7C15);
    let h = (h ^ (h >> 32)).wrapping_mul(0x3F58_476D_1CE4_E5B9);
    (h ^ (h >> 29)) & 0x7FFF_FFFF_FFFF
}

/// Whether a brain is still there and its NPC, if it has one, lives.
fn thinks(brain: &Variant, npc: &Variant) -> bool {
    if brain.try_to::<Gd<Object>>().is_err() {
        return false;
    }
    npc.is_nil() || npc.try_to::<Gd<Object>>().is_ok_and(|n| npc::is_alive(&n))
}

fn now_us(k: &Keys, owner: &Gd<Node>) -> i64 {
    match owner.get(&k.clock).try_to::<Callable>() {
        Ok(clock) if clock.is_valid() => {
            let now = clock.call(&[]);
            now.try_to::<i64>()
                .unwrap_or_else(|_| now.try_to::<f64>().unwrap_or(0.0) as i64)
        }
        _ => Time::singleton().get_ticks_usec() as i64,
    }
}

/// `bump`, for the brains' own caches.
pub(crate) fn count(owner: &Gd<Object>, what: &str, by: i64) {
    if let Ok(owner) = owner.clone().try_cast::<Node>() {
        KEYS.with(|k| bump(k, &owner, what, by));
    }
}

/// Adds to one of the scheduler's `stats`, which script reads and adds to as well.
fn bump(k: &Keys, owner: &Gd<Node>, what: &str, by: i64) {
    if by == 0 {
        return;
    }
    if let Ok(mut stats) = owner.get(&k.stats).try_to::<VarDictionary>() {
        let was = stats.get(what).and_then(|v| v.try_to::<i64>().ok());
        stats.set(what, was.unwrap_or(0) + by);
    }
}

fn kept(cache: &RefCell<VarDictionary>, key: &Variant) -> Option<(i64, Variant)> {
    let row = cache.borrow().get(key)?.try_to::<VarArray>().ok()?;
    Some((row.get(0)?.try_to().ok()?, row.get(1)?))
}

fn keep(cache: &RefCell<VarDictionary>, key: &Variant, until: i64, answer: &Variant) {
    let row = varray![&until.to_variant(), answer];
    cache.borrow_mut().set(key, &row);
}

fn sweep(cache: &RefCell<VarDictionary>, tick: i64) {
    let mut cache = cache.borrow_mut();
    let stale: Vec<Variant> = cache
        .iter_shared()
        .filter(|(_, row)| {
            let until = row
                .try_to::<VarArray>()
                .ok()
                .and_then(|r| r.get(0))
                .and_then(|u| u.try_to::<i64>().ok());
            until.is_none_or(|u| u + SWEEP < tick)
        })
        .map(|(key, _)| key)
        .collect();
    for key in stale {
        cache.remove(&key);
    }
}
