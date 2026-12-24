//! What a player's held modifiers do to a tick: `GSFpsModifier.Aggregate` and the nine row values
//! `GSFpsMotor._fill_values_into` makes from it, in the script's order so the products are the same bits.

/// One modifier's definition, or the product of several.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Effects {
    pub max_speed: f64,
    pub accelerate: f64,
    pub air_accelerate: f64,
    pub friction: f64,
    pub gravity: f64,
    pub jump: f64,
    pub deny_jump: bool,
    pub deny_crouch: bool,
    pub deny_move: bool,
}

impl Default for Effects {
    fn default() -> Self {
        Effects {
            max_speed: 1.0,
            accelerate: 1.0,
            air_accelerate: 1.0,
            friction: 1.0,
            gravity: 1.0,
            jump: 1.0,
            deny_jump: false,
            deny_crouch: false,
            deny_move: false,
        }
    }
}

impl Effects {
    /// `Aggregate.apply`: scales multiply, denials stick.
    pub fn apply(&mut self, m: &Effects) {
        self.max_speed *= m.max_speed;
        self.accelerate *= m.accelerate;
        self.air_accelerate *= m.air_accelerate;
        self.friction *= m.friction;
        self.gravity *= m.gravity;
        self.jump *= m.jump;
        self.deny_jump |= m.deny_jump;
        self.deny_crouch |= m.deny_crouch;
        self.deny_move |= m.deny_move;
    }

    /// `_fill_values_into`; `base` is the tunables' jump velocity, air acceleration, gravity and wall-run gravity.
    pub fn values(&self, base: [f64; 4]) -> [f64; 9] {
        let deny = i32::from(self.deny_move)
            | i32::from(self.deny_jump) << 1
            | i32::from(self.deny_crouch) << 2;
        [
            f64::from(deny),
            self.jump,
            base[0],
            self.max_speed,
            self.friction,
            self.accelerate,
            base[1] * self.air_accelerate,
            base[2] * self.gravity,
            base[3] * self.gravity,
        ]
    }
}

/// Whether an entry ending at tick `expiry` (negative: until removed) is over on `tick` (`_expire_modifiers`).
pub fn expired(expiry: i64, tick: i64) -> bool {
    expiry >= 0 && tick >= expiry
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: [f64; 4] = [5.1, 12.0, 15.24, 15.24 * 0.35];

    #[test]
    fn nothing_held_is_the_tunables() {
        let v = Effects::default().values(BASE);
        assert_eq!(
            v,
            [0.0, 1.0, BASE[0], 1.0, 1.0, 1.0, BASE[1], BASE[2], BASE[3]]
        );
    }

    #[test]
    fn a_freeze_denies_all_and_stops_speed_and_gravity() {
        let mut e = Effects::default();
        e.apply(&Effects {
            max_speed: 0.0,
            gravity: 0.0,
            deny_jump: true,
            deny_crouch: true,
            deny_move: true,
            ..Effects::default()
        });
        assert_eq!(
            e.values(BASE),
            [7.0, 1.0, BASE[0], 0.0, 1.0, 1.0, BASE[1], 0.0, 0.0]
        );
    }

    #[test]
    fn scales_multiply_and_denials_stick() {
        let mut e = Effects::default();
        e.apply(&Effects {
            jump: 1.3,
            friction: 0.7,
            deny_jump: true,
            ..Effects::default()
        });
        e.apply(&Effects {
            jump: 1.1,
            friction: 0.9,
            air_accelerate: 2.0,
            ..Effects::default()
        });
        let v = e.values(BASE);
        assert_eq!(v[0], 2.0);
        assert_eq!(v[1], 1.0 * 1.3 * 1.1);
        assert_eq!(v[4], 1.0 * 0.7 * 0.9);
        assert_eq!(v[6], 24.0);
    }

    #[test]
    fn an_entry_ends_on_its_tick() {
        assert!(!expired(-1, 900));
        assert!(!expired(10, 9));
        assert!(expired(10, 10));
        assert!(expired(0, 0));
    }
}
