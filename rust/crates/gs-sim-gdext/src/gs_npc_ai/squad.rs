//! `GSSimNpcAiSquad`: what a `GSNpcAiSquad` keeps, its members, slots, attack tokens, reports and shared answers.
//!
//! One per squad. The script is called only for `_squad_report`, a member's hook, with nothing borrowed, and for the
//! token log line, which must not call back into the squad.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use godot::builtin::AnyDictionary;
use godot::classes::RandomNumberGenerator;
use godot::prelude::*;

use crate::names::{names, read};

/// Rows kept once the log is trimmed, which happens at twice as many.
const LOG_KEEP: usize = 256;
const ATTACK_PREFIX: &str = "attack:";
const COVER_PREFIX: &str = "cover:";
/// `GSNpcNavData.Cover.IN_COVER`.
const IN_COVER: i32 = 1;
/// Seconds without asking after which a waiter is forgotten.
const WAIT_KEPT: f64 = 60.0;

names!(Keys {
    enabled,
    pool_size,
    per_target_cap,
    timeout_s,
    timeout_jitter,
    los_loss_s,
    retake_cooldown_s,
    wait_window_s,
    waiter_grace_s,
    seed,
    squad_report = "_squad_report",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

static SQUADS: crate::stock::Stock = crate::stock::Stock::new("gs_npc_ai_squads.gd", &["prune"]);

/// Drops from a `GSNpcAiSquads`' `_squads` those nobody is in; how many.
fn prune(squads: AnyDictionary) -> i64 {
    let native = StringName::from("_native");
    let empty: Vec<Variant> = crate::any_dict::read(squads.clone())
        .iter_shared()
        .filter(|(_, squad)| {
            let kept = squad
                .try_to::<Gd<Object>>()
                .ok()
                .and_then(|squad| crate::names::alive::<GSSimNpcAiSquad>(&squad, &native));
            kept.is_some_and(|mut kept| kept.bind_mut().size() == 0)
        })
        .map(|(name, _)| name)
        .collect();
    if !empty.is_empty() {
        crate::any_dict::edit(squads, |squads| {
            for name in &empty {
                squads.remove(name);
            }
        });
    }
    empty.len() as i64
}

/// `GSNpcAiSquads.prune`, unless its class has another.
pub(crate) fn prune_squads(squads: &Gd<Object>) {
    if SQUADS.own(squads) != 0 {
        squads.clone().call("prune", &[]);
    } else if let Ok(all) = squads.get("_squads").try_to::<AnyDictionary>() {
        prune(all);
    }
}

struct Slot {
    name: String,
    /// Oldest first.
    holders: Vec<i64>,
}

pub(crate) struct Report {
    pub(crate) enemy: StringName,
    pub(crate) position: Vector3,
    pub(crate) velocity: Vector3,
    pub(crate) at: f64,
    from: i64,
}

struct Token {
    target: StringName,
    until: f64,
    unseen_since: f64,
}

struct Waiter {
    target: StringName,
    since: f64,
    asked: f64,
}

/// One squad's state.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcAiSquad {
    /// Instance ids, sorted.
    members: Vec<i64>,
    slots: Vec<Slot>,
    slot_of: HashMap<StringName, usize>,
    memo: VarDictionary,
    #[init(val = f64::NEG_INFINITY)]
    memo_at: f64,
    shared: i64,
    log: VecDeque<Report>,
    log_base: i64,
    /// Enemy to the sequence number of its newest report; only that row is delivered.
    latest: HashMap<StringName, i64>,
    tokens: BTreeMap<i64, Token>,
    cooldown: BTreeMap<i64, f64>,
    waiting: BTreeMap<i64, Waiter>,
    #[init(val = f64::NEG_INFINITY)]
    swept: f64,
    rng: Option<Gd<RandomNumberGenerator>>,
    #[init(val = -1)]
    rng_seed: i64,
    #[init(val = vdict! {
        "granted" => 0, "refused" => 0, "kill" => 0, "timeout" => 0, "los" => 0, "left" => 0, "manual" => 0,
    })]
    stats: VarDictionary,
    /// `func(granted: bool, about: StringName, held: int)`: the target of a grant or the reason of a release.
    #[init(val = Callable::invalid())]
    log_fn: Callable,
}

