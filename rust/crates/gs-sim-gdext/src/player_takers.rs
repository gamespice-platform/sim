//! `GSSimPickupReach.roster_takers`: which players of the server's resident table may take a pickup this tick, off
//! their resident motor rows, so the script hands over no position (gs-loadout's `GSPickupField.takers_in`).

use crate::player_state::GSSimPlayerState;
use crate::weapon_reach::GSSimPickupReach;
use godot::prelude::*;
use gs_sim_weapon::reach;

/// Metres a resident row may lie from the script's position without a taker being missed.
const MARGIN: f64 = 0.5;

#[godot_api(secondary)]
impl GSSimPickupReach {
    /// The ids of the living players of `state`'s roster, in its order, that may have a pickup of the table in reach.
    /// A player whose motor row is missing or out of date is named too: the script's own test at the exact position
    /// follows for each one named.
    #[func]
    pub(crate) fn roster_takers(&self, state: Gd<GSSimPlayerState>) -> PackedInt64Array {
        crate::calls::hit("GSSimPickupReach.roster_takers");
        if self.pos.is_empty() {
            return PackedInt64Array::new();
        }
        let table = state.bind();
        let motor = table.motor.as_ref().map(|m| m.bind());
        let states = table.states();
        states
            .roster()
            .iter()
            .filter_map(|&row| {
                let held = motor.as_ref().map(|m| (m, m.keyed_slot(row)));
                let cols = held.and_then(|(m, slot)| m.resident_cols(slot));
                let s = states.sense(row, cols)?;
                let known = s.motor && held.is_some_and(|(m, slot)| m.is_current(slot));
                let named = s.alive
                    && (!known
                        || reach::any_pickup_near(
                            &self.pos,
                            &self.radius,
                            &self.height,
                            s.position,
                            MARGIN,
                        ));
                named.then_some(s.id)
            })
            .collect()
    }
}
