//! Where the players look (`gs_sim_players::views`): the script tells each roster player's pitch once a tick, and the net
//! pull, the kill view and the weapon contexts take the view here instead of from his objects.

use crate::player_state::GSSimPlayerState;
use godot::prelude::*;

#[godot_api(secondary)]
impl GSSimPlayerState {
    /// Every roster player's view pitch on [param tick] in degrees, as his command was applied; NaN for one who takes no
    /// turn. False, with nothing taken, when it is not one per roster row.
    #[func]
    fn tell_pitches(&mut self, tick: i64, pitches: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimPlayerState.tell_pitches");
        let roster = self.states.roster();
        if roster.len() != pitches.len() {
            return false;
        }
        for (&slot, &pitch) in roster.iter().zip(pitches.as_slice()) {
            self.views.tell(slot, tick, pitch);
        }
        true
    }

    /// The yaw and pitch player [param slot]'s last turn left ([constant LEFT_VIEW]), or empty when none is held.
    #[func]
    fn aim_view(&self, slot: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimPlayerState.aim_view");
        let aim = usize::try_from(slot).ok().and_then(|s| self.views.aim(s));
        aim.map_or_else(PackedFloat64Array::new, |a| a.into_iter().collect())
    }

    /// [method walk_aims] with the pitches told for [param tick]; empty too when one of [param rows] was told none.
    #[func]
    fn walk_aims_told(&self, rows: PackedInt32Array, tick: i64, eye: f64) -> PackedVector3Array {
        crate::calls::hit("GSSimPlayerState.walk_aims_told");
        self.aims_of(&rows, eye, |_, slot| self.views.pitch(slot, tick))
    }
}
