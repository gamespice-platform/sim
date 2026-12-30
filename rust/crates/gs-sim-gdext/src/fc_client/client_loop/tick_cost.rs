//! `GSSimFcTickCost`: what a tick costs, how many of them a frame may run, and how far the game is behind the clock
//! (`game/fc_tick_budget.gd`, which holds the cvars and hands them in).

use godot::prelude::*;

/// The wall time a client frame may spend on ticks.
const PHYSICS_BUDGET_SEC: f64 = 0.045;
const MIN_STEPS: i64 = 2;
const MAX_STEPS: i64 = 8;
const SMOOTHING: f64 = 0.1;
/// A tick counts at most this many times the smoothed cost.
const OUTLIER: f64 = 2.0;
const LOAD_HEADROOM: f64 = 0.8;
const MAX_LOAD_SCALE: f64 = 2.0;
const BEHIND_SCALE: f64 = 3.0;
const SHED_RISE: f64 = 0.05;
const SHED_FALL: f64 = 0.01;
const SHED_ON: f64 = 0.5;
/// Ticks a frame lasts to count as slow.
const SLOW_FRAME_TICKS: f64 = 4.0;
/// The engine refuses 0, so "no limit" is a count no frame reaches.
const UNLIMITED_STEPS: i64 = 1 << 30;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcTickCost {
    cost: f64,
    ticks: i64,
    shed: f64,
    said: bool,
}

fn clampi(v: i64, low: i64, high: i64) -> i64 {
    if v < low {
        low
    } else if v > high {
        high
    } else {
        v
    }
}

impl GSSimFcTickCost {
    fn smooth(&mut self, sec: f64) {
        self.cost = if self.cost <= 0.0 {
            sec
        } else {
            self.cost + (sec.min(self.cost * OUTLIER) - self.cost) * SMOOTHING
        };
    }

    fn behind(&mut self, behind: bool) -> f64 {
        self.shed = if behind {
            (self.shed + SHED_RISE).min(1.0)
        } else {
            (self.shed - SHED_FALL).max(0.0)
        };
        self.shed
    }

    pub(crate) fn steps(&mut self, sec: f64, max_steps: i64) -> i64 {
        self.smooth(sec);
        if self.cost <= 0.0 {
            return if max_steps > 0 { max_steps } else { MAX_STEPS };
        }
        let fit = (PHYSICS_BUDGET_SEC / self.cost).floor() as i64;
        if max_steps <= 0 {
            return fit.max(MIN_STEPS);
        }
        clampi(fit, MIN_STEPS.min(max_steps), max_steps)
    }

    pub(crate) fn load(&self, period: f64) -> f64 {
        if self.cost <= 0.0 || period <= 0.0 {
            return 1.0;
        }
        let over = (self.cost / (period * LOAD_HEADROOM)).clamp(1.0, MAX_LOAD_SCALE);
        over.max(1.0 + (BEHIND_SCALE - 1.0) * self.shed)
    }

    pub(crate) fn ticked(&mut self) {
        self.ticks += 1;
    }

    /// The shed after a frame of `frame` seconds, and whether a spell of running behind just began.
    pub(crate) fn drew(&mut self, frame: f64, period: f64, cap: i64) -> (f64, bool) {
        let behind = period > 0.0 && self.ticks >= cap && frame / period > self.ticks as f64 + 0.5;
        self.ticks = 0;
        let shed = self.behind(behind);
        let began = shed >= SHED_ON && !self.said;
        if began {
            self.said = true;
        } else if shed <= 0.0 {
            self.said = false;
        }
        (shed, began)
    }

    pub(crate) fn drew_slow(&mut self, frame: f64, period: f64) -> f64 {
        self.behind(period > 0.0 && frame > period * SLOW_FRAME_TICKS)
    }
}

#[godot_api]
impl GSSimFcTickCost {
    /// The cap for the next frame given what a tick just cost, under `fc_tick_max_steps` [param max_steps] (0: no limit).
    #[func]
    fn steps_for(&mut self, sec: f64, max_steps: i64) -> i64 {
        crate::calls::hit("GSSimFcTickCost.steps_for");
        self.steps(sec, max_steps)
    }

    /// The cap for a server's next frame: as many ticks as fit in [param budget_ms] (0: only [param limit] caps it), at
    /// most [param limit] (0: none). [param sec] 0: none ran.
    #[func]
    pub(crate) fn server_steps(&mut self, sec: f64, limit: i64, budget_ms: i64) -> i64 {
        crate::calls::hit("GSSimFcTickCost.server_steps");
        if sec > 0.0 {
            self.smooth(sec);
        }
        let limit = if limit > 0 { limit } else { UNLIMITED_STEPS };
        if budget_ms <= 0 || self.cost <= 0.0 {
            return limit;
        }
        let fit = (budget_ms as f64 * 0.001 / self.cost).floor() as i64;
        clampi(fit, MIN_STEPS.min(limit), limit)
    }

    /// The smoothed cost of one tick in seconds (0 until one ran).
    #[func]
    pub(crate) fn cost(&self) -> f64 {
        crate::calls::hit("GSSimFcTickCost.cost");
        self.cost
    }

    /// How much to stretch the bots' think periods for the cost measured so far.
    #[func]
    fn load_scale(&self, period: f64) -> f64 {
        crate::calls::hit("GSSimFcTickCost.load_scale");
        self.load(period)
    }

    /// One physics tick ran in the frame being drawn.
    #[func]
    fn note_tick(&mut self) {
        crate::calls::hit("GSSimFcTickCost.note_tick");
        self.ticked();
    }

    /// One frame was drawn after the ticks counted, under a cap of [param cap] steps: (the shed, 1 when a spell of
    /// running behind just began).
    #[func]
    fn note_frame(&mut self, frame: f64, period: f64, cap: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimFcTickCost.note_frame");
        let (shed, began) = self.drew(frame, period, cap);
        PackedFloat64Array::from([shed, f64::from(u8::from(began))])
    }

    /// One frame of a client that drops ticks on purpose: slow past four ticks' length.
    #[func]
    fn note_slow_frame(&mut self, frame: f64, period: f64) -> f64 {
        crate::calls::hit("GSSimFcTickCost.note_slow_frame");
        self.drew_slow(frame, period)
    }

    #[func]
    fn shed(&self) -> f64 {
        crate::calls::hit("GSSimFcTickCost.shed");
        self.shed
    }
}
