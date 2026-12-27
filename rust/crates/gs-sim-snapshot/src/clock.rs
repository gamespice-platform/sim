//! gs-net's client clock (`GSNetClock`): the prediction timeline steered onto the server's lead reports,
//! the receive timeline, the server's measured pace and the engine time a long frame dropped.
//!
//! The script is the specification and the fallback. Its floats are f64 and its `Vector2`s round to
//! f32 as they are stored, which [`Pair`] keeps, so a clock run here and one run there hold the same
//! bits after the same calls. The authority's clock is a counter and stays in script.

use std::collections::VecDeque;

const MAX_DRIFT_RATE: f64 = 0.05;
const SNAP_THRESHOLD_SECONDS: f64 = 1.0;
const RTT_SAMPLE_COUNT: usize = 16;
const RTT_STALL_SECONDS: f64 = 0.25;
const RTT_STALL_MEMORY: usize = 8;
const RTT_HOLD_SECONDS: f64 = 3.0;
const RECEIVE_RECOVERY: f64 = 0.2;
const RECEIVE_SLIP_MAX_SEC: f64 = 0.25;
const SLIP_RECOVERY: f64 = 0.1;
const MAX_SLIP: f64 = 2.0;
const SETTLE_SAMPLES: i64 = 16;
const LEAD_WINDOW_SECONDS: f64 = 1.0;
const LEAD_RAISE_RATE: f64 = 0.12;
const LEAD_GAIN: f64 = 0.1;
const LEAD_SMOOTH_SECONDS: f64 = 0.5;
const LEAD_CAP_TICKS: i64 = 4;
const LEAD_EARLY_TICKS: i64 = 2;
const FIRST_LEAD_AHEAD_SECONDS: f64 = 0.25;
const LEAD_HISTORY: usize = 512;
const ARRIVAL_JITTER_GAIN: f64 = 0.1;
const ARRIVAL_JITTER_CAP_SECONDS: f64 = 0.25;
const PACE_WINDOW_SECONDS: f64 = 1.5;
const PACE_NOMINAL: f64 = 0.97;
const PACE_RELEASE: f64 = 0.985;
const PACE_MIN: f64 = 0.5;
const PACE_WINDOWS: usize = 3;
const PACE_HOLD_WINDOWS: usize = 7;
const PACE_HOLD_SPAN: usize = 3;
const DROP_MARGIN_STEPS: i64 = 3;

/// The script's `Vector2`: two floats, single precision once stored.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pair {
    x: f32,
    y: f32,
}

impl Pair {
    const NONE: Pair = Pair { x: -1.0, y: 0.0 };

    fn new(x: f64, y: f64) -> Self {
        Self {
            x: x as f32,
            y: y as f32,
        }
    }
    fn x(self) -> f64 {
        self.x as f64
    }
    fn y(self) -> f64 {
        self.y as f64
    }
}

/// What the owner of a clock sets, and may change at any time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub tick_rate: i64,
    pub input_margin_ticks: i64,
    pub adaptive_margin: bool,
    pub lead_slack_ticks: i64,
    pub pace_hold: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            tick_rate: 60,
            input_margin_ticks: 2,
            adaptive_margin: true,
            lead_slack_ticks: 2,
            pace_hold: true,
        }
    }
}

/// The scalars a log line carries (`GSNetClock._state_fields`), as they stood when it was noted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub tick: i64,
    pub received: i64,
    pub local: f64,
    pub rtt: f64,
    pub jitter: f64,
    pub one_way: i64,
    pub target_lead: i64,
    pub reported: f64,
    pub live: bool,
}

/// Something the script logs, with the numbers of its line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Note {
    Dropped {
        ticks: i64,
    },
    LostTime {
        seconds: f64,
        ticks: f64,
        synced: bool,
    },
    Sampled {
        server_tick: i64,
        rtt: f64,
    },
    Synced {
        lead: i64,
    },
    Snapped {
        error: i64,
        snaps: i64,
    },
    CaughtUp {
        behind: i64,
        catch_ups: i64,
    },
    Floored {
        behind: i64,
        floors: i64,
        lead_pos: f64,
    },
    SnappedReported {
        error: i64,
        snaps: i64,
        round_trip_error: i64,
    },
    CaughtUpReported {
        behind: i64,
        catch_ups: i64,
    },
    Pace {
        pace: f64,
        was: f64,
    },
    Live {
        lead: i64,
        arrival_lead: i64,
    },
    Held {
        rtt: f64,
        held: f64,
        base: f64,
        count: i64,
    },
}

