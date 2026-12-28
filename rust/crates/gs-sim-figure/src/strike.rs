//! Close blows as others see them. A gun bash is played on the carry's gun frame, so both hands
//! go with it: a short draw back, then the gun driven forward and across, and back to ready.

use crate::carry::quat_from_euler;
use gs_sim_math::{Quat, Vec3};

/// Degrees the chest leans into a bash at its height (and turns the gun shoulder with it).
pub const BASH_LEAN: f64 = 22.0;

/// Fraction of the bash, metres the grip moves and degrees it turns (pitch, yaw, roll), both in the
/// gun's frame: -Z forward, positive pitch muzzle up, positive yaw muzzle left.
const BASH: [(f64, [f32; 3], [f32; 3]); 5] = [
    (0.0, [0.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
    (0.22, [0.05, 0.08, 0.12], [20.0, -15.0, 10.0]),
    (0.42, [-0.10, 0.10, -0.34], [28.0, 62.0, -35.0]),
    (0.62, [-0.10, 0.07, -0.30], [20.0, 55.0, -30.0]),
    (1.0, [0.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
];

/// The two keys around `t` and the eased share between them.
fn span(t: f64) -> (usize, f32) {
    let next = BASH.iter().position(|k| k.0 > t).unwrap_or(BASH.len() - 1);
    let (from, to) = (BASH[next - 1].0, BASH[next].0);
    let x = ((t - from) / (to - from)).clamp(0.0, 1.0);
    (next, (x * x * (3.0 - 2.0 * x)) as f32)
}

fn mix(a: [f32; 3], b: [f32; 3], w: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * w)
}

/// The gun's turn and grip offset `t` (0 to 1) through a bash, `None` outside one.
pub fn bash(t: f64) -> Option<(Quat, Vec3)> {
    if !(t > 0.0 && t < 1.0) {
        return None;
    }
    let (next, w) = span(t);
    let at = mix(BASH[next - 1].1, BASH[next].1, w);
    let deg = mix(BASH[next - 1].2, BASH[next].2, w);
    let turn = quat_from_euler(Vec3::new(
        deg[0].to_radians(),
        deg[1].to_radians(),
        deg[2].to_radians(),
    ));
    Some((turn, Vec3::new(at[0], at[1], at[2])))
}

/// Degrees of chest lean `t` through a bash: in with the drive, out with the recovery.
pub fn bash_lean(t: f64) -> f64 {
    if !(t > 0.0 && t < 1.0) {
        return 0.0;
    }
    let (next, w) = span(t);
    // The share of [`BASH_LEAN`] at each key.
    let share: [f32; 5] = [0.0, -0.3, 1.0, 0.85, 0.0];
    f64::from(share[next - 1] + (share[next] - share[next - 1]) * w) * BASH_LEAN
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bash_drives_forward_and_ends_where_it_began() {
        assert!(bash(0.0).is_none() && bash(1.0).is_none());
        let (_, at) = bash(0.45).unwrap();
        assert!(at.z < -0.25, "{}", at.z);
        let (_, back) = bash(0.999).unwrap();
        assert!(back.z.abs() < 0.01);
        assert!(bash_lean(0.45) > 0.8 * BASH_LEAN && bash_lean(0.0) == 0.0);
    }
}
