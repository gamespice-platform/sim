//! `GSSimStatTally`: gs-stats' counters between two looks at them (`GSStatsTally`). The script names players, counters
//! and cells once and pushes one call per reading; the totals come back changed-only per tick, or whole on a settle.

use godot::prelude::*;
use gs_sim_rank::stat_tally::{Fresh, Tally};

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

#[godot_api]
impl GSSimStatTally {
    #[constant]
    const API: i64 = 1;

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
    fn fresh(&mut self) -> PackedFloat64Array {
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
