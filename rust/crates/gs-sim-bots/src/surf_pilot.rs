//! gs-bot's surf pilot (`GSBotSurfPilot.action`), one tick of one ride: the forecast it keeps and
//! extends, the veto when that forecast falls, and the action held afterwards. What a simulated
//! tick is belongs to the caller ([`Rider`]); this decides which ticks to simulate and what their
//! ends mean, step for step as the script does.

use crate::Vec3;
use crate::surf_ahead::{GOAL, NONE};

/// Steps a whole veto is about: how late a spread one answers.
const VETO_STEPS: i64 = 2000;
/// Metres a ride may be off its forecast; ten times as many metres a second.
const FORECAST_SLACK: f64 = 0.01;
/// Ticks between two forecasts of a ride that keeps leaving them.
const RESYNC_GAP: i64 = 16;
/// Forecast ticks behind the ride before they are dropped.
const PAST: usize = 512;

/// Where a forecast tick left the ride.
pub type Point = (Vec3, Vec3);

/// The ridden state, and rides simulated from copies of it.
pub trait Rider {
    type State: Clone;
    /// A copy of the ridden state.
    fn copy(&mut self) -> Self::State;
    /// Rides `s` on for at least one tick and at most `ticks`, `first` held for the next `held`
    /// of them (negative: none), then the policy. The ticks it ran and the last one's event.
    fn run(
        &mut self,
        s: &mut Self::State,
        ticks: i64,
        hold: (i64, i64),
        path: Option<&mut Vec<Point>>,
    ) -> (i64, i64);
    /// What a future that survived is worth.
    fn score(&mut self, s: &Self::State) -> f64;
    /// What the nearest remembered ride did in the ridden state.
    fn policy(&mut self) -> i64;
    /// The entry to track from (`following`, moved on): its action and the entry `ahead` ticks
    /// later on the same ride. `None` with nothing remembered.
    fn aim(&mut self, _following: &mut i64, _ahead: i64) -> Option<(i64, i64)> {
        None
    }
    /// The squared distance of `s` from entry `target`.
    fn off(&mut self, _s: &Self::State, _target: i64) -> f64 {
        f64::INFINITY
    }
}

/// How far a pilot looks and how much of it a tick may simulate (0: all of it).
#[derive(Debug, Clone, Copy)]
pub struct Rules {
    pub horizon: i64,
    pub check_every: i64,
    pub forecast_budget: i64,
    pub veto_budget: i64,
    pub actions: i64,
    /// Whether the forecast is kept and extended, rather than made anew every check.
    pub rolling: bool,
    /// Ticks an action is tracked for; 0: the policy's action, no tracking.
    pub track_every: i64,
}

/// The ridden state, as far as the pilot itself looks at it.
#[derive(Debug, Clone, Copy)]
pub struct Now {
    pub position: Vec3,
    pub velocity: Vec3,
    pub grounded: bool,
}

/// What a pilot has done so far; the script's counters of the same names.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Tally {
    pub checks: i64,
    pub vetoes: i64,
    pub hopeless: i64,
    pub resyncs: i64,
    pub lookahead_ticks: i64,
    pub veto_ticks: i64,
}

/// A veto under way: the state it began from, the action being tried and the best so far.
struct Veto<S> {
    start: S,
    action: i64,
    future: Option<S>,
    ran: i64,
    best: i64,
    best_score: f64,
    longest: i64,
    longest_ran: f64,
}

pub struct Pilot<S> {
    pub tally: Tally,
    hold: i64,
    hold_left: i64,
    tick: i64,
    cooldown: i64,
    hopeless_streak: i64,
    path: Vec<Point>,
    head: usize,
    /// The forecast's far end, its hold and what it came to.
    end: Option<S>,
    end_hold: i64,
    end_hold_left: i64,
    end_event: i64,
    forecast_tick: i64,
    forecast_left: i64,
    veto: Option<Veto<S>>,
    tracked: i64,
    tracked_left: i64,
    following: i64,
}

impl<S> Default for Pilot<S> {
    fn default() -> Self {
        Self {
            tally: Tally::default(),
            hold: -1,
            hold_left: 0,
            tick: 0,
            cooldown: 0,
            hopeless_streak: 0,
            path: Vec::new(),
            head: 0,
            end: None,
            end_hold: -1,
            end_hold_left: 0,
            end_event: NONE,
            forecast_tick: -1000,
            forecast_left: 0,
            veto: None,
            tracked: -1,
            tracked_left: 0,
            following: -1,
        }
    }
}

fn distance(a: Vec3, b: Vec3) -> f64 {
    let (x, y, z) = (a.x - b.x, a.y - b.y, a.z - b.z);
    (x * x + y * y + z * z).sqrt() as f64
}

