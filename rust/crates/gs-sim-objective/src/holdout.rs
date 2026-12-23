//! `GSObjectiveHoldout`.

use gs_sim_math::clampf;

use crate::{Base, Ctx, Def, Event, People, Phase};

#[derive(Clone, Debug)]
pub struct Holdout {
    /// Team and ticks left, in the order the teams first ran (which decides a tie for the leader).
    pub clocks: Vec<(i64, i64)>,
    pub leader: i64,
    pub(crate) last_fraction: f64,
}

impl Holdout {
    pub fn new(def: &Def) -> Self {
        let mut clocks = Vec::new();
        if def.initial_team > 0 {
            clocks.push((def.initial_team, def.holdout_ticks));
        }
        Self {
            clocks,
            leader: 0,
            last_fraction: -1.0,
        }
    }

    pub fn reset(&mut self, def: &Def) {
        *self = Self::new(def);
    }

    pub fn remaining_for(&self, def: &Def, team: i64) -> i64 {
        self.clocks
            .iter()
            .find(|c| c.0 == team)
            .map_or(def.holdout_ticks, |c| c.1)
    }

    /// The furthest clock, and whose it is.
    fn best(&self, def: &Def) -> (f64, i64) {
        let (mut best, mut who) = (0.0, 0);
        for &(team, left) in &self.clocks {
            let f = clampf(1.0 - left as f64 / def.holdout_ticks as f64, 0.0, 1.0);
            if f > best {
                best = f;
                who = team;
            }
        }
        (best, who)
    }

    /// As the script's, which also notes the leader.
    pub fn progress(&mut self, def: &Def) -> f64 {
        if def.holdout_ticks <= 0 {
            return 0.0;
        }
        let (best, who) = self.best(def);
        self.leader = who;
        best
    }

    fn running(&self, base: &Base, linked: Option<i64>, people: People, cx: &Ctx) -> Vec<i64> {
        let def = cx.def;
        if base.locked {
            return Vec::new();
        }
        let owner = match linked {
            Some(o) if def.holdout_has_owner_of => o,
            _ => base.owner,
        };
        let area = def.area.unwrap_or_default();
        if def.holdout_all_teams {
            return people
                .counts_in(&area, &def.capturable_by)
                .iter()
                .filter(|c| c.cappers > 0)
                .map(|c| c.team)
                .collect();
        }
        if owner <= 0 {
            return Vec::new();
        }
        if !def.holdout_requires_presence {
            return vec![owner];
        }
        let here = people.counts_in(&area, &[owner]);
        if here.iter().any(|c| c.team == owner && c.cappers > 0) {
            vec![owner]
        } else {
            Vec::new()
        }
    }

    pub(crate) fn advance(
        &mut self,
        base: &mut Base,
        linked: Option<i64>,
        people: People,
        cx: &mut Ctx,
    ) {
        let running = self.running(base, linked, people, cx);
        if running.is_empty() {
            if base.phase == Phase::Active {
                base.phase = Phase::Idle;
                cx.emit(Event::new("interrupted").team(self.leader).why("stopped"));
            }
            return;
        }
        if base.phase != Phase::Active {
            base.phase = Phase::Active;
            cx.emit(Event::new("started").team(running[0]));
        }
        for team in running {
            let left = self.remaining_for(cx.def, team) - 1;
            self.set(team, left);
            if left <= 0 {
                self.set(team, 0);
                let by = cx.def.area.and_then(|a| people.nearest(a.centre, team));
                cx.complete(base, team, by, false);
                return;
            }
        }
        let f = self.progress(cx.def);
        cx.announce(&mut self.last_fraction, f, 0.002, self.leader);
    }

    pub fn set(&mut self, team: i64, left: i64) {
        match self.clocks.iter_mut().find(|c| c.0 == team) {
            Some(c) => c.1 = left,
            None => self.clocks.push((team, left)),
        }
    }
}
