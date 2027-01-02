//! `GSRandomSchedule`: whether an event falls on a tick, a pure function of the tick, the last event's and the
//! schedule's settings. A caller asks every tick.

use godot::prelude::*;

use crate::game_frame::num;
use crate::stock::Stock;

type Obj = Gd<Object>;

static SCHEDULE: Stock = Stock::new("gs_random_schedule.gd", &["probability_at"]);

fn probability(schedule: &Obj, since: i64) -> f64 {
    let mean = num(schedule, "mean_interval_ticks");
    if mean <= 0.0 {
        return 0.0;
    }
    let gap = num(schedule, "min_gap_ticks");
    let ramp = num(schedule, "ramp_ticks");
    // The floor and ramp remove time, so the raw rate must exceed 1/mean for the mean to come out right; else the
    // interval is mean + min_gap + ramp/2.
    let target = mean / num(schedule, "rate_scale").max(0.0001) - (gap + ramp * 0.5);
    let mut p = 1.0 / target.max(1.0);
    if ramp > 0.0 {
        p *= ((since as f64 - gap) / ramp).clamp(0.0, 1.0);
    }
    p.clamp(0.0, 1.0)
}

#[derive(GodotClass)]
#[class(no_init, base = RefCounted)]
pub struct GSSimRandomSchedule {}

#[godot_api]
impl GSSimRandomSchedule {
    /// Whether `schedule` fires on `tick`, given the last event at `last_tick` (negative: none yet).
    #[func]
    fn fires_at(schedule: Obj, stream: Option<Obj>, tick: i64, last_tick: i64) -> bool {
        crate::calls::hit("GSSimRandomSchedule.fires_at");
        let Some(mut stream) = stream else {
            return false;
        };
        let setting = |name: &str| num(&schedule, name);
        if setting("mean_interval_ticks") <= 0.0 || setting("rate_scale") <= 0.0 {
            return false;
        }
        let since = tick - last_tick.max(0);
        if since < setting("min_gap_ticks") as i64 {
            return false;
        }
        let most = setting("max_gap_ticks") as i64;
        if most > 0 && since >= most {
            return true;
        }
        let p = if SCHEDULE.own(&schedule) != 0 {
            let said = schedule
                .clone()
                .call("probability_at", &[since.to_variant()]);
            crate::game_frame::float(&said)
        } else {
            probability(&schedule, since)
        };
        // Indexed by the tick rather than by a counter, which is what makes this pure. Two schedules sharing a stream
        // answer the same on the same tick; a caller with several gives each its own child stream.
        p > 0.0
            && stream
                .call("chance_at", &[tick.to_variant(), p.to_variant()])
                .booleanize()
    }

    /// The per-tick probability `since` ticks after the last event.
    #[func]
    fn probability_at(schedule: Obj, since: i64) -> f64 {
        crate::calls::hit("GSSimRandomSchedule.probability_at");
        probability(&schedule, since)
    }
}
