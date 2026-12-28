//! A Day of Defeat map's bomb targets as a bot sees them: what a side may do at one, and who stands near enough to do it.

/// One target's state, by the names of gs-map's `GSMapBombTarget`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Charge {
    /// Neither removed, switched off nor blown.
    pub usable: bool,
    /// A charge is on it.
    pub armed: bool,
    /// Source team number of the side that set the charge.
    pub planted_by: i64,
    /// Source team number that may set one, 0 for either.
    pub bombing: i64,
}

impl Charge {
    /// Whether a body of side `team` has a job here: to plant, or to take off the other side's charge. Team 0, a body
    /// of no side, may do either, as `GSMapBombTarget.use_state_for` has it.
    pub fn job(&self, team: i64) -> bool {
        self.usable
            && (team == 0
                || if self.armed {
                    self.planted_by != team
                } else {
                    self.bombing == 0 || self.bombing == team
                })
    }
}

/// How far below the top of its hull a body's eye is, metres.
pub const EYE_DROP: f32 = 0.15;

/// Whether the eye of a body standing at `feet`, `height` tall, is within `reach` of `at`.
pub fn in_reach(feet: [f32; 3], height: f32, at: [f32; 3], reach: f32) -> bool {
    let d = [
        feet[0] - at[0],
        feet[1] + height - EYE_DROP - at[1],
        feet[2] - at[2],
    ];
    d[0] * d[0] + d[1] * d[1] + d[2] * d[2] <= reach * reach
}

/// Whether work last due at `due` is to be done at tick `now`; a clock set back (a new round, another rate) is due at once.
pub fn is_due(now: i64, due: i64, interval: i64) -> bool {
    now >= due || due - now > interval
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOMBERS: i64 = 2;
    const GUARDS: i64 = 3;

    fn target() -> Charge {
        Charge {
            usable: true,
            bombing: BOMBERS,
            ..Charge::default()
        }
    }

    #[test]
    fn only_the_bombing_side_plants() {
        assert!(target().job(BOMBERS));
        assert!(!target().job(GUARDS));
        let either = Charge {
            bombing: 0,
            ..target()
        };
        assert!(either.job(BOMBERS) && either.job(GUARDS));
    }

    #[test]
    fn only_the_other_side_defuses() {
        let set = Charge {
            armed: true,
            planted_by: BOMBERS,
            ..target()
        };
        assert!(set.job(GUARDS));
        assert!(!set.job(BOMBERS));
    }

    #[test]
    fn a_body_of_no_side_does_either_and_a_spent_target_nothing() {
        assert!(target().job(0));
        let spent = Charge {
            usable: false,
            ..target()
        };
        assert!(!spent.job(0) && !spent.job(BOMBERS) && !spent.job(GUARDS));
    }

    #[test]
    fn reach_is_measured_from_the_eye() {
        let at = [0.0, 0.0, 0.0];
        assert!(in_reach([1.0, 0.0, 0.0], 1.8, at, 2.2));
        assert!(!in_reach([1.6, 0.0, 0.0], 1.8, at, 2.2));
        // Crouched the eye is lower, so the same spot is nearer.
        assert!(in_reach([1.6, 0.0, 0.0], 1.2, at, 2.2));
    }

    #[test]
    fn due_once_an_interval_and_after_a_clock_set_back() {
        assert!(is_due(0, 0, 64));
        assert!(!is_due(63, 64, 64));
        assert!(is_due(64, 64, 64));
        assert!(is_due(5, 9000, 64));
    }
}