/// One reading of the engine, taken by the caller.
#[derive(Clone, Copy, Debug)]
pub struct EngineTime {
    pub wall_usec: i64,
    pub physics_frames: i64,
    pub physics_rate: i64,
    pub max_steps: i64,
}

#[derive(Clone, Debug)]
pub struct Clock {
    pub set: Settings,
    pub tick: i64,
    pub accumulator: f64,
    pub drift_scale: f64,
    pub slip: f64,
    pub slip_recovery: f64,
    pub receive_slip: f64,
    pub received_tick: i64,
    pub rtt_ms: f64,
    pub jitter_ms: f64,
    pub arrival_jitter_ms: f64,
    pub synced: bool,
    pub local_ticks: f64,
    pub pace: f64,
    pub lead_target: f64,
    pub lead_live: bool,
    pub snap_count: i64,
    pub catch_up_count: i64,
    pub floor_count: i64,
    pub lead_reports: i64,
    pub lead_late_reports: i64,
    pub last_arrival_lead: i64,
    pub lost_seconds: f64,
    pub lost_count: i64,
    pub rtt_rejected: i64,
    pub notes: Vec<(Note, Shot)>,
    synced_with_rtt: bool,
    rtt_samples: VecDeque<f64>,
    settle_count: i64,
    settle_open: bool,
    settle_local: f64,
    settle_first_sample: i64,
    settle_first_local: f64,
    stepped_ticks: f64,
    nominal_ticks: f64,
    pace_from: Pair,
    pace_best: Pair,
    pace_window_start: f64,
    pace_measured: VecDeque<f64>,
    pace_bests: VecDeque<Pair>,
    pace_read_at: f64,
    lead_tick: Vec<i64>,
    lead_at: Vec<f64>,
    lead_samples: VecDeque<Pair>,
    receive_excess: f64,
    engine_frame: i64,
    engine_rate: i64,
    engine_wall0: i64,
    engine_physics0: i64,
    engine_prev_wall: i64,
    engine_credited: f64,
    engine_frame_ticks: [i64; 2],
    frame_waits: VecDeque<Pair>,
    last_wall_usec: i64,
    stalls: VecDeque<Pair>,
    hold_since_usec: i64,
    rtt_base: f64,
}

impl Default for Clock {
    fn default() -> Self {
        Self {
            set: Settings::default(),
            tick: 0,
            accumulator: 0.0,
            drift_scale: 1.0,
            slip: 0.0,
            slip_recovery: SLIP_RECOVERY,
            receive_slip: 0.0,
            received_tick: 0,
            rtt_ms: 0.0,
            jitter_ms: 0.0,
            arrival_jitter_ms: 0.0,
            synced: false,
            local_ticks: 0.0,
            pace: 1.0,
            lead_target: 0.0,
            lead_live: false,
            snap_count: 0,
            catch_up_count: 0,
            floor_count: 0,
            lead_reports: 0,
            lead_late_reports: 0,
            last_arrival_lead: 0,
            lost_seconds: 0.0,
            lost_count: 0,
            rtt_rejected: 0,
            notes: Vec::new(),
            synced_with_rtt: false,
            rtt_samples: VecDeque::new(),
            settle_count: 0,
            settle_open: false,
            settle_local: -1.0,
            settle_first_sample: 0,
            settle_first_local: 0.0,
            stepped_ticks: 0.0,
            nominal_ticks: 0.0,
            pace_from: Pair::NONE,
            pace_best: Pair::NONE,
            pace_window_start: 0.0,
            pace_measured: VecDeque::new(),
            pace_bests: VecDeque::new(),
            pace_read_at: -1.0,
            lead_tick: Vec::new(),
            lead_at: Vec::new(),
            lead_samples: VecDeque::new(),
            receive_excess: 0.0,
            engine_frame: -1,
            engine_rate: 0,
            engine_wall0: 0,
            engine_physics0: 0,
            engine_prev_wall: 0,
            engine_credited: 0.0,
            engine_frame_ticks: [0, 0],
            frame_waits: VecDeque::new(),
            last_wall_usec: 0,
            stalls: VecDeque::new(),
            hold_since_usec: 0,
            rtt_base: 0.0,
        }
    }
}

