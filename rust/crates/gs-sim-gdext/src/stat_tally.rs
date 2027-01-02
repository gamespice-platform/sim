//! `GSSimStatTally`: gs-stats' counters between two looks at them (`GSStatsTally`). The script names players, counters
//! and cells once and pushes one call per reading; the totals come back changed-only per tick, or whole on a settle.

use godot::prelude::*;
pub(crate) mod rank;
mod rules;
pub(crate) mod tracker;
use gs_sim_rank::stat_tally::{Fresh, Limit, Offer, Tally};

/// `GSStatsDef.ValueType`: a whole number, a length of time.
const WHOLE: i64 = 1;
const DURATION: i64 = 2;

/// Handles are the script's own small numbers; a negative one is no handle.
fn at(handle: i64) -> usize {
    usize::try_from(handle).unwrap_or(usize::MAX)
}

fn rows(fresh: &[Fresh]) -> PackedFloat64Array {
    fresh
        .iter()
        .flat_map(|&(slot, key, total)| [slot as f64, key as f64, total])
        .collect()
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimStatTally {
    tally: Tally,
}

impl GSSimStatTally {
    /// `GSSimStatFeed` files a reading with the handles the script gave it.
    pub(crate) fn offer_now(
        &mut self,
        slot: i64,
        kind: i64,
        value: f64,
        now: fn() -> f64,
    ) -> Offer {
        self.tally.offer(at(slot), at(kind), value, now)
    }
}

#[godot_api]
impl GSSimStatTally {
    #[constant]
    const API: i64 = 3;

    #[func]
    fn add_player(&mut self) -> i64 {
        crate::calls::hit("GSSimStatTally.add_player");
        self.tally.add_player() as i64
    }

    #[func]
    fn remove_player(&mut self, slot: i64) {
        crate::calls::hit("GSSimStatTally.remove_player");
        self.tally.remove_player(at(slot));
    }

    /// A sort of reading: the counter's key handle and those of the cells it also lands in. Keys count from 0.
    #[func]
    fn add_kind(&mut self, stat: i64, cells: PackedInt64Array) -> i64 {
        crate::calls::hit("GSSimStatTally.add_kind");
        let cells = cells.as_slice().iter().map(|&key| at(key)).collect();
        self.tally.add_kind(at(stat), cells) as i64
    }

    /// [method add_kind] that reads what [method offer] refuses off the stat's own `GSStatsDef`.
    #[func]
    fn add_stat(&mut self, def: Gd<Object>, stat: i64, cells: PackedInt64Array) -> i64 {
        crate::calls::hit("GSSimStatTally.add_stat");
        let on = |name: &str| def.get(name).booleanize();
        let number = |name: &str| def.get(name).try_to_relaxed::<f64>().unwrap_or(0.0);
        let sort = def.get("value_type").try_to_relaxed::<i64>().unwrap_or(0);
        let limit = Limit {
            min: on("has_min").then(|| number("min_value")),
            max: on("has_max").then(|| number("max_value")),
            rate: number("max_rate"),
            whole: sort == WHOLE,
            positive: sort == DURATION,
        };
        let cells = cells.as_slice().iter().map(|&key| at(key)).collect();
        let kind = self.tally.add_kind(at(stat), cells);
        self.tally.limit(kind, limit);
        kind as i64
    }

    /// What [method offer] refuses for this sort of reading: `[least, most, rate, whole, positive]`, NAN for no bound,
    /// a rate of 0 for any, and the last two 0 or 1.
    #[func]
    fn limit(&mut self, kind: i64, limits: PackedFloat64Array) {
        crate::calls::hit("GSSimStatTally.limit");
        let told = |i: usize| limits.get(i).unwrap_or(f64::NAN);
        let bound = |i: usize| Some(told(i)).filter(|b| !b.is_nan());
        let limit = Limit {
            min: bound(0),
            max: bound(1),
            rate: bound(2).unwrap_or(0.0),
            whole: told(3) == 1.0,
            positive: told(4) == 1.0,
        };
        self.tally.limit(at(kind), limit);
    }

    /// [method hold] that keeps to the kind's limits: `held`, `ask` (see [method prime], or the reading does not fit its
    /// stat), or why it was refused as `GSStatsTracker.refused` says it.
    #[func]
    fn offer(&mut self, slot: i64, kind: i64, value: f64) -> StringName {
        crate::calls::hit("GSSimStatTally.offer");
        match self.offer_now(slot, kind, value, crate::stat_feed::now) {
            Offer::Held => StringName::from("held"),
            Offer::Ask => StringName::from("ask"),
            refused => StringName::from(refused.why()),
        }
    }

    /// [method prime], then [method offer].
    #[func]
    fn offer_from(
        &mut self,
        slot: i64,
        kind: i64,
        value: f64,
        session: PackedFloat64Array,
        delta: PackedFloat64Array,
    ) -> StringName {
        crate::calls::hit("GSSimStatTally.offer_from");
        self.tally
            .prime(at(slot), at(kind), session.as_slice(), delta.as_slice());
        self.offer(slot, kind, value)
    }

    /// Forgets every kind and total. Settle the players first.
    #[func]
    fn reset(&mut self) {
        crate::calls::hit("GSSimStatTally.reset");
        self.tally.reset();
    }

    /// Adds one reading; false, and nothing added, until [method prime] gave its totals their starts.
    #[func]
    fn hold(&mut self, slot: i64, kind: i64, value: f64) -> bool {
        crate::calls::hit("GSSimStatTally.hold");
        self.tally.hold(at(slot), at(kind), value)
    }

    /// The stored values the totals of [param kind] start from: the counter's, then each cell's.
    #[func]
    fn prime(
        &mut self,
        slot: i64,
        kind: i64,
        session: PackedFloat64Array,
        delta: PackedFloat64Array,
    ) {
        crate::calls::hit("GSSimStatTally.prime");
        self.tally
            .prime(at(slot), at(kind), session.as_slice(), delta.as_slice());
    }

    #[func]
    fn holds(&self, slot: i64, key: i64) -> bool {
        crate::calls::hit("GSSimStatTally.holds");
        self.tally.holds(at(slot), at(key))
    }

    #[func]
    fn waiting(&self) -> i64 {
        crate::calls::hit("GSSimStatTally.waiting");
        self.tally.waiting() as i64
    }

    /// Slot, key and session total of every counter that changed since the last call.
    #[func]
    pub(crate) fn fresh(&mut self) -> PackedFloat64Array {
        crate::calls::hit("GSSimStatTally.fresh");
        rows(&self.tally.fresh())
    }

    /// [method fresh] for one player.
    #[func]
    fn fresh_of(&mut self, slot: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimStatTally.fresh_of");
        rows(&self.tally.fresh_of(at(slot)))
    }

    /// Key, session value and delta value of everything held for a player, which is then forgotten.
    #[func]
    fn settle(&mut self, slot: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimStatTally.settle");
        self.tally
            .settle(at(slot))
            .into_iter()
            .flat_map(|(key, session, delta)| [key as f64, session, delta])
            .collect()
    }
}
