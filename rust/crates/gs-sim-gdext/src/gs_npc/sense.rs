//! `GSSimNpcSenses`: gs-npc's perception of a tick in one call. It reads every NPC due to look, ranks and tests the
//! candidates, casts the sight rays, and writes who each one chases back on it.

use std::cell::RefCell;

use godot::builtin::{AnyArray, AnyDictionary, VarDictionary};
use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_senses::{self as senses, Blocker, Cands, Npc, Outcome, Target, Tuning};

use crate::gs_npc_ai::npc::stands;
use crate::names::{held, names, read, read_array, write};
use crate::senses::{Caster, Eyes, v3};
use crate::stock::Stock;

names!(Keys {
    alive,
    blind_until,
    blockers = "_blockers",
    commitment_grace,
    decided = "native_decided",
    def,
    engaged_at,
    eye_height,
    facing,
    faction,
    faction_ids = "_faction_ids",
    factions,
    firsts,
    hearing_range,
    id,
    index = "_index",
    line_of_sight_enabled,
    los_casts,
    loudness,
    names,
    node,
    now,
    occlusion_mask,
    perceives,
    position,
    positions,
    prune_by_held,
    require_line_of_sight,
    sense_quiet,
    sight_checks,
    sight_half_angle,
    sight_half_angle_deg,
    sight_range,
    sight_scale,
    switch_ratio,
    target_changed,
    target_id,
    target_seen_at,
    target_since,
    update_target,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

const POSITION: u32 = 1;
const FACING: u32 = 2;
static NPCS: Stock = Stock::new("gs_npc_instance.gd", &["position", "facing"]);
static DEFS: Stock = Stock::new("gs_npc_def.gd", &["sight_half_angle"]);
static SENSES: Stock = Stock::new("gs_npc_senses.gd", &["perceives", "update_target"]);

/// One NPC's answer, written once every NPC has been decided.
struct Answer {
    npc: Gd<Object>,
    outcome: Outcome,
    quiet: bool,
}

/// `GSNpcSenses.Packed`, read once a pass.
struct Columns {
    pos: Vec<Vec3>,
    loud: PackedFloat64Array,
    faction: PackedInt32Array,
    first: PackedInt32Array,
    faction_ids: AnyDictionary,
    index: AnyDictionary,
    names: Option<AnyArray>,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcSenses {
    eyes: RefCell<Eyes>,
}

#[godot_api]
impl GSSimNpcSenses {
    /// Fills `packed` (`GSNpcSenses.Packed`) from a list of `GSNpcSenses.Candidate`.
    #[func]
    pub(super) fn pack(&self, packed: Gd<Object>, candidates: AnyArray) {
        crate::calls::hit("GSSimNpcSenses.pack");
        let mut packed = packed;
        let n = candidates.len();
        let mut pos = Vec::with_capacity(n);
        let mut loud = Vec::with_capacity(n);
        let mut factions = Vec::with_capacity(n);
        let mut firsts = Vec::with_capacity(n);
        let mut faction_ids = VarDictionary::new();
        let mut index = VarDictionary::new();
        KEYS.with(|k| {
            for (i, value) in candidates.iter_shared().enumerate() {
                let Ok(Some(cand)) = value.try_to::<Option<Gd<Object>>>() else {
                    pos.push(Vector3::ZERO);
                    loud.push(0.0);
                    factions.push(-2);
                    firsts.push(-1);
                    continue;
                };
                pos.push(read(&cand, &k.position));
                loud.push(read(&cand, &k.loudness));
                factions.push(number(&mut faction_ids, &cand.get(&k.faction), None));
                firsts.push(number(&mut index, &cand.get(&k.id), Some(i)));
            }
            write(&mut packed, &k.names, VarArray::new());
            write(&mut packed, &k.positions, PackedVector3Array::from(pos));
            write(&mut packed, &k.loudness, PackedFloat64Array::from(loud));
            write(&mut packed, &k.factions, PackedInt32Array::from(factions));
            write(&mut packed, &k.firsts, PackedInt32Array::from(firsts));
            write(&mut packed, &k.faction_ids, faction_ids);
            write(&mut packed, &k.index, index);
        });
    }

    /// One look for each of `due` (`GSNpcInstance`s; a dead one or one without a definition is skipped) with the
    /// settings of `of` (`GSNpcSenses`). `packed` holds the candidates and `list` the same as objects, read only when
    /// they did not come as rows or `of`'s class overrides `perceives`. `emitter`, if any, emits
    /// `target_changed(npc, id)` right after an NPC whose target changed.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn sense(
        &self,
        of: Gd<Object>,
        due: AnyArray,
        packed: Gd<Object>,
        list: AnyArray,
        now: f64,
        cap: i64,
        emitter: Option<Gd<Object>>,
    ) {
        crate::calls::hit("GSSimNpcSenses.sense");
        let mut of = of;
        let mut emitter = emitter;
        KEYS.with(|k| {
            let tuning = self.settings(k, &of);
            let own = SENSES.own(&of) & 1 != 0;
            let blockers = live(k, &of, now);
            let columns = Columns::read(k, &packed);
            let c = columns.cands();
            let (mut checks, mut casts) = (0, 0);
            let mut keys = Vec::new();
            let mut order = Vec::new();
            let mut answers = Vec::with_capacity(due.len());

            for value in due.iter_shared() {
                let Ok(Some(npc)) = value.try_to::<Option<Gd<Object>>>() else {
                    continue;
                };
                let Some((row, node)) = gather(k, &npc, &columns) else {
                    continue;
                };
                senses::rank(
                    row.here,
                    row.reach,
                    row.hearing,
                    row.own,
                    &c,
                    cap,
                    &mut keys,
                    &mut order,
                );
                let mut caster = Caster::default();
                let mut los = |from, to| {
                    let body = || node.clone().try_cast::<Node3D>().ok();
                    self.eyes
                        .borrow_mut()
                        .clear(body, &mut caster, &mut casts, from, to)
                };
                let mut asked = of.clone();
                let mut ask = |i: usize| {
                    let cand = list.get(i).unwrap_or_default();
                    asked
                        .call(&k.perceives, &[value.clone(), cand])
                        .booleanize()
                };
                let outcome = senses::decide_by(
                    &row,
                    &c,
                    &blockers,
                    &order,
                    &tuning,
                    now,
                    &mut checks,
                    &mut los,
                    own.then_some(&mut ask as &mut dyn FnMut(usize) -> bool),
                );
                answers.push(Answer {
                    npc,
                    outcome,
                    quiet: order.is_empty(),
                });
            }

            count(k, &mut of, checks, casts);
            let decided = read::<i64>(&of, &k.decided) + answers.len() as i64;
            write(&mut of, &k.decided, decided);

            for answer in answers {
                apply(k, answer, now, &columns, &list, emitter.as_mut());
            }
        });
    }

    /// `GSNpcSenses.update_targets`: one look for each of `npcs`, asked one by one of a class with an `update_target` of
    /// its own.
    #[func]
    pub(crate) fn update_targets(
        &self,
        of: Gd<Object>,
        npcs: AnyArray,
        packed: Gd<Object>,
        candidates: AnyArray,
        now: f64,
        cap: i64,
    ) {
        crate::calls::hit("GSSimNpcSenses.update_targets");
        let mut of = of;
        if SENSES.own(&of) & 2 != 0 {
            let name = KEYS.with(|k| k.update_target.clone());
            let rest = [candidates.to_variant(), now.to_variant(), cap.to_variant()];
            for npc in npcs.iter_shared() {
                let [list, now, cap] = rest.clone();
                of.call(&name, &[npc, list, now, cap]);
            }
            return;
        }
        KEYS.with(|k| write(&mut of, &k.now, now));
        self.pack(packed.clone(), candidates.clone());
        self.sense(of, npcs, packed, candidates, now, cap, None);
    }

    /// Whether `npc` can perceive `cand` (`GSNpcSenses.Candidate`) at the senses' own clock, its commitment aside.
    #[func]
    fn perceives(&self, of: Gd<Object>, npc: Gd<Object>, cand: Gd<Object>) -> bool {
        crate::calls::hit("GSSimNpcSenses.perceives");
        let mut of = of;
        KEYS.with(|k| {
            let now: f64 = read(&of, &k.now);
            let Some(def) = held::<Object>(&npc, &k.def) else {
                return false;
            };
            if cand.get(&k.faction) == def.get(&k.faction) {
                return false;
            }
            let Some((row, node)) = gather(k, &npc, &Columns::none()) else {
                return false;
            };
            let c = Cands {
                pos: &[v3(read(&cand, &k.position))],
                loud: &[read(&cand, &k.loudness)],
                faction: &[0],
                first: &[0],
            };
            let tuning = self.settings(k, &of);
            let (mut checks, mut casts) = (0, 0);
            let mut caster = Caster::default();
            let mut los = |from, to| {
                let body = || node.clone().try_cast::<Node3D>().ok();
                self.eyes
                    .borrow_mut()
                    .clear(body, &mut caster, &mut casts, from, to)
            };
            let seen = senses::perceives(
                &row,
                &c,
                &live(k, &of, now),
                0,
                &tuning,
                now,
                &mut checks,
                &mut los,
            );
            count(k, &mut of, checks, casts);
            seen
        })
    }

    /// Whether a live blocker stands between two points.
    #[func]
    fn blocked(&self, of: Gd<Object>, from: Vector3, to: Vector3) -> bool {
        crate::calls::hit("GSSimNpcSenses.blocked");
        KEYS.with(|k| {
            let now: f64 = read(&of, &k.now);
            senses::blocked(&live(k, &of, now), now, v3(from), v3(to))
        })
    }

    /// `GSNpcSenses.update_target`: one look for one NPC; its target's id, or empty. `sense_quiet` is left as it was.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn update_target(
        &self,
        of: Gd<Object>,
        packed: Gd<Object>,
        mut npc: Gd<Object>,
        candidates: AnyArray,
        now: f64,
        cap: i64,
    ) -> StringName {
        crate::calls::hit("GSSimNpcSenses.update_target");
        KEYS.with(|k| {
            if !read::<bool>(&npc, &k.alive)
                || held::<Object>(&npc, &k.node).is_none()
                || held::<Object>(&npc, &k.def).is_none()
            {
                return StringName::default();
            }
            self.pack(packed.clone(), candidates.clone());
            let quiet = npc.get(&k.sense_quiet);
            let mut due = VarArray::new();
            due.push(&npc.to_variant());
            self.sense(
                of,
                due.upcast_any_array(),
                packed,
                candidates,
                now,
                cap,
                None,
            );
            npc.set(&k.sense_quiet, &quiet);
            read(&npc, &k.target_id)
        })
    }

    /// Whether `of`'s class decides one NPC at a time, by an `update_target` of its own.
    #[func]
    pub(super) fn asks(&self, of: Gd<Object>) -> bool {
        crate::calls::hit("GSSimNpcSenses.asks");
        SENSES.own(&of) & 2 != 0
    }

    /// Whether `of`'s class has a `perceives` of its own.
    #[func]
    pub(super) fn sees(&self, of: Gd<Object>) -> bool {
        crate::calls::hit("GSSimNpcSenses.sees");
        SENSES.own(&of) & 1 != 0
    }
}

impl GSSimNpcSenses {
    fn settings(&self, k: &Keys, of: &Gd<Object>) -> Tuning {
        self.eyes.borrow_mut().mask = read::<i64>(of, &k.occlusion_mask) as u32;
        Tuning {
            switch_ratio: read(of, &k.switch_ratio),
            grace: read(of, &k.commitment_grace),
            los_enabled: read(of, &k.line_of_sight_enabled),
            prune_by_held: read(of, &k.prune_by_held),
        }
    }
}

impl Columns {
    fn read(k: &Keys, packed: &Gd<Object>) -> Self {
        Self {
            pos: read::<PackedVector3Array>(packed, &k.positions)
                .as_slice()
                .iter()
                .map(|p| v3(*p))
                .collect(),
            loud: read(packed, &k.loudness),
            faction: read(packed, &k.factions),
            first: read(packed, &k.firsts),
            faction_ids: lookup(packed, &k.faction_ids),
            index: lookup(packed, &k.index),
            names: packed
                .get(&k.names)
                .try_to::<AnyArray>()
                .ok()
                .filter(|names| !names.is_empty()),
        }
    }

    fn none() -> Self {
        Self {
            pos: Vec::new(),
            loud: PackedFloat64Array::new(),
            faction: PackedInt32Array::new(),
            first: PackedInt32Array::new(),
            faction_ids: VarDictionary::new().upcast_any_dictionary(),
            index: VarDictionary::new().upcast_any_dictionary(),
            names: None,
        }
    }

    fn cands(&self) -> Cands<'_> {
        Cands {
            pos: &self.pos,
            loud: self.loud.as_slice(),
            faction: self.faction.as_slice(),
            first: self.first.as_slice(),
        }
    }
}

