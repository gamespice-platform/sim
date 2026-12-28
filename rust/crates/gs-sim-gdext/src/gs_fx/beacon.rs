//! `GSSimFxBeacon`: `GSFxBeacon.advance` for one marker a script moves itself.

use godot::classes::Node3D;
use godot::prelude::*;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFxBeacon {}

#[godot_api]
impl GSSimFxBeacon {
    /// Moves `marker` on by `delta`; whether it pinged. An override of `advance` is not asked: it may be the caller.
    #[func]
    fn advance(&self, mut marker: Gd<Node3D>, delta: f64) -> bool {
        crate::calls::hit("GSSimFxBeacon.advance");
        crate::player_present::beacon::pulse(&mut marker, delta)
    }
}
