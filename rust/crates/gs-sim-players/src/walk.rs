//! Who takes a settled or quiet turn in FC's player walk, from resident rows alone: per player slot a [`Gate`] (the
//! facts of its body the script writes when one changes) and a [`Guard`] (its spawn protection). [`judge`] is asked once
//! for the roster before the walk and again as the walk comes to each player.

/// What of a player's own state lets its turn be quiet.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Gate {
    /// Nothing on the body needs the whole turn.
    pub open: bool,
    /// It may shoot while it sprints, so a cooling weapon needs no look at its sprint.
    pub shoots_sprinting: bool,
    /// The light button was down on its last turn.
    pub light_held: bool,
    /// Crouch height ratio of its hitboxes.
    pub ratio: f64,
    /// Metres under the map's floor it falls out at.
    pub depth: f64,
    /// Its slot in the hull world.
    pub hull: i64,
    /// The map it plays on, as the script numbers it.
    pub map: i64,
}

/// The bodies that skip their motor this tick, by the player table's slot: the tick told and the yaw their command turned them to.
#[derive(Debug, Default)]
pub struct Rests(Vec<Option<(i64, f64)>>);

impl Rests {
    /// `yaw` is NaN for a body that does not rest.
    pub fn tell(&mut self, slot: usize, tick: i64, yaw: f64) {
        if self.0.len() <= slot {
            self.0.resize(slot + 1, None);
        }
        self.0[slot] = (!yaw.is_nan()).then_some((tick, yaw));
    }

    /// The yaw of a body told to rest on `tick`.
    pub fn yaw(&self, slot: usize, tick: i64) -> Option<f64> {
        let (told, yaw) = (*self.0.get(slot)?)?;
        (told == tick).then_some(yaw)
    }

    pub fn clear(&mut self, slot: usize) {
        if let Some(row) = self.0.get_mut(slot) {
            *row = None;
        }
    }
}

/// Spawn protection and god mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Guard {
    pub always: bool,
    /// The last protected tick.
    pub until: i64,
}

/// Every player's rows, by the player table's slot.
#[derive(Debug, Default)]
pub struct Gates {
    rows: Vec<(Gate, Option<Guard>)>,
}

impl Gates {
    fn at(&mut self, slot: usize) -> &mut (Gate, Option<Guard>) {
        if self.rows.len() <= slot {
            self.rows.resize(slot + 1, Default::default());
        }
        &mut self.rows[slot]
    }

    pub fn set_gate(&mut self, slot: usize, gate: Gate) {
        self.at(slot).0 = gate;
    }

    pub fn set_guard(&mut self, slot: usize, guard: Guard) {
        self.at(slot).1 = Some(guard);
    }

    /// The gate of a player, shut for one never written.
    pub fn gate(&self, slot: usize) -> Gate {
        self.rows.get(slot).map_or(Gate::default(), |row| row.0)
    }

    /// Whether a player is protected on `tick`; one whose guard was never written is.
    pub fn guarded(&self, slot: usize, tick: i64) -> bool {
        self.rows
            .get(slot)
            .and_then(|row| row.1)
            .is_none_or(|guard| guard.always || tick <= guard.until)
    }

    pub fn clear(&mut self, slot: usize) {
        if let Some(row) = self.rows.get_mut(slot) {
            *row = Default::default();
        }
    }
}

/// What is the same for every player of a tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Walk {
    pub tick: i64,
    /// Whether settled turns, quiet turns and cooling weapons are taken.
    pub settles: bool,
    pub quiets: bool,
    pub cooling: bool,
    /// Every weapon ticks after the walk, so any body's half may be quiet whatever its weapon does.
    pub turns: bool,
    pub map: i64,
    /// Lowest height of the map the feet may end at, a player's depth not taken off.
    pub bottom: f64,
}

/// What a player's weapon does this tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weapon {
    /// It ticks in full, or the script must say.
    Busy,
    Idle,
    Cooling,
}

/// How much of a player's turn is quiet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Turn {
    Whole,
    /// Its body's half; the weapon ticks in full.
    Body,
    /// Its body's half, and the weapon's tick reaches no other player.
    Quiet,
    /// All of it but the lent spread state.
    Settled,
}

/// One player's side of [`judge`]: the command's light button, the weapon's tick, whether that tick changes only the
/// spread state, and that state lent.
#[derive(Clone, Copy, Debug)]
pub struct Hold {
    pub light: bool,
    pub weapon: Weapon,
    pub rests: bool,
    pub lent: bool,
    pub guarded: bool,
}

