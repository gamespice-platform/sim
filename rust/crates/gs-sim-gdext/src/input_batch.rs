//! `GSSimInputBatch`: a client's input packets (gs-net's `GSNetInput.write_batch` format). The
//! script writes each command's own fields once; this keeps them, chooses what every packet sends
//! again (the last copies, and the taps in front of them) and packs it. The script stays the
//! fallback and the specification (game-fatal-contact's `FcNetBridge.encode_input`); the bytes are
//! the same.

use std::cell::RefCell;

use godot::prelude::*;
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
        let &[copies, taps, window] = limits.as_slice() else {
            return PackedByteArray::new();
        };
        let limits = Limits {
            copies: copies.max(1) as usize,
            taps: taps.max(0) as usize,
            window,
        };
        let own = command(tick, delta, attack, &body, bits);
        PackedByteArray::from(
            self.state
                .borrow_mut()
                .encode(&own, oldest, limits)
                .as_slice(),
        )
    }

    /// Forgets every command and tap.
    #[func]
    fn clear(&self) {
        crate::calls::hit("GSSimInputBatch.clear");
        self.state.borrow_mut().clear();
    }
}
