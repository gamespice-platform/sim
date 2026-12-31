//! `GSSimPlayerState`: the server's resident player state table (`gs_sim_players::state`). One row
//! per player at a slot that stays its own; the script writes a value when it changes (push on
//! write) and native phases read it here (pull on read). Position, velocity, yaw, mode and crouch
//! come from the player's resident motor row in the bound `GSSimMotorBatch`, found by the row's
//! slot (`GSSimMotorBatch.slot_key`). `GSSimServerTick.state` makes one bound to its own motor batch.

use crate::batch::GSSimMotorBatch;
use godot::prelude::*;
use gs_sim_players::state::{self, SENSE_STRIDE, Sense, States};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPlayerState {
    pub(crate) states: States,
    pub(crate) motor: Option<Gd<GSSimMotorBatch>>,
    out: Vec<f64>,
    /// This tick's commands as their makers told them (`player_told.rs`).
    pub(crate) told: gs_sim_players::told::Commands,
    /// Where the players look (`player_views.rs`).
    pub(crate) views: gs_sim_players::views::Views,
    /// The weapon rows (`player_hands.rs`).
    #[cfg(feature = "weapon")]
    pub(crate) hands: gs_sim_weapon::hands::Hands,
    /// The reloads under way (`player_feed.rs`).
    #[cfg(feature = "weapon")]
    pub(crate) feeds: gs_sim_weapon::feed::Feeds,
    /// The lent spread states and the posture rules they tick under (`player_spread.rs`).
    #[cfg(feature = "weapon")]
    pub(crate) loans: gs_sim_weapon::loans::Loans,
    #[cfg(feature = "weapon")]
    pub(crate) posture: gs_sim_players::Config,
    /// The last [`Self::run_turns`] or [`Self::run_settled`]'s asks, for `GSSimServerTick.walk_span`.
    #[cfg(feature = "weapon")]
    pub(crate) asks: gs_sim_players::settled::Asks,
    /// The settled players whose spread waits for [`Self::run_due_spreads`].
    #[cfg(feature = "weapon")]
    pub(crate) due: gs_sim_players::due::Due,
    /// The players' gates, the rules and the last [`Self::run_walk`]'s tick (`player_walk.rs`).
    #[cfg(all(feature = "weapon", feature = "volumes"))]
    pub(crate) gates: gs_sim_players::walk::Gates,
    #[cfg(all(feature = "weapon", feature = "volumes"))]
    pub(crate) rests: gs_sim_players::walk::Rests,
    #[cfg(all(feature = "weapon", feature = "volumes"))]
    pub(crate) walk_rules: crate::player_walk::Rules,
    #[cfg(all(feature = "weapon", feature = "volumes"))]
    pub(crate) walk: Option<gs_sim_players::walk::Walk>,
    /// How each player's last settled turn left it (`player_leave.rs`).
    #[cfg(all(feature = "weapon", feature = "volumes"))]
    pub(crate) leaves: gs_sim_players::leave::Leaves,
}

impl GSSimPlayerState {
    pub(crate) fn with_motor(motor: Gd<GSSimMotorBatch>) -> Gd<Self> {
        let mut table = Self::new_gd();
        table.bind_mut().motor = Some(motor);
        table
    }

    pub(crate) fn states(&self) -> &States {
        &self.states
    }

    /// Calls `each` with every player of the roster, in the tick's order: how another kernel reads
    /// the players without a script call. Not while a `GSSimMotorBatch` call is running.
    pub(crate) fn each_sense(&self, mut each: impl FnMut(Sense)) {
        let motor = self.motor.as_ref().map(|m| m.bind());
        for &slot in self.states.roster() {
            let cols = motor
                .as_ref()
                .and_then(|m| m.resident_cols(m.keyed_slot(slot)));
            if let Some(s) = self.states.sense(slot, cols) {
                each(s);
            }
        }
    }

    /// [`Self::each_sense`], also telling whether the player's motor row is there and up to date: the script's own
    /// state answers for one that is not.
    #[cfg(feature = "events")]
    pub(crate) fn each_current(&self, mut each: impl FnMut(Sense, bool)) {
        let motor = self.motor.as_ref().map(|m| m.bind());
        for &row in self.states.roster() {
            let held = motor.as_ref().map(|m| (m, m.keyed_slot(row)));
            let cols = held.and_then(|(m, slot)| m.resident_cols(slot));
            if let Some(s) = self.states.sense(row, cols) {
                let current = s.motor && held.is_some_and(|(m, slot)| m.is_current(slot));
                each(s, current);
            }
        }
    }
}

