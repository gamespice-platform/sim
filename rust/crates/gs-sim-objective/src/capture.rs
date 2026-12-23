//! `GSObjectiveCapture`.

use gs_sim_math::clampf;

use crate::{Base, Ctx, Def, Event, People, Phase};

/// The harmonic sum of `cappers`: what that many take off a capture's clock a tick.
pub fn rate_for(cappers: i64) -> f64 {
    let mut sum = 0.0;
    for i in 1..=cappers {
        sum += 1.0 / i as f64;
    }
    sum
}

#[derive(Clone, Debug)]
pub struct Capture {
    pub remaining: f64,
    pub total: f64,
    pub capturing_team: i64,
    pub blocked: bool,
    pub(crate) attempt: i64,
    pub(crate) block_credit: Vec<(i64, i64)>,
    pub(crate) recovery_until: i64,
    pub(crate) last_fraction: f64,
}

impl Capture {
    pub fn new(def: &Def) -> Self {
        let total = def.capture_ticks.max(1) as f64;
        Self {
            remaining: total,
            total,
            capturing_team: 0,
            blocked: false,
            attempt: 0,
            block_credit: Vec::new(),
            recovery_until: 0,
            last_fraction: -1.0,
        }
    }

    pub fn progress(&self) -> f64 {
        if self.capturing_team <= 0 {
            return 0.0;
        }
        let total = if self.total > 1.0 { self.total } else { 1.0 };
        clampf(1.0 - self.remaining / total, 0.0, 1.0)
    }

    /// As the script's `_reset`, which keeps the attempt count.
    pub fn reset(&mut self) {
        self.capturing_team = 0;
        self.remaining = self.total;
        self.blocked = false;
        self.block_credit.clear();
        self.recovery_until = 0;
        self.last_fraction = -1.0;
    }

    pub(crate) fn not_live(&mut self, base: &mut Base, cx: &mut Ctx) {
        if self.capturing_team > 0 {
            self.abandon(base, cx, "not_live", 0);
        }
    }

    pub(crate) fn advance(&mut self, base: &mut Base, people: People, cx: &mut Ctx) {
        let area = cx.def.area.unwrap_or_default();
        let counts = people.counts_in(&area, &cx.def.capturable_by);
        let mut teams_present = 0;
        let mut zone = None;
        for c in &counts {
            if c.cappers > 0 || c.blockers > 0 {
                teams_present += 1;
                zone = Some(*c);
            }
        }
        if teams_present != 1 {
            zone = None;
        }
        if self.capturing_team <= 0 {
            self.maybe_start(base, &counts, teams_present, cx);
            self.announce(cx);
            return;
        }
        if teams_present > 1 {
            self.contest(base, &counts, cx);
            self.announce(cx);
            return;
        }
        if self.blocked {
            self.blocked = false;
            base.phase = Phase::Active;
        }
        match zone {
            Some(c) if c.team == self.capturing_team => self.remaining -= rate_for(c.cappers),
            Some(c) if base.owner == 0 && c.team > 0 => self.remaining += rate_for(c.cappers),
            _ => self.remaining += cx.rules.decay_per_tick(self.total),
        }
        if self.remaining <= 0.0 {
            let by = counts
                .iter()
                .find(|c| c.team == self.capturing_team)
                .and_then(|c| c.first);
            let team = self.capturing_team;
            self.capturing_team = 0;
            self.remaining = self.total;
            base.owner = team;
            self.last_fraction = -1.0;
            if cx.def.wins_round {
                cx.complete(base, team, by, false);
            } else {
                base.phase = Phase::Idle;
                cx.emit(Event::new("completed").team(team).by(by));
            }
            return;
        }
        if self.remaining >= self.total {
            let recovery = cx.rules.capture_recovery_ticks;
            self.abandon(base, cx, "decayed", recovery);
        }
        self.announce(cx);
    }

    fn maybe_start(
        &mut self,
        base: &mut Base,
        counts: &[crate::Count],
        teams_present: i64,
        cx: &mut Ctx,
    ) {
        if base.locked || teams_present > 1 {
            return;
        }
        if self.recovery_until > 0 && base.tick < self.recovery_until {
            return;
        }
        let def = cx.def;
        for c in counts {
            if c.team == base.owner || !cx.team_allowed(c.team) || c.cappers <= 0 {
                continue;
            }
            if c.cappers < def.capture_required_to_start {
                continue;
            }
            if !def.capture_scales_with_players && c.cappers < def.capture_required {
                continue;
            }
            self.capturing_team = c.team;
            self.attempt += 1;
            let quoted = def.capture_ticks.max(1) as f64;
            self.total = if def.capture_scales_with_players {
                quoted * rate_for(def.capture_required)
            } else {
                quoted
            };
            self.remaining = self.total;
            self.blocked = false;
            base.phase = Phase::Active;
            self.last_fraction = -1.0;
            cx.emit(Event::new("started").team(c.team).by(c.first));
            return;
        }
    }

    fn contest(&mut self, base: &mut Base, counts: &[crate::Count], cx: &mut Ctx) {
        if !self.blocked {
            self.blocked = true;
            base.phase = Phase::Contested;
            cx.emit(
                Event::new("interrupted")
                    .team(self.capturing_team)
                    .why("contested"),
            );
        }
        if self.progress() >= cx.rules.block_credit_fraction {
            for c in counts {
                let Some(first) = c.first else { continue };
                if c.team == self.capturing_team {
                    continue;
                }
                match self.block_credit.iter_mut().find(|b| b.0 == first) {
                    Some(b) if b.1 == self.attempt => continue,
                    Some(b) => b.1 = self.attempt,
                    None => self.block_credit.push((first, self.attempt)),
                }
                cx.emit(Event::new("blocked").by(Some(first)).team(c.team));
                break;
            }
        }
        if cx.rules.block_style == 0 {
            let recovery = cx.rules.capture_recovery_ticks;
            self.abandon(base, cx, "blocked", recovery);
        }
    }

    /// The script's `_break`.
    fn abandon(&mut self, base: &mut Base, cx: &mut Ctx, reason: &'static str, recovery: i64) {
        let team = self.capturing_team;
        self.capturing_team = 0;
        self.remaining = self.total;
        self.blocked = false;
        base.phase = Phase::Idle;
        self.last_fraction = -1.0;
        if recovery > 0 {
            self.recovery_until = base.tick + recovery;
        }
        if team > 0 {
            cx.emit(Event::new("interrupted").team(team).why(reason));
        }
    }

    fn announce(&mut self, cx: &mut Ctx) {
        let f = self.progress();
        cx.announce(&mut self.last_fraction, f, 0.005, self.capturing_team);
    }
}