fn lookup(packed: &Gd<Object>, name: &StringName) -> AnyDictionary {
    packed
        .get(name)
        .try_to::<AnyDictionary>()
        .unwrap_or_else(|_| VarDictionary::new().upcast_any_dictionary())
}

/// The number `of` has under `key`, given now when it is new: `fresh`, or the next one.
fn number(of: &mut VarDictionary, key: &Variant, fresh: Option<usize>) -> i32 {
    if let Some(known) = of.get(key) {
        return known.try_to_relaxed::<i64>().unwrap_or_default() as i32;
    }
    let next = fresh.unwrap_or_else(|| of.len()) as i64;
    of.set(key, next);
    next as i32
}

fn at(of: &AnyDictionary, key: &Variant) -> i32 {
    of.get(key)
        .and_then(|v| v.try_to::<i64>().ok())
        .map_or(-1, |v| v as i32)
}

/// The sight blockers (`GSNpcSenses._blockers`) still standing at `now`; the ended ones are dropped from the list.
fn live(k: &Keys, of: &Gd<Object>, now: f64) -> Vec<Blocker> {
    let mut list = read_array(of, &k.blockers);
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(value) = list.get(i) {
        let row = value
            .try_to::<AnyDictionary>()
            .unwrap_or_else(|_| crate::any_dict::no_dict());
        let until = real(&row, "until");
        if now >= until {
            list.remove(i);
            continue;
        }
        let center: Vector3 = row
            .get(&"center".to_variant())
            .and_then(|at| at.try_to().ok())
            .unwrap_or_default();
        out.push(Blocker {
            center: v3(center),
            radius: real(&row, "radius"),
            until,
        });
        i += 1;
    }
    out
}

