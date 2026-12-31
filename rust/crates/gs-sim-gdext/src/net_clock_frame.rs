//! `GSSimNetClockFrame`: what gs-net's clock script did around its native core, one call an advance,
//! a snapshot or a lead report. The clock object keeps every number, so its reads stay script reads.

use crate::game_frame::num as number;
use crate::net_glue::int;
use crate::stock::Stock;

static CLOCK: Stock = Stock::new("gs_net_clock.gd", &["advance"]);

pub(crate) fn advance(clock: &Gd<Object>, delta: f64) -> i64 {
    if CLOCK.own(clock) != 0 || !CLOCK.extends(clock) {
        return int(&clock.clone().call("advance", &[delta.to_variant()]));
    }
    let served = int(&clock.get("_servers_in_process")) > 0;
    GSSimNetClockFrame {}.advance(clock.clone(), delta, 8, served)
}
use godot::classes::Engine;
use godot::prelude::*;

/// Bits of a row's last column.
const STATE_CHANGED: i64 = 1;
const NOTED: i64 = 2;
/// How fast the drawing takes up what re-anchoring moved, of a tick each tick.
const RECEIVE_RECOVERY: f64 = 0.2;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNetClockFrame {}

fn put(clock: &mut Gd<Object>, name: &str, value: f64) {
    clock.set(name, &value.to_variant());
}

fn put_int(clock: &mut Gd<Object>, name: &str, value: f64) {
    clock.set(name, &(value as i64).to_variant());
}

/// The clock's core, given its settings first when they changed.
fn configured(clock: &mut Gd<Object>) -> Variant {
    if clock.get("_native_stale").booleanize() {
        clock.call("_configure_native", &[]);
    }
    clock.get("_native")
}

/// Takes one call's row into the members. Returns the ticks to run.
fn take(clock: &mut Gd<Object>, row: &Variant) -> i64 {
    let Ok(row) = row.try_to::<PackedFloat64Array>() else {
        return 0;
    };
    let row = row.as_slice();
    if row.len() < 12 {
        return 0;
    }
    put_int(clock, "tick", row[1]);
    put_int(clock, "_received_tick", row[2]);
    put(clock, "_receive_slip", row[3]);
    put(clock, "_slip", row[4]);
    put(clock, "_slip_recovery", row[5]);
    put(clock, "_accumulator", row[6]);
    put(clock, "_pace", row[7]);
    put(clock, "_drift_scale", row[8]);
    put(clock, "_local_ticks", row[9]);
    put(clock, "_lead_target", row[10]);
    let changed = row[11] as i64;
    if changed & STATE_CHANGED != 0 {
        take_state(clock);
    }
    if changed & NOTED != 0 {
        let notes = clock.get("_native").call("notes", &[]);
        for i in 0..crate::net_glue::len(&notes) {
            clock.call("_log_note", &[crate::net_glue::at(&notes, i)]);
        }
    }
    row[0] as i64
}

fn take_state(clock: &mut Gd<Object>) {
    let state = clock.get("_native").call("state", &[]);
    let Ok(state) = state.try_to::<PackedFloat64Array>() else {
        return;
    };
    let state = state.as_slice();
    if state.len() < 14 {
        return;
    }
    put(clock, "_rtt_ms", state[0]);
    put(clock, "_jitter_ms", state[1]);
    put(clock, "_arrival_jitter_ms", state[2]);
    clock.set("_synced", &(state[3] != 0.0).to_variant());
    clock.set("_lead_live", &(state[4] != 0.0).to_variant());
    put_int(clock, "_snap_count", state[5]);
    put_int(clock, "_catch_up_count", state[6]);
    put_int(clock, "_floor_count", state[7]);
    put_int(clock, "_lead_reports", state[8]);
    put_int(clock, "_lead_late_reports", state[9]);
    put_int(clock, "_last_arrival_lead", state[10]);
    put(clock, "_lost_seconds", state[11]);
    put_int(clock, "_lost_count", state[12]);
    put_int(clock, "_rtt_rejected", state[13]);
}

