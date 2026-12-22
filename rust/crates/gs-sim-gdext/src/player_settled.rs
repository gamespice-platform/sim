//! `GSSimPlayerState.run_settled`: which players' turns this tick are settled (`gs_sim_players::settled`), asked once
//! for the whole roster before the walk.

use crate::player_state::GSSimPlayerState;
use godot::prelude::*;
use gs_sim_players::settled;
use gs_sim_players::state::ALIVE;

#[godot_api(secondary)]
impl GSSimPlayerState {
    /// Floats per row of [method run_settled]'s input: player slot, crouch height ratio, lowest height its feet may
    /// end at (-INF: any).
    #[constant]
    const SETTLED_IN: i64 = settled::IN as i64;
    /// Floats per row of its answer: settled (1 or 0), hitbox height scale, end feet xyz.
    #[constant]
    const SETTLED_OUT: i64 = settled::OUT as i64;

    /// For each player of [param rows] whether its turn may be the settled one: alive, its spread state lent
    /// ([method lend_spread]), and its motor run of this loop within [param slack] metres of the tick start and not
    /// below its floor. Changes nothing; the caller compares the end feet with its own state before trusting a row.
    #[func]
    fn run_settled(&self, rows: PackedFloat64Array, slack: f64) -> PackedFloat64Array {
        crate::calls::hit("GSSimPlayerState.run_settled");
        let motor = self.motor.as_ref().map(|m| m.bind());
        let (rows, _) = rows.as_slice().as_chunks::<{ settled::IN }>();
        let mut out = vec![0.0; rows.len() * settled::OUT];
        let (answers, _) = out.as_chunks_mut::<{ settled::OUT }>();
        for (row, answer) in rows.iter().zip(answers) {
            // A negative or NaN slot must not read as slot 0.
            if row[0].is_nan() || row[0] < 0.0 {
                continue;
            }
            let slot = row[0] as usize;
            let ready = self.loans.held(slot)
                && self.states.cols(slot).is_some_and(|own| own[ALIVE] != 0.0);
            if !ready {
                continue;
            }
            let ran = motor
                .as_ref()
                .and_then(|m| m.slot_tick(m.keyed_slot(slot)))
                .map(|(before, new, _)| (before, new));
            settled::row(row[1], row[2], slack, ran, answer);
        }
        PackedFloat64Array::from(out)
    }
}
