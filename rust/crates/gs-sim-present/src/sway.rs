//! Fatal Contact's hurt sway: a hit knocks the gun in your hands and a damped spring swings it back to rest.
//! Angles are degrees of pitch, yaw and roll in `f32`; the spring's constants are `f64`.

use gs_sim_math::Vec3;

/// Damage that knocks the gun at full strength.
const FULL_DAMAGE: f64 = 40.0;
/// The spring's damping ratio: under 1, so the gun swings back past rest once or twice.
const DAMPING: f64 = 0.35;
/// The longest spring step; a longer frame is cut into these.
const STEP_SEC: f64 = 1.0 / 120.0;
/// The most of one frame the spring moves on.
const LONGEST: f64 = 0.1;

/// The server's `fc_hurt_sway*` numbers.
#[derive(Clone, Copy, Debug, Default)]
pub struct SwayRules {
    /// A multiplier on the turn; 0 or less is off.
    pub sway: f64,
    /// How far a full hit turns the gun, degrees.
    pub degrees: f64,
    /// Seconds until it has all but settled.
    pub seconds: f64,
    /// Share left while aiming, 0 to 1.
    pub aimed: f64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Sway {
    rules: SwayRules,
    angle: Vec3,
    rate: Vec3,
}

impl Sway {
    /// The spring's natural frequency, so the sway has all but died after `seconds`.
    fn stiffness(&self) -> f64 {
        3.0 / (DAMPING * self.rules.seconds.max(0.05))
    }

    /// Knocks the gun for `amount` of damage under `rules`; `side` is 1 for a shove to the right, -1 to the left.
    /// False when the rules or the damage leave the gun alone.
    pub fn push(&mut self, amount: f64, side: f64, rules: SwayRules) -> bool {
        if rules.sway <= 0.0 || rules.degrees <= 0.0 || rules.seconds <= 0.0 || amount <= 0.0 {
            return false;
        }
        self.rules = rules;
        let hard = 0.4 + 0.6 * (amount / FULL_DAMAGE).clamp(0.0, 1.0);
        let kick = rules.degrees * rules.sway * hard * self.stiffness() * 1.6;
        self.rate = self.rate
            + Vec3::new(
                (kick * 0.7) as f32,
                (-side * kick) as f32,
                (-side * kick * 0.8) as f32,
            );
        true
    }

    /// Moves the spring `delta` seconds on; false once it is at rest.
    pub fn step(&mut self, delta: f64) -> bool {
        let w = self.stiffness();
        let (pull, drag) = (w * w, 2.0 * DAMPING * w);
        let mut left = delta.min(LONGEST);
        while left > 0.0 {
            let h = left.min(STEP_SEC);
            self.rate = self.rate - (self.angle.scale(pull) + self.rate.scale(drag)).scale(h);
            self.angle = self.angle + self.rate.scale(h);
            left -= h;
        }
        // Hits in a row add up, but only so far.
        let most = ((self.rules.degrees * self.rules.sway).max(0.0) * 2.0) as f32;
        let held = |a: f32| a.clamp(-most, most);
        self.angle = Vec3::new(held(self.angle.x), held(self.angle.y), held(self.angle.z));
        if self.angle.length_squared() < 0.0004 && self.rate.length_squared() < 0.04 {
            self.rest();
            return false;
        }
        true
    }

    /// Puts the gun back at rest at once.
    pub fn rest(&mut self) {
        self.angle = Vec3::default();
        self.rate = Vec3::default();
    }

    /// The gun's turn in degrees with the sights `aim` of the way up (0 to 1), none through a scope.
    pub fn turn(&self, aim: f64, scoped: bool) -> Vec3 {
        if scoped {
            return Vec3::default();
        }
        let share = 1.0 + (self.rules.aimed.clamp(0.0, 1.0) - 1.0) * aim;
        self.angle.scale(share)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: SwayRules = SwayRules {
        sway: 1.0,
        degrees: 4.0,
        seconds: 0.5,
        aimed: 0.25,
    };

    #[test]
    fn a_hit_swings_past_rest_and_settles() {
        let mut s = Sway::default();
        assert!(s.push(40.0, 1.0, RULES));
        let (mut most, mut least, mut frames) = (0.0_f32, 0.0_f32, 0);
        while s.step(1.0 / 60.0) {
            most = most.max(s.angle.x);
            least = least.min(s.angle.x);
            frames += 1;
            assert!(frames < 600, "never at rest");
        }
        assert!(most > 1.0 && most <= 8.0, "peak {most}");
        assert!(least < 0.0, "swings back past rest");
        assert_eq!(s.turn(0.0, false), Vec3::default());
    }

    #[test]
    fn hits_in_a_row_are_held_and_aiming_leaves_a_share() {
        let mut s = Sway::default();
        for _ in 0..50 {
            assert!(s.push(100.0, -1.0, RULES));
        }
        assert!(s.step(1.0 / 60.0));
        let free = s.turn(0.0, false);
        assert_eq!(free.y, 8.0);
        assert_eq!(s.turn(1.0, false).y, 2.0);
        assert_eq!(s.turn(1.0, true), Vec3::default());
    }

    #[test]
    fn off_or_no_damage_does_nothing() {
        let mut s = Sway::default();
        assert!(!s.push(0.0, 1.0, RULES));
        assert!(!s.push(40.0, 1.0, SwayRules { sway: 0.0, ..RULES }));
        assert!(!s.step(1.0 / 60.0));
    }
}