impl Clock {
    /// `GSNetClock.reset`: the counts, the stalls and what the engine was anchored to stay, as there.
    pub fn reset(&mut self, start_tick: i64) {
        let fresh = Self::default();
        let old = std::mem::replace(self, fresh);
        self.set = old.set;
        self.tick = start_tick;
        self.snap_count = old.snap_count;
        self.catch_up_count = old.catch_up_count;
        self.floor_count = old.floor_count;
        self.lead_reports = old.lead_reports;
        self.lead_late_reports = old.lead_late_reports;
        self.last_arrival_lead = old.last_arrival_lead;
        self.lost_seconds = old.lost_seconds;
        self.lost_count = old.lost_count;
        self.rtt_rejected = old.rtt_rejected;
        self.notes = old.notes;
        self.settle_count = old.settle_count;
        self.settle_first_sample = old.settle_first_sample;
        self.settle_first_local = old.settle_first_local;
        self.engine_rate = old.engine_rate;
        self.engine_wall0 = old.engine_wall0;
        self.engine_physics0 = old.engine_physics0;
        self.engine_prev_wall = old.engine_prev_wall;
        self.last_wall_usec = old.last_wall_usec;
        self.stalls = old.stalls;
        self.hold_since_usec = old.hold_since_usec;
        self.rtt_base = old.rtt_base;
    }

    fn rate(&self) -> f64 {
        self.set.tick_rate as f64
    }
    fn tick_duration(&self) -> f64 {
        1.0 / self.rate()
    }
    fn step_seconds(&self) -> f64 {
        self.tick_duration() * self.drift_scale / self.pace
    }
    fn snap_threshold(&self) -> i64 {
        ((SNAP_THRESHOLD_SECONDS * self.rate()).round() as i64).max(1)
    }
    fn one_way(&self) -> i64 {
        ((self.rtt_ms * 0.5) / 1000.0 * self.rate() * self.pace).round() as i64
    }
    fn both_jitters(&self) -> f64 {
        maxf(self.jitter_ms, self.arrival_jitter_ms)
    }
    fn target_lead(&self) -> i64 {
        let mut margin = self.set.input_margin_ticks;
        if self.set.adaptive_margin {
            let jitter = (self.both_jitters() / 1000.0 * self.rate() * self.pace).ceil() as i64;
            margin = margin.max(jitter + 1);
        }
        self.one_way() + margin
    }
    fn server_tick(&self) -> i64 {
        self.received_tick + self.one_way()
    }

    fn shot(&self) -> Shot {
        Shot {
            tick: self.tick,
            received: self.received_tick,
            local: self.local_ticks,
            rtt: self.rtt_ms,
            jitter: self.both_jitters(),
            one_way: self.one_way(),
            target_lead: self.target_lead(),
            reported: self.lead_target,
            live: self.lead_live,
        }
    }
    fn note(&mut self, note: Note) {
        let shot = self.shot();
        self.notes.push((note, shot));
    }

    /// The part of `GSNetClock.advance` after the engine was followed: how many ticks to run.
    pub fn advance(&mut self, delta: f64, max_ticks: i64) -> i64 {
        // The script adds to the accumulator before it follows the engine; see `begin_advance`.
        self.local_ticks += delta * self.rate() * self.pace;
        self.nominal_ticks += delta * self.rate();
        self.stepped_ticks += delta * self.rate();
        if self.lead_live && self.synced {
            self.steer_lead(delta);
        }
        let step = self.step_seconds();
        let mut steps = 0;
        while self.accumulator >= step && steps < max_ticks {
            self.accumulator -= step;
            self.tick += 1;
            steps += 1;
        }
        if self.synced {
            self.received_tick += steps;
        }
        self.receive_slip = move_toward(
            self.receive_slip,
            0.0,
            RECEIVE_RECOVERY * self.rate() * delta,
        );
        self.slip_recovery = maxf(
            SLIP_RECOVERY,
            2.0 * (self.pace / self.drift_scale - 1.0).abs(),
        );
        self.slip = move_toward(self.slip, 0.0, self.slip_recovery * self.rate() * delta);
        if steps != 1 && (steps - 1).abs() <= 1 {
            self.slip = clampf(self.slip + (1 - steps) as f64, -MAX_SLIP, MAX_SLIP);
        }
        if self.accumulator >= step {
            let dropped = (self.accumulator / step) as i64;
            self.accumulator %= step;
            if self.synced {
                self.received_tick += dropped;
            }
            self.note(Note::Dropped { ticks: dropped });
        }
        for produced in self.tick - steps + 1..=self.tick {
            self.note_produced(produced);
        }
        steps
    }

    /// A server's clock: whole ticks out of the time given, no pace, drift, estimate or lead.
    pub fn advance_authority(&mut self, delta: f64, max_ticks: i64) -> i64 {
        self.accumulator += delta;
        let step = self.tick_duration();
        let mut steps = 0;
        while self.accumulator >= step && steps < max_ticks {
            self.accumulator -= step;
            self.tick += 1;
            steps += 1;
        }
        if self.accumulator >= step {
            let dropped = (self.accumulator / step) as i64;
            self.accumulator %= step;
            self.note(Note::Dropped { ticks: dropped });
        }
        steps
    }