/// A living player's turn, but for what its motor run says.
pub fn judge(gate: &Gate, hold: &Hold, walk: &Walk) -> Turn {
    if !gate.open || gate.map != walk.map || gate.light_held != hold.light {
        return Turn::Whole;
    }
    if walk.turns {
        return Turn::Quiet;
    }
    let calm = match hold.weapon {
        Weapon::Busy => false,
        Weapon::Idle => true,
        Weapon::Cooling => gate.shoots_sprinting,
    };
    let counted = hold.weapon != Weapon::Cooling || walk.cooling;
    if walk.settles && calm && counted && hold.rests && hold.lent && !hold.guarded {
        Turn::Settled
    } else if !walk.quiets {
        Turn::Whole
    } else if calm {
        Turn::Quiet
    } else {
        Turn::Body
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GATE: Gate = Gate {
        open: true,
        shoots_sprinting: true,
        light_held: false,
        ratio: 0.5,
        depth: 8.0,
        hull: 3,
        map: 7,
    };
    const HOLD: Hold = Hold {
        light: false,
        weapon: Weapon::Idle,
        rests: true,
        lent: true,
        guarded: false,
    };
    const WALK: Walk = Walk {
        tick: 5,
        settles: true,
        quiets: true,
        cooling: true,
        turns: false,
        map: 7,
        bottom: 0.0,
    };

    #[test]
    fn a_shut_gate_needs_the_whole_turn() {
        assert_eq!(judge(&GATE, &HOLD, &WALK), Turn::Settled);
        let shut = Gate {
            open: false,
            ..GATE
        };
        assert_eq!(judge(&shut, &HOLD, &WALK), Turn::Whole);
        assert_eq!(judge(&Gate { map: 8, ..GATE }, &HOLD, &WALK), Turn::Whole);
        let light = Hold {
            light: true,
            ..HOLD
        };
        assert_eq!(judge(&GATE, &light, &WALK), Turn::Whole);
        let held = Gate {
            light_held: true,
            ..GATE
        };
        assert_eq!(judge(&held, &light, &WALK), Turn::Settled);
    }

    #[test]
    fn what_keeps_a_turn_from_settling_leaves_it_quiet() {
        let quiet = |hold: Hold| assert_eq!(judge(&GATE, &hold, &WALK), Turn::Quiet);
        quiet(Hold {
            rests: false,
            ..HOLD
        });
        quiet(Hold {
            lent: false,
            ..HOLD
        });
        quiet(Hold {
            guarded: true,
            ..HOLD
        });
        let off = Walk {
            settles: false,
            ..WALK
        };
        assert_eq!(judge(&GATE, &HOLD, &off), Turn::Quiet);
        let busy = Hold {
            weapon: Weapon::Busy,
            ..HOLD
        };
        assert_eq!(judge(&GATE, &busy, &WALK), Turn::Body);
        let only = Walk {
            quiets: false,
            ..WALK
        };
        assert_eq!(judge(&GATE, &busy, &only), Turn::Whole);
        assert_eq!(judge(&GATE, &HOLD, &only), Turn::Settled);
    }

    #[test]
    fn a_cooling_weapon_asks_for_its_sprint_and_its_switch() {
        let cool = Hold {
            weapon: Weapon::Cooling,
            ..HOLD
        };
        assert_eq!(judge(&GATE, &cool, &WALK), Turn::Settled);
        let off = Walk {
            cooling: false,
            ..WALK
        };
        assert_eq!(judge(&GATE, &cool, &off), Turn::Quiet);
        let strict = Gate {
            shoots_sprinting: false,
            ..GATE
        };
        assert_eq!(judge(&strict, &cool, &WALK), Turn::Body);
    }

    #[test]
    fn a_walk_before_the_weapons_takes_every_quiet_body() {
        let walk = Walk {
            turns: true,
            quiets: false,
            ..WALK
        };
        let busy = Hold {
            weapon: Weapon::Busy,
            guarded: true,
            ..HOLD
        };
        assert_eq!(judge(&GATE, &busy, &walk), Turn::Quiet);
        assert_eq!(judge(&GATE, &HOLD, &walk), Turn::Quiet);
        let light = Hold {
            light: true,
            ..HOLD
        };
        assert_eq!(judge(&GATE, &light, &walk), Turn::Whole);
    }

    #[test]
    fn a_body_rests_only_on_the_tick_it_was_told_for() {
        let mut rests = Rests::default();
        assert_eq!(rests.yaw(2, 5), None);
        rests.tell(2, 5, 0.25);
        assert_eq!(rests.yaw(2, 5), Some(0.25));
        assert_eq!(rests.yaw(2, 6), None);
        rests.tell(2, 6, f64::NAN);
        assert_eq!(rests.yaw(2, 6), None);
        rests.tell(2, 7, 1.0);
        rests.clear(2);
        assert_eq!(rests.yaw(2, 7), None);
    }

    #[test]
    fn a_slot_starts_shut_and_guarded() {
        let mut gates = Gates::default();
        assert!(!gates.gate(2).open && gates.guarded(2, 5));
        gates.set_gate(2, GATE);
        assert!(gates.guarded(2, 5), "no guard yet");
        gates.set_guard(
            2,
            Guard {
                always: false,
                until: 5,
            },
        );
        assert!(gates.guarded(2, 5) && !gates.guarded(2, 6));
        assert_eq!(gates.gate(2), GATE);
        gates.clear(2);
        assert!(!gates.gate(2).open && gates.guarded(2, 6));
    }
}
