//! `GSSimPlayerState`'s weapon rows (`gs_sim_weapon::hands`): the lane each player's weapon takes this tick, from the
//! arsenal's lane row and the command in force, both written on change.

use crate::player_state::GSSimPlayerState;
use godot::prelude::*;
use gs_sim_weapon::lanes::Rules;

#[godot_api(secondary)]
impl GSSimPlayerState {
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
    fn write_lane(&mut self, slot: i64, row: PackedInt64Array) -> bool {
        crate::calls::hit("GSSimPlayerState.write_lane");
        match self.held(slot) {
            Some(s) => self.hands.set_row(s, row.as_slice()),
            None => false,
        }
    }

    /// The command a player's next weapon tick runs, when it changed: its buttons and wanted slot, the buttons of the
    /// command before (-1: none), and whether the cooling lane is open to it. False when there is no such player.
    #[func]
    fn write_command(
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

    /// Each roster player's weapon lane on [param tick], as `GSSimWeaponLanes.lane` says it: 1 idle, 2 cooling (the
    /// caller turns that down for a carrier who sprints and may not shoot), 0 the full tick, -1 ask the script.
    #[func]
    fn run_lanes(&mut self, tick: i64) -> PackedInt32Array {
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
    pub(crate) fn held(&self, slot: i64) -> Option<usize> {
        let slot = usize::try_from(slot).ok()?;
        self.states().cols(slot).map(|_| slot)
    }
}
