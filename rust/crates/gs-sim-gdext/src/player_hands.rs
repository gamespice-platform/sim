//! `GSSimPlayerState`'s weapon rows (`gs_sim_weapon::hands`): the lane each player's weapon takes this tick, from the
//! arsenal's lane row and the command in force, both written on change.

use crate::player_state::GSSimPlayerState;
use godot::prelude::*;
use gs_sim_weapon::lanes::Rules;

#[godot_api(secondary)]
impl GSSimPlayerState {
    /// The buttons of a player [method moved_commands] is not asked about.
    #[constant]
    const COMMAND_NONE: i64 = i64::MIN;

    /// `GSSimWeaponLanes.set_rules`, for [method run_lanes].
    #[func]
    fn set_lane_rules(
        &mut self,
        attack: i64,
        refused: i64,
        charge: i64,
        burst: i64,
        auto: i64,
        hold: i64,
    ) {
        crate::calls::hit("GSSimPlayerState.set_lane_rules");
        let wide = self.hands.rules.is_some_and(|r| r.wide);
        self.hands.rules = Some(Rules {
            attack,
            refused,
            charge,
            burst,
            auto,
            hold,
            wide,
        });
    }

    /// `GSSimWeaponLanes.set_wide`, for [method run_lanes]. False, with nothing done, before [method set_lane_rules].
    #[func]
    fn set_lane_wide(&mut self, on: bool) -> bool {
        crate::calls::hit("GSSimPlayerState.set_lane_wide");
        match self.hands.rules.as_mut() {
            Some(rules) => {
                rules.wide = on;
                true
            }
            None => false,
        }
    }

    /// Player slot's `GSWeaponArsenal.lane_row`, when it changed; its slot columns must be read at the revision it
    /// carries. False when there is no such player or the row is short.
    #[func]
    pub(crate) fn write_lane(&mut self, slot: i64, row: PackedInt64Array) -> bool {
        crate::calls::hit("GSSimPlayerState.write_lane");
        match self.held(slot) {
            Some(s) => self.hands.set_row(s, row.as_slice()),
            None => false,
        }
    }

    /// Player slot's arsenal changed since its row was written: [method run_lanes] answers -1 for it, and
    /// [method stale_lanes] names it, until [method write_lane]. The arsenal calls it once per row written (gs-weapon 88).
    #[func]
    pub(crate) fn lane_stale(&mut self, slot: i64) {
        crate::calls::hit("GSSimPlayerState.lane_stale");
        if let Some(s) = self.held(slot) {
            self.hands.set_stale(s);
        }
    }

    /// The roster indexes of the players whose row must be written before they are asked about, in order.
    #[func]
    pub(crate) fn stale_lanes(&mut self) -> PackedInt32Array {
        crate::calls::hit("GSSimPlayerState.stale_lanes");
        (self.states().roster().iter().enumerate())
            .filter(|&(_, &slot)| self.hands.wants_row(slot))
            .map(|(row, _)| row as i32)
            .collect()
    }

    /// The first tick player slot's cooling clock has work on, as its row and command stand
    /// (`GSWeaponArsenal.cooling_clock`).
    #[func]
    fn write_cool(&mut self, slot: i64, until: i64) {
        crate::calls::hit("GSSimPlayerState.write_cool");
        if let Some(s) = self.held(slot) {
            self.hands.set_cool(s, until);
        }
    }

    /// The command a player's next weapon tick runs, when it changed: its buttons and wanted slot, the buttons of the
    /// command before (-1: none), and whether the cooling lane is open to it. False when there is no such player.
    #[func]
    pub(crate) fn write_command(
        &mut self,
        slot: i64,
        buttons: i64,
        wanted: i64,
        prev_buttons: i64,
        cool_ok: bool,
    ) -> bool {
        crate::calls::hit("GSSimPlayerState.write_command");
        let held = self.held(slot);
        if let Some(s) = held {
            self.hands
                .set_command(s, buttons, wanted, prev_buttons, cool_ok);
        }
        held.is_some()
    }

    /// The roster indexes of the players whose command [method write_command] must be asked for again, in order (API 12):
    /// [param commands] holds each roster player's buttons and wanted slot, COMMAND_NONE as the buttons of one not asked
    /// about. A player whose gate is shut is always named, as his weapon may tick with other buttons than these.
    #[func]
    fn moved_commands(&mut self, commands: PackedInt64Array, cooling: bool) -> PackedInt32Array {
        crate::calls::hit("GSSimPlayerState.moved_commands");
        let all = self.hands.cooling(cooling);
        let (commands, _) = commands.as_slice().as_chunks::<2>();
        let roster = self.states.roster();
        let mut out = Vec::new();
        for (row, (&slot, &[buttons, wanted])) in roster.iter().zip(commands).enumerate() {
            if buttons == Self::COMMAND_NONE {
                continue;
            }
            let moved = self.hands.moved(slot, buttons, wanted);
            if all || moved || !self.gates.gate(slot).open {
                out.push(row as i32);
            }
        }
        PackedInt32Array::from(out)
    }

    /// Each roster player's weapon lane on [param tick], as `GSSimWeaponLanes.lane` says it: 1 idle, 2 cooling (the
    /// caller turns that down for a carrier who sprints and may not shoot), 0 the full tick, -1 ask the script.
    #[func]
    pub(crate) fn run_lanes(&mut self, tick: i64) -> PackedInt32Array {
        crate::calls::hit("GSSimPlayerState.run_lanes");
        let hands = &self.hands;
        self.states()
            .roster()
            .iter()
            .map(|&s| hands.lane(s, tick) as i32)
            .collect()
    }
}

impl GSSimPlayerState {
    /// Whether player slot's arsenal changed since its row was written.
    pub(crate) fn lane_waits(&self, slot: i64) -> bool {
        self.held(slot).is_some_and(|s| self.hands.wants_row(s))
    }

    pub(crate) fn held(&self, slot: i64) -> Option<usize> {
        let slot = usize::try_from(slot).ok()?;
        self.states().cols(slot).map(|_| slot)
    }
}
