//! `GSSimBotTable`: the state every bot of a match carries between ticks (its beat, the view it turns through, the
//! command it holds, its recoil turn), kept in the library. The game pushes a decision once, when a brain thinks, and
//! reads commands back; nothing is packed from script objects per tick. See gs-sim-bots' `table`.

use crate::tier::{GSSimThinkTier, v3};
use godot::prelude::*;
use gs_sim_bots::table::{BotTable, STATE_LEN};
use gs_sim_weapon::shot::{PREVIEW_LEN, recoil_preview};

/// The resident bot table, one per match.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBotTable {
    table: BotTable,
}

fn wide(ids: &PackedInt32Array) -> Vec<i64> {
    ids.as_slice().iter().map(|&i| i as i64).collect()
}

fn offsets(recoil: &[f64], tick: i64, tick_rate: f64) -> impl Iterator<Item = (f32, f32)> + '_ {
    let rows = recoil.as_chunks::<PREVIEW_LEN>().0;
    rows.iter()
        .map(move |row| recoil_preview(row, tick, tick_rate).unwrap_or((0.0, 0.0)))
}

#[godot_api]
impl GSSimBotTable {
    /// The rows are [param ids] from now on: a bot already here keeps its state, one not listed is forgotten. -1 is a
    /// row with no bot.
    #[func]
    fn roster(&mut self, ids: PackedInt32Array) {
        crate::calls::hit("GSSimBotTable.roster");
        self.table.roster(&wide(&ids));
    }

    /// Row [param row] from the values [method export_bot] gives; false when they do not fit.
    #[func]
    fn import_row(&mut self, row: i64, state: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimBotTable.import_row");
        usize::try_from(row).is_ok_and(|r| self.table.import(r, state.as_slice()))
    }

    /// Bot [param id] as 17 values: every, last think tick, view from (2), view to (2), stick (2), yaw, pitch,
    /// buttons, slot, fire buttons, fire yaw, fire pitch, recoil yaw, recoil pitch; empty when it is not here.
    #[func]
    fn export_bot(&self, id: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotTable.export_bot");
        self.table
            .export(id)
            .map_or_else(PackedFloat64Array::new, |s: [f64; STATE_LEN]| {
                PackedFloat64Array::from(s.as_slice())
            })
    }

    /// Row [param row] thinks every tick until its next decision (its brain went).
    #[func]
    fn stop(&mut self, row: i64) -> bool {
        crate::calls::hit("GSSimBotTable.stop");
        usize::try_from(row).is_ok_and(|r| self.table.stop(r))
    }

    /// Who coasts at [param tick] and who thinks: `[coasting count, firing count, coasting rows..., firing rows...,
    /// then row, recoil yaw, recoil pitch per thinking row]`. Bots in [param woken] always think; nobody coasts unless
    /// [param coasting]; a firing row coasts with a bit of [param attack] held.
    #[func]
    fn begin(
        &mut self,
        tick: i64,
        coasting: bool,
        woken: PackedInt32Array,
        attack: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotTable.begin");
        let split = self.table.begin(tick, coasting, &wide(&woken), attack);
        let mut out = Vec::with_capacity(2 + split.coast.len() * 2 + split.think.len() * 3);
        out.push(split.coast.len() as f64);
        out.push(split.firing.len() as f64);
        out.extend(split.coast.iter().chain(&split.firing).map(|&r| r as f64));
        for &r in &split.think {
            let comp = self.table.comp(r);
            out.extend([r as f64, comp.0 as f64, comp.1 as f64]);
        }
        PackedFloat64Array::from(out.as_slice())
    }

