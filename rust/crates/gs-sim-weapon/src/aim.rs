//! What a weapon tick's context reads off the body that holds it: velocity, aim, muzzle, speed, posture and strafe, from
//! the motor's state columns (`GSFpsStateColumns`) and the view pitch, in the script's order and precision.

use gs_sim_math::{Vec3, Xform};

/// Columns read here, as `GSFpsStateColumns` has them.
const VELOCITY: usize = 3;
const MODE: usize = 9;
const YAW: usize = 12;
const SLIDE: usize = 17;
const WALL_RUN: usize = 22;
const CROUCH: usize = 30;
/// `GSFpsState.Mode.GROUND`.
const GROUND: f64 = 0.0;
/// Over this a crouch counts (`GSFpsState.is_crouched`).
const CROUCHED: f64 = 0.001;

/// [`Aim::flags`]' bits.
pub const AIRBORNE: i64 = 1;
pub const CROUCHES: i64 = 2;
pub const SLIDES: i64 = 4;
pub const WALL_RUNS: i64 = 8;

/// One player's aim.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Aim {
    /// The view direction, a unit vector.
    pub direction: Vec3,
    /// The feet raised to the eyes.
    pub muzzle: Vec3,
    /// Speed over the ground.
    pub speed: f32,
    /// Sideways speed across the aim, positive right; 0 on a wall run.
    pub strafe: f32,
    pub flags: i64,
}

/// The aim of a body with columns `cols` that looks `pitch` degrees up from eyes `eye` over its feet; `None` when the
/// columns carry no crouch.
pub fn aim(cols: &[f64], pitch: f64, eye: f64) -> Option<Aim> {
    let crouch = *cols.get(CROUCH)?;
    let at = |i: usize| Vec3::new(cols[i] as f32, cols[i + 1] as f32, cols[i + 2] as f32);
    let (feet, velocity) = (at(0), at(VELOCITY));
    let (yaw, up) = (cols[YAW].to_radians(), pitch.to_radians());
    let walls = cols[WALL_RUN] >= 0.0;
    let flag = |on: bool, bit: i64| if on { bit } else { 0 };
    Some(Aim {
        // Twice, as the command's direction is unit length already when the context makes it so again.
        direction: Vec3::new(
            (-yaw.sin() * up.cos()) as f32,
            up.sin() as f32,
            (-yaw.cos() * up.cos()) as f32,
        )
        .normalized()
        .normalized(),
        muzzle: Vec3::new(feet.x + 0.0, feet.y + eye as f32, feet.z + 0.0),
        speed: (velocity.x * velocity.x + velocity.z * velocity.z).sqrt(),
        strafe: if walls {
            0.0
        } else {
            let turned = Xform::from_axis_angle(Vec3::new(0.0, 1.0, 0.0), yaw as f32);
            let [x, y, z] = turned.rows;
            velocity.dot(Vec3::new(x.x, y.x, z.x))
        },
        flags: flag(cols[MODE].trunc() != GROUND, AIRBORNE)
            | flag(crouch > CROUCHED, CROUCHES)
            | flag(cols[SLIDE] >= 0.0, SLIDES)
            | flag(walls, WALL_RUNS),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn standing() -> Vec<f64> {
        let mut cols = vec![0.0; 32];
        cols[SLIDE] = -1.0;
        cols[WALL_RUN] = -1.0;
        cols
    }

    #[test]
    fn looks_forward_from_the_eyes() {
        let mut cols = standing();
        cols[..3].copy_from_slice(&[1.0, 2.0, 3.0]);
        let a = aim(&cols, 0.0, 1.5).expect("whole columns");
        assert_eq!(a.direction, Vec3::new(0.0, 0.0, -1.0));
        assert_eq!(a.muzzle, Vec3::new(1.0, 3.5, 3.0));
        assert_eq!((a.speed, a.strafe, a.flags), (0.0, 0.0, 0));
    }

    #[test]
    fn strafe_is_the_speed_across_the_aim() {
        let mut cols = standing();
        cols[VELOCITY] = 3.0;
        cols[VELOCITY + 1] = 9.0;
        cols[VELOCITY + 2] = -4.0;
        let a = aim(&cols, 0.0, 1.5).expect("whole columns");
        assert_eq!((a.speed, a.strafe), (5.0, 3.0));
        cols[YAW] = 90.0;
        let a = aim(&cols, 0.0, 1.5).expect("whole columns");
        assert!((a.strafe - 4.0).abs() < 1e-5);
        cols[WALL_RUN] = 0.0;
        let a = aim(&cols, 0.0, 1.5).expect("whole columns");
        assert_eq!((a.strafe, a.flags), (0.0, WALL_RUNS));
    }

    #[test]
    fn says_the_posture() {
        let mut cols = standing();
        cols[MODE] = 1.0;
        cols[CROUCH] = 0.5;
        cols[SLIDE] = 0.0;
        let a = aim(&cols, 30.0, 1.5).expect("whole columns");
        assert_eq!(a.flags, AIRBORNE | CROUCHES | SLIDES);
        assert!((a.direction.y - 0.5).abs() < 1e-6);
        assert!(aim(&cols[..30], 0.0, 1.5).is_none());
    }
}
