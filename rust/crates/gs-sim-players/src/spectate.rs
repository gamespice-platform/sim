//! Which spectators a tick has work for, and what. `gs_spectator_manager.gd` `may_spectate` and `may_watch` are the
//! specification of the rules; its `_sweep` applies what is found here and judges nothing itself.

/// `GSSpectatorView.Mode`.
pub const NONE: i64 = 0;
pub const DEATH_CAM: i64 = 1;
pub const FIRST_PERSON: i64 = 4;
pub const CHASE: i64 = 5;
pub const ROAMING: i64 = 6;
pub const FREEZE_CAM: i64 = 2;

/// `GSSpectatorRules` as bits.
pub const AUTO_RETARGET: i64 = 1;
pub const ROAMING_PERMITTED: i64 = 2;
pub const ALLOW_ALIVE: i64 = 4;
pub const ALLOW_DEAD: i64 = 8;
pub const ALLOW_UNASSIGNED: i64 = 16;
pub const DEAD_TARGETS: i64 = 32;
pub const OWN_SIDE: i64 = 64;
/// `force_camera 2`: nobody may be watched.
pub const FORBIDS_ALL: i64 = 128;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Look {
    /// Nothing to do.
    Rest,
    /// Its timed camera ran out.
    TimedOut,
    /// It roams where roaming is off.
    RoamingOff,
    /// Something only if it may no longer watch its target.
    Target,
}

/// What a viewer in `mode`, with a timer to `until` (negative: none), needs on `tick`.
pub fn look(mode: i64, until: i64, tick: i64, rules: i64) -> Look {
    if mode == NONE {
        return Look::Rest;
    }
    if until >= 0 {
        return if tick >= until {
            Look::TimedOut
        } else {
            Look::Rest
        };
    }
    if rules & AUTO_RETARGET == 0 {
        return Look::Rest;
    }
    match mode {
        ROAMING if rules & ROAMING_PERMITTED == 0 => Look::RoamingOff,
        FIRST_PERSON | CHASE | FREEZE_CAM => Look::Target,
        _ => Look::Rest,
    }
}

/// `may_watch(...).ok` for a target that is somebody else and present. Sides are asked for only when a rule needs them.
pub fn may_watch(
    rules: i64,
    alive: bool,
    target_alive: bool,
    side: impl Fn() -> i64,
    target_side: impl Fn() -> i64,
) -> bool {
    if rules & FORBIDS_ALL != 0 {
        return false;
    }
    if rules & if alive { ALLOW_ALIVE } else { ALLOW_DEAD } == 0 {
        return false;
    }
    if rules & ALLOW_UNASSIGNED == 0 && side() <= 0 {
        return false;
    }
    if rules & DEAD_TARGETS == 0 && !target_alive {
        return false;
    }
    if rules & OWN_SIDE != 0 {
        let mine = side();
        return mine <= 0 || mine == target_side();
    }
    true
}

/// `_next_wake`: the tick the views are looked at again, `every` ticks on or when the first of `timers` runs out.
pub fn next_wake(tick: i64, every: i64, timers: impl Iterator<Item = i64>) -> i64 {
    if every <= 0 {
        return tick;
    }
    timers.filter(|&t| t >= 0).fold(tick + every, i64::min)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STOCK: i64 = AUTO_RETARGET | ROAMING_PERMITTED | ALLOW_DEAD | ALLOW_UNASSIGNED;

    #[test]
    fn a_timer_is_due_when_it_runs_out() {
        assert_eq!(look(1, 10, 9, STOCK), Look::Rest);
        assert_eq!(look(1, 10, 10, STOCK), Look::TimedOut);
        assert_eq!(look(NONE, 10, 10, STOCK), Look::Rest);
        assert_eq!(look(FREEZE_CAM, 10, 9, STOCK | FORBIDS_ALL), Look::Rest);
        assert_eq!(look(1, 10, 10, 0), Look::TimedOut);
    }

    #[test]
    fn only_followers_ask_for_their_target() {
        assert_eq!(look(CHASE, -1, 5, STOCK), Look::Target);
        assert_eq!(look(CHASE, -1, 5, STOCK & !AUTO_RETARGET), Look::Rest);
        assert_eq!(look(ROAMING, -1, 5, STOCK), Look::Rest);
        assert_eq!(
            look(ROAMING, -1, 5, STOCK & !ROAMING_PERMITTED),
            Look::RoamingOff
        );
        assert_eq!(look(3, -1, 5, STOCK | FORBIDS_ALL), Look::Rest);
    }

    #[test]
    fn the_rules_decide_who_may_watch() {
        let may = |rules, me, them, a, b| may_watch(rules, me, them, || a, || b);
        assert!(may(STOCK, false, true, 0, 2));
        assert!(!may(STOCK, true, true, 1, 1));
        assert!(!may(STOCK | FORBIDS_ALL, false, true, 1, 1));
        assert!(may(STOCK | ALLOW_ALIVE, true, true, 1, 1));
        assert!(!may(STOCK, false, false, 1, 1));
        assert!(may(STOCK | DEAD_TARGETS, false, false, 1, 1));
        assert!(!may(STOCK | OWN_SIDE, false, true, 1, 2));
        assert!(may(STOCK | OWN_SIDE, false, true, 0, 2));
        assert!(!may(STOCK & !ALLOW_UNASSIGNED, false, true, 0, 2));
        assert!(!may(STOCK & !ALLOW_DEAD, false, true, 1, 1));
    }

    #[test]
    fn wakes_at_the_first_timer() {
        assert_eq!(next_wake(5, 0, [6].into_iter()), 5);
        assert_eq!(next_wake(5, 8, [-1, 20].into_iter()), 13);
        assert_eq!(next_wake(5, 8, [-1, 7, 9].into_iter()), 7);
    }
}
