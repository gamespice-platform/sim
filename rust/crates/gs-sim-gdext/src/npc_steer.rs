//! `GSSimNpcSteer`: a tick's NPC bodies steered and turned in one call.
//!
//! gs-npc's `GSNpcBrain.steer_toward` and `face` for a list of 3D bodies, one after another in the
//! list's order, so a body meets the ones before it where they already moved to, as the script's do.

use godot::builtin::math::ApproxEq;
use godot::classes::{CharacterBody3D, Node3D, RigidBody3D};
use godot::prelude::*;
use gs_sim_math::Vec3;

/// The horizontal way from `at` to `to`; `None` when they are as good as above one another.
fn heading(at: Vector3, to: Vector3) -> Option<Vec3> {
    let d = to - at;
    let flat = Vec3::new(d.x, 0.0, d.z);
    (f64::from(flat.length()) >= 0.001).then(|| flat.normalized())
}

/// A walker's velocity for this step: the wanted horizontal, and gravity or the floor on `y`.
fn walk(velocity_y: f32, heading: Vec3, speed: f64, on_floor: bool, delta: f64) -> Vector3 {
    let wanted = heading.scale(speed);
    let y = if on_floor {
        0.0
    } else {
        (f64::from(velocity_y) - 9.8 * delta) as f32
    };
    Vector3::new(wanted.x, y, wanted.z)
}

/// Turns `body` along `heading` from where it is now, as `GSNpcBrain.face`.
fn face(body: &mut Gd<Node3D>, heading: Vec3) {
    if f64::from(heading.length()) < 0.001 {
        return;
    }
    let ahead = heading.normalized();
    let origin = body.get_global_position();
    let target = origin + Vector3::new(ahead.x, ahead.y, ahead.z);
    if origin.is_finite() && !target.approx_eq(&origin) {
        body.look_at(target);
    }
}

/// One body's step toward `to`; false when it is there already.
fn steer_one(mut body: Gd<Node3D>, to: Vector3, speed: f64, delta: f64) -> bool {
    let Some(way) = heading(body.get_global_position(), to) else {
        return false;
    };
    if let Ok(mut walker) = body.clone().try_cast::<CharacterBody3D>() {
        let (y, floor) = (walker.get_velocity().y, walker.is_on_floor());
        walker.set_velocity(walk(y, way, speed, floor, delta));
        walker.move_and_slide();
    } else if let Ok(mut rigid) = body.clone().try_cast::<RigidBody3D>() {
        let wanted = way.scale(speed);
        // `y` stays the body's own, or gravity and every impulse would be cancelled.
        let y = rigid.get_linear_velocity().y;
        rigid.set_linear_velocity(Vector3::new(wanted.x, y, wanted.z));
    } else {
        let step = way.scale(speed).scale(delta);
        let at = body.get_global_position();
        body.set_global_position(at + Vector3::new(step.x, step.y, step.z));
    }
    face(&mut body, way);
    true
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcSteer {}

#[godot_api]
impl GSSimNpcSteer {
    /// Steers each of [param nodes] toward its entry in [param targets] at its speed (m/s) for its seconds in
    /// [param deltas], in order. A null, freed or non-3D node is passed over. Answers the bodies steered; -1,
    /// with nothing moved, when the lists differ in length.
    #[func]
    fn steer(
        &self,
        nodes: VarArray,
        targets: PackedVector3Array,
        speeds: PackedFloat64Array,
        deltas: PackedFloat64Array,
    ) -> i64 {
        crate::calls::hit("GSSimNpcSteer.steer");
        let n = nodes.len();
        if targets.len() != n || speeds.len() != n || deltas.len() != n {
            return -1;
        }
        let mut steered = 0;
        for (i, &to) in targets.as_slice().iter().enumerate() {
            let body = nodes
                .get(i)
                .and_then(|v| v.try_to::<Option<Gd<Node3D>>>().ok().flatten());
            if let Some(body) = body {
                let (speed, delta) = (speeds.as_slice()[i], deltas.as_slice()[i]);
                steered += i64::from(steer_one(body, to, speed, delta));
            }
        }
        steered
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heading_is_flat_and_unit() {
        let way = heading(Vector3::new(1.0, 5.0, 1.0), Vector3::new(4.0, -2.0, 5.0));
        assert_eq!(way, Some(Vec3::new(3.0 / 5.0, 0.0, 4.0 / 5.0)));
        assert_eq!(heading(Vector3::ZERO, Vector3::new(0.0, 9.0, 0.0)), None);
        assert_eq!(heading(Vector3::ZERO, Vector3::new(0.0009, 0.0, 0.0)), None);
    }

    #[test]
    fn gravity_is_summed_in_f64() {
        let way = Vec3::new(1.0, 0.0, 0.0);
        let delta = 1.0 / 60.0;
        let falling = walk(-3.3, way, 4.0, false, delta);
        let y = (f64::from(-3.3_f32) - 9.8 * delta) as f32;
        assert_eq!(falling, Vector3::new(4.0, y, 0.0));
        assert_eq!(
            walk(-3.3, way, 4.0, true, delta),
            Vector3::new(4.0, 0.0, 0.0)
        );
    }
}
