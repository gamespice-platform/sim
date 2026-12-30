//! The input packet of gs-net, both ends: a client's commands behind its ack, and on the server the ack, the commands
//! and the queue they go into. [`Kinds`] is what a match bridge ported to Rust holds; `GSSimNetInputs` is the same for
//! `GSNetInput.read_batch` and `write_batch`.
//!
//! A command that declares its wire layout is read and written whole here. For one that overrides `_read` or `_write`
//! only that hook runs in script, once a command; the packet round it is still read and written here.

use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;

use godot::builtin::AnyArray;
use godot::classes::ResourceLoader;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};

use super::{receive, server_roster};
use crate::input_read::{GSSimInputRead, MAX_TICK};
use crate::input_wire::GSSimInputWire;

/// The most commands of a packet: `GSNetInput.BATCH_MAX`, four bits.
const BATCH_MAX: usize = 15;
const WIRE: &str = "res://addons/gs_net/prediction/gs_net_input_wire.gd";
const READER: &str = "res://addons/gs_net/wire/gs_net_reader.gd";
const WRITER: &str = "res://addons/gs_net/wire/gs_net_writer.gd";

type Obj = Gd<Object>;

fn object(value: &Variant) -> Option<Obj> {
    value.try_to::<Obj>().ok()
}

fn script(path: &str) -> Option<Obj> {
    ResourceLoader::singleton().load(path).map(Gd::upcast)
}

/// How the commands of one script are read and written: none where the script's own hook has to.
#[derive(Clone, Default)]
struct Kind {
    reader: Option<Gd<GSSimInputRead>>,
    writer: Option<Gd<GSSimInputWire>>,
}

/// The command scripts met so far, each asked about once.
#[derive(Default)]
pub(crate) struct Kinds {
    known: RefCell<HashMap<InstanceId, Kind>>,
    reader: OnceCell<Option<Obj>>,
    writer: OnceCell<Option<Obj>>,
}

/// Where a batch ended.
struct End {
    bit_pos: i64,
    exhausted: bool,
}

impl Kinds {
    /// `GSNetInputWire.of(input)`, which proves the layout against the script's own hooks the first time.
    fn of(&self, input: &Obj) -> Kind {
        let Some(own) = object(&input.get("script")) else {
            return Kind::default();
        };
        let id = own.instance_id();
        if let Some(kind) = self.known.borrow().get(&id) {
            return kind.clone();
        }
        let wire =
            script(WIRE).and_then(|mut wire| object(&wire.call("of", &[input.to_variant()])));
        let kind = wire.map_or_else(Kind::default, |wire| Kind {
            reader: wire.get("_reader").try_to().ok(),
            writer: wire.get("_writer").try_to().ok(),
        });
        self.known.borrow_mut().insert(id, kind.clone());
        kind
    }

    /// A `GSNetReader` over [param bytes], for a command that reads itself.
    fn script_reader(&self, bytes: &PackedByteArray) -> Option<Obj> {
        let made = self.reader.get_or_init(|| script(READER)).clone()?;
        object(&made.clone().call("new", &[bytes.to_variant()]))
    }

    fn script_writer(&self) -> Option<Obj> {
        let made = self.writer.get_or_init(|| script(WRITER)).clone()?;
        object(&made.clone().call("new", &[]))
    }

    /// The commands of a packet, oldest first, each what `make` returns: `GSNetInput.read_batch` from bit 0.
    pub(crate) fn read(&self, bytes: &PackedByteArray, make: &Callable) -> Vec<Obj> {
        self.read_from(bytes, (0, -1), None, make).0
    }

    /// Reads from bit `span.0` to bit `span.1` (negative: all). `own` is the caller's `GSNetReader` over the bytes, if it
    /// has one. Untrusted: a batch that runs out part-way, or steps past 32 bits, gives what was whole before it.
    fn read_from(
        &self,
        bytes: &PackedByteArray,
        span: (i64, i64),
        own: Option<Obj>,
        make: &Callable,
    ) -> (Vec<Obj>, End) {
        let mut r = Reader::at(bytes.as_slice(), span.0, span.1);
        let count = r.read_bits(4);
        let first = (count > 0).then(|| object(&make.call(&[]))).flatten();
        let mut out = Vec::new();
        if let Some(first) = first {
            match self.of(&first).reader {
                Some(native) => {
                    let (inputs, whole) = native.bind().batch(&mut r, count, first, make);
                    r.exhausted |= !whole;
                    out = inputs;
                }
                None => {
                    if let Some(own) = own.or_else(|| self.script_reader(bytes)) {
                        own_batch(&mut r, count, first, own, make, &mut out);
                    }
                }
            }
        }
        let end = End {
            bit_pos: r.bit_pos,
            exhausted: r.exhausted,
        };
        (out, end)
    }

