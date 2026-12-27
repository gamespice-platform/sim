//! `GSSimConcussion`: the local player's shake from a blast close by, stepped once a frame while it lasts.

use godot::prelude::*;
use gs_sim_present::concussion::{self, Concussion};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimConcussion {
    state: Concussion,
}

#[godot_api]
impl GSSimConcussion {
    #[constant]
    const API: i64 = 1;

    /// A blast [param distance] metres off, felt within [param radius], behind a wall or not ([param covered]), a full one
    /// wearing off over [param seconds]. Answers how hard it hit, 0 to 1.
    #[func]
    fn blast(&mut self, distance: f64, radius: f64, covered: bool, seconds: f64) -> f64 {
        crate::calls::hit("GSSimConcussion.blast");
        let strength = concussion::severity(distance, radius, covered);
        self.state.hit(strength, seconds);
        strength
    }

    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimConcussion.clear");
        self.state.clear();
    }

    /// One frame: `[aim yaw step, aim pitch step (radians), mouse sensitivity factor, strength left, gun pitch, gun yaw,
    /// gun roll (degrees)]`.
    #[func]
    fn step(&mut self, delta: f64) -> PackedFloat64Array {
        crate::calls::hit("GSSimConcussion.step");
        let s = self.state.step(delta);
        PackedFloat64Array::from(&[
            s.yaw, s.pitch, s.look, s.level, s.gun[0], s.gun[1], s.gun[2],
        ])
    }
}