#[godot_api]
impl GSSimPlayerState {
    /// The API level: callers check it and say loudly what is missing. 2: the weapon rows
    /// (`write_lane`, `write_command`, `run_lanes`).
    /// 3: the lent spread states (`lend_spread`, `run_spreads`, `take_spread`, `set_spread_rules`).
    /// 4: health regeneration (`write_regen`, `regen_at`, `step_regen`).
    /// 5: `take_spread` also answers how many ticks ran, so a held trigger's count is owned here while lent.
    /// 6: `run_settled`, which players' turns this tick change nothing but their lent spread.
    /// 7: `run_turns`, the same rows for players whose weapon is busy (body quiet, spread not lent).
    /// 8: `set_lane_wide`, lanes for a held burst, a release tick and a trigger held through a switch.
    /// 9: the walk's own rows (`write_gate`, `write_guard`, `write_cool`, `set_walk_rules`, `run_walk`, `walk_lanes`), and
    /// weapon rows that say themselves when they are out of date (`lane_stale`, `stale_lanes`).
    /// 10: a reload's rounds (`write_feed`, `finish_reload`).
    /// 11: the lent spreads of the players `GSSimServerTick.walk_rows` took (`WALK_SPREADS`, `run_due_spreads`,
    /// `withdraw_spread`).
    /// 12: which players' commands moved, asked for the roster at once (`moved_commands`).
    /// 13: what a busy weapon's context reads off its holder (`walk_aims`).
    /// 14: what a settled turn still changes on the player's own objects (`leave_walk`).
    /// 15: the same for a quiet turn's body (`leave_turns`, `forget_leave`).
    /// 16: the tick's commands told by their makers (`begin_told`, `tell_commands`, `moved_told`,
    /// `GSSimBotTable.tell_to`).
    /// 17: a use's rounds and cadence, and a switch's clocks (`spend_use`, `finish_switch`).
    /// 18: where the players look (`tell_pitches`, `aim_view`, `walk_aims_told`, `LEFT_VIEW`, and
    /// `GSSimFpsNetPullBatch.write_aims_left`, `GSSimKillViewBatch.record_told`).
    /// 19: `hold_moves`, whose hold a freeze must change.
    /// 20: the walk while the weapons tick after it (`WALK_TURNS`), resting bodies included (`tell_rests`).
    #[constant]
    const API: i64 = 20;
    /// Columns of [`Self::write`] and [`Self::row`].
    #[constant]
    const COL_TEAM: i64 = state::TEAM as i64;
    /// 0 or 1.
    #[constant]
    const COL_ALIVE: i64 = state::ALIVE as i64;
    #[constant]
    const COL_HEALTH: i64 = state::HEALTH as i64;
    #[constant]
    const COL_MAX_HEALTH: i64 = state::MAX_HEALTH as i64;
    #[constant]
    const COL_ARMOUR: i64 = state::ARMOUR as i64;
    /// The tick the player last took damage on.
    #[constant]
    const COL_LAST_HURT: i64 = state::LAST_HURT as i64;
    /// Metres above the feet.
    #[constant]
    const COL_EYE_HEIGHT: i64 = state::EYE_HEIGHT as i64;
    #[constant]
    const COL_AIM_HEIGHT: i64 = state::AIM_HEIGHT as i64;
    #[constant]
    const COL_PITCH: i64 = state::PITCH as i64;
    /// The weapon in hand as the game numbers it (0: none).
    #[constant]
    const COL_WEAPON: i64 = state::WEAPON as i64;
    /// Feet xyz, velocity xyz and yaw of a player with no motor row; ignored for one that has it.
    #[constant]
    const COL_POSITION: i64 = state::POSITION as i64;
    #[constant]
    const COL_VELOCITY: i64 = state::VELOCITY as i64;
    #[constant]
    const COL_YAW: i64 = state::YAW as i64;
    /// Columns per row.
    #[constant]
    const COLUMNS: i64 = state::COLUMNS as i64;
    /// Floats per row of [`Self::senses`]: id, alive, from the motor row (0 or 1), team, health over
    /// max health, eye height, aim height, feet xyz, velocity xyz, yaw, pitch, mode, crouch.
    #[constant]
    const SENSE_STRIDE: i64 = SENSE_STRIDE as i64;

    /// A row for player [param id] (alive, 1 of 1 health, else zeros), or the one it has; its slot.
    /// A removed slot is given to a later player.
    #[func]
    pub(crate) fn add(&mut self, id: i64) -> i64 {
        crate::calls::hit("GSSimPlayerState.add");
        self.states.add(id) as i64
    }

