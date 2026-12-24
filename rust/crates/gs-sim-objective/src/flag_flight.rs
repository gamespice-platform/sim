//! A dropped flag's step through the air and along the floor: Fatal Contact's `fc_flag_carry.gd` `fly` is the
//! specification, to the bit. The caller has the numbers and the ray.

use gs_sim_math::Vec3;

/// The game's numbers: metres, seconds.
#[derive(Clone, Copy, Debug, Default)]
pub struct Flight {
    pub gravity: f64,
    /// Speed lost each second sliding.
    pub friction: f64,
    /// Share of the speed kept off a wall or a hard landing.
    pub bounce: f64,
    /// The foot is a ball this wide; probes start `body_up` above it.
    pub radius: f64,
    pub body_up: f64,
}

/// What a ray met: the point and the normal.
pub type Hit = Option<(Vec3, Vec3)>;

fn times(v: Vec3, by: f64) -> Vec3 {
    let by = by as f32;
    Vec3::new(v.x * by, v.y * by, v.z * by)
}

/// `Vector3.bounce`.
fn bounce(v: Vec3, n: Vec3) -> Vec3 {
    let dot = v.dot(n);
    let reflect = |n: f32, v: f32| 2.0 * n * dot - v;
    -Vec3::new(reflect(n.x, v.x), reflect(n.y, v.y), reflect(n.z, v.z))
}

/// One step of `delta` seconds from `at` with `vel`: where it is, how fast, and whether it came to rest. `ray` takes an
/// origin, a direction and a length.
pub fn fly(
    rules: &Flight,
    mut at: Vec3,
    mut vel: Vec3,
    delta: f64,
    mut ray: impl FnMut(Vec3, Vec3, f64) -> Hit,
) -> (Vec3, Vec3, bool) {
    let up = times(Vec3::new(0.0, 1.0, 0.0), rules.body_up);
    let add = |a: f32, b: f64| (f64::from(a) + b) as f32;
    vel.y = add(vel.y, -(rules.gravity * delta));
    let flat = times(Vec3::new(vel.x, 0.0, vel.z), delta);
    let span = f64::from(flat.length());
    if span > 0.0001 {
        let dir = flat.normalized();
        let from = at + up;
        if let Some((point, normal)) = ray(from, dir, span + rules.radius) {
            let n = Vec3::new(normal.x, 0.0, normal.z);
            let side = if f64::from(n.length()) > 0.01 {
                times(
                    bounce(Vec3::new(vel.x, 0.0, vel.z), n.normalized()),
                    rules.bounce,
                )
            } else {
                Vec3::default()
            };
            vel.x = side.x;
            vel.z = side.z;
            let room = f64::from(from.distance_to(point)) - rules.radius;
            at = at + times(dir, room.max(0.0));
        } else {
            at = at + flat;
        }
    }
    let mut grounded = false;
    let fall = f64::from(vel.y) * delta;
    if fall <= 0.0 {
        let down = Vec3::new(0.0, -1.0, 0.0);
        if let Some((point, _)) = ray(at + up, down, rules.body_up - fall + 0.02) {
            at.y = point.y;
            grounded = true;
            vel.y = if vel.y < -6.0 {
                (-f64::from(vel.y) * rules.bounce) as f32
            } else {
                0.0
            };
        } else {
            at.y = add(at.y, fall);
        }
    } else if ray(at + up, Vec3::new(0.0, 1.0, 0.0), fall + 0.2).is_some() {
        vel.y = 0.0;
    } else {
        at.y = add(at.y, fall);
    }
    let mut rest = false;
    if grounded && vel.y == 0.0 {
        let side = Vec3::new(vel.x, 0.0, vel.z);
        let speed = f64::from(side.length());
        let left = (speed - rules.friction * delta).max(0.0);
        let side = if speed > 0.0 {
            times(side, left / speed)
        } else {
            Vec3::default()
        };
        vel.x = side.x;
        vel.z = side.z;
        rest = left < 0.05;
        if rest {
            vel = Vec3::default();
        }
    }
    (at, vel, rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: Flight = Flight {
        gravity: 20.0,
        friction: 7.0,
        bounce: 0.35,
        radius: 0.2,
        body_up: 0.3,
    };

    /// A floor at 0 and a wall at x = 2.
    fn room(from: Vec3, dir: Vec3, length: f64) -> Hit {
        let far = length as f32;
        if dir.y < 0.0 && from.y <= far {
            Some((Vec3::new(from.x, 0.0, from.z), Vec3::new(0.0, 1.0, 0.0)))
        } else if dir.x > 0.0 && (2.0 - from.x) / dir.x <= far {
            let t = (2.0 - from.x) / dir.x;
            let point = Vec3::new(2.0, from.y, from.z + dir.z * t);
            Some((point, Vec3::new(-1.0, 0.0, 0.0)))
        } else {
            None
        }
    }

    #[test]
    fn it_bounces_off_the_wall_and_slides_to_rest_on_the_floor() {
        let (mut at, mut vel) = (Vec3::new(0.0, 1.0, 0.0), Vec3::new(9.0, 2.0, 0.0));
        let mut turned = false;
        for _ in 0..400 {
            let (a, v, rest) = fly(&RULES, at, vel, 1.0 / 64.0, room);
            turned |= v.x < 0.0;
            (at, vel) = (a, v);
            assert!(at.x < 2.0 && at.y >= 0.0);
            if rest {
                assert!(turned);
                assert_eq!((at.y, vel), (0.0, Vec3::default()));
                return;
            }
        }
        panic!("still moving at {at:?}");
    }

    #[test]
    fn it_falls_free_with_nothing_there() {
        let (at, vel, rest) = fly(&RULES, Vec3::default(), Vec3::default(), 0.5, |_, _, _| {
            None
        });
        assert_eq!((at.y, vel.y, rest), (-5.0, -10.0, false));
    }
}
