//! `GSSimPlayerState.leave_walk`: what the settled turns `GSSimServerTick.walk_rows` took still change on the players' own
//! objects (`gs_sim_players::leave`), so the script writes only that.

use crate::player_state::GSSimPlayerState;
use godot::prelude::*;
use gs_sim_motor::cols::PREVIOUS_BUTTONS;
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

    /// For the roster rows from [param from] up to [param to] that `GSSimServerTick.walk_rows` just took in the last
    /// [method run_walk]'s tick: one word each, -1 for a quiet turn (all of it the caller's), else flags of what the turn
    /// leaves changed since the player's settled turn of the tick before. The caller makes those writes for every row
    /// answered. Empty without such a walk.
    #[func]
    fn leave_walk(&mut self, from: i64, to: i64) -> PackedInt32Array {
        crate::calls::hit("GSSimPlayerState.leave_walk");
        let (Some(walk), Some(motor)) = (&self.walk, self.motor.as_ref().map(|m| m.bind())) else {
            return PackedInt32Array::new();
        };
        let tick = walk.tick;
        let roster = self.states.roster();
        let (Ok(from), Ok(to)) = (usize::try_from(from), usize::try_from(to)) else {
            return PackedInt32Array::new();
        };
        let Some(taken) = roster.get(from..to) else {
            return PackedInt32Array::new();
        };
        let mut words = Vec::with_capacity(taken.len());
        for (row, &slot) in (from..).zip(taken) {
            if !self.asks.settled(row) {
                words.push(-1);
                continue;
            }
            let ran = motor.slot_tick(motor.keyed_slot(slot));
            let Some((feet, held)) = ran.and_then(|(_, new, _)| {
                Some((*new.first_chunk::<3>()?, new[PREVIOUS_BUTTONS] as i64))
            }) else {
                self.leaves.clear(slot);
                words.push(leave::FRESH);
                continue;
            };
            let left = Left {
                tick,
                feet,
                buttons: self.hands.buttons(slot),
                wanted: self.hands.wanted(slot),
            };
            let mut word = self.leaves.book(slot, left);
            if held & BUTTON_SPRINT != 0 {
                word |= leave::SPRINT;
            }
            if self.hands.lane(slot, tick) == lanes::COOL {
                word |= leave::COOL;
            }
            words.push(word);
        }
        PackedInt32Array::from(words)
    }
}