    /// The last [`BATCH_MAX`] of `inputs`, oldest first: `GSNetInput.write_batch`. None when a command overran.
    fn write(&self, inputs: &AnyArray) -> Option<Writer> {
        let newest = (!inputs.is_empty()).then(|| object(&inputs.at(inputs.len() - 1)));
        if let Some(newest) = newest.flatten()
            && let Some(native) = self.of(&newest).writer
            && let Some(written) = native.bind().batch(inputs, BATCH_MAX)
        {
            return Some(written);
        }
        self.own_write(inputs)
    }

    /// [`Kinds::write`] of commands with a `_write` of their own.
    fn own_write(&self, inputs: &AnyArray) -> Option<Writer> {
        let count = inputs.len().min(BATCH_MAX);
        let mut w = Writer::new();
        w.write_bits(count as i64, 4);
        let mut previous = -1;
        for i in inputs.len() - count..inputs.len() {
            let mut input = object(&inputs.at(i))?;
            let tick = server_roster::int(&input, "tick");
            if previous < 0 {
                w.write_bits(tick, 32);
            } else {
                w.write_varint(tick.wrapping_sub(previous).max(1));
            }
            previous = tick;
            let delta = input.get("delta").try_to::<f64>().unwrap_or(0.0);
            w.write_float_range(delta, 0.0, 0.5, 12);
            let mut own = self.script_writer()?;
            input.call("_write", &[own.to_variant()]);
            let bits = server_roster::int(&own, "_bit_pos");
            let bytes: PackedByteArray = own.call("to_bytes", &[]).try_to().ok()?;
            if own.get("overflowed").booleanize() {
                return None;
            }
            append(&mut w, bytes.as_slice(), bits);
        }
        (!w.overflowed).then_some(w)
    }

    /// What a client sends for `packet`: its ack, then the `copies - 1` commands before the packet's tick that its
    /// history holds, then the packet.
    pub(crate) fn packet(&self, net: &Obj, packet: &Obj, copies: i64) -> PackedByteArray {
        let mut batch = VarArray::new();
        let history = object(&net.get("_local_inputs"));
        if let Some(inputs) = history.as_ref().and_then(server_roster::inputs_of) {
            let end = server_roster::lower_bound(&inputs, server_roster::int(packet, "tick"));
            let keep = (copies - 1).max(0) as usize;
            for i in end.saturating_sub(keep)..end {
                batch.push(&inputs.at(i));
            }
        }
        batch.push(&packet.to_variant());
        let mut out = encode_ack(net);
        if let Some(w) = self.write(&batch.upcast_any_array()) {
            out.extend(w.bytes.iter().copied());
        }
        out
    }

    /// Reads what `input` writes into `fresh`. False, with nothing changed, when its script has to.
    pub(crate) fn copy(&self, input: &Obj, fresh: &Obj) -> bool {
        let Some(writer) = self.of(input).writer else {
            return false;
        };
        writer.bind().copy(input.clone(), fresh.clone())
    }
}

/// The commands of a script that reads itself: the tick and the delta here, the rest by its `_read` on `own`.
fn own_batch(
    r: &mut Reader<'_>,
    count: i64,
    first: Obj,
    mut own: Obj,
    make: &Callable,
    out: &mut Vec<Obj>,
) {
    let mut first = Some(first);
    let mut tick = -1;
    for _ in 0..count {
        if tick < 0 {
            tick = r.read_bits(32);
        } else {
            // Bounded first: a varint holds 64 bits, so the sum could wrap to a tick before the last one.
            let step = r.read_varint().max(1);
            if step > MAX_TICK - tick {
                return;
            }
            tick += step;
        }
        let delta = r.read_float_range(0.0, 0.5, 12);
        if r.exhausted {
            return;
        }
        let Some(mut input) = first.take().or_else(|| object(&make.call(&[]))) else {
            return;
        };
        input.set("tick", &tick.to_variant());
        input.set("delta", &delta.to_variant());
        own.set("_bit_pos", &r.bit_pos.to_variant());
        input.call("_read", &[own.to_variant()]);
        r.bit_pos = server_roster::int(&own, "_bit_pos");
        r.exhausted = own.get("exhausted").booleanize();
        if r.exhausted {
            return;
        }
        out.push(input);
    }
}

/// The first `bits` bits of `bytes` behind what `w` holds.
fn append(w: &mut Writer, bytes: &[u8], bits: i64) {
    let mut left = bits;
    for byte in bytes {
        if left <= 0 {
            return;
        }
        w.write_bits(i64::from(*byte), left.min(8));
        left -= 8;
    }
}

