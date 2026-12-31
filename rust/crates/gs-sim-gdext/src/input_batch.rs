//! `GSSimInputBatch`: a client's input packets (gs-net's `GSNetInput.write_batch` format). The
//! script writes each command's own fields once; this keeps them, chooses what every packet sends
//! again (the last copies, and the taps in front of them) and packs it. The script stays the
//! fallback and the specification (game-fatal-contact's `FcNetBridge.encode_input`); the bytes are
//! the same.

use std::cell::RefCell;

use godot::prelude::*;
use gs_sim_snapshot::Writer;
use gs_sim_snapshot::fps_command::FpsCommand;
use gs_sim_snapshot::input_batch::{Command, InputBatch, Limits};

/// One client's commands and unsettled taps.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimInputBatch {
    state: RefCell<InputBatch>,
}

fn command(tick: i64, delta: f64, attack: bool, body: &PackedByteArray, bits: i64) -> Command {
    Command {
        tick,
        delta,
        attack,
        body: body.to_vec(),
        bits: bits.max(0) as usize,
    }
}

/// A shooter's command, its body packed here.
/// `reticle` replaces the row's offset when given.
fn packed(row: &[f64], targets: &[i64], reticle: Option<[f64; 2]>) -> Option<Command> {
    let mut command = FpsCommand::from_row(row)?;
    command.reticle = reticle.or(command.reticle);
    let mut w = Writer::new();
    command.write(&mut w, targets);
    let bits = w.bit_length();
    Some(Command {
        tick: command.tick,
        delta: command.delta,
        attack: command.attack(),
        body: w.bytes,
        bits,
    })
}

/// Fatal Contact's command, read and packed.
fn own(command: &Gd<Object>) -> Option<Command> {
    let (row, targets) = crate::fc_command::row(command)?;
    let reticle = Some(crate::shot_aim::reticle_of(&command.get("fire")));
    packed(&row, &targets, reticle)
}

fn limits_of(limits: &PackedInt64Array) -> Option<Limits> {
    let &[copies, taps, window] = limits.as_slice() else {
        return None;
    };
    Some(Limits {
        copies: copies.max(1) as usize,
        taps: taps.max(0) as usize,
        window,
    })
}

#[godot_api]
impl GSSimInputBatch {
    /// Records the command of [param tick]: its [param body] is [param bits] bits as the command's
    /// `_write` wrote them, [param attack] whether its trigger is down. The first of a tick is kept.
    #[func]
    fn push(&self, tick: i64, delta: f64, attack: bool, body: PackedByteArray, bits: i64) {
        crate::calls::hit("GSSimInputBatch.push");
        self.state
            .borrow_mut()
            .push(command(tick, delta, attack, &body, bits));
    }

    /// The packet for the command of [param tick] (as [method push] takes it, recorded or not).
    /// [param oldest] is the oldest tick the server has not confirmed; [param limits] is
    /// `[copies, taps, window]`: commands a packet carries with its own, the most older taps in
    /// front of them, and the ticks a tap is sent for. Empty for a bad [param limits].
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn encode(
        &self,
        tick: i64,
        delta: f64,
        attack: bool,
        body: PackedByteArray,
        bits: i64,
        oldest: i64,
        limits: PackedInt64Array,
    ) -> PackedByteArray {
        crate::calls::hit("GSSimInputBatch.encode");
        let Some(limits) = limits_of(&limits) else {
            return PackedByteArray::new();
        };
        let own = command(tick, delta, attack, &body, bits);
        PackedByteArray::from(
            self.state
                .borrow_mut()
                .encode(&own, oldest, limits)
                .as_slice(),
        )
    }

    /// Whether [method push_command] takes a row with a reticle offset: two numbers after the weapon index bits,
    /// (pitch, yaw) degrees; a firing command then carries a flag, and the two (-3 to 3, 10 bits) when not zero.
    #[func]
    fn takes_reticle(&self) -> bool {
        crate::calls::hit("GSSimInputBatch.takes_reticle");
        true
    }

