//! `GSSimPlayerZones`: which living players of the server's resident table touch any of a map's boxes this tick, off
//! their resident motor rows, so the script walks no roster for a hurt volume, a resupply locker or a button.

use crate::player_state::GSSimPlayerState;
use godot::prelude::*;
use gs_sim_players::zones::{Body, Zones};

/// One list of boxes; [method set_boxes] and [method set_body] come first.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPlayerZones {
    zones: Zones,
    body: Body,
}

#[godot_api]
impl GSSimPlayerZones {
    #[constant]
    const API: i64 = 1;

    /// The boxes, six floats each: position, then size.
    #[func]
    fn set_boxes(&mut self, rows: PackedFloat32Array) {
        crate::calls::hit("GSSimPlayerZones.set_boxes");
        self.zones.set(rows.as_slice());
    }

    /// The players' hull: [param radius], metres below the feet, and the standing [param height].
    #[func]
    fn set_body(&mut self, radius: f64, below: f64, height: f64) {
        crate::calls::hit("GSSimPlayerZones.set_body");
        self.body = Body {
            radius,
            below,
            height,
        };
    }

    /// The ids of the living players of [param state]'s roster, in its order, whose standing hull touches a box. A
    /// player whose motor row is missing or out of date is named too: the script's own test follows for each.
    #[func]
    fn touching(&self, state: Gd<GSSimPlayerState>) -> PackedInt64Array {
        crate::calls::hit("GSSimPlayerZones.touching");
        named(&state, &self.zones, &self.body)
    }
}

/// The ids `touching` gives, for another class's own boxes.
pub(crate) fn named(state: &Gd<GSSimPlayerState>, zones: &Zones, body: &Body) -> PackedInt64Array {
    if zones.is_empty() {
        return PackedInt64Array::new();
    }
    let table = state.bind();
    let motor = table.motor.as_ref().map(|m| m.bind());
    let states = table.states();
    states
        .roster()
        .iter()
        .filter_map(|&row| {
            let held = motor.as_ref().map(|m| (m, m.keyed_slot(row)));
            let cols = held.and_then(|(m, slot)| m.resident_cols(slot));
            let s = states.sense(row, cols)?;
            let known = s.motor && held.is_some_and(|(m, slot)| m.is_current(slot));
            let near = s.alive && (!known || zones.touched(s.position, body));
            near.then_some(s.id)
        })
        .collect()
}
