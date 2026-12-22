//! `GSSimDirectorStress`: every player's stress for GameSpice NPC AI Director's `GSNpcDirector`, held here while the
//! game reports its players as rows.

use godot::prelude::*;
use gs_sim_npcai::stress::{Rates, STRIDE as ROW, Table};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDirectorStress {
    table: Table,
}

#[godot_api]
impl GSSimDirectorStress {
    #[constant]
    const API: i64 = 1;
    /// Numbers per player in [method take] and [method rows]: position (3), health, value, travelled, last loss,
    /// last health, last position (3), seeded.
    #[constant]
    const STRIDE: i64 = ROW as i64;

    /// Replaces every player with [param rows], in the director's order. False when they are not whole rows.
    #[func]
    fn take(&mut self, rows: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimDirectorStress.take");
        self.table.take(rows.as_slice())
    }

    #[func]
    fn rows(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimDirectorStress.rows");
        self.table.rows().into()
    }

    /// Where the players at [param slots] are and what health they have left, row for row. False when the lengths
    /// differ or a slot is not there.
    #[func]
    fn report(
        &mut self,
        slots: PackedInt32Array,
        positions: PackedVector3Array,
        health: PackedFloat64Array,
    ) -> bool {
        crate::calls::hit("GSSimDirectorStress.report");
        if slots.len() != positions.len() || slots.len() != health.len() {
            return false;
        }
        let rows = positions.as_slice().iter().zip(health.as_slice());
        let mut all = true;
        for (&slot, (p, &left)) in slots.as_slice().iter().zip(rows) {
            let slot = usize::try_from(slot).unwrap_or(usize::MAX);
            all &= self.table.report(slot, [p.x, p.y, p.z], left);
        }
        all
    }

    /// Everybody's position as last reported, in order.
    #[func]
    fn positions(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimDirectorStress.positions");
        let rows = self.table.players().iter();
        rows.map(|r| Vector3::new(r.position[0], r.position[1], r.position[2]))
            .collect()
    }

    /// One tick of every player's estimate (`GSNpcDirectorStress.advance`). [param threats] counts the enemies near
    /// each, or is empty for none; any other length changes nothing and answers false.
    #[func]
    fn advance(
        &mut self,
        delta: f64,
        per_damage: f64,
        per_threat: f64,
        decay: f64,
        threats: PackedInt32Array,
    ) -> bool {
        crate::calls::hit("GSSimDirectorStress.advance");
        let rates = Rates {
            per_damage,
            per_threat,
            decay,
        };
        self.table.advance(&rates, threats.as_slice(), delta)
    }

    /// The worst player's stress, or everybody's average.
    #[func]
    fn stress(&self, of_worst: bool) -> f64 {
        crate::calls::hit("GSSimDirectorStress.stress");
        self.table.stress(of_worst)
    }

    /// Metres the least-travelled player has come since [method reset_travel].
    #[func]
    fn travel(&self) -> f64 {
        crate::calls::hit("GSSimDirectorStress.travel");
        self.table.travel()
    }

    #[func]
    fn reset_travel(&mut self) {
        crate::calls::hit("GSSimDirectorStress.reset_travel");
        self.table.reset_travel();
    }

    /// Health fraction each player lost on the latest [method advance], in order.
    #[func]
    fn losses(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimDirectorStress.losses");
        self.table.players().iter().map(|r| r.last_loss).collect()
    }
}