    /// [method push] of a shooter's command, its body packed here as Fatal Contact's
    /// `FcNetCommand._write` does. [param row] is tick, delta, move x and y, yaw, pitch, move
    /// buttons, slot, fire buttons, weapon, view lag in quarter ticks, view back, view span and
    /// whether the lag always goes, then, if given, the bits the weapon index takes (and then [method takes_reticle]'s two); [param targets] seven whole numbers per view target: id, back,
    /// span, eased (0 or 1), x, y, z. False, recording nothing, for a row of another length.
    #[func]
    fn push_command(&self, row: PackedFloat64Array, targets: PackedInt64Array) -> bool {
        crate::calls::hit("GSSimInputBatch.push_command");
        let Some(own) = packed(row.as_slice(), targets.as_slice(), None) else {
            return false;
        };
        self.state.borrow_mut().push(own);
        true
    }

    /// [method encode] of a command as [method push_command] takes it, behind [param head] (the
    /// snapshot acknowledgement). Empty for a bad [param row] or [param limits].
    #[func]
    fn encode_command(
        &self,
        head: PackedByteArray,
        row: PackedFloat64Array,
        targets: PackedInt64Array,
        oldest: i64,
        limits: PackedInt64Array,
    ) -> PackedByteArray {
        crate::calls::hit("GSSimInputBatch.encode_command");
        let (Some(own), Some(limits)) = (
            packed(row.as_slice(), targets.as_slice(), None),
            limits_of(&limits),
        ) else {
            return PackedByteArray::new();
        };
        let mut out = head.to_vec();
        out.extend(self.state.borrow_mut().encode(&own, oldest, limits));
        PackedByteArray::from(out)
    }

    /// [method push_command] of Fatal Contact's own command object, its fields read here.
    #[func]
    pub(crate) fn push_own(&self, command: Gd<Object>) -> bool {
        crate::calls::hit("GSSimInputBatch.push_own");
        let Some(own) = own(&command) else {
            return false;
        };
        self.state.borrow_mut().push(own);
        true
    }

    /// [method push_command], the reticle offset read off [param fire] (`fire.reticle`, `GSSimShotAim`), so the
    /// command's row is the one without it.
    #[func]
    fn push_aimed(
        &self,
        row: PackedFloat64Array,
        targets: PackedInt64Array,
        fire: Variant,
    ) -> bool {
        crate::calls::hit("GSSimInputBatch.push_aimed");
        let reticle = Some(crate::shot_aim::reticle_of(&fire));
        let Some(own) = packed(row.as_slice(), targets.as_slice(), reticle) else {
            return false;
        };
        self.state.borrow_mut().push(own);
        true
    }

    /// [method encode_command] of Fatal Contact's own command object.
    #[func]
    pub(crate) fn encode_own(
        &self,
        head: PackedByteArray,
        command: Gd<Object>,
        oldest: i64,
        limits: PackedInt64Array,
    ) -> PackedByteArray {
        crate::calls::hit("GSSimInputBatch.encode_own");
        let (Some(own), Some(limits)) = (own(&command), limits_of(&limits)) else {
            return PackedByteArray::new();
        };
        let mut out = head.to_vec();
        out.extend(self.state.borrow_mut().encode(&own, oldest, limits));
        PackedByteArray::from(out)
    }

    /// [method encode_command], the reticle offset read off [param fire] as [method push_aimed] reads it.
    #[func]
    fn encode_aimed(
        &self,
        head: PackedByteArray,
        row: PackedFloat64Array,
        targets: PackedInt64Array,
        fire: Variant,
        oldest: i64,
        limits: PackedInt64Array,
    ) -> PackedByteArray {
        crate::calls::hit("GSSimInputBatch.encode_aimed");
        let reticle = Some(crate::shot_aim::reticle_of(&fire));
        let (Some(own), Some(limits)) = (
            packed(row.as_slice(), targets.as_slice(), reticle),
            limits_of(&limits),
        ) else {
            return PackedByteArray::new();
        };
        let mut out = head.to_vec();
        out.extend(self.state.borrow_mut().encode(&own, oldest, limits));
        PackedByteArray::from(out)
    }

    /// Forgets every command and tap.
    #[func]
    fn clear(&self) {
        crate::calls::hit("GSSimInputBatch.clear");
        self.state.borrow_mut().clear();
    }
}
