//! `GSSimServerTick.walk_span`, `walk_turns` and `walk_rows`: the part of a server's player walk that is the same for every settled or
//! quiet player, taken for a run of neighbours in one call (`gs_sim_players::settled::Asks`).

use crate::server_tick::GSSimServerTick;
use godot::prelude::*;
#[cfg(feature = "volumes")]
use gs_sim_motor::cols::PREVIOUS_BUTTONS;
use gs_sim_players::state::ALIVE;
#[cfg(feature = "volumes")]
use gs_sim_players::walk::Turn;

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
        self.walk(first, count, &hulls, false)
    }

    /// [method walk_span] that also takes the asks `run_turns` answered 1: a body whose half of the turn is quiet, its
    /// weapon's tick still the caller's to run. Only a settled ask needs its spread state lent. The caller asks for a
    /// quiet one only when its weapon tick reaches no other player.
    #[func]
    fn walk_turns(&mut self, first: i64, count: i64, hulls: PackedInt64Array) -> i64 {
        crate::calls::hit("GSSimServerTick.walk_turns");
        self.walk(first, count, &hulls, true)
    }
}

impl GSSimServerTick {
    /// Refiles the hulls of the run of asks from `first` on that still hold; `quiet` takes the unsettled answers too.
    fn walk(&mut self, first: i64, count: i64, hulls: &PackedInt64Array, quiet: bool) -> i64 {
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
        let now = |slot: usize, settled: bool| {
            let alive = state.states.cols(slot).is_some_and(|own| own[ALIVE] != 0.0);
            let may = if settled {
                state.loans.held(slot)
            } else {
                quiet
            };
            if !alive || !may {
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

#[cfg(feature = "volumes")]
#[godot_api(secondary)]
impl GSSimServerTick {
    /// Takes the settled and quiet turns of the roster rows `GSSimPlayerState.run_walk` answered, from [param first] up to
    /// [param limit], in order and for as long as each still is what it was answered: every row it was judged by is read
    /// again, so what an earlier turn of the tick did to the player ends the run. A quiet turn is taken only while its weapon
    /// idles or cools. Each one taken is re-filed in the hull world at its answered feet, and with `WALK_SPREADS` a settled
    /// one's spread is queued for `GSSimPlayerState.run_due_spreads` unless it holds sprint. Returns the row after the last.
    #[func]
    pub(crate) fn walk_rows(&mut self, first: i64, limit: i64) -> i64 {
        crate::calls::hit("GSSimServerTick.walk_rows");
        let (Some(table), Some(world)) = (self.state.as_mut(), self.world.as_mut()) else {
            return first;
        };
        let (Ok(from), Ok(to)) = (usize::try_from(first), usize::try_from(limit)) else {
            return first;
        };
        let held = table.bind();
        let state = &*held;
        let (Some(walk), Some(motor)) = (&state.walk, state.motor.as_ref().map(|m| m.bind()))
        else {
            return first;
        };
        let mut world = world.bind_mut();
        let now = |slot: usize, settled: bool| {
            let least = if settled { Turn::Settled } else { Turn::Quiet };
            if state.turn(slot, walk) < least {
                return None;
            }
            let stood = state.stood(&motor, slot, walk.tick)?;
            stood.new.first_chunk::<3>().copied()
        };
        let roster = state.states.roster();
        let count = to.min(roster.len()).saturating_sub(from);
        let mut settled = vec![];
        let took = state.asks.reach(from, count, now, |row, feet| {
            let slot = roster[row];
            world.refile(state.gates.gate(slot).hull, feet[0], feet[2]);
            if !state.asks.settled(row) {
                return;
            }
            if let Some((_, new, _)) = motor.slot_tick(motor.keyed_slot(slot)) {
                settled.push((slot, new[PREVIOUS_BUTTONS] as i64));
            }
        });
        drop(motor);
        drop(held);
        let due = &mut table.bind_mut().due;
        for (slot, buttons) in settled {
            due.offer(slot, buttons);
        }
        first + took as i64
    }
}
