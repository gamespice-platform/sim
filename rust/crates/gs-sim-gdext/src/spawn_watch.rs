//! `GSSimSpawnWatch`: gs-spawn's mover watch on rows that stay here (`gs_sim_spawn::watch`). Two
//! calls a tick: `open` with every living id, `judge` with what the few rows it asked for are doing.

pub(crate) mod cull;
mod labels;
use godot::prelude::*;
use gs_sim_spawn::watch::{Rules, Seen, Watch};

/// The bits of a row's flags in [`GSSimSpawnWatch::judge`].
const GOAL: u8 = 1;
const NAV_ASKED: u8 = 2;
const OFF_NAV: u8 = 4;
const PATH_ASKED: u8 = 8;
const BLOCKED: u8 = 16;

/// The rules in the order gs-spawn's `gs_spawn_watch_rows.gd` packs them.
fn unpack(rules: &PackedFloat64Array) -> Option<Rules> {
    let &[
        enabled,
        sample_sec,
        max_per_tick,
        kill_y,
        stuck_radius,
        stuck_sec,
        probe_sec,
        off_nav_sec,
        unreachable_sec,
        far_distance,
        far_sec,
    ] = rules.as_slice()
    else {
        return None;
    };
    Some(Rules {
        enabled: enabled != 0.0,
        sample_sec,
        max_per_tick: max_per_tick as i64,
        kill_y,
        stuck_radius,
        stuck_sec,
        probe_sec,
        off_nav_sec,
        unreachable_sec,
        far_distance,
        far_sec,
    })
}

/// The movers told of one at a time: a slot each, and a number for the rows, which know no other ids.
#[derive(Default)]
struct Told {
    /// Id to slot.
    slots: VarDictionary,
    ids: Vec<Variant>,
    numbers: Vec<i64>,
    at: Vec<Vector3>,
    goals: Vec<bool>,
    kinds: Vec<StringName>,
    next: i64,
}

impl Told {
    fn slot(&self, id: &Variant) -> Option<usize> {
        let slot = self.slots.get(id)?.try_to::<i64>().ok()?;
        usize::try_from(slot).ok()
    }
}

/// The game's own probes; an invalid one skips its verdict.
struct Probes {
    nav: Callable,
    off_nav_distance: f64,
    reachable: Callable,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSpawnWatch {
    watch: Watch,
    rules: Option<Rules>,
    told: Told,
    /// A kind's number is its place here.
    kind_names: Vec<StringName>,
    /// The ids the last open wanted.
    wanted: Vec<i64>,
}

fn number_of(value: &Variant) -> f64 {
    value
        .try_to::<f64>()
        .or_else(|_| value.try_to::<i64>().map(|v| v as f64))
        .unwrap_or(0.0)
}

impl GSSimSpawnWatch {
    fn open_rows(&mut self, ids: &[i64], delta: f64) -> Vec<i64> {
        let Some(rules) = self.rules else {
            return Vec::new();
        };
        self.wanted = self.watch.open(ids, delta, &rules);
        self.wanted.clone()
    }

