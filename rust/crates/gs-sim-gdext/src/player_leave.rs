//! `GSSimPlayerState.leave_walk` and `leave_turns`: what the turns `GSSimServerTick.walk_rows` took still change on the players' own
//! objects (`gs_sim_players::leave`), so the script writes only that.

use crate::player_state::GSSimPlayerState;
use godot::prelude::*;
use gs_sim_motor::cols::{PREVIOUS_BUTTONS, YAW};
use gs_sim_players::due::BUTTON_SPRINT;
use gs_sim_players::leave::{self, Left};
use gs_sim_weapon::lanes;

#[godot_api(secondary)]
impl GSSimPlayerState {
    /// [method leave_walk]'s flags: write everything; the feet moved; the command changed; the spread was not queued as
    /// the player holds sprint; the weapon cools (else it rests).
    #[constant]
    const LEFT_FRESH: i64 = leave::FRESH as i64;
    #[constant]
    const LEFT_MOVED: i64 = leave::MOVED as i64;
    #[constant]
    const LEFT_COMMAND: i64 = leave::COMMAND as i64;
    #[constant]
    const LEFT_SPRINT: i64 = leave::SPRINT as i64;
    #[constant]
    const LEFT_COOL: i64 = leave::COOL as i64;
    /// [method leave_turns] only: a quiet turn, whose weapon tick is still the caller's to run.
    #[constant]
    const LEFT_QUIET: i64 = leave::QUIET as i64;
    /// The aim the turn left is held here, for [method aim_view]: only for a pitch told with [method tell_pitches].
    #[constant]
    const LEFT_VIEW: i64 = leave::VIEW as i64;

    /// For the roster rows from [param from] up to [param to] that `GSSimServerTick.walk_rows` just took in the last
    /// [method run_walk]'s tick: one word each, -1 for a quiet turn (all of it the caller's), else flags of what the turn
    /// leaves changed since the player's settled turn of the tick before. The caller makes those writes for every row
    /// answered. Empty without such a walk.
    #[func]
    fn leave_walk(&mut self, from: i64, to: i64) -> PackedInt32Array {
        crate::calls::hit("GSSimPlayerState.leave_walk");
        PackedInt32Array::from(self.leave(from, to, false))
    }

    /// [method leave_walk] that answers quiet turns too, with `LEFT_QUIET`: their body's half is what a settled turn leaves,
    /// so the turn after either kind is spared the same writes.
    #[func]
    fn leave_turns(&mut self, from: i64, to: i64) -> PackedInt32Array {
        crate::calls::hit("GSSimPlayerState.leave_turns");
        PackedInt32Array::from(self.leave(from, to, true))
    }

    /// The caller walked player [param slot]'s turn whole after all, so his next one is written whole too.
    #[func]
    fn forget_leave(&mut self, slot: i64) {
        crate::calls::hit("GSSimPlayerState.forget_leave");
        if let Ok(slot) = usize::try_from(slot) {
            self.leaves.clear(slot);
            self.views.forget(slot);
        }
    }
}

impl GSSimPlayerState {
    fn leave(&mut self, from: i64, to: i64, quiets: bool) -> Vec<i32> {
        let (Some(walk), Some(motor)) = (&self.walk, self.motor.as_ref().map(|m| m.bind())) else {
            return vec![];
        };
        let tick = walk.tick;
        let roster = self.states.roster();
        let (Ok(from), Ok(to)) = (usize::try_from(from), usize::try_from(to)) else {
            return vec![];
        };
        let Some(taken) = roster.get(from..to) else {
            return vec![];
        };
        let mut words = Vec::with_capacity(taken.len());
        for (row, &slot) in (from..).zip(taken) {
            let quiet = !self.asks.settled(row);
            if quiet && !quiets {
                words.push(-1);
                continue;
            }
            let ran = motor.slot_tick(motor.keyed_slot(slot));
            let Some((feet, held, yaw)) = ran.and_then(|(_, new, _)| {
                let feet = *new.first_chunk::<3>()?;
                Some((feet, new[PREVIOUS_BUTTONS] as i64, new[YAW]))
            }) else {
                self.leaves.clear(slot);
                self.views.forget(slot);
                words.push(leave::FRESH | if quiet { leave::QUIET } else { 0 });
                continue;
            };
            let left = Left {
                tick,
                feet,
                buttons: self.hands.buttons(slot),
                wanted: self.hands.wanted(slot),
            };
            let mut word = self.leaves.book(slot, left);
            if quiet {
                word |= leave::QUIET;
            } else if held & BUTTON_SPRINT != 0 {
                word |= leave::SPRINT;
            }
            if self.hands.lane(slot, tick) == lanes::COOL {
                word |= leave::COOL;
            }
            if self.views.leave(slot, tick, yaw) {
                word |= leave::VIEW;
            }
            words.push(word);
        }
        words
    }
}