/// `GSNetManager.encode_ack`: the newest snapshot applied, in 32 bits.
pub(crate) fn encode_ack(net: &Obj) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_bits(server_roster::int(net, "_applied_snapshot_tick"), 32);
    PackedByteArray::from(w.bytes.as_slice())
}

/// The queue of `peer`'s commands on `net`, made by the manager for a peer that has none yet.
pub(crate) fn buffer_of(net: &mut Obj, peer: &Variant) -> Option<Obj> {
    let held = net
        .get("_input_buffers")
        .call("get", std::slice::from_ref(peer));
    object(&held).or_else(|| object(&net.call("input_buffer_for", std::slice::from_ref(peer))))
}

/// The server's half of a packet: the ack in its first `ack` bytes. What was wrong with it is not the commands' affair.
pub(crate) fn take_ack(net: &mut Obj, peer_id: i64, payload: &PackedByteArray, ack: usize) {
    let _refused =
        receive::ack_payload(net, peer_id, &payload.as_slice()[..ack.min(payload.len())]);
}

/// Puts a client's own `input` in its history, as `Buffer.push` does.
pub(crate) fn keep(history: &mut Obj, input: &Obj) {
    server_roster::offer_to(history, input, true);
}

/// Queues `inputs` as `Buffer.push_batch` does and answers its `GSResult`, made by `result` (the script).
pub(crate) fn queue(buffer: &Obj, inputs: &[Obj], result: &Obj) -> Variant {
    let mut buffer = buffer.clone();
    let code = server_roster::offer_all(&mut buffer, inputs);
    server_roster::said(
        &buffer,
        code,
        inputs.last().cloned(),
        &mut result.clone(),
        "state".to_variant(),
    )
}

/// The one `owner` keeps, for a port that holds nothing itself.
pub(crate) fn kept_on(owner: &mut Obj) -> Gd<GSSimNetInputs> {
    const KEY: &str = "gs_sim_net_inputs";
    if owner.has_meta(KEY)
        && let Ok(kept) = owner.get_meta(KEY).try_to::<Gd<GSSimNetInputs>>()
    {
        return kept;
    }
    let made = GSSimNetInputs::new_gd();
    owner.set_meta(KEY, &made.to_variant());
    made
}

/// `GSNetInput.read_batch` and `write_batch`.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNetInputs {
    kinds: Kinds,
}

impl GSSimNetInputs {
    /// [`Kinds::packet`].
    pub(crate) fn packet(&self, net: &Obj, packet: &Obj, copies: i64) -> PackedByteArray {
        self.kinds.packet(net, packet, copies)
    }
}

#[godot_api]
impl GSSimNetInputs {
    /// Appends to [param out] the commands [param reader] (a `GSNetReader`) stands at, each what [param make] returns,
    /// and leaves the reader past them.
    #[func(gd_self)]
    fn fill(this: Gd<Self>, out: AnyArray, mut reader: Gd<Object>, make: Callable) {
        crate::calls::hit("GSSimNetInputs.fill");
        if reader.get("exhausted").booleanize() {
            return;
        }
        let Ok(bytes) = reader.get("_bytes").try_to::<PackedByteArray>() else {
            return;
        };
        let end = reader.get("_end_bits").try_to::<i64>().unwrap_or(-1);
        let span = (server_roster::int(&reader, "_bit_pos"), end);
        let own = Some(reader.clone());
        let (inputs, end) = this.bind().kinds.read_from(&bytes, span, own, &make);
        reader.set("_bit_pos", &end.bit_pos.to_variant());
        reader.set("exhausted", &end.exhausted.to_variant());
        let held = out.to_variant();
        for input in &inputs {
            held.call("append", &[input.to_variant()]);
        }
    }

    /// Writes the last commands of [param inputs] (oldest first, ticks ascending) as one batch into [param writer], a
    /// `GSNetWriter`: a count, the first tick in full and each later one as the step from the one before, then each
    /// command's delta and fields.
    #[func(gd_self)]
    fn write(this: Gd<Self>, mut writer: Gd<Object>, inputs: AnyArray) {
        crate::calls::hit("GSSimNetInputs.write");
        let Some(w) = this.bind().kinds.write(&inputs) else {
            writer.set("overflowed", &true.to_variant());
            return;
        };
        let bytes = PackedByteArray::from(w.bytes.as_slice());
        let bits = w.bit_length() as i64;
        writer.call(
            "write_shifted_run",
            &[bytes.to_variant(), bits.to_variant()],
        );
    }
}
