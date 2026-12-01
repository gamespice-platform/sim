//! The body turn of game-fatal-contact's `_pose_body` (`r_pose`) for a whole frame of remote bodies: the basis
//! `Basis(Vector3.UP, deg_to_rad(yaw)) * Basis(Vector3.BACK, deg_to_rad(roll))`, and whether the mesh already has it
//! (`Basis.is_equal_approx`). In the engine's order and precision: the angles are script floats (f64), the bases
//! `real_t` (f32), built as `Basis::set_axis_angle` and multiplied as `Basis::operator*` do.

use crate::render::Rows;

/// `Math::CMP_EPSILON` rounded to `float`, as `Math::is_equal_approx(float, float)` uses it.
const CMP_EPSILON: f32 = 0.00001;

/// `deg_to_rad` on a script float.
pub fn deg_to_rad(deg: f64) -> f64 {
    deg * (std::f64::consts::PI / 180.0)
}

/// `Basis(axis, angle)` for a unit [param axis]: `Basis::set_axis_angle`, step for step.
pub fn axis_angle(axis: [f32; 3], angle: f32) -> Rows {
    let [x, y, z] = axis;
    let sq = [x * x, y * y, z * z];
    let cosine = angle.cos();
    let mut r = [[0.0f32; 3]; 3];
    r[0][0] = sq[0] + cosine * (1.0 - sq[0]);
    r[1][1] = sq[1] + cosine * (1.0 - sq[1]);
    r[2][2] = sq[2] + cosine * (1.0 - sq[2]);
    let sine = angle.sin();
    let t = 1.0 - cosine;
    let mut xyzt = x * y * t;
    let mut zyxs = z * sine;
    r[0][1] = xyzt - zyxs;
    r[1][0] = xyzt + zyxs;
    xyzt = x * z * t;
    zyxs = y * sine;
    r[0][2] = xyzt + zyxs;
    r[2][0] = xyzt - zyxs;
    xyzt = y * z * t;
    zyxs = x * sine;
    r[1][2] = xyzt - zyxs;
    r[2][1] = xyzt + zyxs;
    r
}

/// `a * b` as `Basis::operator*=` computes it: each cell a transposed dot of [param b]'s column with a row of [param a].
pub fn mul(a: &Rows, b: &Rows) -> Rows {
    let mut out = [[0.0f32; 3]; 3];
    for (i, row) in a.iter().enumerate() {
        for (j, cell) in out[i].iter_mut().enumerate() {
            *cell = b[0][j] * row[0] + b[1][j] * row[1] + b[2][j] * row[2];
        }
    }
    out
}

/// `_pose_body`'s turn: [param yaw] degrees about up (the drawn yaw plus the body's own, summed in script), then
/// [param roll] degrees about back.
pub fn pose_basis(yaw: f64, roll: f64) -> Rows {
    let up = axis_angle([0.0, 1.0, 0.0], deg_to_rad(yaw) as f32);
    let back = axis_angle([0.0, 0.0, 1.0], deg_to_rad(roll) as f32);
    mul(&up, &back)
}

/// `Math::is_equal_approx(float, float)`, with its tolerance from [param left].
pub fn equal_approx(left: f32, right: f32) -> bool {
    if left == right {
        return true;
    }
    let mut tolerance = CMP_EPSILON * left.abs();
    if tolerance < CMP_EPSILON {
        tolerance = CMP_EPSILON;
    }
    (left - right).abs() < tolerance
}

/// `left.is_equal_approx(right)` for two bases, cell by cell.
pub fn basis_equal_approx(left: &Rows, right: &Rows) -> bool {
    left.iter()
        .zip(right.iter())
        .all(|(a, b)| a.iter().zip(b.iter()).all(|(x, y)| equal_approx(*x, *y)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: &Rows, b: &Rows) -> bool {
        a.iter()
            .zip(b.iter())
            .all(|(r, s)| r.iter().zip(s.iter()).all(|(x, y)| (x - y).abs() < 1e-6))
    }

    #[test]
    fn zero_turn_is_identity() {
        let id = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        assert!(close(&pose_basis(0.0, 0.0), &id));
        assert!(basis_equal_approx(&pose_basis(0.0, 0.0), &id));
    }

    #[test]
    fn yaw_turns_about_up() {
        // 90 degrees about up: x goes to -z, z to x (rows of the engine's matrix).
        let b = pose_basis(90.0, 0.0);
        let want = [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]];
        assert!(close(&b, &want), "{b:?}");
    }

    #[test]
    fn roll_then_yaw_compose() {
        let b = pose_basis(30.0, 10.0);
        let want = mul(
            &axis_angle([0.0, 1.0, 0.0], deg_to_rad(30.0) as f32),
            &axis_angle([0.0, 0.0, 1.0], deg_to_rad(10.0) as f32),
        );
        assert_eq!(b, want);
        // Orthonormal: each row has unit length.
        for r in b {
            let len = (r[0] * r[0] + r[1] * r[1] + r[2] * r[2]).sqrt();
            assert!((len - 1.0).abs() < 1e-5);
        }
    }

    #[test]
    fn equal_approx_scales_with_the_left_value() {
        assert!(equal_approx(1.0, 1.0 + 5e-6));
        assert!(!equal_approx(1.0, 1.0 + 2e-5));
        assert!(equal_approx(1000.0, 1000.005));
        assert!(!equal_approx(0.0, 2e-5));
        assert!(equal_approx(f32::INFINITY, f32::INFINITY));
    }
}
