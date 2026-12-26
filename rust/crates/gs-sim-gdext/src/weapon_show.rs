//! `GSSimWeaponShow`: whether fc-weapons' `AwWeaponRig` has anything new to tell its view and world models this tick,
//! off the arsenal's packed lane row. One per rig; no engine object is read from here.

use godot::prelude::*;
use gs_sim_weapon::show::Show;

/// What one carrier's models were last told.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWeaponShow {
    show: Show,
}

#[godot_api]
impl GSSimWeaponShow {
    /// True when the rig may skip its presentation tick. `row` is `GSWeaponArsenal.lane_row`, `revision` its
    /// `revision()`; `busy` is any motion only the rig knows of.
    #[func]
    fn quiet(&mut self, row: PackedInt64Array, revision: i64, trigger: bool, busy: bool) -> bool {
        crate::calls::hit("GSSimWeaponShow.quiet");
        self.show.quiet(row.as_slice(), revision, trigger, busy)
    }

    /// The next tick tells everything again.
    #[func]
    fn forget(&mut self) {
        crate::calls::hit("GSSimWeaponShow.forget");
        self.show.forget();
    }
}
