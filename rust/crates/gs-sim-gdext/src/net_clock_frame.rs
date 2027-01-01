//! `GSSimNetClockFrame`: what gs-net's clock script did around its native core, one call an advance,
//! a snapshot or a lead report. The clock object keeps every number, so its reads stay script reads.

use crate::game_frame::num as number;
use crate::net_clock::GSSimNetClock;
use crate::net_glue::int;
use crate::stock::Stock;

static CLOCK: Stock = Stock::new("gs_net_clock.gd", &["advance"]);

pub(crate) fn served(clock: &Gd<Object>) -> bool {
    clock
        .get_script()
        .is_some_and(|script| int(&script.get("_servers_in_process")) > 0)
}

pub(crate) fn advance(clock: &Gd<Object>, delta: f64) -> i64 {
    if CLOCK.own(clock) != 0 || !CLOCK.extends(clock) {
        return int(&clock.clone().call("advance", &[delta.to_variant()]));
    }
    let served = served(clock);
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
pub(crate) fn configured(clock: &mut Gd<Object>) -> Option<Gd<GSSimNetClock>> {
    let mut native = clock.get("_native").try_to::<Gd<GSSimNetClock>>().ok()?;
    if clock.get("_native_stale").booleanize() {
        native.bind_mut().configure(
            int(&clock.get("tick_rate")),
            int(&clock.get("input_margin_ticks")),
            clock.get("adaptive_margin").booleanize(),
            int(&clock.get("lead_slack_ticks")),
            clock.get("pace_hold").booleanize(),
        );
        clock.set("_native_stale", &false.to_variant());
    }
    Some(native)
}

pub(crate) fn advance_row(
    clock: &mut Gd<Object>,
    delta: f64,
    max_ticks: i64,
    served: bool,
) -> PackedFloat64Array {
    let Some(mut native) = configured(clock) else {
        return PackedFloat64Array::new();
    };
    let mut native = native.bind_mut();
    let tick = int(&clock.get("tick"));
    if clock.get("is_authority").booleanize() {
        return native.advance_authority(delta, max_ticks, tick);
    }
    native.advance(
        delta,
        max_ticks,
        clock.get("follow_engine_time").booleanize(),
        served,
        tick,
        int(&clock.get("_received_tick")),
        number(clock, "_receive_slip"),
        number(clock, "_slip"),
    )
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
        if let Some(mut native) = configured(clock) {
            let notes = native.bind_mut().notes();
            for note in notes.iter_shared() {
                log_note(clock, note.as_slice());
            }
        }
    }
    row[0] as i64
}