    /// `[entry, category, seconds]` of each verdict.
    fn judge_rows(
        &mut self,
        at: &[Vector3],
        goals: &[bool],
        kinds: &[StringName],
        players: &PackedVector3Array,
        probes: &Probes,
    ) -> Vec<(usize, u8, f64)> {
        let Some(rules) = self.rules else {
            return Vec::new();
        };
        if self.wanted.is_empty() || at.len() != self.wanted.len() {
            return Vec::new();
        }
        let players: Vec<[f32; 3]> = players.as_slice().iter().map(|p| [p.x, p.y, p.z]).collect();
        let mut flags: Vec<u8> = goals.iter().map(|&g| if g { GOAL } else { 0 }).collect();
        let nav = probes.nav.is_valid();
        let path = probes.reachable.is_valid() && !players.is_empty();
        if nav || path {
            for (i, probing) in self.watch.probing(&rules).into_iter().enumerate() {
                let (Some(&pos), Some(f)) = (at.get(i), flags.get_mut(i)) else {
                    continue;
                };
                if probing && pos.is_finite() && f64::from(pos.y) >= rules.kill_y {
                    if nav {
                        let far = number_of(&probes.nav.call(&[pos.to_variant()]));
                        *f |= NAV_ASKED
                            | if far > probes.off_nav_distance {
                                OFF_NAV
                            } else {
                                0
                            };
                    }
                    if path {
                        let reached = probes.reachable.call(&[pos.to_variant()]).booleanize();
                        *f |= PATH_ASKED | if reached { 0 } else { BLOCKED };
                    }
                }
            }
        }
        let seen: Vec<Seen> = at
            .iter()
            .zip(&flags)
            .zip(kinds)
            .map(|((p, &f), kind)| {
                let number = match self.kind_names.iter().position(|k| k == kind) {
                    Some(number) => number,
                    None => {
                        self.kind_names.push(kind.clone());
                        self.kind_names.len() - 1
                    }
                };
                Seen {
                    at: [p.x, p.y, p.z],
                    kind: number as u8,
                    has_goal: f & GOAL != 0,
                    off_nav: (f & NAV_ASKED != 0).then_some(f & OFF_NAV != 0),
                    blocked: (f & PATH_ASKED != 0).then_some(f & BLOCKED != 0),
                }
            })
            .collect();
        self.watch
            .judge(&seen, &players, &rules)
            .into_iter()
            .map(|v| (v.row, v.category as u8, v.seconds))
            .collect()
    }
}

#[godot_api]
impl GSSimSpawnWatch {
    /// Sets the rules [method open] and [method judge] go by: enabled, sample seconds, most per tick,
    /// kill height, stuck radius and seconds, probe seconds, off-nav, unreachable seconds, far
    /// distance and seconds. False when there are not that many.
    /// The ids of a `GSNpcSpawner`'s living NPCs in its own order (what `all_npcs()` gathers), without
    /// a script call per NPC; null when [param spawner] keeps no `_npcs` rows.
    #[func]
    pub(crate) fn living(&self, spawner: Gd<Object>) -> Variant {
        crate::calls::hit("GSSimSpawnWatch.living");
        let Ok(npcs) = spawner.get("_npcs").try_to::<VarDictionary>() else {
            return Variant::nil();
        };
        let mut out = PackedInt64Array::new();
        for (id, npc) in npcs.iter_shared() {
            let (Ok(id), Ok(npc)) = (id.try_to::<i64>(), npc.try_to::<Gd<Object>>()) else {
                continue;
            };
            // `GSNpcInstance.is_alive`: alive, with a node not yet freed.
            let alive = npc.get("alive").booleanize();
            if alive && npc.get("node").try_to::<Gd<Object>>().is_ok() {
                out.push(id);
            }
        }
        out.to_variant()
    }

    #[func]
    fn set_rules(&mut self, rules: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimSpawnWatch.set_rules");
        self.rules = unpack(&rules);
        self.rules.is_some()
    }

    /// The first half of a tick: [param ids] are every living mover; one no longer named is forgotten
    /// (see [method gone]). Returns the ids [method judge] wants to hear about, the due ones first.
    #[func]
    fn open(&mut self, ids: PackedInt64Array, delta: f64) -> PackedInt64Array {
        crate::calls::hit("GSSimSpawnWatch.open");
        PackedInt64Array::from(self.open_rows(ids.as_slice(), delta).as_slice())
    }

    /// One mover's state, told of one at a time; it is only stored.
    #[func]
    fn report(&mut self, id: Variant, at: Vector3, kind: StringName, has_goal: bool) {
        crate::calls::hit("GSSimSpawnWatch.report");
        let told = &mut self.told;
        if let Some(slot) = told.slot(&id) {
            told.at[slot] = at;
            told.goals[slot] = has_goal;
            told.kinds[slot] = kind;
            return;
        }
        told.next += 1;
        told.slots.set(&id, told.ids.len() as i64);
        told.ids.push(id);
        told.numbers.push(told.next);
        told.at.push(at);
        told.goals.push(has_goal);
        told.kinds.push(kind);
    }

