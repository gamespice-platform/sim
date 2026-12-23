//! What feeds [`GSSimWorld`] and reads it back without a script object per player: the commands bots and net input told
//! the player table, and the weapon rows of the snapshot.

use crate::world::GSSimWorld;
use godot::prelude::*;
use gs_sim_world::Order;

#[cfg(feature = "net_pull_batch")]
use crate::net_pull_batch::GSSimFpsNetPullBatch;

/// Values per row of [method GSSimWorld.write_net_weapons].
#[cfg(feature = "net_pull_batch")]
const NET_ROW: usize = 5;

#[godot_api(secondary)]
impl GSSimWorld {
    /// Takes every player's order of this tick from the commands told to the bound player table
    /// (`GSSimBotTable.tell_to`, `GSSimPlayerState.tell_commands`). [param sprinting] names those whose move sprinted.
    /// Call it before [method set_orders], which adds a late aim and a shot claim and wins, and before [method turns].
    /// Returns the players with weapons who were told nothing; they hold nothing this tick.
    #[func]
    fn orders_told(&mut self, sprinting: PackedInt64Array) -> PackedInt64Array {
        crate::calls::hit("GSSimWorld.orders_told");
        let mut untold = PackedInt64Array::new();
        let Some(state) = self.state.clone() else {
            return untold;
        };
        let table = state.bind();
        let sprinting = sprinting.as_slice();
        for &slot in table.states.roster() {
            let Some(p) = self.world.player_mut(slot) else {
                continue;
            };
            let id = table.states.id(slot).unwrap_or(-1);
            let told = table.told.get(slot);
            if told.is_none() {
                untold.push(id);
            }
            p.order = told.map_or_else(Order::default, |t| Order {
                buttons: t.buttons,
                slot: t.wanted.max(0),
                sprinting: sprinting.contains(&id),
            });
            p.late_aim = None;
            p.late_behind = 0;
        }
        untold
    }

    /// Writes the weapons this world owns into the snapshot's batch. [param rows] are
    /// `[id, handle, charge shown, windup, fitted]`, the middle two and the last being the game's; [param names] are the
    /// weapon ids in [method set_weapons] order. Returns the ids not written, for the script to write.
    #[cfg(feature = "net_pull_batch")]
    #[func]
    fn write_net_weapons(
        &mut self,
        mut batch: Gd<GSSimFpsNetPullBatch>,
        rows: PackedFloat64Array,
        names: Array<StringName>,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimWorld.write_net_weapons");
        let mut missed = PackedInt64Array::new();
        let Some(state) = self.state.clone() else {
            return missed;
        };
        let table = state.bind();
        let mut batch = batch.bind_mut();
        for r in rows.as_slice().as_chunks::<NET_ROW>().0 {
            let id = r[0] as i64;
            let Some(p) = table.states.slot_of(id).and_then(|s| self.world.player(s)) else {
                missed.push(id);
                continue;
            };
            let number = p.arsenal.current();
            let held = p.arsenal.slot(number);
            let pool = held
                .and_then(|h| self.world.defs.get(h.def))
                .map(|d| d.ammo);
            let name = held
                .and_then(|h| names.get(h.def))
                .unwrap_or_else(|| StringName::from(""));
            let row = PackedFloat64Array::from([
                number as f64,
                f64::from(held.is_some()),
                held.map_or(0, |h| h.mode) as f64,
                held.map_or(0, |h| h.magazine) as f64,
                pool.map_or(0, |a| p.arsenal.pools.count(a)) as f64,
                p.fire_seq as f64,
                p.fire_kind as f64,
                r[2],
                r[3],
                r[4],
                f64::from(p.arsenal.is_reloading()),
                f64::from(p.arsenal.is_switching()),
            ]);
            if !batch.write_weapon(r[1] as i64, row, name) {
                missed.push(id);
            }
        }
        missed
    }
}
