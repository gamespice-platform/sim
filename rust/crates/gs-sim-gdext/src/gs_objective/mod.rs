//! `gs-objective`'s tick in one call: [`GSSimObjectives::run_tick`] reads the script's objectives, rules and people,
//! runs touches, objectives and captures, and writes back what changed. The script only repeats what was said as
//! signals, and is called for nothing but the game's own callables and overrides, with nothing of this class bound.

pub(crate) mod drive;
mod own;
pub(crate) mod wire;

use crate::objective::{GSSimObjectives, place};
use godot::prelude::*;
use gs_sim_objective::{Kind, People, TeamGate};

/// What the game does itself for one objective (`own`): its touch, its tick, its capture, its `team_allowed`.
const PHASES: [u8; 3] = [1, 2, 4];
const TEAMS: u8 = 8;
/// The answer when nothing could be read.
const FAILED: i64 = -1;

/// The presence, asked through its callables where its methods are the addon's, by method where a game has its own.
struct Asked {
    presence: Gd<Object>,
    own: bool,
}

impl Asked {
    /// `method(key)`, or `callable(key)` behind it; `None` where the game set no such callable.
    fn ask(&mut self, method: &str, callable: &str, key: &GString) -> Option<Variant> {
        let key = key.to_variant();
        if self.own {
            return Some(self.presence.call(method, &[key]));
        }
        self.callable(callable).map(|c| c.callv(&varray![&key]))
    }

    fn callable(&self, name: &str) -> Option<Callable> {
        let c = self.presence.get(name).try_to::<Callable>().ok()?;
        c.is_valid().then_some(c)
    }

    fn team(&mut self, key: &GString) -> i64 {
        self.ask("team_of", "team_fn", key).map_or(0, whole)
    }

    fn alive(&mut self, key: &GString) -> bool {
        self.ask("is_alive", "alive_fn", key)
            .is_some_and(|v| v.booleanize())
    }

    fn at(&mut self, key: &GString) -> Vector3 {
        self.ask("position_of", "position_fn", key)
            .and_then(|v| v.try_to().ok())
            .unwrap_or(Vector3::ZERO)
    }

    /// `GSObjectivePresence.living`: the keys and positions of everybody alive.
    fn living(&mut self) -> (PackedStringArray, PackedVector3Array) {
        if !self.own && self.callable("living_fn").is_none() {
            let listed = self.callable("participants_fn");
            let listed = listed.map(|c| texts(&c.callv(&varray![])));
            let mut keys = PackedStringArray::new();
            let mut at = PackedVector3Array::new();
            for key in listed.unwrap_or_default().as_slice() {
                if self.alive(key) {
                    keys.push(key);
                    at.push(self.at(key));
                }
            }
            return (keys, at);
        }
        let direct = (!self.own)
            .then(|| self.callable("living_fn"))
            .flatten()
            .and_then(|c| pair(&c.callv(&varray![])));
        // The script's own `living` says what was wrong with a `living_fn` and asks one by one.
        direct
            .or_else(|| pair(&self.presence.call("living", &[])))
            .unwrap_or_default()
    }

    /// Team, capture value, may capture, may block: a row of `set_rows`.
    fn row(&mut self, key: &GString) -> [i32; 4] {
        let team = self.team(key);
        let yes = |v: Option<Variant>| v.is_none_or(|v| v.booleanize());
        let captures = team > 0 && yes(self.ask("may_capture", "may_capture_fn", key));
        let blocks = team > 0 && !captures && yes(self.ask("may_block", "may_block_fn", key));
        let value = if captures || blocks {
            self.ask("value_of", "capture_value_fn", key)
                .map_or(1, whole)
        } else {
            0
        };
        [
            team as i32,
            value.max(0) as i32,
            i32::from(captures),
            i32::from(blocks),
        ]
    }
}

/// `int(v)`.
fn whole(v: Variant) -> i64 {
    v.try_to::<i64>()
        .or_else(|_| v.try_to::<f64>().map(|f| f as i64))
        .unwrap_or_else(|_| i64::from(v.booleanize()))
}

fn texts(v: &Variant) -> PackedStringArray {
    v.try_to::<PackedStringArray>().unwrap_or_else(|_| {
        v.try_to::<AnyArray>()
            .map(|a| a.iter_shared().map(|k| k.stringify()).collect())
            .unwrap_or_default()
    })
}

fn pair(v: &Variant) -> Option<(PackedStringArray, PackedVector3Array)> {
    let got = v.try_to::<AnyArray>().ok()?;
    if got.len() != 2 {
        return None;
    }
    let keys = got.get(0)?.try_to::<PackedStringArray>().ok()?;
    let at = got.get(1)?.try_to::<PackedVector3Array>().ok()?;
    (keys.len() == at.len()).then_some((keys, at))
}

/// Reads the objects and everybody the tick needs. False when it could not.
fn gather(this: &mut Gd<GSSimObjectives>, objects: &AnyArray, asked: &mut Asked) -> bool {
    let mut places = None;
    if let Some(feed) = asked.callable("feed_fn") {
        let fed = feed.callv(&varray![&this.to_variant(), &objects.to_variant()]);
        places = fed
            .try_to::<PackedInt32Array>()
            .ok()
            .filter(|_| this.bind().ready());
    }
    let places = places.unwrap_or_else(|| {
        let (keys, at) = asked.living();
        this.bind_mut().begin(objects.clone(), keys, at)
    });
    if !this.bind().ready() {
        return false;
    }
    if !places.is_empty() {
        let keys = this.bind().keys_at(places.clone());
        let rows: PackedInt32Array = keys
            .as_slice()
            .iter()
            .flat_map(|key| asked.row(key))
            .collect();
        this.bind_mut().set_rows(places, rows);
    }
    let absent = this.bind().absent();
    for key in absent.as_slice() {
        if asked.alive(key) {
            let (at, team) = (asked.at(key), asked.team(key));
            this.bind_mut().add_person(key.clone(), at, team);
        }
    }
    true
}

