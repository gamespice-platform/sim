//! `GSSimFlagView`: Fatal Contact's flag markers. The class owns each team's marker nodes and places them every frame:
//! the flight ease, what shows, the metres on the label, the carried pose. The script builds and frees the nodes,
//! writes the label through its own `_format_distance` and raises the arm.

use godot::classes::label_3d::DrawFlags as LabelFlag;
use godot::classes::sprite_base_3d::DrawFlags as SpriteFlag;
use godot::classes::{Camera3D, Label3D, Sprite3D};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_present::flag::{Eye, carried, ease, tenth};

/// The label is empty: there is no camera to measure from.
const NO_CAMERA: i64 = -1;
/// The label stands as it is.
const SAME: i64 = -2;

const FLYING: i64 = 1;
const CARRIED: i64 = 2;
const MARKED: i64 = 4;
const THROUGH: i64 = 8;
const CROUCHED: i64 = 16;
const LEFT: i64 = 32;

fn v(a: Vector3) -> Vec3 {
    Vec3::new(a.x, a.y, a.z)
}

fn g(a: Vec3) -> Vector3 {
    Vector3::new(a.x, a.y, a.z)
}

struct Marker {
    team: i64,
    view: Gd<Node3D>,
    plate: Gd<Node3D>,
    icon: Gd<Sprite3D>,
    label: Gd<Label3D>,
    tenth: i64,
    grip: Vector3,
    first: bool,
}

impl Marker {
    fn alive(&self) -> bool {
        self.view.is_instance_valid()
            && self.plate.is_instance_valid()
            && self.icon.is_instance_valid()
            && self.label.is_instance_valid()
    }

    /// Shows or hides the icon and its metres; the new tenth where the label must be told.
    fn mark(&mut self, bits: i64, eye: Option<Vector3>) -> i64 {
        let on = bits & MARKED != 0;
        let through = bits & THROUGH != 0;
        self.icon.set_visible(on);
        self.label.set_visible(on);
        // Rebuilds the material: written only when it changes.
        if self.icon.get_draw_flag(SpriteFlag::DISABLE_DEPTH_TEST) != through {
            self.icon
                .set_draw_flag(SpriteFlag::DISABLE_DEPTH_TEST, through);
        }
        if self.label.get_draw_flag(LabelFlag::DISABLE_DEPTH_TEST) != through {
            self.label
                .set_draw_flag(LabelFlag::DISABLE_DEPTH_TEST, through);
        }
        if !on {
            return SAME;
        }
        let now = eye.map_or(NO_CAMERA, |eye| {
            tenth(v(eye), v(self.icon.get_global_position()))
        });
        if now == self.tenth {
            return SAME;
        }
        self.tenth = now;
        now
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFlagView {
    markers: Vec<Marker>,
}

impl GSSimFlagView {
    fn of(&self, team: i64) -> Option<&Marker> {
        self.markers.iter().find(|m| m.team == team)
    }
}

#[godot_api]
impl GSSimFlagView {
    /// The marker of [param team]'s flag, replacing the one it had.
    #[func]
    fn track(
        &mut self,
        team: i64,
        view: Gd<Node3D>,
        plate: Gd<Node3D>,
        icon: Gd<Sprite3D>,
        label: Gd<Label3D>,
    ) {
        crate::calls::hit("GSSimFlagView.track");
        self.markers.retain(|m| m.team != team);
        self.markers.push(Marker {
            team,
            view,
            plate,
            icon,
            label,
            tenth: NO_CAMERA,
            grip: Vector3::ZERO,
            first: false,
        });
    }

    /// Forgets [param team]'s marker; its nodes are the script's to free.
    #[func]
    fn forget(&mut self, team: i64) {
        crate::calls::hit("GSSimFlagView.forget");
        self.markers.retain(|m| m.team != team);
    }

    /// One frame of [param team]'s marker at [param target], drawn [param scale] of its size. [param bits]: 1 in flight,
    /// 2 carried, 4 marked, 8 marked through walls, 16 carrier crouched, 32 left-handed. Returns the tenths of a metre
    /// the label must be told, -1 to clear it, -2 to leave it.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn step(
        &mut self,
        team: i64,
        target: Vector3,
        bits: i64,
        scale: f64,
        delta: f64,
        camera: Option<Gd<Camera3D>>,
        carrier: Option<Gd<Node3D>>,
    ) -> i64 {
        crate::calls::hit("GSSimFlagView.step");
        let Some(marker) = self.markers.iter_mut().find(|m| m.team == team) else {
            return SAME;
        };
        if !marker.alive() {
            return SAME;
        }
        let at = if bits & FLYING != 0 {
            g(ease(v(marker.view.get_position()), v(target), delta))
        } else {
            target
        };
        let size = Vector3::ONE * scale as f32;
        marker
            .view
            .set_transform(Transform3D::new(Basis::from_scale(size), at));
        marker.plate.set_visible(bits & CARRIED == 0);
        marker.view.set_visible(true);
        let eye = camera.map(|c| c.get_global_transform());
        let told = marker.mark(bits, eye.map(|e| e.origin));
        if let Some(carrier) = carrier {
            let body = carrier.get_global_transform();
            let pose = carried(
                eye.map(|e| Eye {
                    at: v(e.origin),
                    z: v(e.basis.col_c()),
                }),
                v(body.origin),
                v(body.basis.col_c()),
                bits & CROUCHED != 0,
                bits & LEFT != 0,
                scale,
            );
            let [x, y, z] = pose.columns.map(g);
            marker
                .view
                .set_global_transform(Transform3D::new(Basis::from_cols(x, y, z), g(pose.origin)));
            marker.grip = g(pose.grip);
            marker.first = pose.first;
        }
        told
    }

    /// Where the carrier's hand holds [param team]'s flag, as the last carried [method step] placed it.
    #[func]
    fn grip(&self, team: i64) -> Vector3 {
        crate::calls::hit("GSSimFlagView.grip");
        self.of(team).map_or(Vector3::ZERO, |m| m.grip)
    }

    /// Whether that step saw it through the carrier's own eyes.
    #[func]
    fn first(&self, team: i64) -> bool {
        crate::calls::hit("GSSimFlagView.first");
        self.of(team).is_some_and(|m| m.first)
    }
}
