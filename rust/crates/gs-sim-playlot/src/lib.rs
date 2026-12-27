//! Playlot's per-tick searches, pure: which of many rows have any work for the game's script this tick.
//!
//! Each answers exactly what the script's own test answers, so the script can act on the short list it gets back.
//! [`drive`] and [`facing`] are the step a toy NPC takes, worked out as its script does.

use gs_sim_figure::quat_arc;
use gs_sim_math::{Vec3, basis_from_quat, clampf, maxf};

/// GDScript's `CMP_EPSILON` as `is_equal_approx` on two floats uses it.
const CMP_EPSILON: f64 = 0.00001;

/// `velocity.length_squared() > limit_sq` as GDScript runs it: single precision sums, compared in double.
#[must_use]
pub fn is_fast(velocity: [f32; 3], limit_sq: f64) -> bool {
    let [x, y, z] = velocity;
    f64::from(x * x + y * y + z * z) > limit_sq
}

/// GDScript's `is_equal_approx(a, b)` on floats: its tolerance scales with the first argument.
#[must_use]
#[allow(clippy::float_cmp)] // the engine's own first test, which is how equal infinities pass
pub fn is_equal_approx(a: f64, b: f64) -> bool {
    a == b || (a - b).abs() < (CMP_EPSILON * a.abs()).max(CMP_EPSILON)
}

/// Whether a door at `t` (0 shut, 1 open) has still to move to where it was told.
#[must_use]
pub fn is_swinging(open: bool, t: f64) -> bool {
    !is_equal_approx(t, if open { 1.0 } else { 0.0 })
}

/// Whether something that expires at `at` is gone by `now`. A time that is not a number never is.
#[must_use]
pub fn is_due(at: f64, now: f64) -> bool {
    now >= at
}

/// Below this squared length a direction is no direction.
const NO_DIRECTION_SQ: f64 = 0.0001;

/// `direction` along the ground, or `None` when that is too short to steer by.
fn along_ground(direction: Vec3) -> Option<Vec3> {
    let flat = Vec3::new(direction.x, 0.0, direction.z);
    (f64::from(flat.length_squared()) >= NO_DIRECTION_SQ).then_some(flat)
}

/// GDScript's `lerpf` on two vector components, put back in one.
#[allow(clippy::cast_possible_truncation)] // a `Vector3` built from floats rounds them
fn toward(from: f32, to: f32, weight: f64) -> f32 {
    let (from, to) = (f64::from(from), f64::from(to));
    (from + (to - from) * weight) as f32
}

/// The velocity `PlaylotEntity.drive` leaves a body with: the ground axes pulled toward `speed` along `direction`,
/// `y` untouched. `None` when there is no direction and the body is left alone.
#[must_use]
pub fn drive(current: Vec3, direction: Vec3, speed: f64, delta: f64, grip: f64) -> Option<Vec3> {
    let goal = along_ground(direction)?.normalized().scale(speed);
    let blend = clampf(grip * delta, 0.0, 1.0);
    Some(Vec3::new(
        toward(current.x, goal.x, blend),
        current.y,
        toward(current.z, goal.z, blend),
    ))
}

/// The basis rows that point a body along `direction`, upright: `Basis(Quaternion(Vector3.FORWARD, flat))`.
#[must_use]
pub fn facing(direction: Vec3) -> Option<[Vec3; 3]> {
    let flat = along_ground(direction)?.normalized();
    Some(basis_from_quat(quat_arc(Vec3::new(0.0, 0.0, -1.0), flat)))
}

/// Whether the spinner at `centre` reaches a body at `at`: measured along the ground, never one right on top of it.
#[must_use]
pub fn in_reach(at: Vec3, centre: Vec3, reach: f64) -> bool {
    let away = at - centre;
    let distance = f64::from(Vec3::new(away.x, 0.0, away.z).length());
    !(distance < 0.01 || distance > reach)
}

/// `at.distance_to(centre) <= radius`.
#[must_use]
pub fn is_near(at: Vec3, centre: Vec3, radius: f64) -> bool {
    f64::from(at.distance_to(centre)) <= radius
}

/// One end of a rope: where it is tied, and the body it is tied to. The world is an end that never moves.
#[derive(Clone, Copy, Debug)]
pub struct RopeEnd {
    /// The knot, in the world.
    pub at: Vec3,
    /// The body's own position.
    pub centre: Vec3,
    pub linear: Vec3,
    pub angular: Vec3,
    /// One over the mass; 0 for a frozen body and the world.
    pub inv_mass: f64,
}

impl RopeEnd {
    fn velocity(&self) -> Vec3 {
        self.linear + self.angular.cross(self.at - self.centre)
    }
}

/// The pull on a rope longer than `length`: its direction from `b` to `a` and its size. `None` while slack, or when
/// neither end can move.
#[must_use]
pub fn rope_pull(
    a: &RopeEnd,
    b: &RopeEnd,
    length: f64,
    bias: f64,
    delta: f64,
) -> Option<(Vec3, f64)> {
    let span = a.at - b.at;
    let distance = f64::from(span.length());
    if distance <= length || distance < 0.0001 || a.inv_mass + b.inv_mass <= 0.0 {
        return None;
    }
    let along = span.div_scalar(distance);
    let separating = f64::from((a.velocity() - b.velocity()).dot(along));
    let wanted = maxf(separating, 0.0) + (distance - length) * bias / maxf(delta, 0.0001);
    Some((along, wanted / (a.inv_mass + b.inv_mass)))
}

/// Whether `at` is in the box from `low` to `high`, its faces included (`AABB.has_point`).
#[must_use]
pub fn in_box(at: Vec3, low: Vec3, high: Vec3) -> bool {
    at.x >= low.x
        && at.y >= low.y
        && at.z >= low.z
        && at.x <= high.x
        && at.y <= high.y
        && at.z <= high.z
}

#[cfg(test)]
mod tests;