    /// The commands of the bots [method begin] let coast, in its order: `yaw, pitch, buttons, fire buttons` each, then
    /// `index, stick x, stick y, slot, fire yaw, fire pitch` for those whose held command is new since their think.
    /// [param recoil] holds an 18-value row (see gs-sim-weapon's `recoil_preview`) per row of [param firing]. Empty,
    /// with an error logged, when they do not line up.
    #[func]
    fn coast(
        &mut self,
        tick: i64,
        tick_rate: f64,
        firing: PackedInt32Array,
        recoil: PackedFloat64Array,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotTable.coast");
        let (f, r) = (firing.as_slice(), recoil.as_slice());
        let turns: Vec<(usize, f32, f32)> = f
            .iter()
            .zip(offsets(r, tick, tick_rate))
            .map(|(&row, (up, left))| (row as usize, up, left))
            .collect();
        let made = if r.len() == f.len() * PREVIEW_LEN {
            self.table.coast(tick, &turns)
        } else {
            None
        };
        let Some(made) = made else {
            godot_error!(
                "GSSimBotTable.coast: firing rows {:?} and {} recoil values do not line up",
                f,
                r.len()
            );
            return PackedFloat64Array::new();
        };
        let mut out = Vec::with_capacity(made.len() * 10);
        for (b, _) in &made {
            out.extend([b.yaw, b.pitch, b.buttons as f64, b.fire_buttons as f64]);
        }
        for (k, (b, _)) in made.iter().enumerate().filter(|(_, (b, _))| b.fresh) {
            out.extend([
                k as f64,
                b.stick.0 as f64,
                b.stick.1 as f64,
                b.slot as f64,
                b.fire_yaw,
                b.fire_pitch,
            ]);
        }
        PackedFloat64Array::from(out.as_slice())
    }

    /// [method finish] for bots on [param tier]'s schedule: a row with flag 64 takes its period and whether it coasts
    /// from the tier (flags 128 engaged, 256 idle, 512 cannot coast), at [param at] with [param seeds] and the idle and
    /// engaged floors, one per decision. Returns [method finish]'s answer, then `every, body period` per bot.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn finish_tiered(
        &mut self,
        tick: i64,
        tick_rate: f64,
        ints: PackedInt64Array,
        floats: PackedFloat64Array,
        move_mask: i64,
        fire_mask: i64,
        recoil: PackedFloat64Array,
        mut tier: Gd<GSSimThinkTier>,
        at: PackedVector3Array,
        seeds: PackedInt64Array,
        floor: i64,
        floor_engaged: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotTable.finish_tiered");
        let mut rows = ints.to_vec();
        let at: Vec<_> = at.as_slice().iter().map(v3).collect();
        let plans = self.table.tiers(
            tier.bind_mut().tier_mut(),
            tick,
            &mut rows,
            &at,
            seeds.as_slice(),
            (floor, floor_engaged),
        );
        let Some(plans) = plans else {
            godot_error!(
                "GSSimBotTable.finish_tiered: {} ints, {} positions and {} seeds do not line up",
                rows.len(),
                at.len(),
                seeds.len()
            );
            return PackedFloat64Array::new();
        };
        let rows = PackedInt64Array::from(rows.as_slice());
        let mut out = self.finish(tick, tick_rate, rows, floats, move_mask, fire_mask, recoil);
        if !out.is_empty() {
            for (every, body) in plans {
                out.push(every as f64);
                out.push(body as f64);
            }
        }
        out
    }

    /// Takes the decisions of the bots that thought. [param ints] holds `row, flags, every, buttons, slot, fire
    /// buttons` per bot and [param floats] `stick x, stick y, yaw, pitch, fire yaw, fire pitch, body yaw, body pitch,
    /// turn limit`; flags: 1 coasts, 2 limits the turn after a gap, 4 holds a throw's view, 8 keeps only the buttons in
    /// [param move_mask] and [param fire_mask], 16 keeps none, 32 takes the next 18-value row of [param recoil].
    /// Returns `yaw, pitch, yaw before recoil, pitch before recoil, 1 when the turn was limited` per bot; empty, with an
    /// error logged and nothing taken, when they do not line up.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn finish(
        &mut self,
        tick: i64,
        tick_rate: f64,
        ints: PackedInt64Array,
        floats: PackedFloat64Array,
        move_mask: i64,
        fire_mask: i64,
        recoil: PackedFloat64Array,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotTable.finish");
        let r = recoil.as_slice();
        let turns: Vec<(f32, f32)> = offsets(r, tick, tick_rate).collect();
        let made = if r.len().is_multiple_of(PREVIEW_LEN) {
            self.table.finish(
                tick,
                ints.as_slice(),
                floats.as_slice(),
                (move_mask, fire_mask),
                &turns,
            )
        } else {
            None
        };
        let Some(made) = made else {
            godot_error!(
                "GSSimBotTable.finish: {} ints, {} floats and {} recoil values do not line up",
                ints.len(),
                floats.len(),
                r.len()
            );
            return PackedFloat64Array::new();
        };
        let mut out = Vec::with_capacity(made.len() * 5);
        for m in &made {
            let limited = if m.limited { 1.0 } else { 0.0 };
            out.extend([m.yaw, m.pitch, m.view.0, m.view.1, limited]);
        }
        PackedFloat64Array::from(out.as_slice())
    }
}
