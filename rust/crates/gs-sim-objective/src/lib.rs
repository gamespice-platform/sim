//! `gs-objective`'s runtime as plain data: definitions, the six kinds' state, and [`Set`], which advances them the way
//! `GSObjectiveManager` does. Script floats are `f64` here; positions are engine vectors (`f32`).
//!
//! What the script says with signals is told as [`Event`]s, in the order the signals fire. A handler that changes an
//! objective in the middle of a tick does so between [`Set::advance_one`] calls, not inside one.

mod bomb;
mod capture;
mod def;
mod flag;
mod flag_flight;
pub mod flag_step;
mod holdout;
mod live;
mod payload;
mod rescue;
mod set;
#[cfg(test)]
mod tests;

pub use bomb::{Bomb, BombState};
pub use capture::{Capture, rate_for};
pub use def::{Area, Def, Kind, Rules, Shape};
pub use flag::{Flag, FlagState, Touch};
pub use flag_flight::{Flight, Hit, fly};
pub use holdout::Holdout;
pub use live::{Field, Fields, follower_state};
pub use payload::Payload;
pub use rescue::{Follower, FollowerState, Rescue};
pub use set::{Objective, Set, State, TeamGate};

use gs_sim_math::Vec3;

/// `GSObjective.Phase`, same numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    Locked = 0,
    #[default]
    Idle = 1,
    Active = 2,
    Contested = 3,
    Complete = 4,
    Failed = 5,
}

impl Phase {
    pub fn finished(self) -> bool {
        matches!(self, Phase::Complete | Phase::Failed)
    }
}

/// One living participant, in the order the script's `living()` lists them.
#[derive(Clone, Copy, Debug)]
pub struct Person {
    pub key: i64,
    pub at: Vec3,
    pub team: i64,
    /// What one of them counts for (`capture_value_fn`), never below 0.
    pub value: i64,
    pub may_capture: bool,
    pub may_block: bool,
}

/// Who is who for one call: the living, in participant order. A key that is not here is dead.
#[derive(Clone, Copy)]
pub struct People<'a>(pub &'a [Person]);

/// One team's presence in an area (`GSObjectivePresence.Count`).
#[derive(Clone, Copy, Debug)]
pub struct Count {
    pub team: i64,
    pub cappers: i64,
    pub blockers: i64,
    pub first: Option<i64>,
}

impl People<'_> {
    pub fn get(&self, key: i64) -> Option<&Person> {
        self.0.iter().find(|p| p.key == key)
    }

    /// Teams inside `area`, ascending by team id. Empty `allowed` admits every team above 0.
    pub fn counts_in(&self, area: &Area, allowed: &[i64]) -> Vec<Count> {
        let mut out: Vec<Count> = Vec::new();
        for p in self.0 {
            if !area.contains(p.at) || p.team <= 0 {
                continue;
            }
            if !allowed.is_empty() && !allowed.contains(&p.team) {
                continue;
            }
            let i = match out.binary_search_by_key(&p.team, |c| c.team) {
                Ok(i) => i,
                Err(i) => {
                    out.insert(
                        i,
                        Count {
                            team: p.team,
                            cappers: 0,
                            blockers: 0,
                            first: None,
                        },
                    );
                    i
                }
            };
            let c = &mut out[i];
            if p.may_capture {
                c.first = c.first.or(Some(p.key));
                c.cappers += p.value;
            } else if p.may_block {
                c.first = c.first.or(Some(p.key));
                c.blockers += p.value;
            }
        }
        out
    }

    /// The nearest of `team` (0 = any) to `point`.
    pub fn nearest(&self, point: Vec3, team: i64) -> Option<i64> {
        let mut best = None;
        let mut best_d = f64::INFINITY;
        for p in self.0 {
            if team > 0 && p.team != team {
                continue;
            }
            let d = f64::from(p.at.distance_to(point));
            if d < best_d {
                best_d = d;
                best = Some(p.key);
            }
        }
        best
    }
}

/// What the script says with a signal. `what` names it: the signal (`completed`, `started`, `interrupted`, `blocked`,
/// `progressed`, `all_captured`, `round_met`) or the name the kind gives `event`.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    /// The objective's place in the set.
    pub objective: usize,
    pub what: &'static str,
    /// Why, for an `interrupted` or a cancelled plant or defuse.
    pub reason: &'static str,
    pub team: i64,
    pub by: Option<i64>,
    /// Progress for `progressed`, the distance for `checkpoint`, ticks until return for `dropped`, a count for
    /// `captured`, `rescued` and `impossible`, 1 for a defuse with a kit.
    pub value: f64,
    pub at: Vec3,
    /// The follower, for a rescue's events.
    pub follower: Option<usize>,
}

impl Event {
    pub(crate) fn new(what: &'static str) -> Self {
        Self {
            objective: 0,
            what,
            reason: "",
            team: 0,
            by: None,
            value: 0.0,
            at: Vec3::default(),
            follower: None,
        }
    }
    pub(crate) fn team(mut self, team: i64) -> Self {
        self.team = team;
        self
    }
    pub(crate) fn by(mut self, by: Option<i64>) -> Self {
        self.by = by;
        self
    }
    pub(crate) fn value(mut self, value: f64) -> Self {
        self.value = value;
        self
    }
    pub(crate) fn at(mut self, at: Vec3) -> Self {
        self.at = at;
        self
    }
    pub(crate) fn why(mut self, reason: &'static str) -> Self {
        self.reason = reason;
        self
    }
}

/// What every kind has: `GSObjective`'s own fields, and where its events go.
#[derive(Clone, Debug, Default)]
pub struct Base {
    pub phase: Phase,
    pub owner: i64,
    pub tick: i64,
    pub locked: bool,
}

/// One call's surroundings for a kind.
pub(crate) struct Ctx<'a> {
    pub def: &'a Def,
    pub rules: &'a Rules,
    /// Bit `t` set: team `t` holds what `requires_owned` asks of it.
    pub gate: u64,
    /// `gate` is the whole answer (a game's own `team_allowed`), the def's teams included.
    pub gate_only: bool,
    pub out: &'a mut Vec<Event>,
}

impl Ctx<'_> {
    pub fn team_allowed(&self, team: i64) -> bool {
        team > 0
            && (self.gate_only || self.def.may_be_taken_by(team))
            && (team >= 64 || self.gate & (1 << team) != 0)
    }

    pub fn emit(&mut self, event: Event) {
        self.out.push(event);
    }

    /// `_complete`: nothing if already finished.
    pub fn complete(&mut self, base: &mut Base, team: i64, by: Option<i64>, failed: bool) {
        if base.phase.finished() {
            return;
        }
        base.phase = if failed {
            Phase::Failed
        } else {
            Phase::Complete
        };
        if team > 0 {
            base.owner = team;
        }
        self.emit(Event::new("completed").team(team).by(by));
    }

    /// The kinds' `_announce`: a `progressed` once it moved by `step` since the last one.
    pub fn announce(&mut self, last: &mut f64, f: f64, step: f64, team: i64) {
        if (f - *last).abs() < step {
            return;
        }
        *last = f;
        self.emit(Event::new("progressed").value(f).team(team));
    }
}
