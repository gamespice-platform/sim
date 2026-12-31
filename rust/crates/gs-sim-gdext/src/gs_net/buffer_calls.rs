//! The buffer half of `GSSimInterpolator`: what gs-net's `GSNetInterpolator` asks once per snapshot and once per frame.

use crate::interp::GSSimInterpolator;
use godot::classes::Time;
use godot::prelude::*;

use super::buffer::Settings;

#[godot_api(secondary)]
impl GSSimInterpolator {
    /// Starts the buffer at `snapshots` (`GSNetConfig.interpolation_buffer`).
    #[func]
    fn buffer_start(&mut self, snapshots: f64) {
        crate::calls::hit("GSSimInterpolator.buffer_start");
        self.buffer.start(snapshots);
    }

    /// The buffer's settings, in `GSNetConfig` order: adaptive, tick rate, ticks per snapshot, longest extrapolation
    /// (seconds), and the resume ease's longest gap and length.
    #[func]
    pub(crate) fn buffer_configure(
        &mut self,
        adaptive: bool,
        tick_rate: f64,
        ticks_per_snapshot: f64,
        max_extrapolation_sec: f64,
        ease_max: f64,
        ease_sec: f64,
    ) {
        crate::calls::hit("GSSimInterpolator.buffer_configure");
        self.buffer.settings = Settings {
            adaptive,
            tick_rate,
            ticks_per_snapshot,
            max_extrapolation_sec,
            ease_max,
            ease_sec,
        };
    }

    /// A snapshot arrived. Whether the drawn delay crossed a whole snapshot.
    #[func]
    pub(crate) fn note_arrival(&mut self) -> bool {
        crate::calls::hit("GSSimInterpolator.note_arrival");
        let now = Time::singleton().get_ticks_msec() as i64;
        self.buffer.arrival(now).is_some()
    }

    /// The snapshot of `tick` was read with the receive timeline at `received`. Returns as `note_arrival`.
    #[func]
    pub(crate) fn note_lateness(&mut self, tick: i64, received: i64) -> bool {
        crate::calls::hit("GSSimInterpolator.note_lateness");
        self.buffer.late(tick, received).is_some()
    }

    /// Moves the drawn delay toward its target by what `elapsed` seconds of frame allow.
    #[func]
    fn advance(&mut self, elapsed: f64) {
        crate::calls::hit("GSSimInterpolator.advance");
        self.buffer.advance(elapsed);
    }

    /// One frame: `advance`, then every identity drawn the delay behind `server_tick`. A negative `elapsed` leaves the
    /// delay where it is. Returns how many entities were sampled.
    #[func]
    pub(crate) fn frame(&mut self, identities: AnyArray, server_tick: f64, elapsed: f64) -> i64 {
        crate::calls::hit("GSSimInterpolator.frame");
        if elapsed >= 0.0 {
            self.buffer.advance(elapsed);
        }
        let s = self.buffer.settings;
        self.apply_all(
            identities,
            server_tick,
            server_tick - self.buffer.delay_ticks(),
            self.buffer.frame_elapsed,
            self.buffer.max_ticks(),
            s.ease_max,
            s.ease_sec,
        )
    }

    /// Draws one entity as `frame` does, without moving the delay.
    #[func]
    fn draw_one(&mut self, net_id: i64, behaviours: AnyArray, server_tick: f64) -> bool {
        crate::calls::hit("GSSimInterpolator.draw_one");
        let s = self.buffer.settings;
        self.apply(
            net_id,
            behaviours,
            server_tick,
            server_tick - self.buffer.delay_ticks(),
            self.buffer.frame_elapsed,
            self.buffer.max_ticks(),
            s.ease_max,
            s.ease_sec,
        )
    }

    /// The snapshot ticks around `render`, `(-1, -1)` before the oldest held.
    #[func]
    fn bracket_at(&self, render: f64) -> Vector2i {
        crate::calls::hit("GSSimInterpolator.bracket_at");
        let (older, newer) = self.buffer.bracket(render);
        Vector2i::new(older as i32, newer as i32)
    }

    #[func]
    fn delay_snapshots(&self) -> f64 {
        crate::calls::hit("GSSimInterpolator.delay_snapshots");
        self.buffer.delay
    }

    #[func]
    fn buffer_hold(&mut self, snapshots: f64) {
        crate::calls::hit("GSSimInterpolator.buffer_hold");
        self.buffer.delay = snapshots;
        self.buffer.target = snapshots;
    }

    #[func]
    pub(crate) fn delay_ticks(&self) -> f64 {
        crate::calls::hit("GSSimInterpolator.delay_ticks");
        self.buffer.delay_ticks()
    }

    #[func]
    fn delay_ms(&self) -> f64 {
        crate::calls::hit("GSSimInterpolator.delay_ms");
        self.buffer.delay_ms()
    }

    /// For a console: `[target delay, 95th percentile lateness in ticks, snapshots lost in the window, arrival interval
    /// ms, arrival jitter ms]`.
    #[func]
    fn buffer_state(&mut self) -> PackedFloat64Array {
        crate::calls::hit("GSSimInterpolator.buffer_state");
        let late = self.buffer.late_ticks();
        PackedFloat64Array::from([
            self.buffer.target,
            late,
            self.buffer.lost_in_window() as f64,
            self.buffer.interval_ms,
            self.buffer.jitter_ms,
        ])
    }
}
