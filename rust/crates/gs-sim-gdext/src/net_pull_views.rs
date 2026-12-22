//! `GSSimFpsNetPullBatch`'s `interest_aim`, from angles or from the aims the players' turns left in `GSSimPlayerState`
//! (`gs_sim_players::views`).

use crate::net_pull_batch::GSSimFpsNetPullBatch;
#[cfg(all(feature = "motor", feature = "players", feature = "events"))]
use crate::player_state::GSSimPlayerState;
use godot::prelude::*;
use gs_sim_snapshot::net_rest::aim_direction;

impl GSSimFpsNetPullBatch {
    /// Points player `handle`'s identity along `[yaw, pitch]`: whether that changed it, or `None` for one without a live
    /// identity.
    pub(crate) fn set_aim(&mut self, handle: i64, at: [f64; 2]) -> Option<bool> {
        let row = usize::try_from(handle).ok()?;
        let t = self.rows.get_mut(row)?.as_mut()?;
        let on = t.identity.as_mut().filter(|i| i.is_instance_valid())?;
        let aim = aim_direction(at[0], at[1]);
        if t.aim.map(|w| w.map(f32::to_bits)) == Some(aim.map(f32::to_bits)) {
            return Some(false);
        }
        let aimed = Vector3::new(aim[0], aim[1], aim[2]);
        on.set(&self.interest_aim, &aimed.to_variant());
        t.aim = Some(aim);
        Some(true)
    }
}

#[cfg(all(feature = "motor", feature = "players", feature = "events"))]
#[godot_api(secondary)]
impl GSSimFpsNetPullBatch {
    /// [method write_aims] for players whose last turn left its aim in [param state] (`GSSimPlayerState.LEFT_VIEW`): the
    /// state table's slot of each of [param handles]. Returns the indexes it has no aim for, all of them on lengths that
    /// differ.
    #[func]
    fn write_aims_left(
        &mut self,
        state: Gd<GSSimPlayerState>,
        handles: PackedInt64Array,
        slots: PackedInt32Array,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimFpsNetPullBatch.write_aims_left");
        if handles.len() != slots.len() {
            return (0..handles.len() as i32).collect();
        }
        let state = state.bind();
        let pairs = handles.as_slice().iter().zip(slots.as_slice());
        let mut left = PackedInt32Array::new();
        for (i, (&handle, &slot)) in pairs.enumerate() {
            match usize::try_from(slot).ok().and_then(|s| state.views.aim(s)) {
                Some(aim) => {
                    self.set_aim(handle, aim);
                }
                None => left.push(i as i32),
            }
        }
        left
    }
}