    /// Drops a row, from the roster too; false when there was none.
    #[func]
    pub(crate) fn remove(&mut self, slot: i64) -> bool {
        crate::calls::hit("GSSimPlayerState.remove");
        let Ok(slot) = usize::try_from(slot) else {
            return false;
        };
        #[cfg(feature = "weapon")]
        {
            self.hands.clear(slot);
            self.feeds.clear(slot);
            self.loans.clear(slot);
            self.due.withdraw(slot);
        }
        #[cfg(all(feature = "weapon", feature = "volumes"))]
        {
            self.gates.clear(slot);
            self.leaves.clear(slot);
            self.rests.clear(slot);
        }
        self.told.clear(slot);
        self.views.clear(slot);
        self.states.remove(slot)
    }

    /// Player [param id]'s slot, or -1.
    #[func]
    fn slot_of(&self, id: i64) -> i64 {
        crate::calls::hit("GSSimPlayerState.slot_of");
        self.states.slot_of(id).map_or(-1, |s| s as i64)
    }

    /// Rows held.
    #[func]
    fn count(&self) -> i64 {
        crate::calls::hit("GSSimPlayerState.count");
        self.states.len() as i64
    }

    /// Writes one value, when it changed; false when there is no such row or column.
    #[func]
    pub(crate) fn write(&mut self, slot: i64, col: i64, value: f64) -> bool {
        crate::calls::hit("GSSimPlayerState.write");
        self.put(slot, col, &[value])
    }

    /// Writes a player's alive, health, max health, armour and last hurt tick, when any changed;
    /// false when there is no such row.
    #[func]
    pub(crate) fn write_vitals(
        &mut self,
        slot: i64,
        alive: bool,
        health: f64,
        max_health: f64,
        armour: f64,
        last_hurt: i64,
    ) -> bool {
        crate::calls::hit("GSSimPlayerState.write_vitals");
        let row = [
            f64::from(u8::from(alive)),
            health,
            max_health,
            armour,
            last_hurt as f64,
        ];
        self.put(slot, state::ALIVE as i64, &row)
    }

    /// Writes [param values] into a row's columns from [param col] on; false (nothing written) when
    /// there is no such row or they run past its end.
    #[func]
    fn write_from(&mut self, slot: i64, col: i64, values: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimPlayerState.write_from");
        self.put(slot, col, values.as_slice())
    }

    /// One value; 0 when there is no such row or column.
    #[func]
    fn value(&self, slot: i64, col: i64) -> f64 {
        crate::calls::hit("GSSimPlayerState.value");
        let (Ok(slot), Ok(col)) = (usize::try_from(slot), usize::try_from(col)) else {
            return 0.0;
        };
        self.states
            .cols(slot)
            .and_then(|c| c.get(col).copied())
            .unwrap_or(0.0)
    }

    /// A row's [constant COLUMNS] values as written; empty when there is no such row.
    #[func]
    fn row(&self, slot: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimPlayerState.row");
        usize::try_from(slot)
            .ok()
            .and_then(|s| self.states.cols(s))
            .map(|c| PackedFloat64Array::from(&c[..]))
            .unwrap_or_default()
    }

    /// The players' slots in the order the tick runs them, when the roster changes; false (roster
    /// unchanged) when a slot has no row.
    #[func]
    pub(crate) fn set_roster(&mut self, slots: PackedInt64Array) -> bool {
        crate::calls::hit("GSSimPlayerState.set_roster");
        self.states.set_roster(slots.as_slice())
    }

    /// The roster ids whose hold must change ([param held] are held now, [param want] whether the living are to be):
    /// Fatal Contact's round freeze then visits only those.
    #[func]
    pub(crate) fn hold_moves(&self, held: PackedInt64Array, want: bool) -> PackedInt64Array {
        crate::calls::hit("GSSimPlayerState.hold_moves");
        PackedInt64Array::from(self.states.hold_moves(held.as_slice(), want).as_slice())
    }

    /// Every player of the roster as others sense it, [constant SENSE_STRIDE] floats each.
    #[func]
    fn senses(&mut self) -> PackedFloat64Array {
        crate::calls::hit("GSSimPlayerState.senses");
        let mut out = std::mem::take(&mut self.out);
        out.clear();
        self.each_sense(|s| s.write(&mut out));
        let answer = PackedFloat64Array::from(&out[..]);
        self.out = out;
        answer
    }

    /// Values changed since the last [method reset_counters].
    #[func]
    fn writes(&self) -> i64 {
        crate::calls::hit("GSSimPlayerState.writes");
        self.states.writes
    }

    #[func]
    fn reset_counters(&mut self) {
        crate::calls::hit("GSSimPlayerState.reset_counters");
        self.states.reset_writes();
    }
}

impl GSSimPlayerState {
    fn put(&mut self, slot: i64, col: i64, values: &[f64]) -> bool {
        match (usize::try_from(slot), usize::try_from(col)) {
            (Ok(slot), Ok(col)) => self.states.set(slot, col, values),
            _ => false,
        }
    }
}