fn alive(id: i64) -> bool {
    InstanceId::try_from_i64(id).is_some_and(|id| Gd::<Object>::try_from_instance_id(id).is_ok())
}

fn object(id: i64) -> Option<Gd<Object>> {
    Gd::try_from_instance_id(InstanceId::try_from_i64(id)?).ok()
}

fn id_of(member: &Option<Gd<Object>>) -> Option<i64> {
    member.as_ref().map(|m| m.instance_id().to_i64())
}

fn has_report(member: &Gd<Object>) -> bool {
    KEYS.with(|k| member.has_method(&k.squad_report))
}

/// One report for one member: the stock brain takes it here, script is asked where the hook is overridden.
fn hand(member: &mut Gd<Object>, r: &Report) -> bool {
    #[cfg(feature = "npc_ai_think")]
    if let Some(news) = super::think::told(member, r) {
        return news;
    }
    let hook = KEYS.with(|k| k.squad_report.clone());
    member
        .call(
            &hook,
            &[
                r.enemy.to_variant(),
                r.position.to_variant(),
                r.velocity.to_variant(),
                r.at.to_variant(),
            ],
        )
        .booleanize()
}

#[godot_api]
impl GSSimNpcAiSquad {
    /// Who writes the token log lines.
    #[func]
    fn log_with(&mut self, to: Callable) {
        crate::calls::hit("GSSimNpcAiSquad.log_with");
        self.log_fn = to;
    }

    #[func]
    fn join(&mut self, member: Option<Gd<Object>>) {
        crate::calls::hit("GSSimNpcAiSquad.join");
        if let Some(id) = id_of(&member)
            && let Err(at) = self.members.binary_search(&id)
        {
            self.members.insert(at, id);
        }
    }

    /// Leaves, letting go of every slot and token held.
    #[func]
    pub(super) fn leave(&mut self, member: Option<Gd<Object>>) {
        crate::calls::hit("GSSimNpcAiSquad.leave");
        let Some(id) = id_of(&member) else {
            return;
        };
        if let Ok(at) = self.members.binary_search(&id) {
            self.members.remove(at);
        }
        self.cooldown.remove(&id);
        self.let_go(id);
    }

    #[func]
    fn has_member(&self, member: Option<Gd<Object>>) -> bool {
        crate::calls::hit("GSSimNpcAiSquad.has_member");
        id_of(&member).is_some_and(|id| self.knows(id))
    }

    /// The members still alive, by instance id.
    #[func]
    pub(crate) fn members(&mut self) -> Array<Gd<Object>> {
        crate::calls::hit("GSSimNpcAiSquad.members");
        self.bury();
        self.members.iter().filter_map(|&id| object(id)).collect()
    }

    /// Drops from [param squads], a `GSNpcAiSquads`' by name, those nobody is in; how many.
    #[func(rename = prune)]
    fn prune_named(squads: AnyDictionary) -> i64 {
        crate::calls::hit("GSSimNpcAiSquad.prune");
        prune(squads)
    }

    #[func]
    fn size(&mut self) -> i64 {
        crate::calls::hit("GSSimNpcAiSquad.size");
        self.bury();
        self.members.len() as i64
    }

