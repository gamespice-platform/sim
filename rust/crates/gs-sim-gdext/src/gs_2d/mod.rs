//! `GSSim2D`: what GameSpice 2D does every tick and frame around its motor.
//!
//! A controller's tick (`controller`), an arena's bodies into its grid (`grid`), a mirrored entity's net fields
//! (`net`) and the camera's frame (`camera`). It keeps nothing: the scripts hold the state, and a game's own class
//! still answers the hooks it overrides.

mod camera;
pub(crate) mod command;
mod controller;
mod sampler;
pub(crate) mod grid;
pub(crate) mod net;
pub(crate) mod piece;
pub(crate) mod scatter;

use godot::builtin::AnyDictionary;
use godot::classes::{Camera2D, Node2D};
use godot::prelude::*;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSim2D {}

#[godot_api]
impl GSSim2D {
    /// `GS2DController._physics_process`: the whole ticks `delta` completes, or a mirrored state shown.
    #[func]
    fn controller_step(&self, controller: Gd<Node2D>, delta: f64) {
        crate::calls::hit("GSSim2D.controller_step");
        controller::step(&controller, delta);
    }

    /// `GS2DController.simulate_tick`.
    #[func]
    fn controller_tick(&self, controller: Gd<Node2D>, tick: i64, delta: f64) {
        crate::calls::hit("GSSim2D.controller_tick");
        controller::tick(&controller, tick, delta);
    }

    /// `GS2DController._publish`: the node where its state is.
    #[func]
    fn controller_publish(&self, controller: Gd<Node2D>) {
        crate::calls::hit("GSSim2D.controller_publish");
        controller::publish(&controller);
    }

    /// `GS2DController.apply_state`: a received state over the controller's own.
    #[func]
    fn controller_apply(&self, controller: Gd<Node2D>, remote: Option<Gd<Object>>) {
        crate::calls::hit("GSSim2D.controller_apply");
        if let Some(remote) = remote {
            controller::apply_state(&controller, &remote);
        }
    }

    /// `GS2DArena.sync_grid`: every active state placed in the arena's grid, and the rest out of it.
    #[func]
    fn sync_grid(&self, grid: Gd<Object>, states: AnyDictionary) {
        crate::calls::hit("GSSim2D.sync_grid");
        grid::sync(&grid, states);
    }

    /// `GS2DNetSync.pull`: a state onto the node that replicates it.
    #[func]
    fn net_pull(&self, state: Option<Gd<Object>>, target: Option<Gd<Object>>) {
        crate::calls::hit("GSSim2D.net_pull");
        if let (Some(state), Some(target)) = (state, target) {
            net::pull(&state, target);
        }
    }

    /// `GS2DNetSync.push`: received fields onto a state, with the radius `rules` give the mass.
    #[func]
    fn net_push(
        &self,
        source: Option<Gd<Object>>,
        state: Option<Gd<Object>>,
        rules: Option<Gd<Object>>,
    ) {
        crate::calls::hit("GSSim2D.net_push");
        if let (Some(source), Some(state)) = (source, state) {
            net::push(&source, state, rules.as_ref());
        }
    }

    /// `GS2DCameraRig._process`: follow, zoom, clamp.
    #[func]
    fn camera_step(&self, rig: Gd<Camera2D>, delta: f64) {
        crate::calls::hit("GSSim2D.camera_step");
        camera::step(rig, delta);
    }

    /// One stock stage of the camera, for a game's override that calls its `super`.
    #[func]
    fn camera_follow(&self, rig: Gd<Camera2D>, delta: f64) {
        crate::calls::hit("GSSim2D.camera_follow");
        camera::follow(rig, delta);
    }

    #[func]
    fn camera_zoom(&self, rig: Gd<Camera2D>, delta: f64) {
        crate::calls::hit("GSSim2D.camera_zoom");
        camera::zoom(rig, delta);
    }

    #[func]
    fn camera_clamp(&self, rig: Gd<Camera2D>) {
        crate::calls::hit("GSSim2D.camera_clamp");
        camera::clamp(rig);
    }

    /// The radius of the body the rig follows, 0 when it has none.
    #[func]
    fn camera_target_radius(&self, rig: Gd<Camera2D>) -> f64 {
        crate::calls::hit("GSSim2D.camera_target_radius");
        camera::target_radius(&rig)
    }
}
