//! The book a course keeps of its bots: how long each ride has run, whether it ended and why, and
//! how far it got. One row per bot, judged and booked for the whole list at a time.

use super::{EVENT_GOAL, EVENT_NONE};

/// The rules every ride is judged by.
#[derive(Clone, Copy, Debug, Default)]
pub struct RideRules {
    pub start: [f32; 3],
    /// Ticks a ride may last.
    pub limit: i64,
    /// A bot this many ticks within `settle_radius` metres of one spot is stuck.
    pub settle_ticks: i64,
    pub settle_radius: f64,
    pub tick_rate: i64,
}

/// One bot's rides since the counts began.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ride {
    pub ticks: i64,
    pub rides: i64,
    pub arrived: i64,
    pub fell: i64,
    pub stuck: i64,
    pub usec: i64,
    pub worst_usec: i64,
    pub driven: i64,
    pub best: f64,
    pub far: f64,
    pub far_ride: f64,
    /// Where the bot was last seen to settle, and on which tick of the ride.
    pub anchor: Option<[f32; 3]>,
    pub anchor_tick: i64,
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f64 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    f64::from((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt())
}

impl Ride {
    /// Whether the bot at `at` has settled on one spot for too long; moves the anchor when it has not.
    pub fn wedged(&mut self, at: [f32; 3], rules: &RideRules) -> bool {
        let settled = self.anchor.map(|a| distance(at, a));
        if settled.is_none_or(|d| d > rules.settle_radius) {
            self.anchor = Some(at);
            self.anchor_tick = self.ticks;
            return false;
        }
        self.ticks - self.anchor_tick >= rules.settle_ticks
    }

    /// Whether this ride is over for a bot at `at` with the course's `event`, counted when it is.
    pub fn judge(&mut self, at: [f32; 3], event: u8, rules: &RideRules) -> bool {
        // Asked on every tick, over or not: it is what moves the anchor.
        let wedged = self.wedged(at, rules);
        self.end(event, wedged, rules)
    }

    /// [`Ride::judge`] with `wedged` already answered.
    pub fn end(&mut self, event: u8, wedged: bool, rules: &RideRules) -> bool {
        if event == EVENT_NONE && self.ticks < rules.limit && !wedged {
            return false;
        }
        match event {
            EVENT_GOAL => {
                self.arrived += 1;
                let took = self.ticks as f64 / rules.tick_rate.max(1) as f64;
                self.best = if self.best <= 0.0 {
                    took
                } else {
                    self.best.min(took)
                };
            }
            EVENT_NONE => self.stuck += 1,
            _ => self.fell += 1,
        }
        true
    }

    /// Books one command that took `spent` microseconds, for a bot at `at`.
    pub fn drove(&mut self, at: [f32; 3], spent: i64, rules: &RideRules) {
        self.usec += spent;
        self.worst_usec = self.worst_usec.max(spent);
        self.driven += 1;
        self.ticks += 1;
        let away = distance(at, rules.start);
        if away > self.far_ride {
            self.far_ride = away;
            self.far = self.far.max(away);
        }
    }
}