    /// The first line of `GSNetClock.advance`, before the engine is followed.
    pub fn begin_advance(&mut self, delta: f64) {
        self.accumulator += delta;
    }

    /// The engine's frames are not followed from here: a frame ran without a physics step.
    pub fn drop_engine_frame(&mut self) {
        self.engine_frame = -1;
    }

    pub fn note_engine_frame(&mut self, frame: i64, at: EngineTime) {
        if frame == self.engine_frame {
            return;
        }
        let wall = at.wall_usec;
        self.last_wall_usec = wall;
        let before = at.physics_frames - 1;
        if self.engine_frame < 0 || at.physics_rate != self.engine_rate || at.physics_rate <= 0 {
            self.engine_frame = frame;
            self.engine_rate = at.physics_rate;
            self.engine_wall0 = wall;
            self.engine_physics0 = -1;
            self.engine_prev_wall = wall;
            self.engine_credited = 0.0;
            return;
        }
        self.engine_frame = frame;
        if self.engine_physics0 < 0 {
            self.engine_physics0 = before;
        }
        let settled = (self.engine_prev_wall - self.engine_wall0) as f64 / 1000000.0
            - (before - self.engine_physics0) as f64 / at.physics_rate as f64;
        let sent_after = self.engine_frame_ticks[0];
        self.engine_frame_ticks[0] = self.engine_frame_ticks[1];
        self.engine_frame_ticks[1] = self.tick;
        let seconds = (wall - self.engine_prev_wall) as f64 / 1000000.0;
        self.note_stall(wall, seconds);
        let uncovered = self.uncovered(wall, before, at.physics_rate, at.max_steps);
        self.credit_dropped(maxf(settled, uncovered));
        self.discount_long_frame(wall, seconds, sent_after);
        self.engine_prev_wall = wall;
    }

    pub fn note_engine_time(&mut self, at: EngineTime) {
        if self.engine_frame < 0 || self.engine_physics0 < 0 || at.physics_rate != self.engine_rate
        {
            return;
        }
        self.last_wall_usec = at.wall_usec;
        let gap = self.uncovered(
            at.wall_usec,
            at.physics_frames,
            at.physics_rate,
            at.max_steps,
        );
        self.credit_dropped(gap);
    }

    fn uncovered(&self, wall: i64, ran: i64, rate: i64, max_steps: i64) -> f64 {
        (wall - self.engine_wall0) as f64 / 1000000.0
            - (ran - self.engine_physics0 + max_steps.max(1)) as f64 / rate as f64
    }

    fn credit_dropped(&mut self, gap: f64) {
        let lost = gap - self.engine_credited - DROP_MARGIN_STEPS as f64 / self.engine_rate as f64;
        if lost <= 0.0 {
            return;
        }
        self.engine_credited += lost;
        self.note_stall(self.last_wall_usec, lost);
        self.lost_seconds += lost;
        self.lost_count += 1;
        self.nominal_ticks += lost * self.rate();
        let ticks = lost * self.rate() * self.pace;
        self.local_ticks += ticks;
        if self.synced {
            let whole = ticks.floor();
            self.tick += whole as i64;
            self.received_tick += whole as i64;
            self.accumulator += (ticks - whole) * self.step_seconds();
            if lost > LEAD_SMOOTH_SECONDS {
                self.settle_open = false;
            }
        }
        if ticks >= 1.0 {
            self.note(Note::LostTime {
                seconds: lost,
                ticks,
                synced: self.synced,
            });
        }
    }

    fn discount_long_frame(&mut self, wall: i64, seconds: f64, sent_after: i64) {
        let now = wall as f64 / 1000000.0;
        let oldest = now - seconds - LEAD_WINDOW_SECONDS;
        while self.frame_waits.front().is_some_and(|w| w.x() < oldest) {
            self.frame_waits.pop_front();
        }
        let mut longest = 0.0;
        let mut second = 0.0;
        for wait in &self.frame_waits {
            if wait.y() > longest {
                second = longest;
                longest = wait.y();
            } else if wait.y() > second {
                second = wait.y();
            }
        }
        self.frame_waits.push_back(Pair::new(now, seconds));
        let excess = (seconds - second) * self.rate();
        if excess <= 0.0 || second <= 0.0 {
            return;
        }
        for (t, at) in self.lead_tick.iter().zip(&mut self.lead_at) {
            if *t > sent_after && *t <= self.tick {
                *at -= excess;
            }
        }
    }

