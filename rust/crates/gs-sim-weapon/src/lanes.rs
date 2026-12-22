//! A server's per-player weapon lane question: gs-weapon's `GSWeaponArsenal.is_idle_for` and then (only when not idle)
//! `cooling_row_for`, answered off the arsenal's packed lane row (`GSWeaponArsenal.lane_row`) in the scripts' order.
//! A column the row cannot vouch for (slot columns older than the arsenal revision, a behaviour whose posed answer is
//! not fixed by its script, a dry-trigger question, no posture on the idle path) answers [`SCRIPT`], and the script
//! decides; every other answer is the scripts' own.

/// Columns of the lane row, as `GSWeaponArsenalState` writes them.
pub const READY: usize = 0;
pub const DISABLED: usize = 1;
pub const CURRENT: usize = 2;
pub const SWITCH_DONE: usize = 3;
pub const RELOADING: usize = 4;
pub const BURST_LEFT: usize = 5;
pub const CHARGE_STARTED: usize = 6;
pub const BUFFER_UNTIL: usize = 7;
pub const NEXT_USE: usize = 8;
pub const POSTURE_VALID: usize = 9;
/// The arsenal revision the slot columns (`HAS_SLOT` to `CAN_PAY`) were read at; -1: not read since the slot changed.
pub const SLOT_REV: usize = 10;
pub const HAS_SLOT: usize = 11;
pub const MODE: usize = 12;
/// 1 or 0: `tick_needs_context_posed()` of the behaviour in hand; -1: its script may answer otherwise later.
pub const NEEDS_POSED: usize = 13;
pub const CAN_PAY: usize = 14;
pub const LEN: usize = 15;
/// Optional column past [`LEN`]: the tick a running reload or switch is next due, -1 (or absent) when the script runs
/// every tick of it. Before that tick nothing about the timer changes, so the idle lane may take the tick.
pub const WAIT_UNTIL: usize = 15;

/// Neither lane: the full tick.
pub const NONE: i64 = 0;
/// `is_idle_for` holds.
pub const IDLE: i64 = 1;
/// `is_idle_for` does not hold and `cooling_row_for` does.
pub const COOL: i64 = 2;
/// The row cannot answer; ask the scripts.
pub const SCRIPT: i64 = -1;

/// The script constants the answer reads, handed over once (`GSWeaponCommand` buttons, `GSWeaponDef.Fire`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    pub attack: i64,
    /// `GSWeaponArsenal.COOLING_REFUSED`.
    pub refused: i64,
    pub charge: i64,
    pub burst: i64,
    pub auto: i64,
    pub hold: i64,
    /// `GSWeaponArsenal.wide_lanes`: also take a held burst trigger, the tick a trigger comes up, and a trigger held
    /// through a pending switch. False: those are the full tick.
    pub wide: bool,
}

/// One ask. `prev_buttons` is -1 for no previous command; `cool_ok` carries the caller's own conditions for the
/// cooling lane (a host switch, the rig's role and aim button), false skipping it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ask {
    pub revision: i64,
    pub buttons: i64,
    pub slot: i64,
    pub prev_buttons: i64,
    pub tick: i64,
    pub sprinting: bool,
    pub blocks_fire: bool,
    pub cool_ok: bool,
}

/// [`IDLE`], [`COOL`], [`NONE`] or [`SCRIPT`] for `row` (gate 1: the posed behaviour answer).
pub fn lane(rules: &Rules, row: &[i64], ask: &Ask) -> i64 {
    if row.len() < LEN {
        return SCRIPT;
    }
    if row[READY] == 0 || row[DISABLED] != 0 {
        return NONE;
    }
    let other_slot = ask.slot > 0 && ask.slot != row[CURRENT];
    let slot_fresh = row[SLOT_REV] >= 0 && row[SLOT_REV] == ask.revision;
    if ask.buttons == 0 {
        // is_idle_for (a command with nothing pressed never cools).
        // The tick a trigger comes up only tells the behaviour so; one that listens has no fixed `NEEDS_POSED`.
        let released = rules.wide && ask.prev_buttons == rules.attack;
        if other_slot || (ask.prev_buttons > 0 && !released) {
            return NONE;
        }
        let timed = row[SWITCH_DONE] >= 0 || row[RELOADING] != 0;
        let waiting = row.get(WAIT_UNTIL).is_some_and(|&due| ask.tick < due);
        if (timed && !waiting)
            || row[BURST_LEFT] > 0
            || row[CHARGE_STARTED] >= 0
            || row[BUFFER_UNTIL] >= 0
        {
            return NONE;
        }
        return rest(row, slot_fresh);
    }
    if rules.wide && row[SWITCH_DONE] >= 0 {
        // A switch not yet due answers "Switching." before the trigger is read.
        let waiting = row.get(WAIT_UNTIL).is_some_and(|&due| ask.tick < due);
        if !ask.cool_ok
            || !waiting
            || ask.buttons != rules.attack
            || other_slot
            || row[BURST_LEFT] > 0
            || row[CHARGE_STARTED] >= 0
            || row[BUFFER_UNTIL] >= 0
        {
            return NONE;
        }
        return rest(row, slot_fresh);
    }
    // cooling_row_for.
    if !ask.cool_ok || row[SWITCH_DONE] >= 0 || row[POSTURE_VALID] == 0 {
        return NONE;
    }
    if (ask.buttons & (rules.attack | rules.refused)) != rules.attack {
        return NONE;
    }
    if other_slot
        || ask.prev_buttons < 0
        || (ask.prev_buttons & rules.attack) == 0
        || (ask.sprinting && ask.blocks_fire)
    {
        return NONE;
    }
    if row[CHARGE_STARTED] >= 0 || (row[BURST_LEFT] > 0 && !rules.wide) {
        return NONE;
    }
    if !slot_fresh {
        return SCRIPT;
    }
    if row[HAS_SLOT] == 0 {
        return NONE;
    }
    let mode = row[MODE];
    let bursting = row[BURST_LEFT] > 0;
    if mode == rules.burst {
        // A held trigger starts no burst; one under way fires its next shot when the cadence is up.
        if !rules.wide || (bursting && ask.tick >= row[NEXT_USE]) {
            return NONE;
        }
    } else if mode == rules.charge || bursting {
        return NONE;
    } else if ask.tick >= row[NEXT_USE] {
        if mode == rules.auto || mode == rules.hold {
            // A trigger that can pay fires (not dry); one that cannot is _dry_held's to judge.
            if row[CAN_PAY] != 0 {
                return NONE;
            }
            return SCRIPT;
        }
        if row[BUFFER_UNTIL] >= ask.tick {
            return NONE;
        }
    }
    match row[NEEDS_POSED] {
        0 => COOL,
        1 => NONE,
        _ => SCRIPT,
    }
}

