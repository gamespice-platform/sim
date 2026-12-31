//! `GSSimNetClock`: a client's `GSNetClock`. A physics step advances it, a snapshot samples it and a lead
//! report steers it, each one call here; the script keeps the numbers its readers want and writes the log.
//!
//! What a script may set between two calls (the tick, the receive timeline and the two slips) comes in with
//! every call and goes back in its row, so the script's own members stay the truth.

use godot::classes::{Engine, Time};
use godot::prelude::*;
use gs_sim_snapshot::clock::{Clock, EngineTime, Note, Settings, Shot};

/// Bits of a row's last column: the numbers of `state` changed, and `notes` holds log lines.
const STATE_CHANGED: i64 = 1;
const NOTED: i64 = 2;

/// Columns of `state`.
const STATE: usize = 14;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNetClock {
    clock: Clock,
    /// The engine's physics step at the last `advance` the engine drove.
    #[init(val = -1)]
    last_step: i64,
    /// `state` as the script last heard of it.
    #[init(val = [f64::NAN; STATE])]
    told: [f64; STATE],
}

#[godot_api]
impl GSSimNetClock {
    /// The clock's settings, handed over again whenever one of them changed.
    #[func]
    pub(crate) fn configure(
        &mut self,
        tick_rate: i64,
        input_margin_ticks: i64,
        adaptive_margin: bool,
        lead_slack_ticks: i64,
        pace_hold: bool,
    ) {
        crate::calls::hit("GSSimNetClock.configure");
        self.clock.set = Settings {
            tick_rate,
            input_margin_ticks,
            adaptive_margin,
            lead_slack_ticks,
            pace_hold,
        };
    }

    /// `GSNetClock.advance`. `follow` is its `follow_engine_time`, `served` whether a server's clock lives in
    /// this process; the rest are the members a script may have set. Returns `[ticks to run, tick, received
    /// tick, receive slip, slip, slip recovery, accumulator, pace, drift scale, local ticks, reported lead,
    /// changed]`, `changed` a set of bits: 1 the numbers of `state` changed, 2 `notes` holds log lines.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn advance(
        &mut self,
        delta: f64,
        max_ticks: i64,
        follow: bool,
        served: bool,
        tick: i64,
        received: i64,
        receive_slip: f64,
        slip: f64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimNetClock.advance");
        self.take(tick, received, receive_slip, slip);
        self.clock.begin_advance(delta);
        let engine = Engine::singleton();
        let step = engine.get_physics_frames() as i64;
        if engine.is_in_physics_frame() && step != self.last_step {
            // One call a physics step: the engine is what drives this clock.
            self.last_step = step;
            self.follow_engine(follow, served);
        } else if follow {
            // A host driving time by hand: that stretch is never credited as a stall.
            self.clock.drop_engine_frame();
        }
        let steps = self.clock.advance(delta, max_ticks);
        self.row(steps)
    }

    /// One `advance` of a server's own clock, which follows nobody.
    #[func]
    pub(crate) fn advance_authority(
        &mut self,
        delta: f64,
        max_ticks: i64,
        tick: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimNetClock.advance_authority");
        self.clock.tick = tick;
        let steps = self.clock.advance_authority(delta, max_ticks);
        self.row(steps)
    }

    /// Ticks the clock is behind (+) or ahead (-) of where it is steered.
    #[func]
    pub(crate) fn lead_error(&mut self, tick: i64, received: i64) -> f64 {
        crate::calls::hit("GSSimNetClock.lead_error");
        self.clock.tick = tick;
        self.clock.received_tick = received;
        self.clock.lead_error()
    }

    /// `GSNetClock.sync_from_server`, as `advance`; `trace` asks for a note of the sample itself.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sync_from_server(
        &mut self,
        server_tick: i64,
        rtt_ms: f64,
        trace: bool,
        follow: bool,
        served: bool,
        tick: i64,
        received: i64,
        receive_slip: f64,
        slip: f64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimNetClock.sync_from_server");
        self.take(tick, received, receive_slip, slip);
        self.follow_engine(follow, served);
        self.clock.sync_from_server(server_tick, rtt_ms, trace);
        self.row(0)
    }

    /// `GSNetClock.note_input_lead`, as `advance`.
    #[func]
    pub(crate) fn note_input_lead(
        &mut self,
        input_tick: i64,
        arrival_lead: i64,
        tick: i64,
        received: i64,
        receive_slip: f64,
        slip: f64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimNetClock.note_input_lead");
        self.take(tick, received, receive_slip, slip);
        self.clock.note_input_lead(input_tick, arrival_lead);
        self.row(0)
    }

    /// `GSNetClock.note_engine_frame`, or `note_engine_time` for a `frame` below 0, as `advance`; for a host
    /// that hands over the engine's numbers itself.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn note_engine(
        &mut self,
        frame: i64,
        wall_usec: i64,
        physics_frames: i64,
        physics_rate: i64,
        max_steps: i64,
        tick: i64,
        received: i64,
        receive_slip: f64,
        slip: f64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimNetClock.note_engine");
        self.take(tick, received, receive_slip, slip);
        let at = EngineTime {
            wall_usec,
            physics_frames,
            physics_rate,
            max_steps,
        };
        if frame < 0 {
            self.clock.note_engine_time(at);
        } else {
            self.clock.note_engine_frame(frame, at);
        }
        self.row(0)
    }

    /// `GSNetClock.reset`, as `advance`.
    #[func]
    pub(crate) fn reset(&mut self, start_tick: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimNetClock.reset");
        self.clock.reset(start_tick);
        self.last_step = -1;
        self.row(0)
    }

    /// The numbers that seldom change: `[round trip ms, its jitter, arrival jitter, synced, lead reported,
    /// snaps, catch-ups, floors, lead reports, late ones, the last arrival lead, lost seconds, times lost,
    /// round trips held]`.
    #[func]
    pub(crate) fn state(&mut self) -> PackedFloat64Array {
        crate::calls::hit("GSSimNetClock.state");
        self.told = self.seldom();
        PackedFloat64Array::from(&self.told[..])
    }

    /// Stalls remembered for the round trips measured across them.
    #[func]
    pub(crate) fn stall_count(&self) -> i64 {
        crate::calls::hit("GSSimNetClock.stall_count");
        self.clock.stalls().count() as i64
    }

    /// The log lines since the last call, oldest first, each `[kind, tick, received, local, round trip, jitter,
    /// one way, target lead, reported, live, then up to four numbers of its own]`.
    #[func]
    pub(crate) fn notes(&mut self) -> Array<PackedFloat64Array> {
        crate::calls::hit("GSSimNetClock.notes");
        self.clock
            .notes
            .drain(..)
            .map(|(note, shot)| PackedFloat64Array::from(&note_row(&note, &shot)[..]))
            .collect()
    }
}

