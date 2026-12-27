//! What a blast close by does to the player it shook: the aim wanders, the gun sways and the mouse drags.

use std::f64::consts::TAU;

/// How much of a blast's shake gets through a wall.
const COVERED: f64 = 0.3;
/// Degrees the aim wanders at full strength.
const AIM_DEGREES: f64 = 2.6;
/// Degrees the gun in the hands sways at full strength, on top of the aim.
const GUN_DEGREES: f64 = 7.0;
/// Mouse speed lost at full strength.
const SLOW: f64 = 0.65;

/// How shaken a blast `distance` metres off leaves somebody, 0 to 1, for one felt within `radius`.
pub fn severity(distance: f64, radius: f64, covered: bool) -> f64 {
    if radius <= 0.0 || distance >= radius {
        return 0.0;
    }
    let near = (1.0 - distance.max(0.0) / radius).powf(0.7);
    if covered { near * COVERED } else { near }
}

/// One frame of it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shake {
    /// How far to turn the aim this frame, radians.
    pub yaw: f64,
    pub pitch: f64,
    /// What to multiply mouse sensitivity by.
    pub look: f64,
    /// Strength left, 0 to 1.
    pub level: f64,
    /// Where the gun in the hands is turned to, degrees: pitch, yaw, roll.
    pub gun: [f64; 3],
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Concussion {
    level: f64,
    /// Level lost a second.
    fade: f64,
    time: f64,
    yaw: f64,
    pitch: f64,
}

impl Concussion {
    /// Shaken `strength` (0 to 1), a full one wearing off over `seconds`. A weaker one than what is left adds nothing.
    pub fn hit(&mut self, strength: f64, seconds: f64) {
        let strength = strength.clamp(0.0, 1.0);
        if strength <= self.level || seconds <= 0.0 {
            return;
        }
        self.level = strength;
        // A light one is over sooner than a full one.
        self.fade = strength / (seconds * (0.35 + 0.65 * strength));
    }

    /// Over at once (a death). The sway it had turned the aim by is forgotten with it, so the next one starts from there.
    pub fn clear(&mut self) {
        (self.level, self.yaw, self.pitch) = (0.0, 0.0, 0.0);
    }

    pub fn step(&mut self, delta: f64) -> Shake {
        let delta = delta.clamp(0.0, 0.1);
        self.level = (self.level - self.fade * delta).max(0.0);
        self.time += delta;
        let t = self.time * TAU;
        let level = self.level;
        let aim = AIM_DEGREES.to_radians() * level;
        let yaw = aim * ((t * 0.45).sin() + 0.4 * (t * 1.15 + 1.0).sin());
        let pitch = aim * 0.7 * ((t * 0.7 + 2.0).sin() + 0.3 * (t * 1.6).sin());
        let gun = GUN_DEGREES * level;
        let shake = Shake {
            yaw: yaw - self.yaw,
            pitch: pitch - self.pitch,
            look: 1.0 - SLOW * level,
            level,
            gun: [
                gun * 0.6 * (t * 0.62 + 0.5).sin(),
                gun * (t * 0.38).sin(),
                gun * 0.8 * (t * 0.51 + 2.2).sin(),
            ],
        };
        (self.yaw, self.pitch) = (yaw, pitch);
        shake
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearer_is_worse_and_walls_help() {
        assert!(severity(1.0, 10.0, false) > severity(6.0, 10.0, false));
        assert!(severity(1.0, 10.0, true) < severity(1.0, 10.0, false));
        assert_eq!(severity(10.0, 10.0, false), 0.0);
    }

    #[test]
    fn it_wears_off_and_gives_the_aim_back() {
        let mut c = Concussion::default();
        c.hit(1.0, 4.0);
        let mut turned = 0.0;
        let mut last = Shake::default();
        for _ in 0..600 {
            last = c.step(1.0 / 100.0);
            turned += last.yaw;
        }
        assert_eq!(last.level, 0.0);
        assert!(turned.abs() < 1e-9 && (last.look - 1.0).abs() < 1e-12);
    }
}