    /// The member with the lowest instance id, or null.
    #[func]
    fn leader(&mut self) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimNpcAiSquad.leader");
        self.bury();
        self.members.first().and_then(|&id| object(id))
    }

    /// Where `member` stands in [`Self::members`], or -1.
    #[func]
    fn index_of(&mut self, member: Option<Gd<Object>>) -> i64 {
        crate::calls::hit("GSSimNpcAiSquad.index_of");
        self.bury();
        id_of(&member)
            .and_then(|id| self.members.binary_search(&id).ok())
            .map_or(-1, |at| at as i64)
    }

    /// `from` saw `enemy`: logged for [`Self::pull`] when `keep`, else told to every other member now.
    /// Answers how many took it as news.
    #[func(gd_self)]
    pub(crate) fn report(
        mut this: Gd<Self>,
        keep: bool,
        from: Option<Gd<Object>>,
        enemy: StringName,
        position: Vector3,
        velocity: Vector3,
        at: f64,
    ) -> i64 {
        crate::calls::hit("GSSimNpcAiSquad.report");
        let from = id_of(&from).unwrap_or(0);
        let row = Report {
            enemy,
            position,
            velocity,
            at,
            from,
        };
        let members = {
            let mut squad = this.bind_mut();
            squad.shared += 1;
            if keep {
                squad.keep(row);
                return 0;
            }
            squad.bury();
            squad.members.clone()
        };
        let mut told = 0;
        for id in members {
            if id != from
                && let Some(mut member) = object(id)
                && has_report(&member)
                && hand(&mut member, &row)
            {
                told += 1;
            }
        }
        told
    }

    /// The sequence number the next report will get.
    #[func]
    fn report_seq(&self) -> i64 {
        crate::calls::hit("GSSimNpcAiSquad.report_seq");
        self.end()
    }

    /// Hands `member` every enemy's newest report from `since` on that it did not make itself.
    /// Answers the sequence number to pass next time.
    #[func(gd_self)]
    pub(crate) fn pull(this: Gd<Self>, member: Option<Gd<Object>>, since: i64) -> i64 {
        crate::calls::hit("GSSimNpcAiSquad.pull");
        let (end, due) = {
            let squad = this.bind();
            let end = squad.end();
            match id_of(&member) {
                Some(own) if since < end => (end, squad.due(own, since)),
                _ => return end,
            }
        };
        if let Some(mut member) = member {
            for row in &due {
                hand(&mut member, row);
            }
        }
        end
    }

    /// How many reports were passed on.
    #[func]
    fn shared(&self) -> i64 {
        crate::calls::hit("GSSimNpcAiSquad.shared");
        self.shared
    }

    /// Takes one of `capacity` places in `slot`, or keeps the one already held.
    #[func]
    pub(crate) fn claim(
        &mut self,
        slot: StringName,
        member: Option<Gd<Object>>,
        capacity: i64,
    ) -> bool {
        crate::calls::hit("GSSimNpcAiSquad.claim");
        match id_of(&member) {
            Some(id) if capacity > 0 => self.take_slot(slot, id, capacity),
            _ => false,
        }
    }

    #[func]
    pub(crate) fn release(&mut self, slot: StringName, member: Option<Gd<Object>>) {
        crate::calls::hit("GSSimNpcAiSquad.release");
        if let Some(id) = id_of(&member)
            && let Some(&at) = self.slot_of.get(&slot)
        {
            self.slots[at].holders.retain(|&held| held != id);
        }
    }

    /// Releases every slot of `member` whose name begins with `prefix`.
    #[func]
    pub(crate) fn release_prefixed(&mut self, prefix: GString, member: Option<Gd<Object>>) {
        crate::calls::hit("GSSimNpcAiSquad.release_prefixed");
        if let Some(id) = id_of(&member) {
            let prefix = prefix.to_string();
            self.release_where(id, |name| name.starts_with(&prefix));
        }
    }

    /// Releases every slot of `member` whose name ends with `suffix`.
    #[func]
    pub(crate) fn release_suffixed(&mut self, suffix: GString, member: Option<Gd<Object>>) {
        crate::calls::hit("GSSimNpcAiSquad.release_suffixed");
        if let Some(id) = id_of(&member) {
            let suffix = suffix.to_string();
            self.release_where(id, |name| name.ends_with(&suffix));
        }
    }

    /// Every slot, the token and the place in the queue of the member with this instance id.
    #[func]
    fn release_all(&mut self, id: i64) {
        crate::calls::hit("GSSimNpcAiSquad.release_all");
        self.let_go(id);
    }

    #[func]
    pub(crate) fn holds(&mut self, slot: StringName, member: Option<Gd<Object>>) -> bool {
        crate::calls::hit("GSSimNpcAiSquad.holds");
        id_of(&member).is_some_and(|id| self.live(&slot).contains(&id))
    }

    /// The instance ids holding `slot`, oldest first.
    #[func]
    pub(crate) fn holder_ids(&mut self, slot: StringName) -> VarArray {
        crate::calls::hit("GSSimNpcAiSquad.holder_ids");
        self.live(&slot).iter().map(|id| id.to_variant()).collect()
    }

    #[func]
    pub(crate) fn holder_count(&mut self, slot: StringName) -> i64 {
        crate::calls::hit("GSSimNpcAiSquad.holder_count");
        self.live(&slot).len() as i64
    }

    /// Slot name to how many hold it, the empty ones left out.
    #[func]
    fn slot_counts(&mut self) -> VarDictionary {
        crate::calls::hit("GSSimNpcAiSquad.slot_counts");
        let mut out = VarDictionary::new();
        for at in 0..self.slots.len() {
            self.prune(at);
            let slot = &self.slots[at];
            if !slot.holders.is_empty() {
                out.set(
                    &slot.name.to_variant(),
                    &(slot.holders.len() as i64).to_variant(),
                );
            }
        }
        out
    }

    /// What was remembered under `key` at this clock reading, or null.
    #[func]
    pub(crate) fn memo(&mut self, key: Variant, now: f64) -> Variant {
        crate::calls::hit("GSSimNpcAiSquad.memo");
        self.memo_clock(now);
        self.memo.get(&key).unwrap_or_default()
    }

    #[func]
    pub(crate) fn remember(&mut self, key: Variant, now: f64, value: Variant) {
        crate::calls::hit("GSSimNpcAiSquad.remember");
        self.memo_clock(now);
        self.memo.set(&key, &value);
    }

    /// The best cover from `threat` within `max_distance` of `here`, claimed for `member`: its index, or -1.
    /// Without a member nothing is claimed and no holder is asked about.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn find_cover(
        &mut self,
        positions: PackedVector3Array,
        normals: PackedVector3Array,
        flags: PackedInt32Array,
        here: Vector3,
        threat: Vector3,
        max_distance: f64,
        member: Option<Gd<Object>>,
    ) -> i64 {
        crate::calls::hit("GSSimNpcAiSquad.find_cover");
        let own = id_of(&member);
        let taken = own.map(|id| self.cover_taken(id)).unwrap_or_default();
        let mut best = None;
        let mut best_score = f64::NEG_INFINITY;
        let spots = positions.as_slice().iter().zip(normals.as_slice());
        for (i, ((&spot, &normal), &flag)) in spots.zip(flags.as_slice()).enumerate() {
            if flag & IN_COVER == 0 {
                continue;
            }
            let away = f64::from(spot.distance_to(here));
            let to_threat = threat - spot;
            if away > max_distance || f64::from(to_threat.length_squared()) <= 0.0001 {
                continue;
            }
            let covered = f64::from(normal.dot(to_threat.normalized()));
            // gs-npc's own weighting: eight metres of walking per unit of facing.
            let score = covered * 8.0 - away;
            if covered < 0.25 || taken.contains(&i) || score <= best_score || score.is_nan() {
                continue;
            }
            best_score = score;
            best = Some(i);
        }
        let Some(best) = best else {
            return -1;
        };
        if let Some(id) = own {
            self.release_where(id, |name| name.starts_with(COVER_PREFIX));
            let slot = StringName::from(format!("{COVER_PREFIX}{best}").as_str());
            self.take_slot(slot, id, 1);
        }
        best as i64
    }

    /// Asks for an attack token against `target`; true when `member` holds one. `config` is a `GSNpcAiTokenConfig`.
    #[func]
    pub(crate) fn take_token(
        &mut self,
        config: Gd<Object>,
        member: Option<Gd<Object>>,
        target: StringName,
        now: f64,
    ) -> bool {
        crate::calls::hit("GSSimNpcAiSquad.take_token");
        let Some(id) = id_of(&member) else {
            return false;
        };
        KEYS.with(|k| self.ask(&config, id, target, now, k))
    }

    #[func]
    fn has_token(&self, member: Option<Gd<Object>>) -> bool {
        crate::calls::hit("GSSimNpcAiSquad.has_token");
        id_of(&member).is_some_and(|id| self.tokens.contains_key(&id))
    }

    /// Tokens held, in all when `target` is empty.
    #[func]
    fn token_count(&self, target: StringName) -> i64 {
        crate::calls::hit("GSSimNpcAiSquad.token_count");
        if target.is_empty() {
            return self.tokens.len() as i64;
        }
        self.on_target(&target)
    }

    #[func]
    pub(crate) fn release_token(
        &mut self,
        config: Gd<Object>,
        member: Option<Gd<Object>>,
        reason: StringName,
        now: f64,
    ) {
        crate::calls::hit("GSSimNpcAiSquad.release_token");
        if let Some(id) = id_of(&member)
            && self.tokens.contains_key(&id)
        {
            let wait = KEYS.with(|k| read::<f64>(&config, &k.retake_cooldown_s));
            self.drop_token(id, &reason.to_string(), now + wait);
        }
    }

    /// Takes back every token held against `target`: it died or went.
    #[func]
    fn release_target_tokens(&mut self, target: StringName) {
        crate::calls::hit("GSSimNpcAiSquad.release_target_tokens");
        let held: Vec<i64> = self
            .tokens
            .iter()
            .filter(|(_, token)| token.target == target)
            .map(|(&id, _)| id)
            .collect();
        for id in held {
            self.drop_token(id, "kill", 0.0);
        }
    }

    /// Whether `member` sees its target now.
    #[func]
    pub(crate) fn token_sight(&mut self, member: Option<Gd<Object>>, seen: bool, now: f64) {
        crate::calls::hit("GSSimNpcAiSquad.token_sight");
        if let Some(token) = id_of(&member).and_then(|id| self.tokens.get_mut(&id)) {
            if seen {
                token.unseen_since = f64::INFINITY;
            } else if token.unseen_since.is_infinite() {
                token.unseen_since = now;
            }
        }
    }

    /// Takes back tokens that timed out or lost sight for too long, once per clock reading.
    #[func]
    pub(crate) fn sweep(&mut self, config: Gd<Object>, now: f64) {
        crate::calls::hit("GSSimNpcAiSquad.sweep");
        KEYS.with(|k| self.clean(&config, now, k));
    }

    /// The counts of grants, refusals and each release reason: the live dictionary, not a copy.
    #[func]
    fn token_stats(&self) -> VarDictionary {
        crate::calls::hit("GSSimNpcAiSquad.token_stats");
        self.stats.clone()
    }

    /// Members sitting out before they may take a token again.
    #[func]
    fn cooldowns(&self) -> i64 {
        crate::calls::hit("GSSimNpcAiSquad.cooldowns");
        self.cooldown.len() as i64
    }
}