impl GSSimNetClock {
    fn take(&mut self, tick: i64, received: i64, receive_slip: f64, slip: f64) {
        self.clock.tick = tick;
        self.clock.received_tick = received;
        self.clock.receive_slip = receive_slip;
        self.clock.slip = slip;
    }

    /// `GSNetClock._follow_engine`.
    fn follow_engine(&mut self, follow: bool, served: bool) {
        let engine = Engine::singleton();
        if !follow || engine.get_time_scale() != 1.0 {
            return;
        }
        if served {
            // The server beside this client stalled with it.
            self.clock.drop_engine_frame();
            return;
        }
        let physics_frames = engine.get_physics_frames() as i64;
        if self.last_step < 0 || physics_frames - self.last_step > 1 {
            // Only while the engine's steps advance this clock.
            return;
        }
        let at = EngineTime {
            wall_usec: Time::singleton().get_ticks_usec() as i64,
            physics_frames,
            physics_rate: i64::from(engine.get_physics_ticks_per_second()),
            max_steps: i64::from(engine.get_max_physics_steps_per_frame()),
        };
        if engine.is_in_physics_frame() {
            self.clock
                .note_engine_frame(engine.get_process_frames() as i64, at);
        } else {
            self.clock.note_engine_time(at);
        }
    }

    fn seldom(&self) -> [f64; STATE] {
        let clock = &self.clock;
        [
            clock.rtt_ms,
            clock.jitter_ms,
            clock.arrival_jitter_ms,
            f64::from(u8::from(clock.synced)),
            f64::from(u8::from(clock.lead_live)),
            clock.snap_count as f64,
            clock.catch_up_count as f64,
            clock.floor_count as f64,
            clock.lead_reports as f64,
            clock.lead_late_reports as f64,
            clock.last_arrival_lead as f64,
            clock.lost_seconds,
            clock.lost_count as f64,
            clock.rtt_rejected as f64,
        ]
    }

    fn row(&self, steps: i64) -> PackedFloat64Array {
        let clock = &self.clock;
        let mut changed = 0;
        if self.seldom() != self.told {
            changed |= STATE_CHANGED;
        }
        if !clock.notes.is_empty() {
            changed |= NOTED;
        }
        PackedFloat64Array::from(&[
            steps as f64,
            clock.tick as f64,
            clock.received_tick as f64,
            clock.receive_slip,
            clock.slip,
            clock.slip_recovery,
            clock.accumulator,
            clock.pace,
            clock.drift_scale,
            clock.local_ticks,
            clock.lead_target,
            changed as f64,
        ])
    }
}

/// One log line as `GSSimNetClock::notes` hands it over; the kinds are `gs_net_clock_native.gd`'s `NOTE_*`.
fn note_row(note: &Note, shot: &Shot) -> [f64; 14] {
    let (kind, own) = match *note {
        Note::Dropped { ticks } => (0, [ticks as f64, 0.0, 0.0, 0.0]),
        Note::LostTime {
            seconds,
            ticks,
            synced,
        } => (1, [seconds, ticks, f64::from(u8::from(synced)), 0.0]),
        Note::Sampled { server_tick, rtt } => (2, [server_tick as f64, rtt, 0.0, 0.0]),
        Note::Synced { lead } => (3, [lead as f64, 0.0, 0.0, 0.0]),
        Note::Snapped { error, snaps } => (4, [error as f64, snaps as f64, 0.0, 0.0]),
        Note::CaughtUp { behind, catch_ups } => (5, [behind as f64, catch_ups as f64, 0.0, 0.0]),
        Note::Floored {
            behind,
            floors,
            lead_pos,
        } => (6, [behind as f64, floors as f64, lead_pos, 0.0]),
        Note::SnappedReported {
            error,
            snaps,
            round_trip_error,
        } => (
            7,
            [error as f64, snaps as f64, round_trip_error as f64, 0.0],
        ),
        Note::CaughtUpReported { behind, catch_ups } => {
            (8, [behind as f64, catch_ups as f64, 0.0, 0.0])
        }
        Note::Pace { pace, was } => (9, [pace, was, 0.0, 0.0]),
        Note::Live { lead, arrival_lead } => (10, [lead as f64, arrival_lead as f64, 0.0, 0.0]),
        Note::Held {
            rtt,
            held,
            base,
            count,
        } => (11, [rtt, held, base, count as f64]),
    };
    [
        f64::from(kind),
        shot.tick as f64,
        shot.received as f64,
        shot.local,
        shot.rtt,
        shot.jitter,
        shot.one_way as f64,
        shot.target_lead as f64,
        shot.reported,
        f64::from(u8::from(shot.live)),
        own[0],
        own[1],
        own[2],
        own[3],
    ]
}
