//! Playlot's per-tick searches, pure: which of many rows have any work for the game's script this tick.
//!
//! Each answers exactly what the script's own test answers, so the script can act on the short list it gets back.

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

#[cfg(test)]
mod tests;
