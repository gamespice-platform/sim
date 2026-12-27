//! Simulated bullets in flight: gs-weapon's `GSWeaponTrajectory.step` and the clear part of
//! `GSWeaponBullets._fly_tick`. A bullet that would meet something, or end, is left to the script.
//! Vectors are the engine's f32, scalars the script's f64, rounded where the script stores them.

use crate::bullet::{V3, add, distance, dot, length, scale, sub};

/// `GSWeaponTrajectory.GRAVITY`.
const GRAVITY: f64 = 9.8;
/// Under this speed (m/s) the script ends a bullet.
pub const SLOWEST: f64 = 5.0;
/// Metres a body's bounds are widened by, so a graze goes to the script's exact test.
const MARGIN: f64 = 0.01;

/// What a bullet flies by, from its `GSWeaponBallistics`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuning {
    pub gravity: f64,
    pub drag: f64,
    pub max_range: f64,
}

/// A body's bounding sphere.
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    pub centre: V3,
    pub radius: f64,
}

/// Where a bullet is and how far it has flown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bullet {
    pub position: V3,
    pub velocity: V3,
    pub flown: f32,
}

/// One sub-step: the new position and velocity. Drag slows the bullet against `air`, the wind.
pub fn step(position: V3, velocity: V3, t: &Tuning, air: V3, dt: f64) -> (V3, V3) {
    let fall = scale(scale(scale([0.0, -1.0, 0.0], GRAVITY), t.gravity), dt);
    let mut velocity = add(velocity, fall);
    // Still air keeps the plain product: `air + (v - air) * k` can round differently.
    let still = air == [0.0; 3];
    let through = if still { velocity } else { sub(velocity, air) };
    let speed = f64::from(length(through));
    if speed > 0.0 && t.drag > 0.0 {
        let kept = scale(through, (1.0 - t.drag * speed * dt).max(0.0));
        velocity = if still { kept } else { add(air, kept) };
    }
    (add(position, scale(velocity, dt)), velocity)
}

/// Whether a ray of `reach` metres comes near `body`.
fn near(body: &Bounds, from: V3, direction: V3, reach: f64) -> bool {
    let offset = sub(from, body.centre);
    let radius = body.radius + MARGIN;
    let gap = f64::from(dot(offset, offset)) - radius * radius;
    if gap <= 0.0 {
        return true;
    }
    let along = f64::from(dot(offset, direction));
    let depth = along * along - gap;
    along <= 0.0 && depth >= 0.0 && -along - depth.sqrt() <= reach + MARGIN
}

/// Flies one tick of `subs` sub-steps, or `None` when the script must: a body's bounds or a wall
/// on the line, range or speed spent. `blocked` is the world ray: from, unit direction, metres.
pub fn fly(
    bullet: Bullet,
    t: &Tuning,
    air: V3,
    (subs, dt): (i64, f64),
    bodies: &[Bounds],
    blocked: &mut impl FnMut(V3, V3, f64) -> bool,
) -> Option<Bullet> {
    let mut b = bullet;
    for _ in 0..subs {
        let (next, velocity) = step(b.position, b.velocity, t, air, dt);
        let offset = sub(next, b.position);
        let reach = f64::from(length(offset));
        if reach > 0.0 {
            let by = reach as f32;
            let direction = [offset[0] / by, offset[1] / by, offset[2] / by];
            if bodies.iter().any(|s| near(s, b.position, direction, reach))
                || blocked(b.position, direction, reach)
            {
                return None;
            }
        }
        b.flown = (f64::from(b.flown) + f64::from(distance(b.position, next))) as f32;
        b.position = next;
        b.velocity = velocity;
        // Also true for a NaN, which the script then handles its own way.
        let flies = f64::from(b.flown) < t.max_range && f64::from(length(velocity)) >= SLOWEST;
        if !flies {
            return None;
        }
    }
    Some(b)
}

/// Damage multiplier at `flown` metres, `GSWeaponTrajectory.falloff`: 1 up to `start`, then linear to `min` at
/// `max_range`.
pub fn falloff(flown: f64, start: f64, min: f64, max_range: f64) -> f64 {
    if min >= 1.0 || flown <= start || max_range <= start {
        return 1.0;
    }
    1.0 + (min - 1.0) * ((flown - start) / (max_range - start)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: Tuning = Tuning {
        gravity: 1.0,
        drag: 0.001,
        max_range: 500.0,
    };
    const TICK: (i64, f64) = (2, 1.0 / 120.0);
    const CALM: V3 = [0.0; 3];

    fn shot() -> Bullet {
        Bullet {
            position: [0.0; 3],
            velocity: [0.0, 0.0, -600.0],
            flown: 0.0,
        }
    }

    #[test]
    fn a_clear_bullet_flies_its_steps() {
        let b = fly(shot(), &T, CALM, TICK, &[], &mut |_, _, _| false).unwrap();
        let (p, v) = step([0.0; 3], [0.0, 0.0, -600.0], &T, CALM, TICK.1);
        assert_eq!((b.position, b.velocity), step(p, v, &T, CALM, TICK.1));
        assert!(b.position[1] < 0.0 && b.flown > 7.0 && b.flown < 10.0);
    }

    #[test]
    fn a_wall_on_any_step_leaves_it_to_the_script() {
        let mut rays = 0;
        let met = fly(shot(), &T, CALM, TICK, &[], &mut |_, _, _| {
            rays += 1;
            rays == 2
        });
        assert!(met.is_none() && rays == 2);
    }

    #[test]
    fn a_body_on_the_line_and_only_there() {
        let body = |x: f32, z: f32| Bounds {
            centre: [x, 0.0, z],
            radius: 1.5,
        };
        let clear = |b: Bounds| fly(shot(), &T, CALM, TICK, &[b], &mut |_, _, _| false).is_some();
        assert!(!clear(body(0.0, -6.0)) && !clear(body(1.0, 0.0)));
        assert!(clear(body(3.0, -6.0)) && clear(body(0.0, -30.0)) && clear(body(0.0, 4.0)));
    }

    #[test]
    fn wind_pushes_a_bullet_only_through_its_drag() {
        let wind = [10.0, 0.0, 0.0];
        let at =
            |t: &Tuning, air: V3| fly(shot(), t, air, TICK, &[], &mut |_, _, _| false).unwrap();
        assert!(at(&T, wind).velocity[0] > 0.0 && at(&T, wind).position[0] > 0.0);
        let (tail, calm) = (at(&T, [0.0, 0.0, -50.0]), at(&T, CALM));
        assert!(tail.velocity[2] < calm.velocity[2]);
        let slick = Tuning { drag: 0.0, ..T };
        assert_eq!(at(&slick, wind), at(&slick, CALM));
    }

    #[test]
    fn spent_range_or_speed_leaves_it_to_the_script() {
        let far = Bullet {
            flown: 499.0,
            ..shot()
        };
        let slow = Bullet {
            velocity: [0.0, 0.0, -4.0],
            ..shot()
        };
        for b in [far, slow] {
            assert!(fly(b, &T, CALM, TICK, &[], &mut |_, _, _| false).is_none());
        }
    }
}
