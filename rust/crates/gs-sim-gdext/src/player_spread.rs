//! `GSSimPlayerState`'s lent spread states (`gs_sim_weapon::loans`): an idle player's weapon state is owned here from
//! [method lend_spread] to [method take_spread], and [method run_spreads] ticks it from the player's motor row and
//! last hurt tick, with no script object read or written.

use crate::player_state::GSSimPlayerState;
use crate::weapon::GSSimWeaponSpread;
use godot::prelude::*;

use crate::any_dict;
use gs_sim_players::state::LAST_HURT;
use gs_sim_players::table::{COL_CROUCH, COL_MODE, COL_VELOCITY};
use gs_sim_players::{POSTURE, PostIn, idle_row};
use gs_sim_weapon::{Posture, loans::Loan};

/// Where a motor row holds its slide and wall run times (`GSFpsStateColumns.CLOCKS` + 3 and + 8).
const SLIDE_TIME: usize = 17;
const WALL_RUN_TIME: usize = 22;

#[godot_api(secondary)]
impl GSSimPlayerState {
    /// The motor's grounded mode and the flinch window in seconds, for [method run_spreads].
    #[func]
    fn set_spread_rules(&mut self, ground_mode: i64, flinch_sec: f64) {
        crate::calls::hit("GSSimPlayerState.set_spread_rules");
        self.posture.ground_mode = ground_mode;
        self.posture.flinch_sec = flinch_sec;
    }

    /// Takes over [param state], the state of the weapon in player slot's hand, with [param twin]'s tuning and frame as
    /// they are now: whoever changes either takes the state back first. [param rest_ok] is the idle batch's; [param
    /// rate] the arsenal's ticks a second. Returns the number [method take_spread] wants, or 0 when it cannot.
    #[func]
    pub(crate) fn lend_spread(
        &mut self,
        slot: i64,
        twin: Gd<GSSimWeaponSpread>,
        state: AnyDictionary,
        rest_ok: bool,
        rate: i64,
    ) -> i64 {
        crate::calls::hit("GSSimPlayerState.lend_spread");
        let state = any_dict::read(state);
        let (Some(slot), Some((tuning, frame, state))) =
            (self.held(slot), twin.bind().lendable(&state))
        else {
            return 0;
        };
        let loan = Loan {
            tuning,
            frame,
            state,
            rest_ok,
            rate,
            ..Loan::default()
        };
        self.loans.lend(slot, loan)
    }

    /// One idle tick of each lent state in [param slots] (a player's slot, or -1 - slot while it holds sprint), under
    /// the posture its motor row had after this loop's run. Returns the entries that could not run, which are
    /// unchanged: the caller takes those back and ticks them itself.
    #[func]
    fn run_spreads(&mut self, slots: PackedInt64Array, tick: i64) -> PackedInt64Array {
        crate::calls::hit("GSSimPlayerState.run_spreads");
        self.spreads(slots.as_slice(), tick)
    }

    /// [method run_spreads] for the players `GSSimServerTick.walk_rows` queued ([constant WALK_SPREADS]); none wait
    /// after it. Returns the declined slots.
    #[func]
    fn run_due_spreads(&mut self, tick: i64) -> PackedInt64Array {
        crate::calls::hit("GSSimPlayerState.run_due_spreads");
        let slots = self.due.take();
        self.spreads(&slots, tick)
    }

    /// Takes player slot's queued spread back, for a caller that walks its turn after all; whether it was queued.
    #[func]
    fn withdraw_spread(&mut self, slot: i64) -> bool {
        crate::calls::hit("GSSimPlayerState.withdraw_spread");
        usize::try_from(slot).is_ok_and(|s| self.due.withdraw(s))
    }

    /// Ends loan [param serial] and writes the state back into [param state]. Returns what the lent ticks showed:
    /// `[cone of the last tick that computed one (-1: none did), 1 when a rest tick came after it, the
    /// ticks run while it was lent (API 5)]`, or empty (and [param state] untouched) when that loan is not held.
    #[func]
    pub(crate) fn take_spread(
        &mut self,
        slot: i64,
        serial: i64,
        twin: Gd<GSSimWeaponSpread>,
        state: AnyDictionary,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimPlayerState.take_spread");
        let loan = usize::try_from(slot)
            .ok()
            .and_then(|s| self.loans.take(s, serial));
        let Some(loan) = loan else {
            return PackedFloat64Array::new();
        };
        any_dict::edit(state, |state| twin.bind().write_all(&loan.state, state));
        PackedFloat64Array::from(&[
            loan.shown.unwrap_or(-1.0),
            if loan.rested { 1.0 } else { 0.0 },
            loan.ran as f64,
        ])
    }
}

impl GSSimPlayerState {
    /// One idle tick of each of `slots`, as [`Self::run_spreads`] numbers them; the entries that could not run.
    fn spreads(&mut self, slots: &[i64], tick: i64) -> PackedInt64Array {
        let mut declined = PackedInt64Array::new();
        let motor = self.motor.as_ref().map(|m| m.bind());
        let mut row = [0.0; POSTURE];
        for &entry in slots {
            let sprinting = entry < 0;
            let slot = (if sprinting { !entry } else { entry }) as usize;
            let ran = motor
                .as_ref()
                .and_then(|m| m.slot_tick(m.keyed_slot(slot)))
                .map(|(_, new, _)| new)
                .filter(|new| new.len() > COL_CROUCH);
            let (Some(c), Some(own), Some(loan)) =
                (ran, self.states.cols(slot), self.loans.get_mut(slot))
            else {
                declined.push(entry);
                continue;
            };
            let input = PostIn {
                vel_x: c[COL_VELOCITY] as f32,
                vel_z: c[COL_VELOCITY + 2] as f32,
                mode: c[COL_MODE] as i64,
                crouch_fraction: c[COL_CROUCH],
                slide_time: c[SLIDE_TIME],
                wall_run_time: c[WALL_RUN_TIME],
                sprinting,
                tick,
                last_hurt: own[LAST_HURT] as i64,
                rate: loan.rate,
            };
            let still = idle_row(&input, &self.posture, &mut row);
            match Posture::from_row(&row) {
                Some(p) => {
                    loan.idle(&p, still);
                    self.hands.idled(slot, tick);
                }
                None => declined.push(entry),
            }
        }
        declined
    }
}