    /// Stops watching a mover told of by [method report].
    #[func]
    fn forget(&mut self, id: Variant) {
        crate::calls::hit("GSSimSpawnWatch.forget");
        let told = &mut self.told;
        let Some(slot) = told.slot(&id) else {
            return;
        };
        let _ = told.slots.remove(&id);
        told.ids.swap_remove(slot);
        told.numbers.swap_remove(slot);
        told.at.swap_remove(slot);
        told.goals.swap_remove(slot);
        told.kinds.swap_remove(slot);
        if let Some(moved) = told.ids.get(slot) {
            told.slots.set(moved, slot as i64);
        }
    }

    /// A tick of the reported movers: opens, probes and judges. Returns `[id, kind, category,
    /// seconds, position]` of each verdict.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn advance(
        &mut self,
        delta: f64,
        players: PackedVector3Array,
        nav: Callable,
        off_nav_distance: f64,
        reachable: Callable,
    ) -> VarArray {
        crate::calls::hit("GSSimSpawnWatch.advance");
        let numbers = self.told.numbers.clone();
        let wanted = self.open_rows(&numbers, delta);
        let slot_of: std::collections::HashMap<i64, usize> = numbers
            .iter()
            .enumerate()
            .map(|(slot, &number)| (number, slot))
            .collect();
        let slots: Vec<usize> = wanted
            .iter()
            .filter_map(|n| slot_of.get(n).copied())
            .collect();
        let at: Vec<Vector3> = slots.iter().map(|&s| self.told.at[s]).collect();
        let goals: Vec<bool> = slots.iter().map(|&s| self.told.goals[s]).collect();
        let kinds: Vec<StringName> = slots.iter().map(|&s| self.told.kinds[s].clone()).collect();
        let probes = Probes {
            nav,
            off_nav_distance,
            reachable,
        };
        let mut out = VarArray::new();
        for (row, category, seconds) in self.judge_rows(&at, &goals, &kinds, &players, &probes) {
            let Some(&slot) = slots.get(row) else {
                continue;
            };
            let mut verdict = VarArray::new();
            verdict.push(&self.told.ids[slot]);
            verdict.push(&kinds[row].to_variant());
            verdict.push(&i64::from(category).to_variant());
            verdict.push(&seconds.to_variant());
            verdict.push(&at[row].to_variant());
            out.push(&verdict.to_variant());
        }
        out
    }

    /// The movers the last [method open] forgot.
    #[func]
    pub(crate) fn gone(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimSpawnWatch.gone");
        PackedInt64Array::from(self.watch.gone())
    }

    /// How many of the wanted are due; the rest are newcomers that only need a place.
    #[func]
    fn due(&self) -> i64 {
        crate::calls::hit("GSSimSpawnWatch.due");
        self.watch.due() as i64
    }