fn take_state(clock: &mut Gd<Object>) {
    let Some(mut native) = configured(clock) else {
        return;
    };
    let state = native.bind_mut().state();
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

/// The log's channel threshold is checked before collecting the fields for a note.
fn log_note(clock: &Gd<Object>, note: &[f64]) {
    if note.len() < 14 {
        return;
    }
    let Some(mut log) = crate::game_frame::obj(clock, "_net_log") else {
        return;
    };
    let (method, level, text) = match note[0] as i64 {
        0 => ("debug", 1, "dropped ticks to avoid a catch-up spiral"),
        1 => (
            "debug",
            1,
            "the engine dropped time; local time follows the wall clock",
        ),
        2 => ("trace", 0, "snapshot sampled"),
        3 => ("info", 2, "clock synced"),
        4 | 7 => ("warn", 3, "clock snapped; predicted state is stale"),
        5 => (
            "debug",
            1,
            "clock caught up; it had fallen behind the server",
        ),
        6 => ("debug", 1, "clock caught up; it was behind the server"),
        8 => ("debug", 1, "clock caught up to the reported lead"),
        9 => ("info", 2, "clock follows the server's pace"),
        10 => ("info", 2, "input lead follows the server's reports"),
        11 => ("debug", 1, "round trip held; a stall explains it"),
        _ => return,
    };
    let channel = "net.clock";
    let threshold = log
        .get("_channel_levels")
        .try_to::<VarDictionary>()
        .ok()
        .and_then(|levels| levels.get(channel))
        .unwrap_or_else(|| log.get("_level"));
    if int(&threshold) > level {
        return;
    }
    let (a, b, c) = (note[10], note[11], note[12]);
    let rounded = |value: f64, step: f64| (value / step + 0.5).floor() * step;
    let mut fields = VarDictionary::new();
    if matches!(note[0] as i64, 2 | 4 | 6 | 7 | 9 | 10) {
        fields.set("tick", note[1] as i64);
        fields.set("received", note[2] as i64);
        fields.set("local", rounded(note[3], 0.1));
        fields.set("rtt", rounded(note[4], 0.1));
        fields.set("jitter", rounded(note[5], 0.1));
        fields.set("one_way", note[6] as i64);
        fields.set("target_lead", note[7] as i64);
        fields.set("reported", rounded(note[8], 0.1));
        fields.set("live", note[9] != 0.0);
    }
    match note[0] as i64 {
        0 => fields.set("ticks", a as i64),
        1 => {
            fields.set("seconds", rounded(a, 0.001));
            fields.set("ticks", rounded(b, 0.1));
            fields.set("tick", note[1] as i64);
            fields.set("received", note[2] as i64);
            fields.set("synced", c != 0.0);
        }
        2 => {
            fields.set("server_tick", a as i64);
            fields.set("rtt_in", rounded(b, 0.1));
        }
        3 => {
            fields.set("tick", note[1] as i64);
            fields.set("rtt", note[4] as i64);
            fields.set("lead", a as i64);
        }
        4 | 7 => {
            fields.set("error_ticks", a as i64);
            fields.set("snaps", b as i64);
            if note[0] as i64 == 7 {
                fields.set("round_trip_error", c as i64);
            }
        }
        5 | 8 => {
            fields.set("behind_ticks", a as i64);
            fields.set("catch_ups", b as i64);
        }
        6 => {
            fields.set("behind_ticks", a as i64);
            fields.set("floors", b as i64);
            fields.set("lead_pos", rounded(c, 0.1));
        }
        9 => {
            fields.set("pace", rounded(a, 0.001));
            fields.set("was", rounded(b, 0.001));
        }
        10 => {
            fields.set("lead", a as i64);
            fields.set("arrival_lead", b as i64);
        }
        11 => {
            fields.set("rtt", rounded(a, 0.1));
            fields.set("held", rounded(b, 0.1));
            fields.set("base", rounded(c, 0.1));
            fields.set("held_count", note[13] as i64);
        }
        _ => return,
    }
    log.call(method, vslice![channel, text, fields]);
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
    let Some(mut native) = configured(clock) else {
        return;
    };
    let row = native
        .bind_mut()
        .sync_from_server(
            sampled,
            rtt,
            trace,
            clock.get("follow_engine_time").booleanize(),
            served,
            int(&clock.get("tick")),
            int(&clock.get("_received_tick")),
            number(clock, "_receive_slip"),
            number(clock, "_slip"),
        )
        .to_variant();
    take(clock, &row);
}

/// `GSNetClock.note_input_lead`.
pub(crate) fn lead(clock: &mut Gd<Object>, produced: i64, arrival_lead: i64) {
    if clock.get("is_authority").booleanize() {
        return;
    }
    let Some(mut native) = configured(clock) else {
        return;
    };
    let row = native
        .bind_mut()
        .note_input_lead(
            produced,
            arrival_lead,
            int(&clock.get("tick")),
            int(&clock.get("_received_tick")),
            number(clock, "_receive_slip"),
            number(clock, "_slip"),
        )
        .to_variant();
    take(clock, &row);
}

#[godot_api]
impl GSSimNetClockFrame {
    /// `GSNetClock.advance`: the ticks to run now.
    #[func]
    fn advance(&self, mut clock: Gd<Object>, delta: f64, max_ticks: i64, served: bool) -> i64 {
        crate::calls::hit("GSSimNetClockFrame.advance");
        let row = advance_row(&mut clock, delta, max_ticks, served).to_variant();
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
        let Some(mut native) = configured(&mut clock) else {
            return;
        };
        let row = native
            .bind_mut()
            .note_engine(
                frame,
                wall_usec,
                physics_frames,
                physics_rate,
                max_steps,
                int(&clock.get("tick")),
                int(&clock.get("_received_tick")),
                number(&clock, "_receive_slip"),
                number(&clock, "_slip"),
            )
            .to_variant();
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

/// The clock's public methods. Its script holds the settings and the clocks-in-process count.
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimNetClockHost {}

pub(crate) fn one_way(clock: &Gd<Object>) -> i64 {
    (number(clock, "_rtt_ms") * 0.0005 * number(clock, "tick_rate") * number(clock, "_pace"))
        .round() as i64
}

fn jitter(clock: &Gd<Object>) -> f64 {
    number(clock, "_jitter_ms").max(number(clock, "_arrival_jitter_ms"))
}

fn margin(clock: &Gd<Object>) -> i64 {
    let mut margin = int(&clock.get("input_margin_ticks"));
    if clock.get("adaptive_margin").booleanize() {
        let ticks = (jitter(clock) / 1000. * number(clock, "tick_rate") * number(clock, "_pace"))
            .ceil() as i64;
        margin = margin.max(ticks + 1)
    }
    margin
}

#[godot_api]
impl GSSimNetClockHost {
    #[func]
    fn server_in_process() -> bool {
        crate::calls::hit("GSSimNetClockHost.server_in_process");
        thread_local! {
            static CLOCK_CLASS:Option<Gd<godot::classes::Script>>=try_load::<godot::classes::Script>("res://addons/gs_net/core/gs_net_clock.gd").ok();
        }
        CLOCK_CLASS.with(|script| {
            script
                .as_ref()
                .is_some_and(|s| int(&s.get("_servers_in_process")) > 0)
        })
    }
    #[func]
    pub(crate) fn adopt_tick_rate(rate: i64) {
        crate::calls::hit("GSSimNetClockHost.adopt_tick_rate");
        if rate <= 0 {
            return;
        }
        let mut engine = Engine::singleton();
        let steps = rate.saturating_add(3) / 4;
        let raised = i64::from(engine.get_max_physics_steps_per_frame()) < steps;
        if raised {
            engine.set_max_physics_steps_per_frame(steps as i32);
        }
        engine.set_physics_ticks_per_second(rate as i32);
    }
    #[func(gd_self)]
    fn lost_seconds(this: Gd<Self>) -> f64 {
        number(&this.upcast(), "_lost_seconds")
    }
    #[func(gd_self)]
    fn lost_count(this: Gd<Self>) -> i64 {
        int(&this.upcast::<Object>().get("_lost_count"))
    }
    #[func(gd_self)]
    fn floor_count(this: Gd<Self>) -> i64 {
        int(&this.upcast::<Object>().get("_floor_count"))
    }
    #[func(gd_self)]
    fn is_lead_reported(this: Gd<Self>) -> bool {
        this.upcast::<Object>().get("_lead_live").booleanize()
    }
    #[func(gd_self)]
    fn reported_lead(this: Gd<Self>) -> f64 {
        number(&this.upcast(), "_lead_target")
    }
    #[func(gd_self)]
    fn lead_reports(this: Gd<Self>) -> i64 {
        int(&this.upcast::<Object>().get("_lead_reports"))
    }
    #[func(gd_self)]
    fn late_lead_reports(this: Gd<Self>) -> i64 {
        int(&this.upcast::<Object>().get("_lead_late_reports"))
    }
    #[func(gd_self)]
    fn catch_up_threshold_ticks(this: Gd<Self>) -> i64 {
        margin(&this.upcast()).max(1)
    }
    #[func(gd_self)]
    fn snap_threshold_ticks(this: Gd<Self>) -> i64 {
        int(&this.upcast::<Object>().get("tick_rate")).max(1)
    }
    #[func(gd_self)]
    fn _target_lead(this: Gd<Self>) -> i64 {
        let clock = this.upcast::<Object>();
        one_way(&clock) + margin(&clock)
    }
    #[func(gd_self)]
    fn rtt_rejected(this: Gd<Self>) -> i64 {
        int(&this.upcast::<Object>().get("_rtt_rejected"))
    }
    #[func(gd_self)]
    fn drift_percent(this: Gd<Self>) -> f64 {
        (number(&this.upcast(), "_drift_scale") - 1.) * 100.
    }
    #[func(gd_self)]
    fn is_native(this: Gd<Self>) -> bool {
        this.upcast::<Object>().get("_native").booleanize()
    }
    #[func(gd_self)]
    fn stall_count(this: Gd<Self>) -> i64 {
        this.upcast::<Object>()
            .get("_native")
            .try_to::<Gd<GSSimNetClock>>()
            .ok()
            .map_or(0, |core| core.bind().stall_count())
    }
    #[func(gd_self)]
    fn advance(this: Gd<Self>, delta: f64, #[opt(default = 8)] max_ticks: i64) -> i64 {
        let clock = this.upcast::<Object>();
        let served = served(&clock);
        GSSimNetClockFrame {}.advance(clock, delta, max_ticks, served)
    }

    #[func(gd_self)]
    fn tick_duration(this: Gd<Self>) -> f64 {
        tick_duration(&this.upcast())
    }

    #[func(gd_self)]
    fn server_pace(this: Gd<Self>) -> f64 {
        number(&this.upcast(), "_pace")
    }

    #[func(gd_self)]
    fn received_tick(this: Gd<Self>) -> i64 {
        received(&this.upcast())
    }

    #[func(gd_self)]
    fn input_tick(this: Gd<Self>) -> i64 {
        input_tick(&this.upcast())
    }

    #[func(gd_self)]
    fn is_synced(this: Gd<Self>) -> bool {
        synced(&this.upcast())
    }

    #[func(gd_self)]
    fn one_way_ticks(this: Gd<Self>) -> i64 {
        one_way(&this.upcast())
    }

    #[func(gd_self)]
    fn server_tick(this: Gd<Self>) -> i64 {
        let clock = this.upcast::<Object>();
        if clock.get("is_authority").booleanize() {
            input_tick(&clock)
        } else {
            received(&clock) + one_way(&clock)
        }
    }

    #[func(gd_self)]
    fn render_tick(this: Gd<Self>, delay_ticks: i64) -> i64 {
        received(&this.upcast()) - delay_ticks.max(0)
    }

    #[func(gd_self)]
    fn rtt_ms(this: Gd<Self>) -> f64 {
        number(&this.upcast(), "_rtt_ms")
    }

    #[func(gd_self)]
    fn jitter_ms(this: Gd<Self>) -> f64 {
        jitter(&this.upcast())
    }

    #[func(gd_self)]
    fn alpha(this: Gd<Self>) -> f64 {
        let clock = this.upcast::<Object>();
        (number(&clock, "_accumulator") * number(&clock, "_pace") / tick_duration(&clock))
            .clamp(0.0, 1.0)
    }

    #[func(gd_self)]
    fn render_alpha(
        this: Gd<Self>,
        #[opt(default=-1.0)] physics_fraction: f64,
        #[opt(default=-1.0)] physics_delta: f64,
    ) -> f64 {
        render_alpha(&this.upcast(), physics_fraction, physics_delta)
    }

    #[func(gd_self)]
    fn receive_slip(
        this: Gd<Self>,
        #[opt(default=-1.0)] physics_fraction: f64,
        #[opt(default=-1.0)] physics_delta: f64,
    ) -> f64 {
        receive_slip(&this.upcast(), physics_fraction, physics_delta)
    }

    #[func(gd_self)]
    fn seconds_to_ticks(this: Gd<Self>, seconds: f64) -> i64 {
        (seconds * number(&this.upcast(), "tick_rate")).round() as i64
    }

    #[func(gd_self)]
    fn ticks_to_seconds(this: Gd<Self>, ticks: i64) -> f64 {
        ticks as f64 * tick_duration(&this.upcast())
    }

    #[func(gd_self)]
    fn note_engine_frame(
        this: Gd<Self>,
        frame: i64,
        wall_usec: i64,
        physics_frames: i64,
        physics_rate: i64,
        #[opt(default = 8)] max_steps: i64,
    ) {
        GSSimNetClockFrame {}.engine(
            this.upcast(),
            frame.max(0),
            wall_usec,
            physics_frames,
            physics_rate,
            max_steps,
        )
    }

    #[func(gd_self)]
    fn note_engine_time(
        this: Gd<Self>,
        wall_usec: i64,
        physics_frames: i64,
        physics_rate: i64,
        #[opt(default = 8)] max_steps: i64,
    ) {
        GSSimNetClockFrame {}.engine(
            this.upcast(),
            -1,
            wall_usec,
            physics_frames,
            physics_rate,
            max_steps,
        )
    }

    #[func(gd_self)]
    fn sync_from_server(this: Gd<Self>, server_tick: i64, rtt_ms: f64) {
        let mut clock = this.upcast::<Object>();
        let served = served(&clock);
        let trace = crate::gs_net::batch_calls::traced();
        sync(&mut clock, server_tick, rtt_ms, trace, served)
    }

    #[func(gd_self)]
    fn note_input_lead(this: Gd<Self>, input_tick: i64, arrival_lead: i64) {
        lead(&mut this.upcast(), input_tick, arrival_lead)
    }

    #[func(gd_self)]
    fn lead_error(this: Gd<Self>) -> f64 {
        let mut clock = this.upcast::<Object>();
        let Some(mut native) = configured(&mut clock) else {
            return 0.0;
        };
        native
            .bind_mut()
            .lead_error(input_tick(&clock), int(&clock.get("_received_tick")))
    }

    #[func(gd_self)]
    fn reset(this: Gd<Self>, #[opt(default = 0)] start_tick: i64) {
        let mut clock = this.upcast::<Object>();
        let Some(mut native) = configured(&mut clock) else {
            return;
        };
        let row = native.bind_mut().reset(start_tick);
        take(&mut clock, &row.to_variant());
    }
}