fn real(row: &AnyDictionary, key: &str) -> f64 {
    row.get(&key.to_variant())
        .and_then(|value| value.try_to_relaxed().ok())
        .unwrap_or(0.0)
}

/// What a look reads of one NPC, and its node; `None` for a dead one or one without a definition.
fn gather(k: &Keys, npc: &Gd<Object>, columns: &Columns) -> Option<(Npc, Gd<Object>)> {
    if !read::<bool>(npc, &k.alive) {
        return None;
    }
    let node = held::<Object>(npc, &k.node)?;
    let def = held::<Object>(npc, &k.def)?;
    let (mut here, mut facing) = stands(&node);
    let own = NPCS.own(npc);
    if own & POSITION != 0 {
        here = npc.clone().call(&k.position, &[]).try_to().unwrap_or(here);
    }
    if own & FACING != 0 {
        facing = npc.clone().call(&k.facing, &[]).try_to().unwrap_or(facing);
    }
    let half_deg = read::<f64>(&def, &k.sight_half_angle_deg);
    let half_rad = if DEFS.own(&def) == 0 {
        half_deg * (std::f64::consts::PI / 180.0)
    } else {
        def.clone()
            .call(&k.sight_half_angle, &[])
            .try_to()
            .unwrap_or_default()
    };
    let target = read::<StringName>(npc, &k.target_id);
    let has_target = !target.is_empty();
    let scale = read::<f64>(npc, &k.sight_scale);
    let row = Npc {
        here: v3(here),
        facing: v3(facing),
        eye: read(&def, &k.eye_height),
        reach: read::<f64>(&def, &k.sight_range) * if scale > 0.0 { scale } else { 0.0 },
        hearing: read(&def, &k.hearing_range),
        half_deg,
        half_rad,
        blind_until: read(npc, &k.blind_until),
        target_seen_at: read(npc, &k.target_seen_at),
        own: at(&columns.faction_ids, &def.get(&k.faction)),
        held: if has_target {
            at(&columns.index, &target.to_variant())
        } else {
            -1
        },
        has_target,
        require_los: read(&def, &k.require_line_of_sight),
    };
    Some((row, node))
}