impl<S: Clone> Pilot<S> {
    /// This tick's action. Called once a tick, in order.
    pub fn action<R: Rider<State = S>>(&mut self, r: &mut R, rules: &Rules, now: Now) -> i64 {
        if self.veto.is_some() {
            self.run_veto(r, rules);
            if self.veto.is_none() && rules.rolling {
                self.forecast(r, rules, self.hold, self.hold_left);
            }
        } else if rules.horizon > 0 {
            if rules.rolling && rules.track_every <= 0 {
                self.keep_forecast(r, rules, now);
            } else if self.hold_left <= 0 && self.tick % rules.check_every.max(1) == 0 {
                self.check(r, rules);
            }
        }
        self.tick += 1;
        self.cooldown -= (self.cooldown > 0) as i64;
        if self.hold_left > 0 {
            self.hold_left -= 1;
            return self.hold;
        }
        if rules.track_every > 0 {
            if self.tracked_left <= 0 {
                self.tracked = self.track(r, rules);
                self.tracked_left = rules.track_every;
            }
            self.tracked_left -= 1;
            return self.tracked;
        }
        r.policy()
    }

    /// Vetoes when the policy's own future falls.
    fn check<R: Rider<State = S>>(&mut self, r: &mut R, rules: &Rules) {
        self.tally.checks += 1;
        let mut s = r.copy();
        let mut t = 0;
        while t < rules.horizon {
            let (ran, event) = r.run(&mut s, rules.horizon - t, (-1, 0), None);
            t += ran;
            self.tally.lookahead_ticks += ran;
            if event == GOAL {
                return;
            }
            if event != NONE {
                self.begin_veto(r, rules);
                return;
            }
        }
    }

    /// The action whose future ends nearest where the followed ride was that many ticks later.
    /// One that reaches the goal wins; one that falls is not chosen while another does not.
    fn track<R: Rider<State = S>>(&mut self, r: &mut R, rules: &Rules) -> i64 {
        let Some((mut best, target)) = r.aim(&mut self.following, rules.track_every) else {
            return 0;
        };
        let mut best_off = f64::INFINITY;
        for action in 0..rules.actions {
            let mut s = r.copy();
            let (mut t, mut event) = (0, NONE);
            while t < rules.track_every && event == NONE {
                let left = rules.track_every - t;
                let (ran, ended) = r.run(&mut s, left, (action, left), None);
                t += ran;
                event = ended;
            }
            if event == GOAL {
                return action;
            }
            if event != NONE {
                continue;
            }
            let off = r.off(&s, target);
            if off < best_off {
                best_off = off;
                best = action;
            }
        }
        best
    }

    /// The rolling veto: follows the forecast while the ride is on it, adds a tick at its far end,
    /// and vetoes when that end falls.
    fn keep_forecast<R: Rider<State = S>>(&mut self, r: &mut R, rules: &Rules, now: Now) {
        if self.forecast_left > 0 {
            // The ride moves on while the forecast catches up; the head follows it.
            self.head += 1;
            self.run_forecast(r, rules);
            if self.forecast_left == 0 {
                self.judge(r, rules);
            }
            return;
        }
        let kept = self.end.is_some();
        let mut on_it = false;
        if let Some((p, v)) = self.path.get(self.head).filter(|_| kept) {
            on_it = distance(now.position, *p) <= FORECAST_SLACK
                && distance(now.velocity, *v) <= FORECAST_SLACK * 10.0;
            self.head += 1;
        }
        if !on_it {
            self.tally.resyncs += (kept && self.tick > 0) as i64;
            if kept && (self.cooldown > 0 || self.tick - self.forecast_tick < RESYNC_GAP) {
                return;
            }
            if now.grounded {
                // Walking to the ramp: nothing to fall from yet.
                self.drop_forecast();
                return;
            }
            let hold = if self.hold_left > 0 { self.hold } else { -1 };
            self.forecast(r, rules, hold, self.hold_left);
            if self.forecast_left == 0 {
                self.judge(r, rules);
            }
            return;
        }
        if self.end_event == NONE {
            let hold = (self.end_hold, self.end_hold_left);
            if let Some(end) = &mut self.end {
                let (ran, event) = r.run(end, 1, hold, Some(&mut self.path));
                self.tally.lookahead_ticks += ran;
                self.end_event = event;
            }
            self.end_hold_left = (self.end_hold_left - 1).max(0);
            if self.head > PAST {
                self.path.drain(..self.head.min(self.path.len()));
                self.head = 0;
            }
        }
        self.judge(r, rules);
    }

