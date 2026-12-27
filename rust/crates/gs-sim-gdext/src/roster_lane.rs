//! `GSSimRosterTick.walk_row`: the whole tick of a lane of one player (gs-player-controller's `gs_fps_roster_walk.gd`): start,
//! motor and end over a row kept here, so the script's batch arrays are written only when the script has to go on with the tick.

use crate::batch::GSSimMotorBatch;
use crate::roster_tick::{
    EXTRA, FLAG_BEFORE, FLAG_EVENTS, GSSimRosterTick, META, Start, Why, field, put,
};
use crate::roster_tick_end::{EVENT_IN, Ended, OUT, marker};
use crate::server_tick::GSSimServerTick;
use godot::builtin::AnyArray;
use godot::prelude::*;

/// Bits of [`GSSimRosterTick::walk_row`]'s answer.
pub(crate) const TOOK: i64 = 1;
pub(crate) const RAN: i64 = 2;
pub(crate) const ENDED: i64 = 4;
pub(crate) const TOLD: i64 = 8;
pub(crate) const OPENED: i64 = 16;
pub(crate) const PLACED: i64 = 32;
pub(crate) const MOVED: i64 = 64;

/// The row a walk's lanes share: one player ticks at a time.
#[derive(Clone)]
pub(crate) struct Lane {
    /// Shared with the body, which writes its part of the row into it.
    meta: Variant,
    cols: VarArray,
}

impl Default for Lane {
    fn default() -> Self {
        let mut cols = VarArray::new();
        cols.push(&Variant::nil());
        Self {
            meta: PackedInt64Array::from([0; META]).to_variant(),
            cols,
        }
    }
}

#[godot_api(secondary)]
impl GSSimRosterTick {
    /// The whole tick of [param roster]'s only player, [param batch] started and empty and [param server] its motor's and
    /// [param events]' owner. Answers bits: 1 the tick started here, 2 the motor ran, 4 the tick ended here, 8 it left
    /// [param events] a row to derive, 16 the batch opened the body, 32 a scene node was looked at, 64 it moved. 0: nothing
    /// was written and the script ticks the player; 1 without 4: [param batch] holds the row and the script ends it.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn walk_row(
        &mut self,
        mut roster: Gd<Object>,
        mut batch: Gd<Object>,
        mut events: Gd<Object>,
        mut server: Gd<GSSimServerTick>,
        tick: i64,
        delta: f64,
        flags: i64,
    ) -> i64 {
        crate::calls::hit("GSSimRosterTick.walk_row");
        const NEEDS: i64 = FLAG_EVENTS | FLAG_BEFORE;
        let (native, mut lane) = server.bind_mut().lane();
        if flags & NEEDS != NEEDS || delta <= 0.0 {
            return 0;
        }
        // Two objects at most: the controller's and the motor's. More are old ones a game has replaced.
        if !self.recheck || self.tuns.len() > 2 {
            self.tuns.clear();
        }
        self.recheck = true;
        self.surfaces.clear();
        self.definitions.borrow_mut().clear();
        self.rows.resize_with(1, || None);
        let Some(mut c) = field::<AnyArray>(&roster, &self.k.controllers)
            .filter(|a| !a.is_empty())
            .and_then(|a| a.at(0).try_to::<Gd<Object>>().ok())
        else {
            return 0;
        };
        self.asked.set(Why::Script);
        if !self.plain_controller(&c) {
            self.refuse();
            return 0;
        }
        let Some(mut s) = self.start(0, &c, native.instance_id(), flags, delta) else {
            self.refuse();
            return 0;
        };
        let Some(opened) = self.open_body(&mut s, &lane.meta, 0, flags) else {
            self.asked.set(Why::Body);
            self.refuse();
            return 0;
        };
        if !self.push_dirty(&mut s, &native) {
            self.asked.set(Why::Unsynced);
            self.refuse();
            return 0;
        }
        self.write_start(&mut c, &mut s, flags, opened);
        let mut bits = TOOK | if opened { OPENED } else { 0 };
        let mut extra = [0.0; EXTRA];
        s.extra(delta, &mut extra);
        let mut meta = lane.meta.to::<PackedInt64Array>();
        meta.as_mut_slice()[META - 1] = s.clocks();
        let out = run(&native, s.slot, meta.as_slice(), &extra, &mut lane.cols);
        let cols = lane.cols.at(0);
        let mut ended = Ended::default();
        if out.len() == OUT {
            bits |= RAN;
            let sent = (s.position, s.velocity);
            let event = self.end(
                0,
                &mut c,
                out.as_slice(),
                &cols,
                sent,
                tick,
                delta,
                &mut ended.nodes,
            );
            ended.told.extend(event);
        }
        let Some(told) = ended.told.first() else {
            self.hand_over(&mut roster, &mut batch, &s, delta, meta, &extra, out, &cols);
            return bits;
        };
        bits |= ENDED;
        let mut row = [0.0; EVENT_IN];
        marker(told, &mut row);
        if !server.bind_mut().quiet(&row) {
            self.record(&mut events, &ended.told);
            bits |= TOLD;
        }
        ended.place();
        if ended.placed > 0 {
            bits |= PLACED;
        }
        if ended.moved > 0 {
            bits |= MOVED;
        }
        bits
    }
}

