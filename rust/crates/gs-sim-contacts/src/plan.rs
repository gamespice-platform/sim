//! The brain half of FC's per-bot `think_setup` that repeats every tick: the brain written into
//! the world's brain map, its settings synced to the game's, and its objective role assigned. Each
//! of those is a no-op once done until something it reads changes, so [`Plan`] remembers per bot
//! what it last asked for and names only the steps the script must still take.

use std::collections::HashMap;

/// Action: write the bot's brain into the world's brain map.
pub const REGISTER: u8 = 1;
/// Action: sync the bot's settings to the game's.
pub const SYNC: u8 = 2;
/// Action: assign the bot's objective role.
pub const ASSIGN: u8 = 4;

/// Input: the bot's brain (or the world it plans in) is not the one last planned; start over.
pub const FRESH: u8 = 1;
/// Input: the bot's settings follow another base than the game's; sync every tick.
pub const ALWAYS_SYNC: u8 = 2;

/// What one bot was last asked to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Kept {
    /// The world epoch its brain was registered under.
    registered: i64,
    /// The settings revision it was synced to.
    synced: i64,
    /// The world epoch and team its role was assigned under.
    assigned: (i64, i32),
}

const NONE: Kept = Kept {
    registered: i64::MIN,
    synced: i64::MIN,
    assigned: (i64::MIN, i32::MIN),
};

/// The world-wide inputs of one [`Plan::step`].
#[derive(Clone, Copy, Debug)]
pub struct Keys {
    /// Bumped by the world whenever a brain leaves its map or a role may have been taken or
    /// changed outside the plan (a bot forgotten, a setup in script).
    pub epoch: i64,
    /// The game settings' revision.
    pub revision: i64,
    /// Whether the objective hands out roles this tick.
    pub objective: bool,
}

/// Per bot (by player id), the steps last asked for.
#[derive(Default, Debug)]
pub struct Plan {
    kept: HashMap<i32, Kept>,
}

impl Plan {
    /// The actions ([`REGISTER`], [`SYNC`], [`ASSIGN`] bits) into `out` for the bots `ids`, on
    /// `teams`, with input bits `flags` ([`FRESH`], [`ALWAYS_SYNC`]); remembers them as done.
    /// A role is assigned only on a team above 0. False, with nothing changed, when the slices'
    /// lengths differ.
    pub fn step(
        &mut self,
        ids: &[i32],
        teams: &[i32],
        flags: &[u8],
        keys: Keys,
        out: &mut [u8],
    ) -> bool {
        let n = ids.len();
        if teams.len() != n || flags.len() != n || out.len() != n {
            return false;
        }
        for k in 0..n {
            let e = self.kept.entry(ids[k]).or_insert(NONE);
            if flags[k] & FRESH != 0 {
                *e = NONE;
            }
            let mut a = 0u8;
            if e.registered != keys.epoch {
                a |= REGISTER;
                e.registered = keys.epoch;
            }
            if flags[k] & ALWAYS_SYNC != 0 || e.synced != keys.revision {
                a |= SYNC;
                e.synced = keys.revision;
            }
            let team = teams[k];
            if keys.objective && team > 0 && e.assigned != (keys.epoch, team) {
                a |= ASSIGN;
                e.assigned = (keys.epoch, team);
            }
            out[k] = a;
        }
        true
    }

    /// Forgets every bot, so the next step asks for every action.
    pub fn forget(&mut self) {
        self.kept.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: u8 = REGISTER | SYNC | ASSIGN;

    fn keys(epoch: i64, revision: i64, objective: bool) -> Keys {
        Keys {
            epoch,
            revision,
            objective,
        }
    }

    fn step(p: &mut Plan, ids: &[i32], teams: &[i32], flags: &[u8], k: Keys) -> Vec<u8> {
        let mut out = vec![0xff; ids.len()];
        assert!(p.step(ids, teams, flags, k, &mut out));
        out
    }

    #[test]
    fn first_tick_asks_everything_then_nothing() {
        let mut p = Plan::default();
        let k = keys(0, 3, true);
        assert_eq!(step(&mut p, &[1, 2], &[1, 2], &[0, 0], k), [ALL, ALL]);
        assert_eq!(step(&mut p, &[1, 2], &[1, 2], &[0, 0], k), [0, 0]);
    }

    #[test]
    fn each_input_asks_its_own_step() {
        let mut p = Plan::default();
        let k = keys(0, 3, true);
        step(&mut p, &[1, 2], &[1, 1], &[0, 0], k);
        // A settings change syncs everyone.
        assert_eq!(
            step(&mut p, &[1, 2], &[1, 1], &[0, 0], keys(0, 4, true)),
            [SYNC, SYNC]
        );
        // A team change assigns that bot only.
        assert_eq!(
            step(&mut p, &[1, 2], &[2, 1], &[0, 0], keys(0, 4, true)),
            [ASSIGN, 0]
        );
        // An epoch bump registers and assigns again.
        assert_eq!(
            step(&mut p, &[1, 2], &[2, 1], &[0, 0], keys(1, 4, true)),
            [REGISTER | ASSIGN, REGISTER | ASSIGN]
        );
        // A fresh brain starts over; a foreign base syncs every tick.
        assert_eq!(
            step(
                &mut p,
                &[1, 2],
                &[2, 1],
                &[FRESH, ALWAYS_SYNC],
                keys(1, 4, true)
            ),
            [ALL, SYNC]
        );
        assert_eq!(
            step(
                &mut p,
                &[1, 2],
                &[2, 1],
                &[0, ALWAYS_SYNC],
                keys(1, 4, true)
            ),
            [0, SYNC]
        );
    }

    #[test]
    fn no_role_off_objective_or_teamless() {
        let mut p = Plan::default();
        assert_eq!(
            step(&mut p, &[1, 2], &[1, 0], &[0, 0], keys(0, 0, false)),
            [REGISTER | SYNC; 2]
        );
        // Turned on later, the team-1 bot is assigned; the teamless one never.
        assert_eq!(
            step(&mut p, &[1, 2], &[1, 0], &[0, 0], keys(0, 0, true)),
            [ASSIGN, 0]
        );
        // Off and on again with nothing released keeps the role.
        step(&mut p, &[1, 2], &[1, 0], &[0, 0], keys(0, 0, false));
        assert_eq!(
            step(&mut p, &[1, 2], &[1, 0], &[0, 0], keys(0, 0, true)),
            [0, 0]
        );
    }

    #[test]
    fn forget_and_bad_lengths() {
        let mut p = Plan::default();
        let k = keys(0, 0, true);
        step(&mut p, &[5], &[1], &[0], k);
        p.forget();
        assert_eq!(step(&mut p, &[5], &[1], &[0], k), [ALL]);
        let mut out = [9u8; 1];
        assert!(!p.step(&[5, 6], &[1], &[0, 0], k, &mut out));
        assert_eq!(out, [9]);
    }
}
