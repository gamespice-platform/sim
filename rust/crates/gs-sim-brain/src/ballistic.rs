//! The bullet lead of `GSBotAimSolver`: where to aim so a bullet that drops and slows meets a
//! moving target.

use crate::num::{Vec2, Vec3, scale3};

const STEP: f64 = 1.0 / 120.0;
const MAX_TIME: f64 = 15.0;

/// A bullet: its muzzle speed, the pull on it and its drag.
#[derive(Clone, Copy, Debug)]
pub struct Bullet {
    pub speed: f64,
    pub gravity: f64,
    pub drag: f64,
}

/// `GSBotAimSolver.solve`: `target` itself for a hitscan weapon and where no shot reaches.
pub fn solve(muzzle: Vec3, target: Vec3, velocity: Vec3, b: &Bullet) -> Vec3 {
    if b.speed <= 0.0 {
        return target;
    }
    let flat = |aim: Vec3| {
        Vec2::of(
            aim.x as f64 - muzzle.x as f64,
            aim.z as f64 - muzzle.z as f64,
        )
        .length() as f64
    };
    let height = |aim: Vec3| aim.y as f64 - muzzle.y as f64;
    let mut aim = target;
    for _ in 0..5 {
        let r = flat(aim);
        let Some(t) = pitch(b, r, height(aim))
            .and_then(|p| height_at(b, p, r))
            .map(|at| at.y as f64)
        else {
            return target;
        };
        aim = target + scale3(velocity, t);
    }
    let r = flat(aim);
    if r < 0.001 {
        return target;
    }
    match pitch(b, r, height(aim)) {
        Some(p) => Vec3::new(aim.x, (muzzle.y as f64 + p.tan() * r) as f32, aim.z),
        None => target,
    }
}

/// The launch pitch that reaches `r` out at height `h`, radians.
fn pitch(b: &Bullet, r: f64, h: f64) -> Option<f64> {
    let (mut lo, mut hi) = (-0.6, 1.0);
    if (height_at(b, hi, r)?.x as f64) < h {
        return None;
    }
    for _ in 0..24 {
        let mid = (lo + hi) * 0.5;
        if height_at(b, mid, r).is_none_or(|at| (at.x as f64) < h) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let best = height_at(b, hi, r)?.x as f64;
    ((best - h).abs() <= 0.25 + r * 0.01).then_some(hi)
}

/// Height and time at `r` out for a bullet launched at `pitch`, rounded as the script's Vector2.
fn height_at(b: &Bullet, pitch: f64, r: f64) -> Option<Vec2> {
    let (mut x, mut y, mut t) = (0.0f64, 0.0f64, 0.0f64);
    let mut vx = pitch.cos() * b.speed;
    let mut vy = pitch.sin() * b.speed;
    while t < MAX_TIME {
        vy -= b.gravity * STEP;
        let s = (vx * vx + vy * vy).sqrt();
        if s > 0.0 && b.drag > 0.0 {
            let k = (1.0 - b.drag * s * STEP).max(0.0);
            vx *= k;
            vy *= k;
        }
        let nx = x + vx * STEP;
        if nx >= r {
            let f = (r - x) / (nx - x).max(0.000001);
            return Some(Vec2::of(y + vy * STEP * f, t + STEP * f));
        }
        x = nx;
        y += vy * STEP;
        t += STEP;
        if vx < 1.0 {
            break;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const RIFLE: Bullet = Bullet {
        speed: 400.0,
        gravity: 9.8,
        drag: 0.0005,
    };
    const EYE: Vec3 = Vec3::new(0.0, 1.6, 0.0);
    const FAR: Vec3 = Vec3::new(0.0, 1.6, -150.0);
    const STILL: Vec3 = Vec3::new(0.0, 0.0, 0.0);

    #[test]
    fn a_far_target_is_aimed_above_and_a_crossing_one_led() {
        let still = solve(EYE, FAR, STILL, &RIFLE);
        assert!(still.y > FAR.y + 0.3 && still.x == 0.0 && still.z == FAR.z);
        let right = solve(EYE, FAR, Vec3::new(10.0, 0.0, 0.0), &RIFLE);
        assert!(right.x > 1.0 && right.y > FAR.y);
    }

    #[test]
    fn hitscan_and_out_of_reach_keep_the_target() {
        let hitscan = Bullet {
            speed: 0.0,
            ..RIFLE
        };
        assert_eq!(solve(EYE, FAR, STILL, &hitscan), FAR);
        let out = Vec3::new(0.0, 1.6, -5000.0);
        assert_eq!(solve(EYE, out, STILL, &RIFLE), out);
    }
}
