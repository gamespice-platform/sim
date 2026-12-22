//! `GSSimPlayerState`'s reloads (`gs_sim_weapon::feed`): what a player's weapon holds and draws from while it reloads,
//! written when the reload starts, and what the end of its clock puts in. The arsenal keeps the mirror and the signals.

use crate::player_state::GSSimPlayerState;
use godot::prelude::*;

#[godot_api(secondary)]
impl GSSimPlayerState {
    /// Player slot's weapon as its reload stands: the arsenal's instance id and revision, rounds in the magazine, its
    /// capacity, rounds in the reserve, whether it draws from none (0 or 1), whether it loads round by round (0 or 1) and
    /// the ticks a round takes. False when there is no such player or the row is short.
    #[func]
    fn write_feed(&mut self, slot: i64, row: PackedInt64Array) -> bool {
        crate::calls::hit("GSSimPlayerState.write_feed");
        match self.held(slot) {
            Some(s) => self.feeds.set(s, row.as_slice()),
            None => false,
        }
    }

    /// The reload clock of player slot's arsenal [param owner] ends on [param tick]: the rounds that go in (0: none, the
    /// reload stops), the magazine and the reserve after them, and the tick of the next round (-1: the reload is over).
    /// Empty unless [method write_feed] wrote it at [param revision]; a feed answers once.
    #[func]
    fn finish_reload(
        &mut self,
        slot: i64,
        owner: i64,
        revision: i64,
        tick: i64,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimPlayerState.finish_reload");
        self.held(slot)
            .and_then(|s| self.feeds.finish(s, owner, revision, tick))
            .map(|f| PackedInt64Array::from([f.took, f.magazine, f.reserve, f.next]))
            .unwrap_or_default()
    }
}