impl GSSimNpcAiSquad {
    fn knows(&self, id: i64) -> bool {
        self.members.binary_search(&id).is_ok()
    }

    /// Drops the members that were freed without leaving.
    fn bury(&mut self) {
        let dead: Vec<i64> = self
            .members
            .iter()
            .copied()
            .filter(|&id| !alive(id))
            .collect();
        if dead.is_empty() {
            return;
        }
        self.members.retain(|id| !dead.contains(id));
        for id in dead {
            self.let_go(id);
        }
    }

    fn let_go(&mut self, id: i64) {
        self.release_where(id, |_| true);
        self.drop_token(id, "left", 0.0);
        self.waiting.remove(&id);
    }

    fn release_where(&mut self, id: i64, named: impl Fn(&str) -> bool) {
        for slot in &mut self.slots {
            if slot.holders.contains(&id) && named(&slot.name) {
                slot.holders.retain(|&held| held != id);
            }
        }
    }

    /// A member freed without leaving would hold its slot for ever.
    fn prune(&mut self, at: usize) {
        let members = &self.members;
        self.slots[at]
            .holders
            .retain(|id| members.binary_search(id).is_ok() && alive(*id));
    }

    fn live(&mut self, slot: &StringName) -> &[i64] {
        let Some(&at) = self.slot_of.get(slot) else {
            return &[];
        };
        self.prune(at);
        &self.slots[at].holders
    }

