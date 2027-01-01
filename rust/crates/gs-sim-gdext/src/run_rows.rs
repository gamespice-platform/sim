//! A game's timed players read into rows for `GSSimRunBook.tick`, so no script loops over them.

use godot::builtin::AnyDictionary;
use godot::prelude::*;

/// `GSFpsStateColumns` offsets.
const MODE: usize = 9;
const YAW: usize = 12;
const PREVIOUS_BUTTONS: usize = 13;
const TIME_SINCE_JUMP: usize = 14;
const CROUCH_FRACTION: usize = 30;
const DUCKED: i64 = 4;
const JUMPED: i64 = 8;
const TELEPORTED: i64 = 16;

struct Names {
    timer: StringName,
    replay: StringName,
    controller: StringName,
    state: StringName,
    columns: StringName,
    pitch: StringName,
    tick_rate: StringName,
    teleported: StringName,
}

/// Reads a game's players for `GSSimRunBook.tick`: gs-player-controller's `GSFpsState` on `controller.state`, a `timer`,
/// and optionally a `replay` being shown instead of a run and a `_teleported` mark, which is cleared once read.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRunRows {
    #[init(val = Names {
        timer: "timer".into(),
        replay: "replay".into(),
        controller: "controller".into(),
        state: "state".into(),
        columns: "_f".into(),
        pitch: "pitch".into(),
        tick_rate: "tick_rate".into(),
        teleported: "_teleported".into(),
    })]
    k: Names,
    ids: Array<StringName>,
    positions: Vec<Vector3>,
    velocities: Vec<Vector3>,
    angles: Vec<f64>,
    states: Vec<u8>,
    buttons: Vec<i64>,
    flags: Vec<i64>,
    marked: Vec<Gd<Object>>,
}

#[godot_api]
impl GSSimRunRows {
    /// One row per timed player of [param players], under its [param keys] entry, or its own id without one. False, with
    /// nothing consumed, when a player's movement state is not laid out as expected: the caller reads them itself.
    #[func]
    pub(crate) fn gather(&mut self, players: AnyDictionary, keys: AnyDictionary) -> bool {
        crate::calls::hit("GSSimRunRows.gather");
        self.ids.clear();
        self.positions.clear();
        self.velocities.clear();
        self.angles.clear();
        self.states.clear();
        self.buttons.clear();
        self.flags.clear();
        self.marked.clear();
        let keys = crate::any_dict::read(keys);
        for (id, player) in crate::any_dict::read(players).iter_shared() {
            let Ok(player) = player.try_to::<Gd<Object>>() else {
                return false;
            };
            if player.get(&self.k.timer).is_nil() || !player.get(&self.k.replay).is_nil() {
                continue;
            }
            let key = keys.get(&id).unwrap_or(id);
            if self.read(player, &key).is_none() {
                return false;
            }
        }
        for player in &mut self.marked {
            player.set(&self.k.teleported, &false.to_variant());
        }
        true
    }

    fn read(&mut self, player: Gd<Object>, key: &Variant) -> Option<()> {
        let key = key.try_to_relaxed::<StringName>().ok()?;
        let object = |of: &Gd<Object>, name| of.get(name).try_to::<Gd<Object>>().ok();
        let controller = object(&player, &self.k.controller)?;
        let state = object(&controller, &self.k.state)?;
        let columns = state
            .get(&self.k.columns)
            .try_to::<PackedFloat64Array>()
            .ok()?;
        let f = columns.as_slice();
        let crouch = *f.get(CROUCH_FRACTION)?;
        let pitch = state.get(&self.k.pitch).try_to::<f64>().ok()?;
        let rate = controller
            .get(&self.k.tick_rate)
            .try_to::<i64>()
            .ok()?
            .max(1);
        let teleported = player.get(&self.k.teleported).booleanize();

        self.ids.push(&key);
        self.positions
            .push(Vector3::new(f[0] as f32, f[1] as f32, f[2] as f32));
        self.velocities
            .push(Vector3::new(f[3] as f32, f[4] as f32, f[5] as f32));
        self.angles.extend([f[YAW], pitch]);
        // GSTimerBook's bits: grounded and alive.
        self.states.push(u8::from(f[MODE] as i64 == 0) | 2);
        self.buttons.push(f[PREVIOUS_BUTTONS] as i64);
        self.flags.push(
            i64::from(crouch > 0.5) * DUCKED
                + i64::from(f[TIME_SINCE_JUMP] < 1.5 / rate as f64) * JUMPED
                + i64::from(teleported) * TELEPORTED,
        );
        if teleported {
            self.marked.push(player);
        }
        Some(())
    }

    #[func]
    pub(crate) fn ids(&self) -> Array<StringName> {
        crate::calls::hit("GSSimRunRows.ids");
        self.ids.clone()
    }

    #[func]
    pub(crate) fn positions(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimRunRows.positions");
        self.positions.as_slice().into()
    }

    #[func]
    pub(crate) fn velocities(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimRunRows.velocities");
        self.velocities.as_slice().into()
    }

    #[func]
    pub(crate) fn angles(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimRunRows.angles");
        self.angles.as_slice().into()
    }

    #[func]
    pub(crate) fn states(&self) -> PackedByteArray {
        crate::calls::hit("GSSimRunRows.states");
        self.states.as_slice().into()
    }

    #[func]
    pub(crate) fn buttons(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimRunRows.buttons");
        self.buttons.as_slice().into()
    }

    #[func]
    pub(crate) fn replay_flags(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimRunRows.replay_flags");
        self.flags.as_slice().into()
    }
}