/// The motor tick of `slot`'s row; empty when it did not run.
fn run(
    native: &Gd<GSSimMotorBatch>,
    slot: i64,
    meta: &[i64],
    extra: &[f64],
    cols: &mut VarArray,
) -> PackedFloat64Array {
    let mut native = native.clone();
    let mut held = native.bind_mut();
    held.slots_run(&[slot], meta, extra, Some(cols), 0, 1)
}

/// Sets `name[0]` of `obj`, a packed array, to `$v`.
macro_rules! first {
    ($obj:expr, $name:expr, $t:ty, $v:expr) => {
        if let Some(mut a) = field::<$t>($obj, $name) {
            if a.is_empty() {
                a.resize(1);
            }
            a.as_mut_slice()[0] = $v;
            put($obj, $name, a);
        }
    };
}

impl GSSimRosterTick {
    /// Writes a started row into the script's arrays as `begin_rows` and the motor call after it leave them, for the script to
    /// end the tick.
    #[allow(clippy::too_many_arguments)]
    fn hand_over(
        &self,
        roster: &mut Gd<Object>,
        batch: &mut Gd<Object>,
        s: &Start,
        delta: f64,
        meta: PackedInt64Array,
        extra: &[f64],
        out: PackedFloat64Array,
        cols: &Variant,
    ) {
        let k = &self.k;
        first!(roster, &k.rows, PackedInt32Array, 0);
        first!(roster, &k._plain, PackedByteArray, 1);
        batch.call(&k.reserve, &[1i64.to_variant()]);
        if let Some(mut m) = field::<PackedInt64Array>(batch, &k._meta) {
            m.as_mut_slice()[..META].copy_from_slice(meta.as_slice());
            put(batch, &k._meta, m);
        }
        if let Some(mut e) = field::<PackedFloat64Array>(batch, &k._extra) {
            e.as_mut_slice()[..EXTRA].copy_from_slice(extra);
            put(batch, &k._extra, e);
        }
        first!(batch, &k._stage, PackedByteArray, self.ready as u8);
        first!(batch, &k._deltas, PackedFloat64Array, delta);
        first!(batch, &k._slots, PackedInt64Array, s.slot);
        first!(batch, &k._sent_position, PackedVector3Array, s.position);
        first!(batch, &k._sent_velocity, PackedVector3Array, s.velocity);
        let ran = i64::from(!out.is_empty());
        for (name, v) in [
            (&k._motors, s.motor.to_variant()),
            (&k._states, s.state.to_variant()),
            (&k._commands, s.command.clone()),
        ] {
            batch.get(name).call("set", &[0i64.to_variant(), v]);
        }
        if ran == 1 {
            batch
                .get(&k._cols_new)
                .call("set", &[0i64.to_variant(), cols.clone()]);
        }
        put(batch, &k._count, 1i64);
        put(batch, &k._out, out);
        put(batch, &k._out_from, 0i64);
        put(batch, &k._out_to, ran);
    }
}
