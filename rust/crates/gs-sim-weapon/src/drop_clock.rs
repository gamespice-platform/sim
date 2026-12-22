//! gs-weapon's `GSWeaponDrops.tick`, one lying weapon at a time: its ages, whether it lies still long enough to rest,
//! and what the script has to do about it. Times are `f64` as the script's floats, speeds `f32` lengths widened.

/// Slower than this a weapon lies still (`SETTLE_SPEED`); its spin may be twice that.
pub const SETTLE_SPEED: f64 = 0.08;
/// Below this height a resting weapon has left the world.
pub const LOST_Y: f64 = -200.0;

/// What the script does after the walk, in entry order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// It passed a floor or fell out of the world: `_rescue`.
    Rescue = 1,
    /// It lay still long enough: topple it or rest it.
    Settle = 2,
    /// It moved for the longest time allowed: `_rest_grounded`.
    Ground = 3,
    /// Its wait after a forced rest is over: `_ground`.
    Land = 4,
    /// It rests below the world: remove it.
    Lost = 5,
}

/// The rules the walk reads, as `GSWeaponDropRules` holds them.
#[derive(Clone, Copy, Debug)]
pub struct Rules {
    pub sleep_time: f64,
    pub settle_max: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Row {
    pub age: f64,
    pub life: f64,
    pub delay: f64,
    pub still: f64,
    pub moving: f64,
    pub touched: f64,
    pub rest: bool,
    /// Ticks until a forced rest is swept onto the floor; negative for none.
    pub ground_in: i64,
}

impl Row {
    /// The part every machine runs: the pickup delay down, the age up.
    pub fn age_by(&mut self, delta: f64) {
        self.delay = (self.delay - delta).max(0.0);
        self.age += delta;
    }

    pub fn expired(&self) -> bool {
        self.life > 0.0 && self.age >= self.life
    }

    /// The authority's part for a moving weapon.
    pub fn settle(
        &mut self,
        delta: f64,
        clock: f64,
        speed: f64,
        spin: f64,
        rules: Rules,
    ) -> Option<Act> {
        if speed < SETTLE_SPEED && spin < SETTLE_SPEED * 2.0 {
            self.still += delta;
        } else {
            self.still = 0.0;
            self.touched = clock;
        }
        self.moving += delta;
        if self.still >= rules.sleep_time {
            Some(Act::Settle)
        } else if rules.settle_max > 0.0 && self.moving >= rules.settle_max {
            Some(Act::Ground)
        } else {
            None
        }
    }

    /// The authority's part for a resting weapon at height `y`.
    pub fn lie(&mut self, y: f64) -> Option<Act> {
        if y < LOST_Y {
            return Some(Act::Lost);
        }
        if self.ground_in < 0 {
            return None;
        }
        self.ground_in -= 1;
        if self.ground_in > 0 {
            return None;
        }
        self.ground_in = -1;
        Some(Act::Land)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: Rules = Rules {
        sleep_time: 0.6,
        settle_max: 2.0,
    };
    const DT: f64 = 0.25;

    fn row() -> Row {
        Row {
            ground_in: -1,
            ..Row::default()
        }
    }

    #[test]
    fn the_delay_stops_at_nothing_and_life_ends_at_its_age() {
        let mut r = Row {
            delay: 0.3,
            life: 0.5,
            ..row()
        };
        r.age_by(DT);
        assert!(r.delay > 0.0 && !r.expired());
        r.age_by(DT);
        assert!(r.delay == 0.0 && r.expired());
        r.life = 0.0;
        assert!(!r.expired());
    }

    #[test]
    fn lying_still_settles_and_a_stir_starts_over() {
        let mut r = row();
        assert_eq!(r.settle(DT, 1.0, 0.01, 0.1, RULES), None);
        assert_eq!(r.settle(DT, 1.25, 0.01, 0.17, RULES), None);
        assert_eq!((r.still, r.touched), (0.0, 1.25));
        assert_eq!(r.settle(DT, 1.5, 0.0, 0.0, RULES), None);
        assert_eq!(r.settle(DT, 1.75, 0.0, 0.0, RULES), None);
        assert_eq!(r.settle(DT, 2.0, 0.0, 0.0, RULES), Some(Act::Settle));
        assert_eq!(r.touched, 1.25);
    }

    #[test]
    fn a_weapon_that_never_lies_still_is_grounded_once_its_time_is_up() {
        let mut r = row();
        for _ in 0..7 {
            assert_eq!(r.settle(DT, 0.0, 3.0, 0.0, RULES), None);
        }
        assert_eq!(r.settle(DT, 0.0, 3.0, 0.0, RULES), Some(Act::Ground));
        let free = Rules {
            settle_max: 0.0,
            ..RULES
        };
        assert_eq!(r.settle(DT, 0.0, 3.0, 0.0, free), None);
    }

    #[test]
    fn a_forced_rest_lands_after_its_wait_and_only_once() {
        let mut r = Row {
            rest: true,
            ground_in: 2,
            ..row()
        };
        assert_eq!(r.lie(0.0), None);
        assert_eq!(r.lie(0.0), Some(Act::Land));
        assert_eq!(r.lie(0.0), None);
        assert_eq!(r.lie(-200.5), Some(Act::Lost));
    }
}
