//! `GSSimServerTick.walk_span`: the part of a server's player walk that is the same for every settled player, taken for
//! a run of neighbours in one call (`gs_sim_players::settled::Asks`).

use crate::server_tick::GSSimServerTick;
use godot::prelude::*;
use gs_sim_players::state::ALIVE;

#[godot_api(secondary)]
impl GSSimServerTick {
    /// Takes the settled turns of the state table's last asks (`GSSimPlayerState.run_turns` or `run_settled`) from
    /// [param first] on, at most [param count], in order: as long as the player is alive, its spread state lent and its
    /// motor's answer still the feet it was asked with, it is re-filed in the hull world at them, under
    /// [param hulls][lb]ask[rb] (its slot there). The motor's own run already moved its hull, so only rows whose motor told
    /// the hull world may be asked. Answers how many were taken; the player after them takes its ordinary turn.
    #[func]
    fn walk_span(&mut self, first: i64, count: i64, hulls: PackedInt64Array) -> i64 {
        crate::calls::hit("GSSimServerTick.walk_span");
        let (Some(state), Some(world)) = (self.state.as_ref(), self.world.as_mut()) else {
            return 0;
        };
        let (Ok(first), Ok(count)) = (usize::try_from(first), usize::try_from(count)) else {
            return 0;
        };
        let state = state.bind();
        let Some(motor) = state.motor.as_ref().map(|m| m.bind()) else {
            return 0;
        };
        let mut world = world.bind_mut();
        let hulls = hulls.as_slice();
        // An ask without a hull slot is not taken.
        let count = count.min(hulls.len().saturating_sub(first));
        let now = |slot: usize| {
            let alive = state.states.cols(slot).is_some_and(|own| own[ALIVE] != 0.0);
            if !alive || !state.loans.held(slot) {
                return None;
            }
            let (_, new, _) = motor.slot_tick(motor.keyed_slot(slot))?;
            new.first_chunk::<3>().copied()
        };
        state.asks.reach(first, count, now, |ask, feet| {
            world.refile(hulls[ask], feet[0], feet[2]);
        }) as i64
    }
}
