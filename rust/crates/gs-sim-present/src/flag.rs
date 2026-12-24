//! Where a flag's marker draws this frame: its flight ease, the tenth of a metre its label shows and the pose of a
//! carried flag in its carrier's hand (Fatal Contact's `FcFlagView.refresh` and `FcFlagCarry.pose_view`).

use gs_sim_math::{Vec3, clampf, lerp_f32, maxf};

const UP: Vec3 = Vec3::new(0.0, 1.0, 0.0);
/// How fast a flag in flight catches up with its told place, per second.
const FLIGHT_EASE: f64 = 18.0;
/// The grip in the carrier's own view (across, up, ahead of the eye).
const EYE_GRIP: Vec3 = Vec3::new(0.34, -0.72, 0.1);
/// The grip on a carrier seen from outside (across, up, ahead of the feet).
const BODY_GRIP: Vec3 = Vec3::new(0.3, 1.0, 0.12);
/// Metres up the pole the hand holds it.
const GRIP_ALONG: f64 = 0.7;
/// Metres above the feet of a carrier's eye, and how near the camera must be to be that eye.
const EYE_HEIGHT: f64 = 1.4;
const EYE_NEAR: f64 = 1.2;
/// Metres a crouched carrier's grip sinks.
const CROUCH: f64 = 0.35;

/// The place of a flag in flight this frame, eased from `at` towards `target`.
pub fn ease(at: Vec3, target: Vec3, delta: f64) -> Vec3 {
    let weight = clampf(delta * FLIGHT_EASE, 0.0, 1.0) as f32;
    Vec3::new(
        lerp_f32(at.x, target.x, weight),
        lerp_f32(at.y, target.y, weight),
        lerp_f32(at.z, target.z, weight),
    )
}

/// The tenths of a metre between the eye and the icon, as the label shows them.
pub fn tenth(eye: Vec3, icon: Vec3) -> i64 {
    (maxf(f64::from(eye.distance_to(icon)), 0.0) * 10.0).round() as i64
}

/// Whoever looks: the camera's place and the z column of its basis.
#[derive(Clone, Copy, Debug)]
pub struct Eye {
    pub at: Vec3,
    pub z: Vec3,
}

/// A carried flag's pose.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Carried {
    /// The basis columns, scaled.
    pub columns: [Vec3; 3],
    pub origin: Vec3,
    /// Where the hand holds it.
    pub grip: Vec3,
    /// Seen through the carrier's own eyes.
    pub first: bool,
}

/// The pose of a flag carried by a body at `feet` whose basis z column is `body_z`.
pub fn carried(
    eye: Option<Eye>,
    feet: Vec3,
    body_z: Vec3,
    crouched: bool,
    left_handed: bool,
    scale: f64,
) -> Carried {
    let head = feet + UP.scale(EYE_HEIGHT);
    let own = eye.filter(|e| f64::from(e.at.distance_to(head)) <= EYE_NEAR);
    let mut fwd = -own.map_or(body_z, |e| e.z);
    fwd.y = 0.0;
    fwd = if f64::from(fwd.length()) > 0.01 {
        fwd.normalized()
    } else {
        Vec3::new(0.0, 0.0, -1.0)
    };
    let right = fwd.cross(UP).normalized();
    let side = if own.is_some() && left_handed {
        right
    } else {
        -right
    };
    let hold = |from: Vec3, by: Vec3, sink: f64| {
        from + side.scale(f64::from(by.x))
            + UP.scale(f64::from(by.y) - sink)
            + fwd.scale(f64::from(by.z))
    };
    let (grip, up) = match own {
        Some(e) => (
            hold(e.at, EYE_GRIP, 0.0),
            (UP + side.scale(0.18) - fwd.scale(0.12)).normalized(),
        ),
        None => (
            hold(feet, BODY_GRIP, if crouched { CROUCH } else { 0.0 }),
            (UP - fwd.scale(0.22) + side.scale(0.08)).normalized(),
        ),
    };
    let back = -fwd;
    let x = (back - up.scale(f64::from(back.dot(up)))).normalized();
    let z = x.cross(up).normalized();
    Carried {
        columns: [x.scale(scale), up.scale(scale), z.scale(scale)],
        origin: grip - up.scale(GRIP_ALONG),
        grip,
        first: own.is_some(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AHEAD: Vec3 = Vec3::new(0.0, 0.0, 1.0);

    #[test]
    fn a_flight_eases_and_a_long_frame_lands() {
        let to = Vec3::new(10.0, 0.0, 0.0);
        let some = ease(Vec3::new(0.0, 0.0, 0.0), to, 1.0 / 60.0);
        assert!((some.x - 3.0).abs() < 1e-5);
        assert_eq!(ease(Vec3::new(0.0, 0.0, 0.0), to, 1.0), to);
    }

    #[test]
    fn the_label_counts_tenths() {
        let at = Vec3::new(0.0, 0.0, 0.0);
        assert_eq!(tenth(at, Vec3::new(3.0, 4.0, 0.0)), 50);
        assert_eq!(tenth(at, Vec3::new(1.26, 0.0, 0.0)), 13);
    }

    #[test]
    fn the_own_view_holds_it_by_the_eye() {
        let feet = Vec3::new(5.0, 0.0, 5.0);
        let eye = Eye {
            at: Vec3::new(5.0, 1.6, 5.0),
            z: AHEAD,
        };
        let right_handed = carried(Some(eye), feet, AHEAD, false, false, 0.55);
        assert!(right_handed.first && right_handed.grip.x < feet.x);
        let left_handed = carried(Some(eye), feet, AHEAD, false, true, 0.55);
        assert!(left_handed.grip.x > feet.x);
    }

    #[test]
    fn a_far_camera_sees_it_on_the_body_and_a_crouch_lowers_it() {
        let feet = Vec3::new(0.0, 0.0, 0.0);
        let far = Some(Eye {
            at: Vec3::new(0.0, 1.6, 9.0),
            z: AHEAD,
        });
        let up = carried(far, feet, AHEAD, false, true, 1.0);
        let down = carried(None, feet, AHEAD, true, false, 1.0);
        assert!(!up.first && !down.first);
        assert!((up.grip.y - down.grip.y - 0.35).abs() < 1e-5);
        assert!((up.columns[1].length() - 1.0).abs() < 1e-5);
        assert!(up.columns[0].dot(up.columns[1]).abs() < 1e-5);
    }

    #[test]
    fn a_look_straight_down_still_has_a_heading() {
        let down = carried(
            None,
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            false,
            false,
            1.0,
        );
        assert!((down.grip.z + 0.12).abs() < 1e-5);
    }
}