fn move_toward(from: f64, to: f64, step: f64) -> f64 {
    if (to - from).abs() <= step {
        to
    } else if to > from {
        from + step
    } else {
        from - step
    }
}

fn fraction(asked: f64) -> f64 {
    let asked = if asked < 0.0 {
        Engine::singleton().get_physics_interpolation_fraction()
    } else {
        asked
    };
    asked.clamp(0.0, 1.0)
}

fn step_seconds(asked: f64) -> f64 {
    if asked <= 0.0 {
        let rate = Engine::singleton().get_physics_ticks_per_second().max(1);
        1.0 / f64::from(rate)
    } else {
        asked
    }
}

/// `GSNetClock.receive_slip`: below 0 (or at 0) the engine's own fraction and step.
pub(crate) fn receive_slip(clock: &Gd<Object>, physics_fraction: f64, physics_delta: f64) -> f64 {
    let slip = number(clock, "_receive_slip");
    if slip == 0.0 {
        return 0.0;
    }
    let rate = RECEIVE_RECOVERY * number(clock, "tick_rate");
    let step = rate * fraction(physics_fraction) * step_seconds(physics_delta);
    move_toward(slip, 0.0, step)
}

/// `GSNetClock.render_alpha`. Taken up within the frame as well as across frames, so the drawing is
/// continuous at every physics frame. Never more than a tick before the frame's first tick, nor a
/// tick past the extrapolation a renderer already allows past 1.
pub(crate) fn render_alpha(clock: &Gd<Object>, physics_fraction: f64, physics_delta: f64) -> f64 {
    let frac = fraction(physics_fraction);
    let slip = number(clock, "_slip");
    if slip == 0.0 {
        return frac;
    }
    let rate = number(clock, "_slip_recovery") * number(clock, "tick_rate");
    let step = rate * frac * step_seconds(physics_delta);
    (frac + move_toward(slip, 0.0, step)).clamp(-1.0, 2.0)
}

/// `GSNetClock.sync_from_server`.
pub(crate) fn sync(clock: &mut Gd<Object>, sampled: i64, rtt: f64, trace: bool, served: bool) {
    if clock.get("is_authority").booleanize() {
        return;
    }
    let row = configured(clock).call(
        "sync_from_server",
        &[
            sampled.to_variant(),
            rtt.to_variant(),
            trace.to_variant(),
            clock.get("follow_engine_time"),
            served.to_variant(),
            clock.get("tick"),
            clock.get("_received_tick"),
            clock.get("_receive_slip"),
            clock.get("_slip"),
        ],
    );
    take(clock, &row);
}

/// `GSNetClock.note_input_lead`.
pub(crate) fn lead(clock: &mut Gd<Object>, produced: i64, arrival_lead: i64) {
    if clock.get("is_authority").booleanize() {
        return;
    }
    let row = configured(clock).call(
        "note_input_lead",
        &[
            produced.to_variant(),
            arrival_lead.to_variant(),
            clock.get("tick"),
            clock.get("_received_tick"),
            clock.get("_receive_slip"),
            clock.get("_slip"),
        ],
    );
    take(clock, &row);
}

#[godot_api]
impl GSSimNetClockFrame {
    /// `GSNetClock.advance`: the ticks to run now.
    #[func]
    fn advance(&self, mut clock: Gd<Object>, delta: f64, max_ticks: i64, served: bool) -> i64 {
        crate::calls::hit("GSSimNetClockFrame.advance");
        let native = configured(&mut clock);
        let row = if clock.get("is_authority").booleanize() {
            native.call(
                "advance_authority",
                &[
                    delta.to_variant(),
                    max_ticks.to_variant(),
                    clock.get("tick"),
                ],
            )
        } else {
            native.call(
                "advance",
                &[
                    delta.to_variant(),
                    max_ticks.to_variant(),
                    clock.get("follow_engine_time"),
                    served.to_variant(),
                    clock.get("tick"),
                    clock.get("_received_tick"),
                    clock.get("_receive_slip"),
                    clock.get("_slip"),
                ],
            )
        };
        take(&mut clock, &row)
    }

