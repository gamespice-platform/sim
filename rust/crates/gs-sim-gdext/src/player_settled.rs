//! `GSSimPlayerState.run_settled`: which players' turns this tick are settled (`gs_sim_players::settled`), asked once
//! for the whole roster before the walk; `run_turns` also answers the ones quiet in all but the weapon.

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
    fn run_settled(&mut self, rows: PackedFloat64Array, slack: f64) -> PackedFloat64Array {
        crate::calls::hit("GSSimPlayerState.run_settled");
        self.turns(rows.as_slice(), slack, true)
    }

    /// [method run_settled]'s rows for every living player whose motor ran, whatever its weapon does: the first float is
    /// 2 for a settled turn (its spread state is lent), 1 when only the body's half of the turn is quiet (head,
    /// volumes and floor as in a settled one; the weapon ticks on its own), 0 when neither.
    #[func]
    fn run_turns(&mut self, rows: PackedFloat64Array, slack: f64) -> PackedFloat64Array {
        crate::calls::hit("GSSimPlayerState.run_turns");
        self.turns(rows.as_slice(), slack, false)
    }
}

impl GSSimPlayerState {
    /// [`settled::row`] for every row; with `lent_only` a player whose spread state is not lent answers zeros. The rows
    /// and answers stay as this tick's asks.
    fn turns(&mut self, rows: &[f64], slack: f64, lent_only: bool) -> PackedFloat64Array {
        let motor = self.motor.as_ref().map(|m| m.bind());
        let (rows, _) = rows.as_chunks::<{ settled::IN }>();
        let mut out = vec![0.0; rows.len() * settled::OUT];
        let (answers, _) = out.as_chunks_mut::<{ settled::OUT }>();
        self.asks.clear();
        #[cfg(all(feature = "weapon", feature = "volumes"))]
        {
            self.walk = None;
        }
        for (row, answer) in rows.iter().zip(answers) {
            // A negative or NaN slot must not read as slot 0.
            if row[0].is_nan() || row[0] < 0.0 {
                self.asks.push(None, false, answer);
                continue;
            }
            let slot = row[0] as usize;
            let lent = self.loans.held(slot);
            let alive = self.states.cols(slot).is_some_and(|own| own[ALIVE] != 0.0);
            if !alive || (lent_only && !lent) {
                self.asks.push(Some(slot), false, answer);
                continue;
            }
            let ran = motor
                .as_ref()
                .and_then(|m| m.slot_tick(m.keyed_slot(slot)))
                .map(|(before, new, _)| (before, new));
            settled::row(row[1], row[2], slack, ran, answer);
            let settled = lent && answer[0] != 0.0;
            self.asks.push(Some(slot), settled, answer);
            if settled && !lent_only {
                answer[0] = 2.0;
            }
        }
        PackedFloat64Array::from(out)
    }
}
