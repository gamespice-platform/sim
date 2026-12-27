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