    /// First come, first kept: a holder is never displaced, or attacks would change hands every tick.
    fn take_slot(&mut self, slot: StringName, id: i64, capacity: i64) -> bool {
        let holders = self.live(&slot);
        if holders.contains(&id) {
            return true;
        }
        if holders.len() as i64 >= capacity {
            return false;
        }
        if let Some(&at) = self.slot_of.get(&slot) {
            self.slots[at].holders.push(id);
        } else {
            self.slots.push(Slot {
                name: slot.to_string(),
                holders: vec![id],
            });
            self.slot_of.insert(slot, self.slots.len() - 1);
        }
        true
    }

    /// The cover spots somebody holds and `id` does not.
    fn cover_taken(&mut self, id: i64) -> HashSet<usize> {
        let mut out = HashSet::new();
        for at in 0..self.slots.len() {
            let Some(spot) = self.slots[at]
                .name
                .strip_prefix(COVER_PREFIX)
                .and_then(|spot| spot.parse().ok())
            else {
                continue;
            };
            self.prune(at);
            let holders = &self.slots[at].holders;
            if !holders.is_empty() && !holders.contains(&id) {
                out.insert(spot);
            }
        }
        out
    }

    fn memo_clock(&mut self, now: f64) {
        if now != self.memo_at {
            self.memo.clear();
            self.memo_at = now;
        }
    }

