//! `GSSimFpsNetPullBatch.pull_states`: the players' movement pulls read from their resident motor rows, so a tick
//! hands over each player's view and nothing the motor already holds.

use crate::net_pull_batch::{GSSimFpsNetPullBatch, read_held, write_changed};
use crate::player_state::GSSimPlayerState;
use godot::prelude::*;
use gs_sim_motor::cols;
use gs_sim_motor::net_pull_batch::RESIDENT_COLUMNS;

/// One player's movement columns and `[pitch, stamina, exhausted, delay, modifiers]`.
pub(crate) type Movement = ([f64; RESIDENT_COLUMNS], [f64; 5]);

impl GSSimPlayerState {
    /// State row `slot`'s motor columns facing `view` (`[yaw, pitch]`), or `None` while the script holds newer ones.
    pub(crate) fn movement(&self, slot: i32, view: [f64; 2]) -> Option<Movement> {
        let motor = self.motor.as_ref()?.bind();
        let at = motor.keyed_slot(usize::try_from(slot).ok()?);
        if !motor.is_current(at) {
            return None;
        }
        let held = motor.resident_cols(at)?.first_chunk::<RESIDENT_COLUMNS>()?;
        let mut row = *held;
        // The script turns a player without marking his row, so its yaw is the caller's to say.
        row[cols::YAW] = view[0];
        Some((row, [view[1], 1.0, 0.0, 0.0, 0.0]))
    }
}

#[godot_api(secondary)]
impl GSSimFpsNetPullBatch {
    /// [method pull_resident] for players whose motor rows are resident: [param slots] is each one's row in
    /// [param state], [param views] his yaw and pitch. For players at full stamina with no movement modifiers. Returns
    /// the indexes it left alone (a row the script has changed since, a handle not tracked), all of them on lengths
    /// that do not fit.
    #[func]
    fn pull_states(
        &mut self,
        state: Gd<GSSimPlayerState>,
        handles: PackedInt64Array,
        slots: PackedInt32Array,
        views: PackedFloat64Array,
        timer_scale: f64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimFpsNetPullBatch.pull_states");
        let (hs, ss) = (handles.as_slice(), slots.as_slice());
        let (looks, rest) = views.as_slice().as_chunks::<2>();
        if ss.len() != hs.len() || looks.len() != hs.len() || !rest.is_empty() {
            return (0..hs.len() as i32).collect();
        }
        self.name_fields();
        let mut left = PackedInt32Array::new();
        for (i, ((&handle, &slot), &view)) in hs.iter().zip(ss).zip(looks).enumerate() {
            // Bound for the read alone: a net object's setter may push into the table.
            let movement = state.bind().movement(slot, view);
            let tracked = usize::try_from(handle)
                .ok()
                .and_then(|h| self.rows.get_mut(h)?.as_mut());
            let (Some((row, loose)), Some(t)) = (movement, tracked) else {
                left.push(i as i32);
                continue;
            };
            let names = &self.names;
            let held = t.row.held().unwrap_or_else(|| read_held(&t.net, names));
            let (now, changed) = t.row.step(&row, &loose, held, timer_scale);
            write_changed(&mut t.net, names, &now, changed);
        }
        left
    }
}
