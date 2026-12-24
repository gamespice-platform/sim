//! What a client draws of things in flight: FC's `fc_projectile_view.gd` (a round easing from the muzzle onto its path,
//! its smoke stretched along the flight) and gs-weapon's `GSWeaponKnives._draw` (a thrown knife's holder and model).

use gs_sim_math::{Vec3, Xform};

const UP: Vec3 = Vec3::new(0.0, 1.0, 0.0);
const RIGHT: Vec3 = Vec3::new(1.0, 0.0, 0.0);

/// A round's launch offset (muzzle minus true origin), eased out over `seconds`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ease {
    offset: Vec3,
    age: f64,
    seconds: f64,
    running: bool,
}

impl Ease {
    /// Starts at the whole `offset`.
    pub fn new(offset: Vec3, seconds: f64) -> Self {
        Self {
            offset,
            age: 0.0,
            seconds,
            running: true,
        }
    }

    /// Whether the round is still off its path.
    pub fn running(&self) -> bool {
        self.running
    }

    /// The offset after `delta` more seconds, zero from `seconds` on.
    pub fn step(&mut self, delta: f64) -> Vec3 {
        if !self.running {
            return Vec3::default();
        }
        self.age += delta;
        if self.age >= self.seconds {
            self.running = false;
            return Vec3::default();
        }
        self.offset.scale(1.0 - self.age / self.seconds)
    }
}

/// Half the length one frame of flight covers, at least `least`; none while it is within 0.02 of the drawn `half`.
pub fn trail_half(half: f32, moved: f32, least: f64) -> Option<f64> {
    let want = least.max(f64::from(moved) * 0.5);
    ((f64::from(half) - want).abs() >= 0.02).then_some(want)
}

/// The up a round flying along `direction` turns by: sideways when it flies straight up or down.
pub fn flight_up(direction: Vec3) -> Vec3 {
    if f64::from(direction.normalized().dot(UP).abs()) > 0.99 {
        RIGHT
    } else {
        UP
    }
}

/// `GSWeaponKnifePose.basis_along(facing)` at `at`: -Z along the facing (forward when it has none).
pub fn knife_holder(facing: Vec3, at: Vec3) -> Xform {
    let long = f64::from(facing.length()) > 0.01;
    let ahead = if long {
        facing
    } else {
        Vec3::new(0.0, 0.0, -1.0)
    };
    let f = ahead.normalized();
    let up = if f64::from(f.dot(UP).abs()) < 0.98 {
        UP
    } else {
        RIGHT
    };
    let n = f.normalized();
    let z = Vec3::new(-n.x, -n.y, -n.z);
    let x = up.cross(z).normalized();
    let y = z.cross(x);
    Xform {
        rows: [
            Vec3::new(x.x, y.x, z.x),
            Vec3::new(x.y, y.y, z.y),
            Vec3::new(x.z, y.z, z.z),
        ],
        origin: at,
    }
}

/// The model of a flying knife in its holder: turned end over end by `spun` radians about its own `centre`.
pub fn knife_tumble(spun: f64, centre: Vec3) -> Xform {
    let mut middle = Xform::IDENTITY;
    middle.origin = Vec3::new(-centre.x, -centre.y, -centre.z);
    Xform::from_axis_angle(RIGHT, -spun as f32).mul(&middle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_launch_eases_to_nothing() {
        let mut ease = Ease::new(Vec3::new(1.0, 0.0, 2.0), 0.18);
        assert_eq!(ease.step(0.09), Vec3::new(0.5, 0.0, 1.0));
        assert!(ease.running());
        assert_eq!(ease.step(0.1), Vec3::default());
        assert!(!ease.running());
        assert_eq!(Ease::default().step(0.1), Vec3::default());
    }

    #[test]
    fn a_trail_covers_a_frame_of_flight() {
        assert_eq!(trail_half(0.4, 0.5, 0.4), None);
        assert_eq!(trail_half(0.4, 2.0, 0.4), Some(1.0));
        assert_eq!(trail_half(1.0, 0.0, 0.4), Some(0.4));
    }

    #[test]
    fn a_vertical_flight_turns_by_the_side() {
        assert_eq!(flight_up(Vec3::new(0.0, -9.0, 0.1)), RIGHT);
        assert_eq!(flight_up(Vec3::new(3.0, 1.0, 0.0)), UP);
    }

    #[test]
    fn a_knife_points_along_its_facing() {
        let at = Vec3::new(1.0, 2.0, 3.0);
        assert_eq!(knife_holder(Vec3::default(), at).rows, Xform::IDENTITY.rows);
        let down = knife_holder(Vec3::new(0.0, -2.0, 0.0), at);
        assert_eq!(down.basis_xform(Vec3::new(0.0, 0.0, -1.0)).y, -1.0);
        assert_eq!(down.origin, at);
    }

    #[test]
    fn a_tumble_keeps_the_middle_still() {
        let centre = Vec3::new(0.1, 0.2, -0.3);
        let mid = knife_tumble(2.5, centre).xform(centre);
        assert!(mid.length() < 1e-6);
    }
}
