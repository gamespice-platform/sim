//! `GSSimClock`: the clocks and the camera an addon's `Callable` fields hold until a game puts its own there. Taken
//! with `GSSimStatic.of`, so a field read every tick or frame runs no script.

use godot::classes::Time;
use godot::prelude::*;

#[derive(GodotClass)]
#[class(base = Object, no_init)]
pub struct GSSimClock;

#[godot_api]
impl GSSimClock {
    /// Whole seconds since the Unix epoch.
    #[func]
    fn unix_sec() -> i64 {
        crate::calls::hit("GSSimClock.unix_sec");
        Time::singleton().get_unix_time_from_system() as i64
    }

    /// Seconds since the Unix epoch.
    #[func]
    fn unix_time() -> f64 {
        crate::calls::hit("GSSimClock.unix_time");
        Time::singleton().get_unix_time_from_system()
    }

    /// Seconds since the engine started.
    #[func]
    fn ticks_sec() -> f64 {
        crate::calls::hit("GSSimClock.ticks_sec");
        Time::singleton().get_ticks_usec() as f64 / 1_000_000.0
    }

    /// `GSKillViewRules.Camera.EYE`.
    #[func]
    fn eye_camera() -> i64 {
        crate::calls::hit("GSSimClock.eye_camera");
        0
    }
}
