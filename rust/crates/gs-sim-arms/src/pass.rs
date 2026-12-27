//! What the view arms' whole reach does between the stages of [`crate::reach_arm`]: how far a shoulder
//! may move before its cut end shows, the skin bind a moved joint stretches, and the lean's ease.
//! gs-player-char's `_extend_limit_to`, `_stretch_binds` and `_lean`, to the bit.

use gs_sim_math::{Vec3, Xform, maxf, minf};

/// The camera a shoulder's stretch is measured against (`_eye_frame`).
#[derive(Clone, Copy, Debug)]
pub struct Eye {
    /// World to camera.
    pub inv: Xform,
    pub lens: f64,
    /// The tangent of half its fov.
    pub edge: f64,
}

/// The arm's girth and cut, as `_extend_limit_to` reads them.
#[derive(Clone, Copy, Debug)]
pub struct Cut {
    pub margin: f64,
    pub past_shoulder: f64,
    pub scale: f64,
}

/// `_extend_limit_to`: how far the shoulder at `joint` may move toward `target` (both world). 0 is not
/// at all, below 0 no limit.
pub fn extend_limit_to(joint: Vec3, target: Vec3, eye: Option<&Eye>, limit: f64, cut: &Cut) -> f64 {
    let Some(eye) = eye.filter(|_| finite(target)) else {
        return limit;
    };
    let at = eye.inv.xform(joint);
    let way = eye.inv.basis_xform((target - joint).normalized());
    let climb = way.y as f64 * eye.lens - way.z as f64 * eye.edge;
    let over = at.y as f64 * eye.lens - at.z as f64 * eye.edge
        + cut.margin
        + maxf(climb, 0.0) * cut.past_shoulder * cut.scale;
    if over >= 0.0 {
        return 0.0;
    }
    if climb <= 0.0 {
        return limit;
    }
    let room = -over / climb;
    if limit < 0.0 { room } else { minf(limit, room) }
}

/// `Vector3.is_finite()`.
pub fn finite(v: Vec3) -> bool {
    v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
}

/// `_stretch_binds`' basis for one joint: `I + by (x) from / |from|^2`, which takes the rest offset
/// `from` to `from + by`. None when either is too small to stretch anything.
pub fn bind_stretch(from: Vec3, by: Vec3) -> Option<Xform> {
    let long = from.length_squared() as f64;
    if long < 0.000001 || (by.length_squared() as f64) < 0.00000001 {
        return None;
    }
    let k = from.div_scalar(long);
    let mut out = Xform::IDENTITY;
    for (row, by) in out.rows.iter_mut().zip([by.x, by.y, by.z]) {
        *row = *row + Vec3::new(by * k.x, by * k.y, by * k.z);
    }
    Some(out)
}

/// `_lean`'s ease: a lean is taken as far as it grew, and by `step` at most past that. A lean that only turned
/// is eased too, or the figure jumps to its new side the moment a shrinking lean stops shrinking.
pub fn ease_lean(was: Vec3, lean: Vec3, step: f64) -> Vec3 {
    let grown = (lean.length() - was.length()).max(0.0);
    gs_sim_figure::move_toward(was, lean, step as f32 + grown)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CUT: Cut = Cut {
        margin: 0.06,
        past_shoulder: 0.1,
        scale: 1.0,
    };
    const EYE: Eye = Eye {
        inv: Xform::IDENTITY,
        lens: 1.0,
        edge: 0.5,
    };

    #[test]
    fn a_shoulder_under_the_view_rises_only_to_its_edge() {
        let joint = Vec3::new(0.0, -1.0, -0.2);
        let up = Vec3::new(0.0, 5.0, -0.2);
        // over = -1 + 0.1 + 0.06 + 0.1, climb = 1.
        let room = extend_limit_to(joint, up, Some(&EYE), -1.0, &CUT);
        assert!((room - 0.74).abs() < 1e-6, "{room}");
        assert_eq!(extend_limit_to(joint, up, Some(&EYE), 0.3, &CUT), 0.3);
        let down = Vec3::new(0.0, -5.0, -0.2);
        assert_eq!(extend_limit_to(joint, down, Some(&EYE), 0.3, &CUT), 0.3);
    }

    #[test]
    fn a_shoulder_in_view_does_not_move() {
        let joint = Vec3::new(0.0, 0.0, -0.2);
        let to = Vec3::new(0.0, 1.0, -0.2);
        assert_eq!(extend_limit_to(joint, to, Some(&EYE), 0.3, &CUT), 0.0);
    }

    #[test]
    fn no_eye_or_no_target_leaves_the_limit() {
        let to = Vec3::new(0.0, f32::INFINITY, 0.0);
        assert_eq!(extend_limit_to(to, to, Some(&EYE), 0.3, &CUT), 0.3);
        assert_eq!(
            extend_limit_to(Vec3::default(), Vec3::default(), None, -1.0, &CUT),
            -1.0
        );
    }

    #[test]
    fn a_bind_takes_the_rest_offset_to_the_moved_joint() {
        let from = Vec3::new(0.0, 0.25, 0.0);
        let by = Vec3::new(0.1, 0.05, 0.0);
        let s = bind_stretch(from, by).expect("stretched");
        assert!(s.xform(from).is_equal_approx(from + by));
        let square = Vec3::new(0.3, 0.0, 0.2);
        assert!(s.xform(square).is_equal_approx(square));
        assert!(bind_stretch(from, Vec3::default()).is_none());
        assert!(bind_stretch(Vec3::default(), by).is_none());
    }

    #[test]
    fn a_lean_grows_at_once_and_shrinks_by_the_step() {
        let (far, near) = (Vec3::new(0.2, 0.0, 0.0), Vec3::new(0.1, 0.0, 0.0));
        assert_eq!(ease_lean(near, far, 0.01), far);
        assert!(ease_lean(far, near, 0.01).is_equal_approx(Vec3::new(0.19, 0.0, 0.0)));
    }

    #[test]
    fn a_lean_that_turns_moves_by_the_step() {
        let (was, to) = (Vec3::new(0.2, 0.0, 0.0), Vec3::new(0.0, 0.0, 0.201));
        let first = ease_lean(was, to, 0.01);
        assert!((first - was).length() < 0.0111, "{first:?}");
        let mut at = was;
        for _ in 0..40 {
            at = ease_lean(at, to, 0.01);
        }
        assert!(at.is_equal_approx(to), "{at:?}");
    }
}