    /// A fresh forecast from the ridden state, `first` held for `held` ticks.
    fn forecast<R: Rider<State = S>>(&mut self, r: &mut R, rules: &Rules, first: i64, held: i64) {
        self.tally.checks += 1;
        self.forecast_tick = self.tick;
        self.drop_forecast();
        self.end = Some(r.copy());
        self.end_hold = first;
        self.end_hold_left = if first >= 0 { held } else { 0 };
        self.forecast_left = rules.horizon;
        self.run_forecast(r, rules);
    }

    fn run_forecast<R: Rider<State = S>>(&mut self, r: &mut R, rules: &Rules) {
        let mut n = match rules.forecast_budget {
            budget if budget > 0 => budget,
            _ => self.forecast_left,
        };
        let Some(end) = &mut self.end else {
            self.forecast_left = 0;
            return;
        };
        while self.forecast_left > 0 && n > 0 {
            let hold = (self.end_hold, self.end_hold_left);
            let ticks = n.min(self.forecast_left);
            let (ran, event) = r.run(end, ticks, hold, Some(&mut self.path));
            n -= ran;
            self.forecast_left -= ran;
            self.end_hold_left = (self.end_hold_left - ran).max(0);
            self.end_event = event;
            self.tally.lookahead_ticks += ran;
            if event != NONE {
                self.forecast_left = 0;
            }
        }
    }

    /// Vetoes when the forecast ends in a fall, then forecasts again from the veto's action.
    fn judge<R: Rider<State = S>>(&mut self, r: &mut R, rules: &Rules) {
        if self.end_event == NONE || self.end_event == GOAL || self.cooldown > 0 {
            return;
        }
        self.begin_veto(r, rules);
        if self.veto.is_none() {
            self.forecast(r, rules, self.hold, self.hold_left);
        }
    }

    fn begin_veto<R: Rider<State = S>>(&mut self, r: &mut R, rules: &Rules) {
        self.tally.vetoes += 1;
        let mut start = r.copy();
        if rules.veto_budget > 0 {
            // A spread veto answers late, so it starts that many ticks ahead.
            let late = VETO_STEPS as f64 / rules.veto_budget as f64;
            let late = (late.ceil() as i64).min(rules.check_every);
            let mut i = 0;
            while i < late {
                let (ran, event) =
                    r.run(&mut start, late - i, (self.hold, self.hold_left - i), None);
                i += ran;
                if event != NONE {
                    break;
                }
            }
        }
        self.veto = Some(Veto {
            start,
            action: 0,
            future: None,
            ran: 0,
            best: -1,
            best_score: f64::NEG_INFINITY,
            longest: -1,
            longest_ran: -1.0,
        });
        self.run_veto(r, rules);
    }

    /// Runs the veto's next steps: every action's future in turn.
    fn run_veto<R: Rider<State = S>>(&mut self, r: &mut R, rules: &Rules) {
        let Some(mut v) = self.veto.take() else {
            return;
        };
        let mut n = match rules.veto_budget {
            budget if budget > 0 => budget,
            _ => 1 << 30,
        };
        while v.action < rules.actions && n > 0 {
            let mut s = v.future.take().unwrap_or_else(|| {
                v.ran = 0;
                v.start.clone()
            });
            // At least one tick even at the horizon, as a step at a time always ran.
            let ticks = (rules.horizon - v.ran).min(n).max(1);
            let hold = (v.action, rules.check_every - v.ran);
            let (ran, event) = r.run(&mut s, ticks, hold, None);
            self.tally.veto_ticks += ran;
            n -= ran;
            v.ran += ran;
            if event == GOAL || (event == NONE && v.ran >= rules.horizon) {
                let score = if event == GOAL {
                    f64::INFINITY
                } else {
                    r.score(&s)
                };
                if score > v.best_score {
                    v.best_score = score;
                    v.best = v.action;
                }
            } else if event != NONE {
                let lasted = (v.ran - 1) as f64;
                if lasted > v.longest_ran {
                    v.longest_ran = lasted;
                    v.longest = v.action;
                }
            } else {
                v.future = Some(s);
                continue;
            }
            v.action += 1;
            if v.best_score == f64::INFINITY {
                v.action = rules.actions; // nothing scores higher
            }
        }
        if v.action < rules.actions {
            self.veto = Some(v);
            return;
        }
        let mut best = v.best;
        if best < 0 {
            // No way out in sight: the action that puts the fall off the longest.
            self.tally.hopeless += 1;
            self.hopeless_streak += 1;
            best = v.longest;
        } else {
            self.hopeless_streak = 0;
        }
        if best >= 0 {
            self.hold = best;
            self.hold_left = rules.check_every;
            self.tracked_left = 0;
        }
        // A doomed ride waits longer before it looks for a way out again.
        self.cooldown = rules.check_every * (1 << self.hopeless_streak.min(3));
    }