    fn note_stall(&mut self, wall: i64, seconds: f64) {
        if seconds < RTT_STALL_SECONDS {
            return;
        }
        self.stalls
            .push_back(Pair::new(wall as f64 / 1000000.0, seconds));
        if self.stalls.len() > RTT_STALL_MEMORY {
            self.stalls.pop_front();
        }
    }

    /// The stalls remembered, as `x, y` pairs.
    pub fn stalls(&self) -> impl Iterator<Item = (f32, f32)> + '_ {
        self.stalls.iter().map(|s| (s.x, s.y))
    }

    fn across_stall(&self, rtt_ms: f64) -> bool {
        if self.last_wall_usec <= 0 || self.stalls.is_empty() || self.rtt_base <= 0.0 {
            return false;
        }
        let excess = (rtt_ms - self.rtt_base) / 1000.0;
        if excess <= RTT_STALL_SECONDS {
            return false;
        }
        let now = self.last_wall_usec as f64 / 1000000.0;
        let from = now - rtt_ms / 1000.0 - 1.0;
        self.stalls
            .iter()
            .any(|s| s.x() >= from && s.y() >= 0.5 * excess)
    }

    fn note_rtt(&mut self, sampled: f64) {
        let mut rtt_ms = sampled;
        if rtt_ms <= 0.0 {
            return;
        }
        let mut held_down = self.across_stall(rtt_ms);
        if !held_down {
            self.hold_since_usec = 0;
        } else if self.hold_since_usec == 0 {
            self.hold_since_usec = self.last_wall_usec;
        } else if (self.last_wall_usec - self.hold_since_usec) as f64 / 1000000.0 > RTT_HOLD_SECONDS
        {
            held_down = false;
        }
        if held_down {
            self.rtt_rejected += 1;
            let held = self.rtt_base + RTT_STALL_SECONDS * 1000.0;
            self.note(Note::Held {
                rtt: rtt_ms,
                held,
                base: self.rtt_base,
                count: self.rtt_rejected,
            });
            rtt_ms = held;
        }
        self.rtt_samples.push_back(rtt_ms);
        if self.rtt_samples.len() > RTT_SAMPLE_COUNT {
            self.rtt_samples.pop_front();
        }
        let mut sorted: Vec<f64> = self.rtt_samples.iter().copied().collect();
        sorted.sort_by(f64::total_cmp);
        self.rtt_ms = sorted[sorted.len() / 2];
        if !held_down {
            self.rtt_base = self.rtt_ms;
        }
        let total: f64 = self
            .rtt_samples
            .iter()
            .fold(0.0, |sum, s| sum + (s - self.rtt_ms).abs());
        self.jitter_ms = total / self.rtt_samples.len() as f64;
    }

    /// `GSNetClock.sync_from_server` after the engine was followed. `trace` notes every sample.
    pub fn sync_from_server(&mut self, server_tick: i64, rtt_ms: f64, trace: bool) {
        self.note_rtt(rtt_ms);
        let first = !self.synced || (!self.synced_with_rtt && self.rtt_ms > 0.0);
        self.measure_pace(server_tick, !self.synced);
        self.follow_arrival(server_tick, first);
        if trace {
            self.note(Note::Sampled {
                server_tick,
                rtt: rtt_ms,
            });
        }
        if self.lead_live && !first {
            self.follow_reported_lead();
            return;
        }
        let target = self.server_tick() + self.target_lead();
        let error = target - self.tick;
        if first {
            self.tick = target;
            self.synced = true;
            self.synced_with_rtt = self.rtt_ms > 0.0;
            self.drift_scale = 1.0;
            self.note(Note::Synced {
                lead: self.target_lead(),
            });
            return;
        }
        if error.abs() > self.snap_threshold() {
            self.snap_count += 1;
            self.note(Note::Snapped {
                error,
                snaps: self.snap_count,
            });
            self.tick = target;
            self.drift_scale = 1.0;
            return;
        }
        if error > (self.target_lead() - self.one_way()).max(1) {
            self.catch_up_count += 1;
            self.note(Note::CaughtUp {
                behind: error,
                catch_ups: self.catch_up_count,
            });
            self.tick = target;
            self.drift_scale = 1.0;
            return;
        }
        let correction = clampf(
            error as f64 / self.set.tick_rate.max(1) as f64,
            -MAX_DRIFT_RATE,
            MAX_DRIFT_RATE,
        );
        self.drift_scale = 1.0 - correction;
    }

    fn follow_reported_lead(&mut self) {
        let round_trip = self.server_tick() + self.target_lead();
        let lead_pos = self.lead_position();
        if self.tick <= self.received_tick {
            let to =
                (self.received_tick + 1 + self.set.input_margin_ticks).max(lead_pos.ceil() as i64);
            self.floor_count += 1;
            self.catch_up_count += 1;
            self.note(Note::Floored {
                behind: to - self.tick,
                floors: self.floor_count,
                lead_pos,
            });
            self.tick = to;
            self.drift_scale = 1.0;
            return;
        }
        let behind = lead_pos.round() as i64 - self.tick;
        let snap = self.snap_threshold();
        let trip = round_trip - self.tick;
        if (behind > snap && trip > snap) || (behind < -snap && trip < -snap) {
            self.snap_count += 1;
            self.note(Note::SnappedReported {
                error: behind,
                snaps: self.snap_count,
                round_trip_error: trip,
            });
            self.tick += behind;
            self.drift_scale = 1.0;
        }
    }

    fn follow_arrival(&mut self, sampled: i64, anchor: bool) {
        let ahead = sampled - self.received_tick;
        let snap = self.snap_threshold();
        if anchor || ahead > snap {
            self.received_tick = sampled;
            self.receive_slip = 0.0;
            self.settle_open = false;
            return;
        }
        let late_ms = minf(
            (-ahead).max(0) as f64 / self.rate() * 1000.0,
            ARRIVAL_JITTER_CAP_SECONDS * 1000.0,
        );
        self.arrival_jitter_ms += (late_ms - self.arrival_jitter_ms) * ARRIVAL_JITTER_GAIN;
        if ahead >= 0 {
            self.received_tick = sampled;
            self.receive_slip = maxf(
                self.receive_slip - ahead as f64,
                minf(self.receive_slip, -RECEIVE_SLIP_MAX_SEC * self.rate()),
            );
            self.settle_open = false;
            return;
        }
        if !self.settle_open {
            self.settle_open = true;
            self.settle_count = 0;
            self.settle_first_sample = sampled;
            self.settle_first_local = self.local_ticks;
        } else if self.stepped_ticks == self.settle_local {
            return;
        }
        self.settle_local = self.stepped_ticks;
        self.settle_count += 1;
        if self.settle_count < SETTLE_SAMPLES {
            return;
        }
        self.settle_open = false;
        if ahead < -snap {
            if (sampled - self.settle_first_sample) as f64
                <= self.local_ticks - self.settle_first_local + 2.0
            {
                self.received_tick = sampled;
                self.receive_slip = 0.0;
            }
            return;
        }
        self.received_tick -= 1;
        self.receive_slip += 1.0;
    }

    fn measure_pace(&mut self, sampled: i64, anchored: bool) {
        let at = Pair::new(self.nominal_ticks, sampled as f64 - self.nominal_ticks);
        let window = PACE_WINDOW_SECONDS * self.rate();
        let jumped = self.pace_from.x() >= 0.0
            && (at.y() - self.pace_from.y()).abs()
                > self.snap_threshold() as f64 + (self.nominal_ticks - self.pace_from.x());
        if anchored || jumped {
            self.pace_from = Pair::NONE;
            self.pace_best = at;
            self.pace_window_start = self.nominal_ticks;
            self.pace_measured.clear();
            self.pace_bests.clear();
            self.pace_read_at = -1.0;
            if !(self.set.pace_hold && self.synced) {
                self.set_pace(1.0);
            }
            return;
        }
        if self.set.pace_hold {
            if self.nominal_ticks == self.pace_read_at {
                return;
            }
            self.pace_read_at = self.nominal_ticks;
        }
        if self.pace_best.x() < 0.0 || at.y() > self.pace_best.y() {
            self.pace_best = at;
        }
        if self.nominal_ticks - self.pace_window_start < window {
            return;
        }
        let span = self.pace_best.x() - self.pace_from.x();
        if self.set.pace_hold {
            if let Some(median) = self.held_median(self.pace_best) {
                self.follow_median(median);
            }
        } else if self.pace_from.x() >= 0.0 && span >= 0.5 * window {
            self.pace_measured.push_back(clampf(
                1.0 + (self.pace_best.y() - self.pace_from.y()) / span,
                PACE_MIN,
                2.0,
            ));
            if self.pace_measured.len() > PACE_WINDOWS {
                self.pace_measured.pop_front();
            }
            if self.pace_measured.len() == PACE_WINDOWS {
                let mut sorted: Vec<f64> = self.pace_measured.iter().copied().collect();
                sorted.sort_by(f64::total_cmp);
                self.follow_median(sorted[sorted.len() >> 1]);
            }
        }
        self.pace_from = self.pace_best;
        self.pace_best = Pair::NONE;
        self.pace_window_start = self.nominal_ticks;
    }

    fn follow_median(&mut self, median: f64) {
        if median < PACE_NOMINAL || (self.pace < 1.0 && median < PACE_RELEASE) {
            self.set_pace(median);
        } else {
            self.set_pace(1.0);
        }
    }

    fn held_median(&mut self, best: Pair) -> Option<f64> {
        if best.x() < 0.0 {
            return None;
        }
        self.pace_bests.push_back(best);
        if self.pace_bests.len() > PACE_HOLD_WINDOWS {
            self.pace_bests.pop_front();
        }
        let min_span = 0.5 * PACE_WINDOW_SECONDS * self.rate() * PACE_HOLD_SPAN as f64;
        let bests = &self.pace_bests;
        let mut slopes = Vec::with_capacity(PACE_HOLD_WINDOWS * PACE_HOLD_WINDOWS);
        for i in 0..bests.len() {
            for j in i + PACE_HOLD_SPAN..bests.len() {
                // Two `Vector2` components meet as the floats they are widened to.
                let span = bests[j].x() - bests[i].x();
                if span >= min_span {
                    let rise = bests[j].y() - bests[i].y();
                    slopes.push(clampf(1.0 + rise / span, PACE_MIN, 2.0));
                }
            }
        }
        if slopes.len() < 3 {
            return None;
        }
        slopes.sort_by(f64::total_cmp);
        Some(slopes[slopes.len() >> 1])
    }

    fn set_pace(&mut self, pace: f64) {
        if pace == self.pace {
            return;
        }
        if (pace - self.pace).abs() >= 0.02 || pace == 1.0 || self.pace == 1.0 {
            self.note(Note::Pace {
                pace,
                was: self.pace,
            });
        }
        self.pace = pace;
    }

    pub fn note_input_lead(&mut self, input_tick: i64, arrival_lead: i64) {
        if !self.synced || self.lead_tick.is_empty() {
            return;
        }
        let slot = input_tick.rem_euclid(LEAD_HISTORY as i64) as usize;
        if self.lead_tick[slot] != input_tick {
            return;
        }
        let needed = self.lead_at[slot] - arrival_lead as f64 + self.set.lead_slack_ticks as f64;
        self.lead_samples
            .push_back(Pair::new(self.local_ticks, needed));
        self.lead_reports += 1;
        self.last_arrival_lead = arrival_lead;
        if arrival_lead < 0 {
            self.lead_late_reports += 1;
        }
        self.trim_lead_samples();
        if self.lead_live {
            return;
        }
        self.lead_live = true;
        self.receive_excess = 0.0;
        self.note(Note::Live {
            lead: self.tick - self.server_tick(),
            arrival_lead,
        });
        let to = self.lead_position().ceil() as i64;
        if self.tick - to > (FIRST_LEAD_AHEAD_SECONDS * self.rate()) as i64 {
            self.tick = to.max(self.received_tick + 1 + self.set.input_margin_ticks);
            self.drift_scale = 1.0;
        }
    }

    fn trim_lead_samples(&mut self) {
        let oldest = self.local_ticks - LEAD_WINDOW_SECONDS * self.rate();
        while self.lead_samples.front().is_some_and(|s| s.x() < oldest) {
            self.lead_samples.pop_front();
        }
        let Some(first) = self.lead_samples.front() else {
            return;
        };
        self.lead_target = self
            .lead_samples
            .iter()
            .fold(first.y(), |most, s| maxf(most, s.y()));
    }

    fn lead_position(&self) -> f64 {
        let reported = self.local_ticks + self.lead_target;
        let cap =
            (self.server_tick() + self.target_lead() + self.one_way() + LEAD_CAP_TICKS) as f64;
        let jitter = if self.set.adaptive_margin {
            (self.arrival_jitter_ms / 1000.0 * self.rate() * self.pace).ceil() as i64
        } else {
            0
        };
        let floor_at = (self.received_tick + 1 + self.set.input_margin_ticks + jitter) as f64;
        maxf(minf(reported, cap), floor_at)
    }

    /// `GSNetClock.lead_error`: ticks the clock is behind (+) or ahead (-) of where it should be.
    pub fn lead_error(&self) -> f64 {
        if self.lead_live {
            return self.lead_position() - self.position();
        }
        (self.server_tick() + self.target_lead() - self.tick) as f64
    }

    fn position(&self) -> f64 {
        self.tick as f64 + self.accumulator * self.pace / self.tick_duration()
    }

    fn note_produced(&mut self, produced: i64) {
        if self.lead_tick.is_empty() {
            self.lead_tick.resize(LEAD_HISTORY, -1);
            self.lead_at.resize(LEAD_HISTORY, 0.0);
        }
        let slot = produced.rem_euclid(LEAD_HISTORY as i64) as usize;
        self.lead_tick[slot] = produced;
        self.lead_at[slot] = produced as f64 + self.accumulator * self.pace / self.tick_duration()
            - self.local_ticks;
    }

    fn steer_lead(&mut self, delta: f64) {
        self.trim_lead_samples();
        let error = self.lead_position() - self.position();
        if error > LEAD_RAISE_RATE * LEAD_SMOOTH_SECONDS * self.rate() {
            let jump = error.ceil() as i64;
            self.catch_up_count += 1;
            self.note(Note::CaughtUpReported {
                behind: jump,
                catch_ups: self.catch_up_count,
            });
            self.tick += jump;
            self.drift_scale = 1.0;
            return;
        }
        let early = self.last_arrival_lead - self.set.lead_slack_ticks;
        let slowest = if early <= LEAD_EARLY_TICKS {
            MAX_DRIFT_RATE
        } else {
            LEAD_RAISE_RATE
        };
        let correction = clampf(error * LEAD_GAIN, -slowest, LEAD_RAISE_RATE);
        self.drift_scale = 1.0 - correction;
        self.receive_excess += delta * self.rate() * self.pace * (1.0 / self.drift_scale - 1.0);
        while self.receive_excess >= 1.0 {
            self.receive_excess -= 1.0;
            self.received_tick -= 1;
            self.receive_slip += 1.0;
        }
        while self.receive_excess <= -1.0 {
            self.receive_excess += 1.0;
            self.received_tick += 1;
            self.receive_slip -= 1.0;
        }
    }
}

