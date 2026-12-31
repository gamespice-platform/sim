//! `GSSimNpcSpawnerTick`: one tick of a `GSNpcSpawner`, whole: who looks, what every brain thinks, the steps and paths
//! they asked for, and who is reclaimed. Script is asked only for what a class overrides, a listener or a split think.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Script;
use godot::prelude::*;
use gs_sim_senses::prey::nearest_sq;

use super::director;
use super::sense::GSSimNpcSenses;
use super::turns::GSSimNpcPacing;
use crate::names::{held, names, read, read_array, read_dict, write};
use crate::npc_turns::GSSimNpcTurns;
use crate::prey;
use crate::stock::Stock;

names!(Keys {
    decide = "_decide_and_apply",
    authoritative,
    blockers = "_blockers",
    candidate_positions = "_candidate_positions",
    candidates,
    clock = "_clock",
    factions,
    faction_ids = "_faction_ids",
    find_paths,
    firsts,
    goals = "_goals",
    id,
    index = "_index",
    instance_id,
    limits,
    list = "_candidates",
    listed = "_listed",
    loudness,
    names,
    nav,
    now = "_now",
    npcs = "_npcs",
    pacer = "_pacing",
    pacing,
    packed,
    partial,
    path_workers,
    pathing = "_pathing",
    paths = "_paths",
    pending = "_pending",
    perception = "_perception",
    points,
    position,
    positions,
    queries = "_queries",
    reclaim_count,
    reclaim_distance,
    reclaim_grace,
    rows,
    row_faction = "_faction",
    seen_at = "now",
    sense_candidate_cap,
    sense_period_ticks,
    sense_quiet,
    sense_quiet_mult,
    senses,
    steering,
    target_changed,
    target_id,
    tick,
    ticks = "_ticks",
    turns = "_turns",
    update_target,
    set_candidates,
    set_candidate_rows,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

const TICK: u32 = 1;
const ROWS: u32 = 1 << 1;
const LIST: u32 = 1 << 2;

static SPAWNER: Stock = Stock::new(
    "gs_npc_spawner.gd",
    &["tick", "set_candidate_rows", "set_candidates"],
);

/// `GSNpcSpawner.REASON_RECLAIMED`.
const RECLAIMED: &str = "reclaimed";

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcSpawnerTick {
    #[init(val = GSSimNpcSenses::new_gd())]
    senses: Gd<GSSimNpcSenses>,
    #[init(val = GSSimNpcTurns::new_gd())]
    turns: Gd<GSSimNpcTurns>,
}

#[godot_api]
impl GSSimNpcSpawnerTick {
    /// One simulated tick of `spawner`: perceive, think, reclaim. Perception first, so a brain thinks about this tick's
    /// world; reclaim last, so an NPC that found a target this tick is kept.
    #[func(gd_self)]
    fn tick(this: Gd<Self>, spawner: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimNpcSpawnerTick.tick");
        KEYS.with(|k| Self::run(&this, k, spawner, delta));
    }

    /// The candidates of this tick as columns, all of `faction`. The names are only looked at when they changed.
    #[func(gd_self)]
    fn take_rows(
        _this: Gd<Self>,
        spawner: Gd<Object>,
        names: AnyArray,
        positions: PackedVector3Array,
        loudness: PackedFloat64Array,
        faction: StringName,
    ) {
        crate::calls::hit("GSSimNpcSpawnerTick.take_rows");
        KEYS.with(|k| take(k, &spawner, &names, &positions, &loudness, &faction));
    }

    /// The candidates of this tick as `GSNpcSenses.Candidate`s.
    #[func(gd_self)]
    fn take_list(_this: Gd<Self>, spawner: Gd<Object>, list: AnyArray) {
        crate::calls::hit("GSSimNpcSpawnerTick.take_list");
        KEYS.with(|k| take_list(k, &spawner, &list));
    }

    /// Answers every repath queued since the last call, on the spawner's `path_workers`.
    #[func(gd_self)]
    fn answer(_this: Gd<Self>, spawner: Gd<Object>) {
        crate::calls::hit("GSSimNpcSpawnerTick.answer");
        KEYS.with(|k| answer(k, &spawner));
    }

    /// Removes every living NPC without a target that is past the grace and far from every candidate.
    #[func(gd_self)]
    fn reclaim(_this: Gd<Self>, spawner: Gd<Object>) {
        crate::calls::hit("GSSimNpcSpawnerTick.reclaim");
        KEYS.with(|k| reclaim(k, spawner));
    }
}

/// `spawner.tick(delta)`, in script only when its class has its own (or predates this one).
pub(crate) fn tick(spawner: &Gd<Object>, delta: f64) {
    KEYS.with(|k| {
        if SPAWNER.own(spawner) & TICK == 0
            && let Some(clock) = held::<GSSimNpcSpawnerTick>(spawner, &k.clock)
        {
            GSSimNpcSpawnerTick::run(&clock, k, spawner.clone(), delta);
            return;
        }
        spawner.clone().call(&k.tick, &[delta.to_variant()]);
    });
}

/// `spawner.set_candidate_rows(..)`, in script only when its class has its own.
pub(crate) fn set_rows(
    spawner: &Gd<Object>,
    names: &AnyArray,
    positions: &PackedVector3Array,
    loudness: &PackedFloat64Array,
    faction: &StringName,
) {
    KEYS.with(|k| {
        if SPAWNER.own(spawner) & ROWS == 0 {
            take(k, spawner, names, positions, loudness, faction);
            return;
        }
        let args = [
            names.to_variant(),
            positions.to_variant(),
            loudness.to_variant(),
            faction.to_variant(),
        ];
        spawner.clone().call(&k.set_candidate_rows, &args);
    });
}

/// `spawner.set_candidates(list)`, in script only when its class has its own.
pub(crate) fn set_list(spawner: &Gd<Object>, list: &AnyArray) {
    KEYS.with(|k| {
        if SPAWNER.own(spawner) & LIST == 0 {
            take_list(k, spawner, list);
        } else {
            spawner
                .clone()
                .call(&k.set_candidates, &[list.to_variant()]);
        }
    });
}

impl GSSimNpcSpawnerTick {
    /// Nothing is bound here: a brain, a listener or an overridden hook may come back to the spawner.
    fn run(this: &Gd<Self>, k: &Keys, mut spawner: Gd<Object>, delta: f64) {
        if !read::<bool>(&spawner, &k.authoritative) {
            return;
        }
        let now = read::<f64>(&spawner, &k.now) + delta;
        write(&mut spawner, &k.now, now);
        let ticks = read::<i64>(&spawner, &k.ticks) + 1;
        write(&mut spawner, &k.ticks, ticks);
        let (senses, turns) = {
            let own = this.bind();
            (own.senses.clone(), own.turns.clone())
        };
        perceive(k, &spawner, &senses, &turns, now, ticks);
        think(k, &spawner, delta);
        reclaim(k, spawner);
    }
}

/// The NPCs whose turn it is look for a target.
fn perceive(
    k: &Keys,
    spawner: &Gd<Object>,
    native: &Gd<GSSimNpcSenses>,
    turns: &Gd<GSSimNpcTurns>,
    now: f64,
    ticks: i64,
) {
    let (Some(mut senses), Some(limits), Some(mut perception)) = (
        held::<Object>(spawner, &k.senses),
        held::<Object>(spawner, &k.limits),
        held::<Object>(spawner, &k.perception),
    ) else {
        return;
    };
    // Staggered by place in the list, never by id: a wave has consecutive ids and would all look on one tick.
    let period = read::<i64>(&limits, &k.sense_period_ticks).max(1);
    let quiet = period * read::<i64>(&limits, &k.sense_quiet_mult).max(1);
    let npcs = read_dict(spawner, &k.npcs);
    let due = turns.bind().due(npcs, ticks, period, quiet);
    if due.is_empty() {
        return;
    }
    let cap: i64 = read(&limits, &k.sense_candidate_cap);
    let as_objects = |perception: &mut Gd<Object>| {
        perception
            .call(&k.candidates, &[])
            .try_to::<AnyArray>()
            .unwrap_or_else(|_| crate::any_dict::no_array())
    };
    if native.bind().asks(senses.clone()) {
        let list = as_objects(&mut perception).to_variant();
        for value in due.iter_shared() {
            let Ok(mut npc) = value.try_to::<Gd<Object>>() else {
                continue;
            };
            let before: StringName = read(&npc, &k.target_id);
            let args = [value, list.clone(), now.to_variant(), cap.to_variant()];
            let after: StringName = senses
                .call(&k.update_target, &args)
                .try_to()
                .unwrap_or_default();
            write(
                &mut npc,
                &k.sense_quiet,
                after.is_empty() && before.is_empty(),
            );
            if after != before {
                let args = [npc.to_variant(), after.to_variant()];
                spawner.clone().emit_signal(&k.target_changed, &args);
            }
        }
        return;
    }
    let Some(packed) = held::<Object>(&perception, &k.packed) else {
        return;
    };
    if !read::<bool>(&perception, &k.rows) {
        native
            .bind()
            .pack(packed.clone(), read_array(spawner, &k.list));
    }
    // Rows are made into objects only for a subclass that looks at them.
    let list = if native.bind().sees(senses.clone()) {
        as_objects(&mut perception)
    } else {
        read_array(spawner, &k.list)
    };
    write(&mut senses, &k.seen_at, now);
    let blockers = blockers(k, &senses, now);
    native.bind().sense(
        senses,
        due.upcast_any_array(),
        packed,
        list,
        now,
        cap,
        blockers,
        Some(spawner.clone()),
    );
}

fn number(row: &AnyDictionary, key: &str) -> f64 {
    let value = row.get(&key.to_variant()).unwrap_or_default();
    value
        .try_to::<f64>()
        .or_else(|_| value.try_to::<i64>().map(|n| n as f64))
        .unwrap_or(0.0)
}

/// `GSNpcSenses.packed_blockers`: drops the smoke that ended and answers the rest as numbers.
fn blockers(k: &Keys, senses: &Gd<Object>, now: f64) -> PackedFloat64Array {
    let mut list = read_array(senses, &k.blockers);
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(value) = list.get(i) {
        let row = value
            .try_to::<AnyDictionary>()
            .unwrap_or_else(|_| crate::any_dict::no_dict());
        let until = number(&row, "until");
        if now >= until {
            list.remove(i);
            continue;
        }
        let at = row.get(&"center".to_variant()).unwrap_or_default();
        let at: Vector3 = at.try_to().unwrap_or_default();
        let radius = number(&row, "radius");
        out.extend([at.x, at.y, at.z].map(f64::from));
        out.extend([radius, until]);
        i += 1;
    }
    PackedFloat64Array::from(out)
}

/// Every brain's turn, then the steps and the paths they asked for.
fn think(k: &Keys, spawner: &Gd<Object>, delta: f64) {
    let steering = held::<Object>(spawner, &k.steering);
    let turns = held::<Object>(spawner, &k.pacer)
        .and_then(|pacing| held::<GSSimNpcPacing>(&pacing, &k.turns));
    let (mut split, mut gathered) = (VarArray::new(), VarArray::new());
    if let (Some(turns), Ok(npcs)) = (turns, spawner.get(&k.npcs).try_to::<VarDictionary>()) {
        GSSimNpcPacing::set_on(turns.clone(), read(spawner, &k.pacing), npcs.clone());
        if let Some(steering) = &steering {
            crate::npc_steer::open_queue(steering);
        }
        GSSimNpcPacing::think(turns, npcs, delta, split.clone(), gathered.clone());
    }
    if !split.is_empty() {
        let args = [split.to_variant(), gathered.to_variant()];
        spawner.clone().call(&k.decide, &args);
        split.clear();
        gathered.clear();
    }
    if let Some(steering) = &steering {
        crate::npc_steer::flush_queue(steering);
    }
    answer(k, spawner);
}

/// The queue is taken out before it is answered: a repath asked meanwhile waits for the next tick.
fn answer(k: &Keys, spawner: &Gd<Object>) {
    let Some(mut pathing) = held::<Object>(spawner, &k.pathing) else {
        return;
    };
    let mut queue = read_array(&pathing, &k.paths);
    if queue.is_empty() {
        return;
    }
    let mut asked = read_array(&pathing, &k.queries);
    let goals: PackedVector3Array = read(&pathing, &k.goals);
    let (paths, queries) = (queue.duplicate_shallow(), asked.duplicate_shallow());
    queue.clear();
    asked.clear();
    write(&mut pathing, &k.goals, PackedVector3Array::new());
    read_dict(&pathing, &k.pending).clear();
    let Some(mut nav) = held::<Object>(spawner, &k.nav).filter(|_| director::finds_paths(spawner))
    else {
        return;
    };
    #[cfg(feature = "navbuild")]
    super::search::paths(&mut nav, &queries, read(spawner, &k.path_workers));
    #[cfg(not(feature = "navbuild"))]
    nav.call(
        &k.find_paths,
        &[queries.to_variant(), spawner.get(&k.path_workers)],
    );
    let now = director::now(spawner).unwrap_or(0.0);
    for ((path, query), &goal) in paths
        .iter_shared()
        .zip(queries.iter_shared())
        .zip(goals.as_slice())
    {
        let (Ok(path), Ok(query)) = (path.try_to::<Gd<Object>>(), query.try_to::<Gd<Object>>())
        else {
            continue;
        };
        let partial = read(&query, &k.partial);
        director::set_points(&path, read(&query, &k.points), now, goal, partial);
    }
}

/// One removal at a time, the candidates read again after each: a listener of a removal may change the rest. With nobody
/// to be far from nothing is taken, or a server would empty the moment its last player left.
fn reclaim(k: &Keys, mut spawner: Gd<Object>) {
    let (Some(limits), Some(perception)) = (
        held::<Object>(&spawner, &k.limits),
        held::<Object>(&spawner, &k.perception),
    ) else {
        return;
    };
    let distance: f64 = read(&limits, &k.reclaim_distance);
    if distance <= 0.0 {
        return;
    }
    let mut near = places(k, &spawner, &perception);
    if near.is_empty() {
        return;
    }
    let npcs = read_dict(&spawner, &k.npcs);
    let ids = npcs.keys_array();
    let limit_sq = distance * distance;
    let engaged_by = read::<f64>(&spawner, &k.now) - read::<f64>(&limits, &k.reclaim_grace);
    for id in ids.iter_shared() {
        let Some(npc) = npcs.get(&id).and_then(|v| v.try_to::<Gd<Object>>().ok()) else {
            continue;
        };
        let far =
            prey::reclaimable(npc.clone(), prey::asks_itself(&npc), engaged_by).is_some_and(|at| {
                nearest_sq(near.iter().copied().map(prey::v3), prey::v3(at)) > limit_sq
            });
        if !far {
            continue;
        }
        let count = read::<i64>(&spawner, &k.reclaim_count) + 1;
        write(&mut spawner, &k.reclaim_count, count);
        super::events::remove(
            &mut spawner,
            read(&npc, &k.instance_id),
            StringName::from(RECLAIMED),
        );
        near = places(k, &spawner, &perception);
    }
}

/// The LOD service reads the positions recorded when the spawner took the list.
pub(crate) fn candidate_positions(spawner: &Gd<Object>) -> Option<Vec<Vector3>> {
    static SOURCE: Stock = Stock::new("gs_npc_spawner.gd", &["candidate_positions"]);
    if !SOURCE.extends(spawner) || SOURCE.own(spawner) != 0 {
        return None;
    }
    let perception = held::<Object>(spawner, &StringName::from("_perception"))?;
    if read::<bool>(&perception, &StringName::from("rows")) {
        return Some(KEYS.with(|k| places(k, spawner, &perception)));
    }
    let positions = spawner
        .get("_candidate_positions")
        .try_to::<AnyDictionary>()
        .ok()?;
    Some(
        positions
            .values_array()
            .iter_shared()
            .filter_map(|pos| pos.try_to().ok())
            .collect(),
    )
}

/// Where this tick's candidates are.
fn places(k: &Keys, spawner: &Gd<Object>, perception: &Gd<Object>) -> Vec<Vector3> {
    if read::<bool>(perception, &k.rows) {
        return held::<Object>(perception, &k.packed).map_or_else(Vec::new, |packed| {
            read::<PackedVector3Array>(&packed, &k.positions).to_vec()
        });
    }
    prey::places_of(&spawner.get(&k.list))
}

fn take(
    k: &Keys,
    spawner: &Gd<Object>,
    names: &AnyArray,
    positions: &PackedVector3Array,
    loudness: &PackedFloat64Array,
    faction: &StringName,
) {
    if positions.len() != names.len() || loudness.len() != names.len() {
        godot_error!("GSNpcSpawner.set_candidate_rows: the columns differ in length");
        return;
    }
    let Some(mut perception) = held::<Object>(spawner, &k.perception) else {
        return;
    };
    write(&mut perception, &k.rows, true);
    write(&mut perception, &k.listed, false);
    write(&mut perception, &k.row_faction, faction.clone());
    let Some(mut packed) = held::<Object>(&perception, &k.packed) else {
        return;
    };
    write(&mut packed, &k.positions, positions.clone());
    write(&mut packed, &k.loudness, loudness.clone());
    let n = names.len();
    let kept = read::<PackedInt32Array>(&packed, &k.factions).len() == n
        && packed.get(&k.names) == names.to_variant()
        && (n == 0 || read_dict(&packed, &k.faction_ids).contains_key(&faction.to_variant()));
    if kept {
        return;
    }
    let (mut index, mut sides) = (VarDictionary::new(), VarDictionary::new());
    let mut firsts = Vec::with_capacity(n);
    for (i, name) in names.iter_shared().enumerate() {
        let first = index.get(&name).and_then(|at| at.try_to::<i64>().ok());
        firsts.push(first.unwrap_or(i as i64) as i32);
        if first.is_none() {
            index.set(&name, i as i64);
        }
    }
    if n > 0 {
        sides.set(faction, 0_i64);
    }
    write(&mut packed, &k.names, names.clone());
    write(&mut packed, &k.factions, PackedInt32Array::from(vec![0; n]));
    write(&mut packed, &k.firsts, PackedInt32Array::from(firsts));
    write(&mut packed, &k.faction_ids, sides);
    write(&mut packed, &k.index, index);
}

fn take_list(k: &Keys, spawner: &Gd<Object>, list: &AnyArray) {
    if let Some(mut perception) = held::<Object>(spawner, &k.perception) {
        write(&mut perception, &k.rows, false);
    }
    let mut spawner = spawner.clone();
    write(&mut spawner, &k.list, list.clone());
    let mut known = VarDictionary::new();
    for value in list.iter_shared() {
        if let Ok(Some(candidate)) = value.try_to::<Option<Gd<Object>>>() {
            known.set(&candidate.get(&k.id), &candidate.get(&k.position));
        }
    }
    write(&mut spawner, &k.candidate_positions, known);
}

/// What `GSNpcPrey.feed` does with rows of one faction, and with any others.
pub(crate) fn feed_objects(spawner: &Gd<Object>, list: AnyArray, candidate: Gd<Script>) {
    set_list(
        spawner,
        &prey::objects_of(&list, candidate).upcast_any_array(),
    );
}