    fn drop_forecast(&mut self) {
        self.path.clear();
        self.head = 0;
        self.end = None;
        self.end_event = NONE;
        self.end_hold_left = 0;
        self.forecast_left = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surf_ahead::PIT;

    const RULES: Rules = Rules {
        horizon: 20,
        check_every: 4,
        forecast_budget: 0,
        veto_budget: 0,
        actions: 3,
        rolling: true,
        track_every: 0,
    };

    /// A line: action 1 goes right, 2 left, 0 straight on; it falls at x over 30 and arrives at
    /// `goal`. The policy always goes right.
    struct Line {
        x: f32,
        goal: f32,
        longest_call: i64,
    }

    fn step(x: &mut f32, action: i64) {
        *x += match action {
            1 => 1.0,
            2 => -1.0,
            _ => 0.0,
        };
    }

    impl Rider for Line {
        type State = f32;
        fn copy(&mut self) -> f32 {
            self.x
        }
        fn run(
            &mut self,
            s: &mut f32,
            ticks: i64,
            hold: (i64, i64),
            mut path: Option<&mut Vec<Point>>,
        ) -> (i64, i64) {
            assert!(ticks > 0);
            self.longest_call = self.longest_call.max(ticks);
            for i in 0..ticks {
                step(s, if hold.0 >= 0 && i < hold.1 { hold.0 } else { 1 });
                if let Some(path) = &mut path {
                    path.push((Vec3::new(*s, 0.0, 0.0), Vec3::default()));
                }
                if *s > 30.0 {
                    return (i + 1, PIT);
                }
                if *s <= self.goal {
                    return (i + 1, GOAL);
                }
            }
            (ticks, NONE)
        }
        fn score(&mut self, s: &f32) -> f64 {
            -*s as f64
        }
        fn policy(&mut self) -> i64 {
            1
        }
    }

    fn ride(rules: &Rules, goal: f32, ticks: usize) -> (Line, Pilot<f32>, Vec<i64>) {
        let (mut line, mut pilot) = (
            Line {
                x: 0.0,
                goal,
                longest_call: 0,
            },
            Pilot::default(),
        );
        let mut actions = Vec::new();
        for _ in 0..ticks {
            let now = Now {
                position: Vec3::new(line.x, 0.0, 0.0),
                velocity: Vec3::default(),
                grounded: false,
            };
            let action = pilot.action(&mut line, rules, now);
            step(&mut line.x, action);
            actions.push(action);
        }
        (line, pilot, actions)
    }

    #[test]
    fn follows_the_policy_and_keeps_its_forecast() {
        let (_, pilot, actions) = ride(&RULES, -99.0, 10);
        assert!(actions.iter().all(|a| *a == 1));
        assert_eq!(pilot.tally.checks, 1);
        assert_eq!(pilot.tally.resyncs, 0);
        assert_eq!(pilot.tally.lookahead_ticks, 20 + 9);
    }

    #[test]
    fn turns_away_from_a_fall_for_good() {
        let (line, pilot, actions) = ride(&RULES, -99.0, 400);
        assert!(line.x <= 30.0, "fell at {}", line.x);
        assert!(pilot.tally.vetoes > 1);
        let at = actions.iter().position(|a| *a != 1).unwrap();
        assert_eq!(actions[at..at + 4], [2; 4], "held for check_every ticks");
    }

    #[test]
    fn budgets_spread_the_work() {
        let rules = Rules {
            forecast_budget: 3,
            veto_budget: 5,
            ..RULES
        };
        let (line, pilot, _) = ride(&rules, -99.0, 400);
        assert_eq!(line.longest_call, 5);
        assert!(pilot.tally.vetoes > 1);
    }

    #[test]
    fn a_hopeless_veto_waits_longer() {
        let mut line = Line {
            x: 29.0,
            goal: -99.0,
            longest_call: 0,
        };
        let rules = Rules {
            horizon: 60,
            ..RULES
        };
        let now = Now {
            position: Vec3::new(29.0, 0.0, 0.0),
            velocity: Vec3::default(),
            grounded: false,
        };
        let mut pilot = Pilot::default();
        assert_eq!(pilot.action(&mut line, &rules, now), 2, "lasts the longest");
        assert_eq!(pilot.tally.hopeless, 1);
        assert_eq!(pilot.cooldown, 7);
    }

    #[test]
    fn walking_needs_no_forecast() {
        let mut line = Line {
            x: 0.0,
            goal: -99.0,
            longest_call: 0,
        };
        let now = Now {
            position: Vec3::default(),
            velocity: Vec3::default(),
            grounded: true,
        };
        let mut pilot = Pilot::default();
        assert_eq!(pilot.action(&mut line, &RULES, now), 1);
        assert_eq!(pilot.tally, Tally::default());
    }
}
