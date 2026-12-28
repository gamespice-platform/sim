//! The local body's footsteps, handed from the footstep pass to the view pose inside Rust.

use std::cell::Cell;

use godot::classes::Engine;
use godot::obj::Singleton;
use gs_sim_hold::weapon_pose::Feet;

thread_local! {
    static FEET: Cell<Option<(u64, Feet)>> = const { Cell::new(None) };
}

fn frame() -> u64 {
    Engine::singleton().get_physics_frames()
}

/// This physics frame's footsteps of the local body.
pub fn publish(feet: Feet) {
    FEET.set(Some((frame(), feet)));
}

/// The newest footsteps, unless they are older than two physics frames (stopped, airborne, no local body).
pub fn now() -> Option<Feet> {
    let now = frame();
    FEET.get()
        .filter(|(at, _)| now.saturating_sub(*at) <= 2)
        .map(|(_, feet)| feet)
}
