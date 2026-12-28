//! `GSSimWeaponLanes`: gs-weapon's per-player lane question (`GSWeaponArsenal.lane_for`): idle, cooling or neither,
//! off the arsenal's packed lane row, or -1 for the script to answer. The script constants go in once
//! ([`GSSimWeaponLanes::set_rules`]); no engine object is read from here.

use godot::prelude::*;
use gs_sim_weapon::lanes;

/// The script's button and fire-mode numbers, kept between asks.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWeaponLanes {
    rules: lanes::Rules,
}

impl GSSimWeaponLanes {
    pub(crate) fn rules(&self) -> &lanes::Rules {
        &self.rules
    }
}

#[godot_api]
impl GSSimWeaponLanes {
    /// The attack button, the buttons a cooling tick refuses, and the CHARGE, BURST, AUTO and HOLD fire modes.
    #[func]
    fn set_rules(
        &mut self,
        attack: i64,
        refused: i64,
        charge: i64,
        burst: i64,
        auto: i64,
        hold: i64,
    ) {
        crate::calls::hit("GSSimWeaponLanes.set_rules");
        self.rules = lanes::Rules {
            attack,
            refused,
            charge,
            burst,
            auto,
            hold,
            wide: self.rules.wide,
        };
    }

    /// `GSWeaponArsenal.wide_lanes`: held bursts, release ticks and held switches get a lane too. Off until called.
    #[func]
    fn set_wide(&mut self, on: bool) {
        crate::calls::hit("GSSimWeaponLanes.set_wide");
        self.rules.wide = on;
    }

    /// 1 idle, 2 cooling, 0 neither, -1 the script decides (`gs_sim_weapon::lanes::lane`).
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn lane(
        &self,
        row: PackedInt64Array,
        revision: i64,
        buttons: i64,
        slot: i64,
        prev_buttons: i64,
        tick: i64,
        sprinting: bool,
        blocks_fire: bool,
        cool_ok: bool,
    ) -> i64 {
        crate::calls::hit("GSSimWeaponLanes.lane");
        lanes::lane(
            &self.rules,
            row.as_slice(),
            &lanes::Ask {
                revision,
                buttons,
                slot,
                prev_buttons,
                tick,
                sprinting,
                blocks_fire,
                cool_ok,
            },
        )
    }
}
