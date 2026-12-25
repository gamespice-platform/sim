//! Sprint stamina: `GSFpsMotor._tick_stamina` with `GSFpsNetSync.snap_stamina` after it, operation for operation.

use crate::net_pack::{pack_stamina_of, unpack_stamina};
use gs_sim_math::{clampf, maxf, minf};

/// The tunables' stamina numbers.
#[derive(Clone, Copy, Debug)]
pub struct Rules {
    pub drain: f64,
    pub load_drain: f64,
    pub recover: f64,
    pub resume_at: f64,
    pub exhaust_delay: f64,
}

/// What a player's state holds of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stamina {
    pub left: f64,
    pub exhausted: bool,
    pub delay_left: f64,
}

/// What a motor without stamina leaves in the state.
pub const FULL: Stamina = Stamina {
    left: 1.0,
    exhausted: false,
    delay_left: 0.0,
};

/// One tick: whether the player sprints, and the stamina after it on the wire grid.
pub fn tick(rules: &Rules, now: Stamina, wants: bool, load: f64, delta: f64) -> (bool, Stamina) {
    let mut s = now;
    let sprinting = wants && !s.exhausted && s.left > 0.0;
    if sprinting {
        let load = clampf(load, 0.0, 1.0);
        s.left -= rules.drain * (1.0 + load * rules.load_drain) * delta;
        if s.left <= 0.0 {
            s.left = 0.0;
            s.exhausted = true;
            s.delay_left = rules.exhaust_delay;
        }
    } else {
        s.delay_left = maxf(s.delay_left - delta, 0.0);
        if s.delay_left <= 0.0 {
            s.left = minf(s.left + rules.recover * delta, 1.0);
        }
        if s.exhausted && s.left >= rules.resume_at && s.delay_left <= 0.0 {
            s.exhausted = false;
        }
    }
    (sprinting, unpack_stamina(pack_stamina_of(s)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: Rules = Rules {
        drain: 0.5,
        load_drain: 1.0,
        recover: 0.5,
        resume_at: 0.3,
        exhaust_delay: 0.25,
    };
    const STEP: f64 = 1.0 / 64.0;

    #[test]
    fn runs_out_waits_and_comes_back() {
        let mut s = FULL;
        let mut ran = 0;
        while !s.exhausted {
            let (sprints, next) = tick(&RULES, s, true, 0.0, STEP);
            assert!(sprints);
            s = next;
            ran += 1;
        }
        // Two seconds of stamina, give or take the wire grid's rounding.
        assert!((127..=130).contains(&ran), "{ran}");
        assert_eq!((s.left, s.delay_left), (0.0, 0.25));
        let mut rested = 0;
        loop {
            let (sprints, next) = tick(&RULES, s, true, 0.0, STEP);
            if sprints {
                break;
            }
            s = next;
            rested += 1;
        }
        // 16 ticks of delay, the last of them refilling, then 0.3 at 1/128 a tick.
        assert!((53..=56).contains(&rested), "{rested}");
        assert!(!s.exhausted && s.left >= 0.3 - 1.0 / 16383.0);
    }

    #[test]
    fn load_drains_faster_and_rest_stays_full() {
        let light = tick(&RULES, FULL, true, 0.0, STEP).1.left;
        let heavy = tick(&RULES, FULL, true, 5.0, STEP).1.left;
        assert_eq!(heavy, tick(&RULES, FULL, true, 1.0, STEP).1.left);
        assert!(heavy < light && light < 1.0);
        assert_eq!(tick(&RULES, FULL, false, 0.0, STEP), (false, FULL));
    }
}
