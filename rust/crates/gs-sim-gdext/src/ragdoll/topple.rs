//! `GSSimRagdollTopple`: a one-piece body tipping over like a stick about the edge of its footprint
//! (`GSPlayerRagdoll`'s topple style, gs-player-char).

use std::f64::consts::FRAC_PI_2;

use godot::prelude::*;

/// The angular speed a stick starts with, radians a second each second.
const START: f64 = 2.0;
/// What a stick lying flat gains on top, radians a second each second.
const LEAN: f64 = 9.0;

/// One body's topple.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRagdollTopple {
    body: Option<Gd<Node3D>>,
    start: Transform3D,
    pivot: Vector3,
    axis: Vector3,
    angle: f64,
    spin: f64,
}

#[godot_api]
impl GSSimRagdollTopple {
    /// Topples [param body] from where it is, about [param axis] through [param pivot].
    #[func]
    pub(super) fn begin(&mut self, body: Gd<Node3D>, pivot: Vector3, axis: Vector3) {
        crate::calls::hit("GSSimRagdollTopple.begin");
        self.start = body.get_global_transform();
        self.body = Some(body);
        self.pivot = pivot;
        self.axis = axis;
        self.angle = 0.0;
        self.spin = 0.0;
    }

    /// Turns the body on by [param delta] seconds: gravity on a stick, roughly, so it turns faster
    /// the further over it is. True once it lies flat.
    #[func]
    fn advance(&mut self, delta: f64) -> bool {
        crate::calls::hit("GSSimRagdollTopple.advance");
        self.turn_on(delta)
    }
}

impl GSSimRagdollTopple {
    /// [method advance], for the native step.
    pub(super) fn turn_on(&mut self, delta: f64) -> bool {
        let Some(body) = self.body.as_mut().filter(|body| body.is_instance_valid()) else {
            return false;
        };
        self.spin += (START + LEAN * self.angle.sin()) * delta;
        self.angle = (self.angle + self.spin * delta).min(FRAC_PI_2);
        let turn = Transform3D::new(
            Basis::from_axis_angle(self.axis, self.angle as f32),
            Vector3::ZERO,
        );
        let about = Transform3D::new(Basis::IDENTITY, self.pivot)
            * turn
            * Transform3D::new(Basis::IDENTITY, -self.pivot);
        body.set_global_transform(about * self.start);
        self.angle >= FRAC_PI_2
    }
}