/// The teams a game's own gate, or its own `team_allowed`, lets at each objective; and the objective a holdout follows.
fn gates(this: &mut Gd<GSSimObjectives>, objects: &AnyArray, own: &[u8], made: &AnyArray) {
    let mut out = Vec::with_capacity(objects.len());
    for (i, object) in objects.iter_shared().enumerate() {
        let Ok(mut object) = object.try_to::<Gd<Object>>() else {
            out.push(None);
            continue;
        };
        let asks = own.get(i).is_some_and(|o| o & TEAMS != 0);
        let gate = object.get("team_gate");
        if !asks && made.get(i).is_some_and(|m| m == gate) {
            out.push(None);
            continue;
        }
        let gate = gate.try_to::<Callable>().ok().filter(Callable::is_valid);
        let mut teams = u64::MAX;
        if asks || gate.is_some() {
            let met = this.bind().teams_met(i);
            for team in met {
                let team_v = team.to_variant();
                let may = match &gate {
                    _ if asks => object.call("team_allowed", &[team_v]),
                    Some(gate) => gate.callv(&varray![&team_v]),
                    None => continue,
                };
                if !may.booleanize() {
                    teams &= !(1 << team);
                }
            }
        }
        out.push(Some(TeamGate { teams, whole: asks }));
    }
    let mut me = this.bind_mut();
    for (i, o) in me.set.objectives.iter_mut().enumerate() {
        if o.def.kind != Kind::Holdout {
            continue;
        }
        let linked = objects
            .get(i)
            .and_then(|h| h.try_to::<Gd<Object>>().ok())
            .map(|h| h.get("linked"));
        o.def.holdout_owner = linked
            .filter(|l| !l.is_nil())
            .and_then(|l| objects.iter_shared().position(|other| other == l));
    }
    me.set.team_gates = out;
}

impl GSSimObjectives {
    /// The teams an answer may be asked about for objective `i`: everybody's who was read, and the objective's own.
    fn teams_met(&self, i: usize) -> Vec<i64> {
        let mut teams: Vec<i64> = self.people.iter().map(|p| p.team).collect();
        if let Some(o) = self.set.objectives.get(i) {
            teams.extend([o.base.owner, o.def.initial_team]);
        }
        teams.retain(|t| (1..64).contains(t));
        teams.sort_unstable();
        teams.dedup();
        teams
    }

    /// Step `i` of a phase (0 touches, 1 objectives, 2 captures); whether something was said.
    fn one(&mut self, phase: usize, i: usize, tick: i64) -> bool {
        let people = People(&self.people);
        match phase {
            0 => {
                self.set.touch_near(i, people, &mut self.events);
            }
            1 => self.set.advance_one(i, tick, people, &mut self.events),
            _ => {
                if let Some(carrier) = self.set.capturer(i, people) {
                    self.set.capture(i, Some(carrier), &mut self.events);
                }
            }
        }
        if phase == 1 || !self.events.is_empty() {
            self.store(i);
        }
        !self.events.is_empty()
    }
}

#[godot_api(secondary)]
impl GSSimObjectives {
    /// One tick over [param objects] from [param step] on: with `n` objectives, steps `0..n` are the flags' touches,
    /// `n..2n` the objectives in order and `2n..3n` the flags' captures, so a set that polls no touches starts at `n`.
    /// Stops after a step that said something: repeat [method take_events] as signals and go on at the step returned
    /// (everything is read again, so the rest see what the handlers did) until that is `3n`.
    ///
    /// [param own] has a byte per objective for what a game overrides: 1 its touch, 2 its tick, 4 its capture, 8 its
    /// `team_allowed`. Such a step is not run: `-2 - step` is returned, and the script runs it and goes on at the step after.
    /// -1: nothing could be read, and nothing was written. [param made] holds the `team_gate`s the set made itself, by
    /// place; any other is called. [param presence_own]: the presence has a script of its own, so its methods are called
    /// and not the callables behind them.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    fn run_tick(
        mut this: Gd<Self>,
        objects: AnyArray,
        presence: Gd<Object>,
        presence_own: bool,
        rules: Gd<Object>,
        own: PackedByteArray,
        made: AnyArray,
        step: i64,
        tick: i64,
    ) -> i64 {
        crate::calls::hit("GSSimObjectives.run_tick");
        let n = objects.len();
        let own = own.as_slice();
        let first = place(step);
        let end = n * PHASES.len();
        let yours = |s: usize| own.get(s % n).is_some_and(|o| o & PHASES[s / n] != 0);
        if first >= end {
            return end as i64;
        }
        if yours(first) {
            return -2 - step;
        }
        {
            let mut me = this.bind_mut();
            me.events.clear();
            me.live.touching = first < n;
            own::complain_rules(&rules);
            if !me.set_rules(rules) {
                return FAILED;
            }
        }
        let mut asked = Asked {
            presence,
            own: presence_own,
        };
        if !gather(&mut this, &objects, &mut asked) {
            return FAILED;
        }
        gates(&mut this, &objects, own, &made);
        let mut me = this.bind_mut();
        for s in first..end {
            if yours(s) {
                return -2 - s as i64;
            }
            if me.one(s / n, s % n, tick) {
                return s as i64 + 1;
            }
        }
        end as i64
    }
}
