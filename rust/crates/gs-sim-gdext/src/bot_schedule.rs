//! `GSSimBotSchedule`: gs-bot's `GSBotScheduleColumns.gate` in one call, the bots that coast this tick and the view
//! each holds, bit for bit the script's.

use godot::prelude::*;
use gs_sim_bots::schedule;

/// The schedule gate over packed columns.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBotSchedule {}

#[godot_api]
impl GSSimBotSchedule {
    /// `row, yaw, pitch` per row of [param every], [param last_think] and [param view] (four per row) that coasts at
    /// [param tick]; empty, with an error logged, when the columns do not line up.
    #[func]
    fn gate(
        every: PackedInt32Array,
        last_think: PackedInt64Array,
        view: PackedFloat32Array,
        tick: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotSchedule.gate");
        match schedule::gate(
            every.as_slice(),
            last_think.as_slice(),
            view.as_slice(),
            tick,
        ) {
            Some(out) => PackedFloat64Array::from(out.as_slice()),
            None => {
                godot_error!(
                    "GSSimBotSchedule.gate: {} rows, {} last thinks and {} view values do not line up",
                    every.len(),
                    last_think.len(),
                    view.len()
                );
                PackedFloat64Array::new()
            }
        }
    }
}