    /// `GSNetClock.sync_from_server`. [param trace] is whether the log takes trace lines.
    #[func]
    fn sync(&self, mut clock: Gd<Object>, sampled: i64, rtt: f64, trace: bool, served: bool) {
        crate::calls::hit("GSSimNetClockFrame.sync");
        sync(&mut clock, sampled, rtt, trace, served);
    }

    /// `GSNetClock.note_input_lead`.
    #[func]
    fn lead(&self, mut clock: Gd<Object>, produced: i64, arrival_lead: i64) {
        crate::calls::hit("GSSimNetClockFrame.lead");
        lead(&mut clock, produced, arrival_lead);
    }

    /// `GSNetClock.note_engine_frame`; [param frame] below 0 is a moment outside a physics step.
    #[func]
    fn engine(
        &self,
        mut clock: Gd<Object>,
        frame: i64,
        wall_usec: i64,
        physics_frames: i64,
        physics_rate: i64,
        max_steps: i64,
    ) {
        crate::calls::hit("GSSimNetClockFrame.engine");
        if clock.get("is_authority").booleanize() {
            return;
        }
        let row = configured(&mut clock).call(
            "note_engine",
            &[
                frame.to_variant(),
                wall_usec.to_variant(),
                physics_frames.to_variant(),
                physics_rate.to_variant(),
                max_steps.to_variant(),
                clock.get("tick"),
                clock.get("_received_tick"),
                clock.get("_receive_slip"),
                clock.get("_slip"),
            ],
        );
        take(&mut clock, &row);
    }

    /// Takes a row of the core's into the members. Returns the ticks to run.
    #[func]
    fn take_row(&self, mut clock: Gd<Object>, row: Variant) -> i64 {
        crate::calls::hit("GSSimNetClockFrame.take_row");
        take(&mut clock, &row)
    }

    #[func]
    fn receive_slip(&self, clock: Gd<Object>, physics_fraction: f64, physics_delta: f64) -> f64 {
        crate::calls::hit("GSSimNetClockFrame.receive_slip");
        receive_slip(&clock, physics_fraction, physics_delta)
    }

    #[func]
    fn render_alpha(&self, clock: Gd<Object>, physics_fraction: f64, physics_delta: f64) -> f64 {
        crate::calls::hit("GSSimNetClockFrame.render_alpha");
        render_alpha(&clock, physics_fraction, physics_delta)
    }

    /// The newest snapshot tick a clock expects to hold now: `GSNetClock.received_tick`.
    #[func]
    fn received(&self, clock: Gd<Object>) -> i64 {
        crate::calls::hit("GSSimNetClockFrame.received");
        received(&clock)
    }
}

pub(crate) fn received(clock: &Gd<Object>) -> i64 {
    if clock.get("is_authority").booleanize() {
        int(&clock.get("tick"))
    } else {
        int(&clock.get("_received_tick"))
    }
}

/// Whether prediction may run: `GSNetClock.is_synced`.
pub(crate) fn synced(clock: &Gd<Object>) -> bool {
    clock.get("is_authority").booleanize() || clock.get("_synced").booleanize()
}

/// The tick an input sent now is for: `GSNetClock.input_tick`.
pub(crate) fn input_tick(clock: &Gd<Object>) -> i64 {
    int(&clock.get("tick"))
}

/// The length of a tick in seconds: `GSNetClock.tick_duration`.
pub(crate) fn tick_duration(clock: &Gd<Object>) -> f64 {
    1.0 / int(&clock.get("tick_rate")).max(1) as f64
}