/// The engine's `maxf`, `minf`, `clampf` and `move_toward`, whose order decides equal and NaN values.
fn maxf(a: f64, b: f64) -> f64 {
    if a > b { a } else { b }
}
fn minf(a: f64, b: f64) -> f64 {
    if a < b { a } else { b }
}
fn clampf(v: f64, low: f64, high: f64) -> f64 {
    if v < low {
        low
    } else if v > high {
        high
    } else {
        v
    }
}
fn move_toward(from: f64, to: f64, delta: f64) -> f64 {
    if (to - from).abs() <= delta {
        to
    } else {
        from + if to - from > 0.0 { delta } else { -delta }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: f64 = 1.0 / 60.0;

    fn step(clock: &mut Clock, delta: f64) -> i64 {
        clock.begin_advance(delta);
        clock.advance(delta, 8)
    }

    #[test]
    fn a_steady_link_locks_and_stays() {
        let mut c = Clock::default();
        for t in 0..600 {
            assert!(step(&mut c, STEP) <= 2);
            c.sync_from_server(1000 + t, 50.0, false);
        }
        assert!(c.synced);
        assert_eq!(c.received_tick, 1599);
        assert_eq!(c.snap_count, 0);
        assert!(c.lead_error().abs() <= 1.0, "{}", c.lead_error());
        assert!(matches!(c.notes[0].0, Note::Synced { .. }));
    }

    #[test]
    fn reports_steer_the_lead_to_the_slack() {
        let mut c = Clock::default();
        step(&mut c, STEP);
        c.sync_from_server(1000, 100.0, false);
        // A command arrives `lead` early when the clock runs that far past what the link needs.
        let flight = 3;
        for t in 1..900 {
            step(&mut c, STEP);
            c.sync_from_server(1000 + t, 100.0, false);
            let input = c.tick;
            c.note_input_lead(input, input - (1000 + t) - 2 * flight);
        }
        assert!(c.lead_live);
        let early = c.tick - 1899 - 2 * flight;
        assert!((early - c.set.lead_slack_ticks).abs() <= 1, "{early}");
    }

    #[test]
    fn a_reset_keeps_the_counts_and_the_settings() {
        let mut c = Clock::default();
        c.set.tick_rate = 30;
        step(&mut c, STEP);
        c.sync_from_server(10, 20.0, false);
        c.sync_from_server(5000, 20.0, false);
        let snaps = c.snap_count;
        assert_eq!(snaps, 1);
        c.reset(7);
        assert_eq!((c.tick, c.received_tick, c.synced), (7, 0, false));
        assert_eq!((c.set.tick_rate, c.snap_count), (30, snaps));
    }

    #[test]
    fn pairs_round_as_the_scripts_vectors() {
        let p = Pair::new(0.1, 16_777_217.0);
        assert_eq!(p.x(), 0.1f32 as f64);
        assert_eq!(p.y(), 16_777_216.0);
    }
}