fn count(k: &Keys, of: &mut Gd<Object>, checks: i64, casts: i64) {
    let checks = read::<i64>(of, &k.sight_checks) + checks;
    write(of, &k.sight_checks, checks);
    let casts = read::<i64>(of, &k.los_casts) + casts;
    write(of, &k.los_casts, casts);
}

/// Writes one answer on its NPC and tells `emitter` when its target is another one.
fn apply(
    k: &Keys,
    answer: Answer,
    now: f64,
    columns: &Columns,
    list: &AnyArray,
    emitter: Option<&mut Gd<Object>>,
) {
    let Answer {
        mut npc,
        outcome,
        quiet,
    } = answer;
    write(&mut npc, &k.sense_quiet, quiet);
    if outcome.seen {
        write(&mut npc, &k.target_seen_at, now);
        write(&mut npc, &k.engaged_at, now);
    }
    if outcome.since {
        write(&mut npc, &k.target_since, now);
    }
    let id = match outcome.target {
        Target::Keep => return,
        Target::Clear => StringName::default(),
        Target::Set(i) => chosen(k, i as usize, columns, list),
    };
    if id == read::<StringName>(&npc, &k.target_id) {
        return;
    }
    write(&mut npc, &k.target_id, id.clone());
    if let Some(emitter) = emitter {
        emitter.emit_signal(&k.target_changed, &[npc.to_variant(), id.to_variant()]);
    }
}

fn chosen(k: &Keys, i: usize, columns: &Columns, list: &AnyArray) -> StringName {
    match &columns.names {
        Some(names) => names.get(i).and_then(|v| v.try_to_relaxed().ok()),
        None => list
            .get(i)
            .and_then(|v| v.try_to::<Gd<Object>>().ok())
            .map(|cand| read(&cand, &k.id)),
    }
    .unwrap_or_default()
}
