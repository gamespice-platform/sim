//! `GSSimLocomotion`: which movement state a body is in, for `GSAnimationLocomotion` and `GSPlayerAnimState`. The rules
//! are the figure mind's own (`gs_sim_figure::mind`), so a figure decided there and a driver decided here agree.

use godot::builtin::AnyDictionary;
use godot::prelude::*;
use gs_sim_figure::mind::Mind;

use crate::figure_mind::Keys;

/// The states' names, numbered as `State`.
const STATES: [&str; 11] = [
    "idle",
    "walk",
    "run",
    "crouch_idle",
    "crouch_walk",
    "jump",
    "fall",
    "land",
    "climb",
    "swim",
    "dead",
];

struct Names([StringName; 11]);

impl Default for Names {
    fn default() -> Self {
        Self(STATES.map(StringName::from))
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimLocomotion {
    /// Whether a jump's or fall's state is held over the touch between two hops.
    #[var]
    hops: bool,
    #[init(val = Mind::new())]
    mind: Mind,
    keys: Keys,
    names: Names,
}

/// A script's thresholds, in the order `advance` takes them.
#[cfg(feature = "playlot")]
pub(crate) const THRESHOLDS: [&str; 9] = [
    "run_speed",
    "run_exit_speed",
    "move_speed",
    "move_exit_speed",
    "air_grace",
    "jump_speed",
    "land_time",
    "land_threshold",
    "land_stride_speed",
];

#[cfg(feature = "playlot")]
impl GSSimLocomotion {
    /// The state after `delta` more seconds of `motion`, by thresholds in the order of `THRESHOLDS`.
    pub(crate) fn on(
        &mut self,
        motion: &gs_sim_figure::mind::Motion,
        delta: f64,
        by: [f64; 9],
    ) -> StringName {
        let t = &mut self.mind.tune;
        [
            t.run_speed,
            t.run_exit_speed,
            t.move_speed,
            t.move_exit_speed,
            t.air_grace,
            t.jump_speed,
            t.land_time,
            t.land_threshold,
            t.land_stride_speed,
        ] = by;
        let state = self.mind.walk(motion, delta, motion.speed, self.hops);
        self.names.0[state as usize].clone()
    }
}

#[godot_api]
impl GSSimLocomotion {
    /// The state after [param delta] more seconds of [param motion]. [param speed_now] stands in for its `speed`, NAN
    /// for none; the rest are the script's thresholds.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn advance(
        &mut self,
        motion: AnyDictionary,
        delta: f64,
        speed_now: f64,
        run_speed: f64,
        run_exit_speed: f64,
        move_speed: f64,
        move_exit_speed: f64,
        air_grace: f64,
        jump_speed: f64,
        land_time: f64,
        land_threshold: f64,
        land_stride_speed: f64,
    ) -> StringName {
        crate::calls::hit("GSSimLocomotion.advance");
        let t = &mut self.mind.tune;
        t.run_speed = run_speed;
        t.run_exit_speed = run_exit_speed;
        t.move_speed = move_speed;
        t.move_exit_speed = move_exit_speed;
        t.air_grace = air_grace;
        t.jump_speed = jump_speed;
        t.land_time = land_time;
        t.land_threshold = land_threshold;
        t.land_stride_speed = land_stride_speed;
        let motion = self.keys.read(&motion);
        let state = self.mind.walk(&motion, delta, speed_now, self.hops);
        self.names.0[state as usize].clone()
    }

    /// Back to standing on the floor.
    #[func]
    pub(crate) fn forget(&mut self) {
        crate::calls::hit("GSSimLocomotion.forget");
        self.mind.forget();
    }

    /// How long the feet have been off the floor, in seconds.
    #[func]
    fn air_time(&self) -> f64 {
        crate::calls::hit("GSSimLocomotion.air_time");
        self.mind.air_time()
    }
}
