//! Health regeneration on the resident table: [`States`] holds each player's rules beside its vitals, says which tick the
//! next regeneration step is due on, and steps [`HEALTH`] itself, in `GSHealth.tick`'s order and precision.

use crate::state::{ALIVE, HEALTH, LAST_HURT, MAX_HEALTH, States};

/// The due tick of a player that regenerates on no tick until something about it changes.
pub const NEVER: i64 = i64::MAX;

/// `GSHealth`'s regeneration exports, the delay already in ticks.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Regen {
    pub per_second: f64,
    pub delay_ticks: i64,
    /// 0: the player's max health.
    pub ceiling: f64,
}

impl States {
    /// The first tick `slot`'s player regenerates on as its row stands ([`NEVER`]: dead, full, no regeneration, or no
    /// such row).
    pub fn regen_at(&self, slot: usize) -> i64 {
        let (Some(c), Some(rules)) = (self.cols(slot), self.regen(slot)) else {
            return NEVER;
        };
        if c[ALIVE] == 0.0 || rules.per_second <= 0.0 || c[HEALTH] >= ceiling(&rules, c[MAX_HEALTH])
        {
            return NEVER;
        }
        (c[LAST_HURT] as i64).saturating_add(rules.delay_ticks)
    }

    /// One tick of `GSHealth.tick` on `slot`'s health; the health after it (0 with no such row).
    pub fn step_regen(&mut self, slot: usize, tick: i64, delta: f64) -> f64 {
        let due = tick >= self.regen_at(slot);
        let (Some(c), Some(rules)) = (self.cols(slot), self.regen(slot)) else {
            return 0.0;
        };
        let health = c[HEALTH];
        // NEVER is a tick no server reaches; the test keeps a dead player dead even there.
        if !due || self.regen_at(slot) == NEVER {
            return health;
        }
        let after = (health + rules.per_second * delta).min(ceiling(&rules, c[MAX_HEALTH]));
        self.set(slot, HEALTH, &[after]);
        after
    }
}

fn ceiling(rules: &Regen, max_health: f64) -> f64 {
    if rules.ceiling > 0.0 {
        rules.ceiling
    } else {
        max_health
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: Regen = Regen {
        per_second: 7.3,
        delay_ticks: 330,
        ceiling: 0.0,
    };

    fn player(health: f64, last_hurt: i64, rules: Regen) -> (States, usize) {
        let mut t = States::default();
        let s = t.add(4);
        assert!(t.set(s, ALIVE, &[1.0, health, 100.0, 0.0, last_hurt as f64]));
        assert!(t.set_regen(s, rules));
        (t, s)
    }

    /// `GSHealth.tick`, line by line.
    fn script(health: f64, max: f64, last_hurt: i64, r: &Regen, tick: i64, delta: f64) -> f64 {
        if r.per_second <= 0.0 || tick - last_hurt < r.delay_ticks {
            return health;
        }
        let ceiling = if r.ceiling > 0.0 { r.ceiling } else { max };
        if health >= ceiling {
            return health;
        }
        ceiling.min(health + r.per_second * delta)
    }

    #[test]
    fn steps_as_the_script_does() {
        let delta = 1.0 / 66.0;
        for rules in [
            RULES,
            Regen {
                ceiling: 60.0,
                ..RULES
            },
            Regen {
                delay_ticks: 0,
                ..RULES
            },
            Regen {
                per_second: 0.0,
                ..RULES
            },
        ] {
            let (mut t, s) = player(41.7, 1000, rules);
            let mut want = 41.7;
            for tick in 990..2400 {
                let before = want;
                want = script(want, 100.0, 1000, &rules, tick, delta);
                let due = tick >= t.regen_at(s);
                assert!(due || want == before, "a step missed at {tick}");
                assert_eq!(t.step_regen(s, tick, delta).to_bits(), want.to_bits());
                assert_eq!(t.cols(s).unwrap()[HEALTH].to_bits(), want.to_bits());
            }
        }
    }

    #[test]
    fn says_when_it_is_due() {
        let (mut t, s) = player(50.0, 1000, RULES);
        assert_eq!(t.regen_at(s), 1330);
        assert!(t.set(s, LAST_HURT, &[1200.0]));
        assert_eq!(t.regen_at(s), 1530);
        assert!(t.set(s, HEALTH, &[100.0]));
        assert_eq!(t.regen_at(s), NEVER);
        assert!(t.set(s, ALIVE, &[0.0, 0.0]));
        assert_eq!(t.regen_at(s), NEVER);
        assert_eq!(t.step_regen(s, NEVER, 1.0), 0.0);
        assert_eq!(t.regen_at(9), NEVER);
        assert!(!t.set_regen(9, RULES));
    }

    #[test]
    fn a_new_player_has_no_rules() {
        let (mut t, s) = player(50.0, 0, RULES);
        assert!(t.remove(s));
        assert_eq!(t.step_regen(s, 5000, 1.0), 0.0);
        assert_eq!(t.add(8), s);
        assert!(t.set(s, HEALTH, &[0.5]));
        assert_eq!(t.regen_at(s), NEVER);
    }
}