    /// The second half, one entry per id [method open] returned: where it is, whether it has somewhere
    /// to go and its kind; [param players] are the living players and [param nav] and
    /// [param reachable] the game's probes, asked for the rows whose turn it is. Returns
    /// `[entry, kind, category, seconds, position]` of each verdict.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn judge(
        &mut self,
        at: PackedVector3Array,
        goals: PackedByteArray,
        kinds: Array<StringName>,
        players: PackedVector3Array,
        nav: Callable,
        off_nav_distance: f64,
        reachable: Callable,
    ) -> VarArray {
        crate::calls::hit("GSSimSpawnWatch.judge");
        let goals: Vec<bool> = goals.as_slice().iter().map(|&g| g != 0).collect();
        let kinds: Vec<StringName> = kinds.iter_shared().collect();
        let probes = Probes {
            nav,
            off_nav_distance,
            reachable,
        };
        let at = at.as_slice();
        let mut out = VarArray::new();
        for (row, category, seconds) in self.judge_rows(at, &goals, &kinds, &players, &probes) {
            let mut verdict = VarArray::new();
            verdict.push(&(row as i64).to_variant());
            verdict.push(&kinds[row].to_variant());
            verdict.push(&i64::from(category).to_variant());
            verdict.push(&seconds.to_variant());
            verdict.push(&at[row].to_variant());
            out.push(&verdict.to_variant());
        }
        out
    }

    /// The kind a number of [method kind_stats] stands for.
    #[func]
    fn kind_name(&self, number: i64) -> StringName {
        crate::calls::hit("GSSimSpawnWatch.kind_name");
        usize::try_from(number)
            .ok()
            .and_then(|i| self.kind_names.get(i).cloned())
            .unwrap_or_default()
    }

    /// The watch's clock.
    #[func]
    fn now(&self) -> f64 {
        crate::calls::hit("GSSimSpawnWatch.now");
        self.watch.now()
    }

    #[func]
    fn tracked(&self) -> i64 {
        crate::calls::hit("GSSimSpawnWatch.tracked");
        match self.told.ids.len() {
            0 => self.watch.tracked() as i64,
            told => told as i64,
        }
    }

    #[func]
    fn ever_stuck(&self) -> i64 {
        crate::calls::hit("GSSimSpawnWatch.ever_stuck");
        self.watch.ever_stuck() as i64
    }

    /// Four numbers a kind, in the order first sampled: its number, seconds with a goal, seconds stuck
    /// and the longest stretch.
    #[func]
    fn kind_stats(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimSpawnWatch.kind_stats");
        self.watch
            .kinds()
            .iter()
            .flat_map(|k| [f64::from(k.kind), k.goal_sec, k.stuck_sec, k.longest])
            .collect()
    }

    /// The stuck spots snapped to 4 m, in the order first seen; [method spot_counts] goes with them.
    #[func]
    fn spots(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimSpawnWatch.spots");
        self.watch
            .spots()
            .iter()
            .map(|s| Vector3::new(s.0[0], s.0[1], s.0[2]))
            .collect()
    }

    #[func]
    fn spot_counts(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimSpawnWatch.spot_counts");
        self.watch.spots().iter().map(|s| s.1).collect()
    }
}

/// Microseconds since the engine started.
fn ticks() -> i64 {
    godot::classes::Time::singleton().get_ticks_usec() as i64
}

fn read_int(of: &Gd<Object>, property: &str) -> i64 {
    of.get(property).try_to_relaxed::<i64>().unwrap_or(0)
}

/// Reads the `GSSpawnWatch`'s rules, moves its clock and returns when the call began.
fn begin(watch: &mut Gd<Object>, delta: f64) -> (i64, Option<Rules>) {
    let t0 = ticks();
    let now = number_of(&watch.get("now")) + delta;
    watch.set("now", &now.to_variant());
    let rules = watch
        .get("rules")
        .try_to::<Gd<Object>>()
        .ok()
        .and_then(|r| {
            let packed: PackedFloat64Array = [
                "enabled",
                "sample_sec",
                "max_per_tick",
                "kill_y",
                "stuck_radius",
                "stuck_sec",
                "probe_sec",
                "off_nav_sec",
                "unreachable_sec",
                "far_distance",
                "far_sec",
            ]
            .iter()
            .map(|name| {
                let v = r.get(*name);
                v.try_to::<bool>()
                    .map_or_else(|_| number_of(&v), |b| f64::from(u8::from(b)))
            })
            .collect();
            unpack(&packed)
        });
    (t0, rules)
}

/// The judged tick's own time and share, onto the watch.
fn count(watch: &mut Gd<Object>, t0: i64, due: i64) {
    let last = ticks() - t0;
    let samples = read_int(watch, "samples") + due;
    let visited = read_int(watch, "max_visited").max(due);
    let longest = read_int(watch, "max_advance_usec").max(last);
    watch.set("samples", &samples.to_variant());
    watch.set("max_visited", &visited.to_variant());
    watch.set("last_advance_usec", &last.to_variant());
    watch.set("max_advance_usec", &longest.to_variant());
}