/// The slot half of `is_idle_for`: something in hand whose tick reads no context.
fn rest(row: &[i64], slot_fresh: bool) -> i64 {
    if !slot_fresh {
        return SCRIPT;
    }
    if row[HAS_SLOT] == 0 {
        return NONE;
    }
    if row[POSTURE_VALID] == 0 || row[NEEDS_POSED] < 0 {
        return SCRIPT;
    }
    if row[NEEDS_POSED] == 0 { IDLE } else { NONE }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: Rules = Rules {
        attack: 1,
        refused: 2 | 4 | 8,
        charge: 3,
        burst: 2,
        auto: 1,
        hold: 4,
        wide: false,
    };
    const WIDE: Rules = Rules {
        wide: true,
        ..RULES
    };

    fn row() -> [i64; LEN] {
        let mut r = [0_i64; LEN];
        r[READY] = 1;
        r[CURRENT] = 1;
        r[SWITCH_DONE] = -1;
        r[CHARGE_STARTED] = -1;
        r[BUFFER_UNTIL] = -1;
        r[NEXT_USE] = 100;
        r[POSTURE_VALID] = 1;
        r[SLOT_REV] = 7;
        r[HAS_SLOT] = 1;
        r[MODE] = 1;
        r[CAN_PAY] = 1;
        r
    }

    fn ask(buttons: i64, prev: i64, tick: i64) -> Ask {
        Ask {
            revision: 7,
            buttons,
            slot: 0,
            prev_buttons: prev,
            tick,
            sprinting: false,
            blocks_fire: false,
            cool_ok: true,
        }
    }

    #[test]
    fn idle_and_its_refusals() {
        let r = row();
        assert_eq!(lane(&RULES, &r, &ask(0, 0, 5)), IDLE);
        assert_eq!(lane(&RULES, &r, &ask(0, -1, 5)), IDLE);
        assert_eq!(lane(&RULES, &r, &ask(0, 1, 5)), NONE);
        let mut busy = r;
        busy[RELOADING] = 1;
        assert_eq!(lane(&RULES, &busy, &ask(0, 0, 5)), NONE);
        let mut stale = r;
        stale[SLOT_REV] = 6;
        assert_eq!(lane(&RULES, &stale, &ask(0, 0, 5)), SCRIPT);
        let mut unposed = r;
        unposed[POSTURE_VALID] = 0;
        assert_eq!(lane(&RULES, &unposed, &ask(0, 0, 5)), SCRIPT);
        let mut needs = r;
        needs[NEEDS_POSED] = 1;
        assert_eq!(lane(&RULES, &needs, &ask(0, 0, 5)), NONE);
        let mut empty = r;
        empty[HAS_SLOT] = 0;
        assert_eq!(lane(&RULES, &empty, &ask(0, 0, 5)), NONE);
        let mut off = r;
        off[DISABLED] = 1;
        assert_eq!(lane(&RULES, &off, &ask(0, 0, 5)), NONE);
        assert_eq!(lane(&RULES, &r[..LEN - 1], &ask(0, 0, 5)), SCRIPT);
    }

    #[test]
    fn a_timer_not_yet_due_is_idle() {
        let mut r = [-1_i64; LEN + 1];
        r[..LEN].copy_from_slice(&row());
        r[RELOADING] = 1;
        assert_eq!(lane(&RULES, &r, &ask(0, 0, 5)), NONE, "no due tick");
        r[WAIT_UNTIL] = 8;
        assert_eq!(lane(&RULES, &r, &ask(0, 0, 7)), IDLE);
        assert_eq!(lane(&RULES, &r, &ask(0, 0, 8)), NONE, "due");
        assert_eq!(lane(&RULES, &r, &ask(0, 1, 7)), NONE, "a release");
        r[RELOADING] = 0;
        r[SWITCH_DONE] = 8;
        assert_eq!(lane(&RULES, &r, &ask(0, 0, 7)), IDLE);
    }

    #[test]
    fn wide_takes_the_release_tick() {
        let r = row();
        assert_eq!(lane(&WIDE, &r, &ask(0, 1, 5)), IDLE);
        assert_eq!(lane(&WIDE, &r, &ask(0, 1 | 4, 5)), NONE, "more was held");
        let mut heard = r;
        heard[NEEDS_POSED] = -1;
        assert_eq!(lane(&WIDE, &heard, &ask(0, 1, 5)), SCRIPT);
        let mut charge = r;
        charge[CHARGE_STARTED] = 2;
        assert_eq!(lane(&WIDE, &charge, &ask(0, 1, 5)), NONE);
    }

    #[test]
    fn wide_takes_a_trigger_held_through_a_switch() {
        let mut r = [-1_i64; LEN + 1];
        r[..LEN].copy_from_slice(&row());
        r[SWITCH_DONE] = 20;
        assert_eq!(lane(&WIDE, &r, &ask(1, 1, 5)), NONE, "no due tick");
        r[WAIT_UNTIL] = 8;
        assert_eq!(lane(&RULES, &r, &ask(1, 1, 5)), NONE);
        assert_eq!(lane(&WIDE, &r, &ask(1, 1, 5)), IDLE);
        assert_eq!(lane(&WIDE, &r, &ask(1, 0, 5)), IDLE, "a fresh press");
        assert_eq!(lane(&WIDE, &r, &ask(1 | 4, 1, 5)), NONE);
        assert_eq!(lane(&WIDE, &r, &ask(1, 1, 8)), NONE, "due");
        let mut client = ask(1, 1, 5);
        client.cool_ok = false;
        assert_eq!(lane(&WIDE, &r, &client), NONE);
    }

    #[test]
    fn wide_takes_a_held_burst_between_shots() {
        let mut r = row();
        r[MODE] = 2;
        assert_eq!(lane(&WIDE, &r, &ask(1, 1, 5)), COOL);
        assert_eq!(lane(&WIDE, &r, &ask(1, 1, 100)), COOL, "burst over");
        r[BURST_LEFT] = 2;
        assert_eq!(lane(&WIDE, &r, &ask(1, 1, 99)), COOL);
        assert_eq!(lane(&WIDE, &r, &ask(1, 1, 100)), NONE, "the next shot");
        assert_eq!(lane(&WIDE, &r, &ask(1, 0, 5)), NONE, "a fresh press");
        r[MODE] = 1;
        assert_eq!(lane(&WIDE, &r, &ask(1, 1, 5)), NONE, "left from a burst");
    }

    #[test]
    fn cooling_and_its_refusals() {
        let r = row();
        assert_eq!(lane(&RULES, &r, &ask(1, 1, 5)), COOL);
        assert_eq!(lane(&RULES, &r, &ask(1, -1, 5)), NONE);
        assert_eq!(lane(&RULES, &r, &ask(1, 0, 5)), NONE);
        assert_eq!(lane(&RULES, &r, &ask(1 | 4, 1, 5)), NONE);
        let mut no_cool = ask(1, 1, 5);
        no_cool.cool_ok = false;
        assert_eq!(lane(&RULES, &r, &no_cool), NONE);
        let mut sprint = ask(1, 1, 5);
        sprint.sprinting = true;
        assert_eq!(lane(&RULES, &r, &sprint), COOL);
        sprint.blocks_fire = true;
        assert_eq!(lane(&RULES, &r, &sprint), NONE);
        // Past the cadence: an AUTO trigger that can pay fires; a dry one is the script's.
        assert_eq!(lane(&RULES, &r, &ask(1, 1, 100)), NONE);
        let mut dry = r;
        dry[CAN_PAY] = 0;
        assert_eq!(lane(&RULES, &dry, &ask(1, 1, 100)), SCRIPT);
        let mut semi = r;
        semi[MODE] = 0;
        assert_eq!(lane(&RULES, &semi, &ask(1, 1, 100)), COOL);
        semi[BUFFER_UNTIL] = 100;
        assert_eq!(lane(&RULES, &semi, &ask(1, 1, 100)), NONE);
        let mut burst = r;
        burst[MODE] = 2;
        assert_eq!(lane(&RULES, &burst, &ask(1, 1, 5)), NONE);
        let mut unknown = r;
        unknown[NEEDS_POSED] = -1;
        assert_eq!(lane(&RULES, &unknown, &ask(1, 1, 5)), SCRIPT);
        let mut other = ask(1, 1, 5);
        other.slot = 2;
        assert_eq!(lane(&RULES, &r, &other), NONE);
    }
}
