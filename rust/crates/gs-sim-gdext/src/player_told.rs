//! This tick's commands told straight to `GSSimPlayerState` by the bot table (`GSSimBotTable.tell_to`) and by net input,
//! so the walk asks whose command moved without reading one (`gs_sim_players::told`).

use crate::player_state::GSSimPlayerState;
use godot::prelude::*;
use gs_sim_players::told::Told;

/// Values per player in [`GSSimPlayerState::tell_commands`].
const TOLD: usize = 3;

impl GSSimPlayerState {
    /// Player `id`'s command this tick; nothing when the id has no row.
    pub(crate) fn tell(&mut self, id: i64, buttons: i64, wanted: i64) {
        if let Some(slot) = self.states.slot_of(id) {
            self.told.tell(slot, Told { buttons, wanted });
        }
    }
}

#[godot_api(secondary)]
impl GSSimPlayerState {
    /// Forgets the commands told so far: call it once a tick, before anyone makes one (API 16).
    #[func]
    pub(crate) fn begin_told(&mut self) {
        crate::calls::hit("GSSimPlayerState.begin_told");
        self.told.begin();
    }

    /// This tick's weapon commands as `player id, buttons, wanted slot` each; an id without a row is skipped. False, with
    /// nothing taken, when the values do not line up.
    #[func]
    pub(crate) fn tell_commands(&mut self, commands: PackedInt64Array) -> bool {
        crate::calls::hit("GSSimPlayerState.tell_commands");
        let (rows, rest) = commands.as_slice().as_chunks::<TOLD>();
        if !rest.is_empty() {
            return false;
        }
        for &[id, buttons, wanted] in rows {
            self.tell(id, buttons, wanted);
        }
        true
    }

    /// [method moved_commands] from the commands told this tick, for the roster indexes in [param rows]. Named too: a
    /// player nobody told a command for, and one holding any of the buttons [param asks], which the caller may have
    /// changed since.
    #[func]
    pub(crate) fn moved_told(
        &mut self,
        rows: PackedInt32Array,
        asks: i64,
        cooling: bool,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimPlayerState.moved_told");
        let all = self.hands.cooling(cooling);
        let mut out = Vec::new();
        for &row in rows.as_slice() {
            let Some(&slot) = usize::try_from(row)
                .ok()
                .and_then(|r| self.states.roster().get(r))
            else {
                continue;
            };
            let still = self.told.get(slot).is_some_and(|c| {
                c.buttons & asks == 0 && !self.hands.moved(slot, c.buttons, c.wanted)
            });
            if all || !still || !self.gates.gate(slot).open {
                out.push(row);
            }
        }
        PackedInt32Array::from(out)
    }
}