    fn end(&self) -> i64 {
        self.log_base + self.log.len() as i64
    }

    fn keep(&mut self, row: Report) {
        self.latest.insert(row.enemy.clone(), self.end());
        self.log.push_back(row);
        if self.log.len() >= LOG_KEEP * 2 {
            let cut = self.log.len() - LOG_KEEP;
            self.log.drain(..cut);
            self.log_base += cut as i64;
            let base = self.log_base;
            self.latest.retain(|_, seq| *seq >= base);
        }
    }

    /// Each enemy's newest row from `since` on, in log order, `own` ones left out.
    fn due(&self, own: i64, since: i64) -> Vec<Report> {
        let first = since.max(self.log_base);
        let mut seqs: Vec<i64> = self
            .latest
            .values()
            .copied()
            .filter(|&seq| seq >= first)
            .collect();
        seqs.sort_unstable();
        seqs.into_iter()
            .filter_map(|seq| self.log.get((seq - self.log_base) as usize))
            .filter(|row| row.from != own)
            .map(|row| Report {
                enemy: row.enemy.clone(),
                ..*row
            })
            .collect()
    }

    fn count(&mut self, what: &str) {
        let n = self
            .stats
            .get(what)
            .and_then(|n| n.try_to_relaxed::<i64>().ok())
            .unwrap_or(0);
        self.stats.set(&what.to_variant(), &(n + 1).to_variant());
    }

    fn say(&self, granted: bool, about: &str) {
        if self.log_fn.is_valid() {
            self.log_fn.call(&[
                granted.to_variant(),
                StringName::from(about).to_variant(),
                (self.tokens.len() as i64).to_variant(),
            ]);
        }
    }

    fn on_target(&self, target: &StringName) -> i64 {
        self.tokens.values().filter(|t| t.target == *target).count() as i64
    }

    fn cooling(&self, id: i64, now: f64) -> bool {
        self.cooldown.get(&id).is_some_and(|&until| until > now)
    }

