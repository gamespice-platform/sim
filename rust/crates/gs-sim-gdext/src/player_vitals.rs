//! `GSSimPlayerState`'s health regeneration (`gs_sim_players::vitals`): the table owns each player's rules and steps its
//! health column; the script asks once per change which tick is due and calls only from that tick on.

use crate::player_state::GSSimPlayerState;
use godot::prelude::*;
use gs_sim_players::vitals::{NEVER, Regen};

#[godot_api(secondary)]
impl GSSimPlayerState {
    /// A player's regeneration as `GSHealth` has it, when it changed: health a second, the delay after damage in ticks,
    /// and the ceiling (0: max health). False when there is no such row.
    #[func]
    pub(crate) fn write_regen(
        &mut self,
        slot: i64,
        per_second: f64,
        delay_ticks: i64,
        ceiling: f64,
    ) -> bool {
        crate::calls::hit("GSSimPlayerState.write_regen");
        usize::try_from(slot).is_ok_and(|s| {
            self.states.set_regen(
                s,
                Regen {
                    per_second,
                    delay_ticks,
                    ceiling,
                },
            )
        })
    }

    /// The first tick [method step_regen] changes the player's health on, as its row stands; the largest int while it is
    /// dead, full or has no regeneration. Ask again after any write to its vitals or rules.
    #[func]
    pub(crate) fn regen_at(&self, slot: i64) -> i64 {
        crate::calls::hit("GSSimPlayerState.regen_at");
        usize::try_from(slot).map_or(NEVER, |s| self.states.regen_at(s))
    }

    /// `GSHealth.tick` on the player's health column; returns the health after it (0 when there is no such row).
    #[func]
    pub(crate) fn step_regen(&mut self, slot: i64, tick: i64, delta: f64) -> f64 {
        crate::calls::hit("GSSimPlayerState.step_regen");
        usize::try_from(slot).map_or(0.0, |s| self.states.step_regen(s, tick, delta))
    }
}