/// A fresh array of the watch's own verdict type, filled with a `GSSpawnVerdict` per `[id, kind, category, seconds,
/// position]` row.
pub(crate) fn verdicts(watch: &Gd<Object>, rows: impl Iterator<Item = [Variant; 5]>) -> Variant {
    let out = watch.get("_none").call("duplicate", &[]);
    let Ok(mut script) = watch.get("_verdict_script").try_to::<Gd<Object>>() else {
        return out;
    };
    let now = watch.get("now");
    let list = out.clone();
    for row in rows {
        let made = script.call("new", &[]);
        let Ok(mut verdict) = made.try_to::<Gd<Object>>() else {
            continue;
        };
        for (name, value) in ["id", "kind", "category", "seconds", "position"]
            .iter()
            .zip(&row)
        {
            verdict.set(*name, value);
        }
        verdict.set("time", &now);
        list.call("append", &[made]);
    }
    out
}

fn five(row: &Variant) -> Option<[Variant; 5]> {
    let row = row.try_to::<VarArray>().ok()?;
    Some([
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
    ])
}

/// The players, callables and off-nav distance a `GSSpawnWatch` holds.
fn held(watch: &Gd<Object>) -> (PackedVector3Array, Callable, f64, Callable) {
    let players = watch.get("_players").try_to().unwrap_or_default();
    let nav = watch
        .get("nav_distance_fn")
        .try_to::<Callable>()
        .unwrap_or_else(|_| Callable::invalid());
    let reachable = watch
        .get("reachable_fn")
        .try_to::<Callable>()
        .unwrap_or_else(|_| Callable::invalid());
    let off_nav = watch
        .get("rules")
        .try_to::<Gd<Object>>()
        .map_or(0.0, |r| number_of(&r.get("off_nav_distance")));
    (players, nav, off_nav, reachable)
}

#[godot_api(secondary)]
impl GSSimSpawnWatch {
    /// `GSSpawnWatch.advance`: a tick of the reported movers, as an `Array[GSSpawnVerdict]`.
    #[func]
    fn advance_watch(&mut self, mut watch: Gd<Object>, delta: f64) -> Variant {
        crate::calls::hit("GSSimSpawnWatch.advance_watch");
        let (t0, rules) = begin(&mut watch, delta);
        self.rules = rules;
        let (players, nav, off_nav, reachable) = held(&watch);
        let found = self.advance(delta, players, nav, off_nav, reachable);
        count(&mut watch, t0, self.watch.due() as i64);
        verdicts(&watch, found.iter_shared().filter_map(|row| five(&row)))
    }

    /// `GSSpawnWatch.open`: the ids [method judge_watch] wants to hear about.
    #[func]
    pub(crate) fn open_watch(
        &mut self,
        mut watch: Gd<Object>,
        ids: PackedInt64Array,
        delta: f64,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimSpawnWatch.open_watch");
        let (t0, rules) = begin(&mut watch, delta);
        self.rules = rules;
        let wanted = PackedInt64Array::from(self.open_rows(ids.as_slice(), delta).as_slice());
        watch.set("_wanted", &wanted.to_variant());
        watch.set("last_advance_usec", &(ticks() - t0).to_variant());
        wanted
    }

    /// `GSSpawnWatch.judge`: an `Array[GSSpawnVerdict]` for the rows the last open wanted.
    #[func]
    pub(crate) fn judge_watch(
        &mut self,
        mut watch: Gd<Object>,
        at: PackedVector3Array,
        goals: PackedByteArray,
        kinds: Array<StringName>,
    ) -> Variant {
        crate::calls::hit("GSSimSpawnWatch.judge_watch");
        let wanted: PackedInt64Array = watch.get("_wanted").try_to().unwrap_or_default();
        if wanted.is_empty() || at.len() != wanted.len() {
            return watch.get("_none").call("duplicate", &[]);
        }
        let t0 = ticks() - read_int(&watch, "last_advance_usec");
        let (players, nav, off_nav, reachable) = held(&watch);
        let found = self.judge(at, goals, kinds, players, nav, off_nav, reachable);
        count(&mut watch, t0, self.watch.due() as i64);
        let rows = found.iter_shared().filter_map(|row| {
            let mut row = five(&row)?;
            let entry = usize::try_from(row[0].try_to::<i64>().ok()?).ok()?;
            row[0] = wanted.get(entry)?.to_variant();
            Some(row)
        });
        verdicts(&watch, rows)
    }
}
