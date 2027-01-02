//! The view model's lens (`GSViewLens.apply`): the X and Y scale that draws the hands at their own field of view under
//! the camera's, and the pull along Z that keeps them at the depth they were posed at.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use crate::game_frame::float;
use godot::classes::{Camera3D, INode, Node3D};
use godot::prelude::*;

const REFERENCE_FOV: f64 = 90.0;
const REFERENCE_DEPTH: f64 = 0.55;
const MAX_PULL_IN: f64 = 0.1;

pub(crate) fn lens_scale(camera: f64, hands: f64) -> f64 {
    if hands <= 1.0 || hands >= 179.0 || camera <= 1.0 || camera >= 179.0 {
        return 1.0;
    }
    (camera.to_radians() * 0.5).tan() / (hands.to_radians() * 0.5).tan()
}

/// Lenses `model`, a direct child of `camera` (no lens without one).
pub(crate) fn place(
    model: &mut Gd<Node3D>,
    camera: Option<&Gd<Camera3D>>,
    hands: f64,
    depth_comp: f64,
    extra_z: f64,
) {
    let k = camera.map_or(1.0, |c| lens_scale(f64::from(c.get_fov()), hands)) as f32;
    model.set_scale(Vector3::new(k, k, 1.0));
    // A wider hands lens shrinks the gun, so pull it in. Sized at the reference field of view, not the camera's,
    // or zooming through the sights would move the gun.
    let size = camera.map_or(1.0, |_| lens_scale(REFERENCE_FOV, hands));
    let pull = ((size - 1.0) * REFERENCE_DEPTH * depth_comp).max(-MAX_PULL_IN);
    model.set_position(Vector3::new(0.0, 0.0, (-pull + extra_z) as f32));
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimViewLens {}

#[godot_api]
impl GSSimViewLens {
    /// Lenses `model`, a direct child of `camera` (no lens without one).
    #[func]
    fn apply(
        &self,
        mut model: Gd<Node3D>,
        camera: Option<Gd<Camera3D>>,
        hands: f64,
        depth_comp: f64,
        extra_z: f64,
    ) {
        crate::calls::hit("GSSimViewLens.apply");
        place(&mut model, camera.as_ref(), hands, depth_comp, extra_z);
    }
}

/// A tool's kick is gone in a sixth of a second, and pushes the model back this far, in metres.
const KICK_FADE: f64 = 6.0;
const KICK_BACK: f64 = 0.05;

/// `GSSimToolLens`: a child of a gs-props `GSToolView` that lenses it, with the kick of its last use, on every drawn frame.
#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimToolLens {
    left: f64,
    camera: Option<Gd<Camera3D>>,
    base: Base<Node>,
}

#[godot_api]
impl GSSimToolLens {
    /// The tool was used.
    #[func]
    fn kick(&mut self) {
        crate::calls::hit("GSSimToolLens.kick");
        self.left = 1.0;
    }

    /// How much of the last kick is left, 1 to 0.
    #[func]
    fn kick_left(&self) -> f64 {
        crate::calls::hit("GSSimToolLens.kick_left");
        self.left
    }

    /// One drawn frame. The script is asked for its camera (`_find_camera`) until there is one.
    #[func]
    fn frame(&mut self, delta: f64) {
        crate::calls::hit("GSSimToolLens.frame");
        let parent = self.base().get_parent();
        let Some(mut view) = parent.and_then(|p| p.try_cast::<Node3D>().ok()) else {
            return;
        };
        self.left = (self.left - delta * KICK_FADE).max(0.0);
        if !self.camera.as_ref().is_some_and(Gd::is_instance_valid) {
            self.camera = view.call("_find_camera", &[]).try_to().ok();
        }
        let hands = float(&view.get("hands_fov"));
        place(
            &mut view,
            self.camera.as_ref(),
            hands,
            1.0,
            self.left * KICK_BACK,
        );
    }
}

#[godot_api]
impl INode for GSSimToolLens {
    fn process(&mut self, delta: f64) {
        self.frame(delta);
    }
}
