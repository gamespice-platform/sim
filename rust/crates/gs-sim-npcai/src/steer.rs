//! gs-npc-ai's steering: desired directions on the ground plane. Nothing here moves a body.

use gs_sim_math::Vec3;

fn flat_unit(v: Vec3) -> Vec3 {
    let d = Vec3::new(v.x, 0.0, v.z);
    if f64::from(d.length()) > 0.001 {
        d.normalized()
    } else {
        Vec3::default()
    }
}

/// Straight at `goal`, flat and unit.
pub fn seek(from: Vec3, goal: Vec3) -> Vec3 {
    flat_unit(goal - from)
}

/// Away from those of `others` within `radius` on the floor, weighted toward the closest. A body
/// stacked on this one has no horizontal offset and is shoved along `tie_break`.
pub fn separate(
    from: Vec3,
    others: impl IntoIterator<Item = Vec3>,
    radius: f64,
    tie_break: Vec3,
) -> Vec3 {
    if radius <= 0.0 {
        return Vec3::default();
    }
    let escape = flat_unit(tie_break);
    let mut push = Vec3::default();
    for other in others {
        let offset = from - other;
        let away = Vec3::new(offset.x, 0.0, offset.z);
        let distance = f64::from(away.length());
        // The range test is horizontal; height only rules out something far overhead.
        if distance > radius || f64::from(offset.y.abs()) > radius * 2.0 {
            continue;
        }
        if distance < 0.05 {
            push = push + escape;
            continue;
        }
        push = push + away.div_scalar(distance).scale(1.0 - distance / radius);
    }
    if f64::from(push.length()) > 0.001 {
        push.normalized()
    } else {
        Vec3::default()
    }
}

/// The seek with 0.6 of a separation push, flat and unit; zero when they cancel.
pub fn spaced(from: Vec3, goal: Vec3, apart: Vec3) -> Vec3 {
    flat_unit(seek(from, goal) + apart.scale(0.6))
}

/// The next wander angle: a small step fixed by `mixed`, the hash of the caller's seed.
pub fn wander(angle: f64, jitter: f64, mixed: u32) -> f64 {
    let unit = f64::from(mixed % 20011) / 20011.0 * 2.0 - 1.0;
    (angle + unit * jitter).rem_euclid(std::f64::consts::TAU)
}

pub fn angle_to_direction(angle: f64) -> Vec3 {
    Vec3::new(angle.sin() as f32, 0.0, angle.cos() as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3::new(x, y, z)
    }

    #[test]
    fn seek_is_flat() {
        assert_eq!(seek(v(0.0, 0.0, 0.0), v(10.0, 5.0, 0.0)), v(1.0, 0.0, 0.0));
    }

    #[test]
    fn separation_and_its_tie_break() {
        let none = Vec3::default();
        let p = separate(none, [v(1.0, 0.0, 0.0), v(0.0, 0.0, 1.0)], 3.0, none);
        assert!(p.x < 0.0 && p.z < 0.0);
        assert_eq!(separate(none, [v(50.0, 0.0, 0.0)], 3.0, none), none);
        assert_eq!(separate(none, [v(0.0, -1.4, 0.0)], 1.6, none), none);
        let right = v(1.0, 0.0, 0.0);
        assert_eq!(separate(none, [v(0.0, -1.4, 0.0)], 1.6, right), right);
    }

    #[test]
    fn a_wander_drifts_and_repeats() {
        let a = wander(1.0, 0.3, 12345);
        assert!((a - 1.0).abs() <= 0.3);
        assert_eq!(a, wander(1.0, 0.3, 12345));
    }
}
