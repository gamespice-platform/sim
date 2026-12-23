//! The small rules asked of every player, prop and deck each tick or frame: the carry, a landing, a creak, a rotor.

use crate::{Vec2, normal};
use gs_sim_math::{Vec3, Xform, clampf};

/// How far the deck under (`x`, `z`) rose since the last tick: `ScPlatforms.lift_at` for a deck still there.
#[must_use]
pub fn lift(
    centre: Vec3,
    sink: f64,
    previous_sink: f64,
    lean: Vec2,
    previous_normal: Vec3,
    at: Vec3,
) -> f64 {
    let offset = Vec2::new(at.x - centre.x, at.z - centre.z);
    let now = normal(lean);
    if f64::from(previous_normal.y).abs() < 0.001 || f64::from(now.y).abs() < 0.001 {
        return 0.0;
    }
    let surface = |sink: f64, n: Vec3| {
        sink - (f64::from(n.x) * f64::from(offset.x) + f64::from(n.z) * f64::from(offset.y))
            / f64::from(n.y)
    };
    surface(sink, now) - surface(previous_sink, previous_normal)
}

/// Where a body that moved from `was` to `now` takes a rider at `at`; `None` when it did not move him.
#[must_use]
pub fn carried(now: &Xform, was: &Xform, at: Vec3) -> Option<Vec3> {
    let to = now.mul(&was.affine_inverse()).xform(at);
    (f64::from((to - at).length_squared()) >= 0.000_000_1).then_some(to)
}

/// The speed a prop landed at, from its fall before and after the tick.
#[must_use]
pub fn landing(was: f32, now: f32, min_speed: f64, loss: f64) -> Option<f64> {
    let (was, now) = (f64::from(was), f64::from(now));
    if was > -min_speed || now < was * (1.0 - loss) {
        return None;
    }
    Some(-was)
}

/// `_bot_walk`: a world direction as the stick of somebody facing `yaw` degrees.
#[must_use]
pub fn stick(yaw: f64, dir: Vec3) -> Vec2 {
    let flat = Vec3::new(dir.x, 0.0, dir.z);
    if f64::from(flat.length()) < 0.01 {
        return Vec2::default();
    }
    let flat = flat.normalized();
    let turned = yaw.to_radians();
    let (sin, cos) = (turned.sin(), turned.cos());
    let ahead = Vec3::new((-sin) as f32, 0.0, (-cos) as f32);
    let right = Vec3::new(cos as f32, 0.0, (-sin) as f32);
    let stick = Vec2::new(flat.dot(right), flat.dot(ahead));
    let length = stick.length();
    // `limit_length(1.0)`: divided, then multiplied by one.
    if length > 1.0 {
        return Vec2::new(stick.x / length, stick.y / length);
    }
    stick
}

/// What a deck's lean does to its creak.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Creak {
    Leave,
    Clear,
    Sound,
}

#[must_use]
pub fn creak(fraction: f64, creaking: bool, at: f64, clears_at: f64) -> Creak {
    if creaking {
        return if fraction < clears_at {
            Creak::Clear
        } else {
            Creak::Leave
        };
    }
    if fraction < at {
        Creak::Leave
    } else {
        Creak::Sound
    }
}

/// A rotor's speed after `delta`, for a machine moving at `moving` (`None` parked).
#[must_use]
pub fn rotor(speed: f64, moving: Option<f64>, idle: f64, flying: f64, delta: f64) -> f64 {
    let wanted = moving.map_or(idle, |m| {
        let from = idle * 2.2;
        from + (flying - from) * clampf(m / 12.0, 0.0, 1.0)
    });
    let step = 30.0 * delta;
    let gap = wanted - speed;
    if gap.abs() <= step {
        wanted
    } else if gap > 0.0 {
        speed + step
    } else {
        speed - step
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UP: Vec3 = Vec3::new(0.0, 1.0, 0.0);

    #[test]
    fn a_level_deck_lifts_by_its_sink_alone() {
        let at = Vec3::new(3.0, 0.0, 2.0);
        assert_eq!(
            lift(Vec3::default(), 0.5, 0.25, Vec2::default(), UP, at),
            0.25
        );
    }

    #[test]
    fn a_lean_lifts_its_two_sides_apart() {
        let lean = Vec2::new(0.1, 0.0);
        let side = |x: f32| {
            let at = Vec3::new(x, 0.0, 0.0);
            lift(Vec3::default(), 0.0, 0.0, lean, UP, at)
        };
        assert!(side(2.0) < 0.0 && side(-2.0) > 0.0);
    }

    #[test]
    fn a_rider_goes_where_the_body_goes() {
        let rows = [Vec3::new(1.0, 0.0, 0.0), UP, Vec3::new(0.0, 0.0, 1.0)];
        let was = Xform {
            rows,
            origin: Vec3::new(1.0, 0.0, 0.0),
        };
        let mut now = was;
        let at = Vec3::new(1.0, 2.0, 0.0);
        assert_eq!(carried(&now, &was, at), None);
        now.origin.x = 1.5;
        assert_eq!(carried(&now, &was, at), Some(Vec3::new(1.5, 2.0, 0.0)));
    }

    #[test]
    fn a_landing_is_a_fall_that_stopped() {
        assert_eq!(landing(-10.0, 0.0, 4.0, 0.5), Some(10.0));
        assert_eq!(landing(-10.0, -9.0, 4.0, 0.5), None);
        assert_eq!(landing(-3.0, 0.0, 4.0, 0.5), None);
    }

    #[test]
    fn the_stick_is_in_the_facing() {
        assert_eq!(stick(0.0, Vec3::new(0.0, 5.0, -2.0)), Vec2::new(0.0, 1.0));
        assert_eq!(stick(0.0, Vec3::new(0.001, 5.0, 0.0)), Vec2::default());
    }

    #[test]
    fn a_creak_sounds_once_until_it_clears() {
        assert_eq!(creak(0.8, false, 0.7, 0.5), Creak::Sound);
        assert_eq!(creak(0.8, true, 0.7, 0.5), Creak::Leave);
        assert_eq!(creak(0.6, true, 0.7, 0.5), Creak::Leave);
        assert_eq!(creak(0.4, true, 0.7, 0.5), Creak::Clear);
        assert_eq!(creak(0.6, false, 0.7, 0.5), Creak::Leave);
    }

    #[test]
    fn a_rotor_winds_up_and_down() {
        assert_eq!(rotor(0.0, None, 7.0, 40.0, 0.1), 3.0);
        assert_eq!(rotor(6.0, None, 7.0, 40.0, 0.1), 7.0);
        assert_eq!(rotor(40.0, Some(12.0), 7.0, 40.0, 0.1), 40.0);
        assert_eq!(rotor(40.0, None, 7.0, 40.0, 0.1), 37.0);
    }
}