    fn ask(
        &mut self,
        config: &Gd<Object>,
        id: i64,
        target: StringName,
        now: f64,
        k: &Keys,
    ) -> bool {
        self.clean(config, now, k);
        if let Some(held) = self.tokens.get(&id) {
            if held.target == target {
                return true;
            }
            self.drop_token(
                id,
                "manual",
                now + read::<f64>(config, &k.retake_cooldown_s),
            );
        }
        if self.cooling(id, now) {
            return false;
        }
        if self.tokens.len() as i64 >= read::<i64>(config, &k.pool_size)
            || self.on_target(&target) >= read::<i64>(config, &k.per_target_cap)
            || !self.first_waiter(config, id, &target, now, k)
        {
            let since = self.waited_since(id, &target).unwrap_or(now);
            self.waiting.insert(
                id,
                Waiter {
                    target,
                    since,
                    asked: now,
                },
            );
            self.count("refused");
            return false;
        }
        self.waiting.remove(&id);
        let roll = self.roll(read::<i64>(config, &k.seed));
        let life = read::<f64>(config, &k.timeout_s)
            * (1.0 - read::<f64>(config, &k.timeout_jitter) * roll);
        let about = target.to_string();
        self.tokens.insert(
            id,
            Token {
                target,
                until: now + life,
                unseen_since: f64::INFINITY,
            },
        );
        self.count("granted");
        self.say(true, &about);
        true
    }

    /// The engine's own generator, so a seed hands out the lives it always did.
    fn roll(&mut self, seed: i64) -> f64 {
        let rng = self.rng.get_or_insert_with(RandomNumberGenerator::new_gd);
        if self.rng_seed != seed {
            self.rng_seed = seed;
            rng.set_seed(seed as u64);
        }
        f64::from(rng.randf())
    }

    fn waited_since(&self, id: i64, target: &StringName) -> Option<f64> {
        self.waiting
            .get(&id)
            .filter(|wait| wait.target == *target)
            .map(|wait| wait.since)
    }

    /// True when no member that has waited longer on `target` is still asking and could be served.
    fn first_waiter(
        &self,
        config: &Gd<Object>,
        id: i64,
        target: &StringName,
        now: f64,
        k: &Keys,
    ) -> bool {
        let mine = self.waited_since(id, target).unwrap_or(now);
        // A waiter that stopped asking (throttled, or gone) does not hold a free token back.
        let patience =
            read::<f64>(config, &k.wait_window_s).min(read::<f64>(config, &k.waiter_grace_s));
        !self.waiting.iter().any(|(&other, wait)| {
            other != id
                && wait.since < mine
                && wait.target == *target
                && now - wait.asked <= patience
                && !self.cooling(other, now)
                && self.knows(other)
        })
    }

    fn clean(&mut self, config: &Gd<Object>, now: f64, k: &Keys) {
        if now == self.swept {
            return;
        }
        self.swept = now;
        if !read::<bool>(config, &k.enabled) {
            self.tokens.clear();
            self.cooldown.clear();
            self.waiting.clear();
            return;
        }
        let members = &self.members;
        self.cooldown
            .retain(|id, until| *until > now && members.binary_search(id).is_ok());
        if !self.tokens.is_empty() {
            let lost = read::<f64>(config, &k.los_loss_s);
            let again = now + read::<f64>(config, &k.retake_cooldown_s);
            let over: Vec<(i64, &'static str)> = self
                .tokens
                .iter()
                .filter_map(|(&id, token)| {
                    if !self.knows(id) || !alive(id) {
                        Some((id, "left"))
                    } else if now >= token.until {
                        Some((id, "timeout"))
                    } else if token.unseen_since.is_finite() && now - token.unseen_since >= lost {
                        Some((id, "los"))
                    } else {
                        None
                    }
                })
                .collect();
            for (id, reason) in over {
                self.drop_token(id, reason, again);
            }
        }
        let members = &self.members;
        self.waiting
            .retain(|id, wait| now - wait.asked <= WAIT_KEPT && members.binary_search(id).is_ok());
    }

    /// Every reason but kill, left and claim keeps the member from another token until `again`.
    fn drop_token(&mut self, id: i64, reason: &str, again: f64) {
        let Some(token) = self.tokens.remove(&id) else {
            return;
        };
        self.count(reason);
        if !matches!(reason, "kill" | "left" | "claim") {
            self.cooldown.insert(id, again);
        }
        // A brain that lost its token stops holding the attack.
        let slot = StringName::from(format!("{ATTACK_PREFIX}{}", token.target).as_str());
        if let Some(&at) = self.slot_of.get(&slot) {
            self.slots[at].holders.retain(|&held| held != id);
        }
        self.say(false, reason);
    }
}
