//! The frames of a `cl_perf` recording: their times, the engine's process and physics times and the ticks a frame ran.
//! `FcFrameProbe.report_frames` hears them once an interval.

use godot::classes::performance::Monitor;
use godot::classes::{Engine, Performance};
use godot::prelude::*;

/// What the frames since the last report took.
#[derive(Default)]
struct Window {
    frames: PackedFloat32Array,
    elapsed: f64,
    process_sum: f64,
    process_max: f64,
    physics_sum: f64,
    physics_max: f64,
    steps_max: i64,
}

#[derive(Default)]
pub(super) struct FrameLog {
    window: Window,
    interval: f64,
    /// When the last frame was, 0 before the first.
    last_usec: i64,
    /// The physics frame it saw.
    last_step: Option<i64>,
}

impl FrameLog {
    /// Whether a recording has begun.
    pub(super) fn running(&self) -> bool {
        self.interval > 0.0
    }

    /// Forgets everything once the recording stops.
    pub(super) fn stop(&mut self) {
        if self.interval > 0.0 {
            *self = Self::default();
        }
    }

    /// Notes one frame; the arguments of the report when `interval` seconds have passed. The wall time counts, not
    /// `delta`, which the engine clamps: the stalls are what this shows.
    pub(super) fn note(&mut self, now: i64, delta: f64, interval: f64) -> Option<Vec<Variant>> {
        if self.interval != interval {
            *self = Self {
                interval,
                ..Self::default()
            };
        }
        let spent = if self.last_usec == 0 {
            delta
        } else {
            (now - self.last_usec) as f64 / 1_000_000.0
        };
        self.last_usec = now;
        let monitors = Performance::singleton();
        let process = monitors.get_monitor(Monitor::TIME_PROCESS);
        let physics = monitors.get_monitor(Monitor::TIME_PHYSICS_PROCESS);
        let step = Engine::singleton().get_physics_frames() as i64;
        let w = &mut self.window;
        w.frames.push(spent as f32);
        w.process_sum += process;
        w.process_max = w.process_max.max(process);
        w.physics_sum += physics;
        w.physics_max = w.physics_max.max(physics);
        if let Some(before) = self.last_step.replace(step) {
            w.steps_max = w.steps_max.max(step - before);
        }
        w.elapsed += spent;
        if w.elapsed < interval {
            return None;
        }
        let w = std::mem::take(&mut self.window);
        Some(vec![
            w.frames.to_variant(),
            w.elapsed.to_variant(),
            w.process_sum.to_variant(),
            w.process_max.to_variant(),
            w.physics_sum.to_variant(),
            w.physics_max.to_variant(),
            w.steps_max.to_variant(),
        ])
    }
}
