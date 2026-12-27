//! `GSSimRoundView` and `GSSimKnifeView`: what a client draws of rockets, grenades and thrown knives each frame
//! (`gs_sim_present::thrown`), for FC's `fc_projectile_view.gd` and gs-weapon's `GSWeaponKnives`.
//! The scripts make, keep and free the nodes.

use crate::ribbons::v;
use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_math::{Vec3, Xform};
use gs_sim_present::thrown::{self, Ease};

pub(crate) fn g(p: Vec3) -> Vector3 {
    Vector3::new(p.x, p.y, p.z)
}

pub(crate) fn placed(x: &Xform) -> Transform3D {
    Transform3D::new(
        Basis::from_rows(g(x.rows[0]), g(x.rows[1]), g(x.rows[2])),
        g(x.origin),
    )
}

/// One drawn round.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRoundView {
    node: Option<Gd<Node3D>>,
    trail: Option<Gd<Node3D>>,
    light: Option<Gd<Node3D>>,
    half: f32,
    least: f64,
    back: f64,
    ease: Ease,
    heard: thrown::Heard,
    normal: Vector3,
}

#[godot_api]
impl GSSimRoundView {
    /// Draws on [param node]. [param trail] is its CPUParticles3D or null, never born along less than [param least]
    /// metres either way and starting [param back] metres behind the middle. A launcher's own `Missile` under [param node]
    /// puts its motor at its own tail instead, sized to the round.
    #[func]
    fn bind(&mut self, node: Gd<Node3D>, trail: Option<Gd<Node3D>>, least: f64, back: f64) {
        crate::calls::hit("GSSimRoundView.bind");
        let extents = trail.as_ref().map(|t| t.get("emission_box_extents"));
        self.half = extents
            .and_then(|e| e.try_to::<Vector3>().ok())
            .map_or(0.0, |e| e.z);
        let fitted = trail
            .as_ref()
            .and_then(|t| crate::motor_fit::fit(&node, t.clone(), least));
        let back = fitted.unwrap_or(back);
        self.node = Some(node);
        self.trail = trail;
        self.light = None;
        self.least = least;
        self.back = back;
        self.ease = Ease::default();
        self.heard = thrown::Heard::default();
    }

    /// Starts the round [param offset] off its path, back on it after [param seconds]; [param light] (or null) is shown then.
    #[func]
    fn ease(&mut self, offset: Vector3, seconds: f64, light: Option<Gd<Node3D>>) {
        crate::calls::hit("GSSimRoundView.ease");
        self.ease = Ease::new(v(offset), seconds);
        self.light = light;
    }

    /// One frame: the place, the smoke's length, whether it shows and the turn. A round with a fuse ([param fused]) tumbles
    /// until it is [param resting]; one without points along [param velocity], hidden within [param near] metres of the
    /// camera while it eases. [param fresh] is its first frame. Answers what there is to hear of a fused one: above 0
    /// the speed it just knocked into something with ([method impact_normal] points away from it), below 0 the speed it
    /// is rolling at (now and then, not every frame), 0 nothing.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn step(
        &mut self,
        position: Vector3,
        velocity: Vector3,
        fused: bool,
        resting: bool,
        fresh: bool,
        near: f64,
        delta: f64,
    ) -> f64 {
        crate::calls::hit("GSSimRoundView.step");
        let Some(node) = self.node.as_mut().filter(|n| n.is_instance_valid()) else {
            return 0.0;
        };
        let (heard, normal) = if fused {
            self.heard.step(v(velocity), fresh, resting, delta)
        } else {
            (0.0, Vec3::default())
        };
        if heard > 0.0 {
            self.normal = g(normal);
        }
        let was = node.get_global_position();
        let easing = self.ease.running();
        node.set_global_position(position + g(self.ease.step(delta)));
        if easing && !self.ease.running() {
            let light = self.light.take().filter(|l| l.is_instance_valid());
            if let Some(mut light) = light {
                light.set_visible(true);
            }
        }
        let at = node.get_global_position();
        if let Some(trail) = self.trail.as_mut().filter(|t| t.is_instance_valid()) {
            let moved = if fresh {
                0.0
            } else {
                v(was).distance_to(v(at))
            };
            if let Some(half) = thrown::trail_half(self.half, moved, self.least) {
                self.half = half as f32;
                let extents = Vector3::new(0.02, 0.02, self.half);
                trail.set("emission_box_extents", &extents.to_variant());
                let mut place = trail.get_position();
                place.z = (self.back + half) as f32;
                trail.set_position(place);
            }
        }
        let hidden = !fused && self.ease.running() && at_the_eye(node, at, near);
        node.set_visible(!hidden);
        if !fused && f64::from(v(velocity).length_squared()) > 0.01 {
            let up = g(thrown::flight_up(v(velocity)));
            node.look_at_ex(position + velocity).up(up).done();
        } else if !resting {
            // Tumbles as fast as it travels, whatever the frame rate.
            let turn = (f64::from(velocity.length()) * delta * 1.4).min(0.5);
            node.rotate_x(turn as f32);
        }
        heard
    }

    /// Away from what the last knock [method step] answered was against.
    #[func]
    fn impact_normal(&self) -> Vector3 {
        crate::calls::hit("GSSimRoundView.impact_normal");
        self.normal
    }
}

/// Whether `at` is within `near` metres of the camera that draws `node`.
fn at_the_eye(node: &Gd<Node3D>, at: Vector3, near: f64) -> bool {
    let camera = node.get_viewport().and_then(|w| w.get_camera_3d());
    camera.is_some_and(|c| {
        let away = v(c.get_global_position()) - v(at);
        f64::from(away.length_squared()) < near * near
    })
}

/// A knife in flight.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimKnifeView {}

#[godot_api]
impl GSSimKnifeView {
    /// Places [param holder] at [param at] along [param facing] and turns [param model] in it by [param spun] radians, end
    /// over end about its own [param centre].
    #[func]
    fn fly(
        &self,
        mut holder: Gd<Node3D>,
        mut model: Gd<Node3D>,
        at: Vector3,
        facing: Vector3,
        centre: Vector3,
        spun: f64,
    ) {
        crate::calls::hit("GSSimKnifeView.fly");
        holder.set_global_transform(placed(&thrown::knife_holder(v(facing), v(at))));
        model.set_transform(placed(&thrown::knife_tumble(spun, v(centre))));
    }
}
