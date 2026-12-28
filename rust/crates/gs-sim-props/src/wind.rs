//! The weather's wind on a prop: the drag of its side, so a cardboard box goes and a full barrel stays.

use crate::rules::Def;
use gs_sim_math::Vec3;

/// Half the density of air times the drag of a box.
const DRAG: f64 = 0.6 * 1.1;

/// The speed a second (m/s2) that `wind` gives a prop moving at `velocity`.
pub(crate) fn accel(def: &Def, wind: Vec3, velocity: Vec3, scale: f64) -> Vec3 {
    let past = wind - velocity;
    let speed = f64::from(past.length());
    past.scale(DRAG * scale * def.area() * speed / def.mass.max(0.1))
}

/// The change of speed (m/s) `push` from [`accel`] gives in `delta`. The drag fades as the prop catches up, so a light
/// one in a storm nears the wind's speed and never passes it.
pub(crate) fn gust(push: Vec3, wind: Vec3, velocity: Vec3, delta: f64) -> Vec3 {
    let past = f64::from((wind - velocity).length()).max(0.01);
    push.scale(delta / (1.0 + f64::from(push.length()) * delta / past))
}
