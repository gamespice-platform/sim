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
mod layout;
use crate::input_read::{GSSimInputRead, MAX_TICK};
use crate::input_wire::GSSimInputWire;
use crate::net_bits::stream::{GSSimNetReader, GSSimNetWriter};
use crate::stock::Stock;

/// The most commands of a packet: `GSNetInput.BATCH_MAX`, four bits.
const BATCH_MAX: usize = 15;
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
    /// The layout's writer whatever the script overrides: what an override's `super._write` runs.
    plain: Option<Gd<GSSimInputWire>>,
    /// The command's own properties the layout sets, or sets a member of.
    heads: Vec<StringName>,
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
    /// A command class supplies its layout once. The stock Fatal Contact command has its layout here.
    fn of(&self, input: &Obj) -> Kind {
        let Some(own) = input.get_script() else {
            return Kind::default();
        };
        let id = own.instance_id();
        if let Some(kind) = self.known.borrow().get(&id) {
            return kind.clone();
        }
        if let Some((layout, names)) = crate::fc_command::layout(input) {
            let reader = GSSimInputRead::new_gd();
            let writer = GSSimInputWire::new_gd();
            let heads = layout::heads(&names);
            let reader = reader
                .bind()
                .configure(layout.clone(), names.clone())
                .then_some(reader.clone());
            let plain = writer
                .bind()
                .configure(layout, names, own.to_variant(), false)
                .then_some(writer.clone());
            let writer = (crate::fc_command::packs(input) || INPUT.own(input) & WRITE_BODY == 0)
                .then(|| plain.clone())
                .flatten();
            let kind = Kind {
                reader,
                writer,
                plain,
                heads,
            };
            self.known.borrow_mut().insert(id, kind.clone());
            return kind;
        }
        let kind = layout::describe(input, &own, None);
        // What is met while a writer is being proved has no writer yet.
        if !layout::proving() {
            self.known.borrow_mut().insert(id, kind.clone());
        }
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

    fn write_body(&self, input: &mut Obj, writer: &mut Gd<GSSimNetWriter>) {
        let kind = self.of(input);
        let scripted = INPUT.own(input) & WRITE_BODY != 0;
        let native = kind.writer.or(if scripted { None } else { kind.plain });
        if let Some(native) = native
            && write_by(&native, input, writer)
        {
            return;
        }
        if scripted {
            input.call("_write", &[writer.to_variant()]);
        } else {
            godot_error!("GSNetInput requires a layout or a custom writer");
            writer.bind_mut().bits.overflowed = true;
        }
    }

    /// The default `_write`, reached by name or by an override's `super`: the layout, never the script again.
    fn write_layout(&self, input: &mut Obj, writer: &mut Gd<GSSimNetWriter>) {
        if let Some(native) = self.of(input).plain
            && write_by(&native, input, writer)
        {
            return;
        }
        godot_error!("GSNetInput requires a layout or a custom writer");
        writer.bind_mut().bits.overflowed = true;
    }

    fn read_body(&self, input: &mut Obj, reader: &mut Gd<GSSimNetReader>) {
        if let Some(native) = self.of(input).reader {
            reader
                .bind_mut()
                .cursor(|bits| native.bind().body(bits, input));
        } else if INPUT.own(input) & READ_BODY != 0 {
            input.call("_read", &[reader.to_variant()]);
        } else {
            godot_error!("GSNetInput requires a layout or a custom reader");
            reader.bind_mut().exhausted = true;
        }
    }

    fn read_one(&self, input: &mut Obj, reader: &mut Gd<GSSimNetReader>) {
        let (tick, delta) = reader
            .bind_mut()
            .cursor(|r| (r.read_bits(32), r.read_float_range(0., 0.5, 12)));
        input.set("tick", &tick.to_variant());
        input.set("delta", &delta.to_variant());
        self.read_body(input, reader);
    }

    fn write_one(&self, input: &mut Obj, writer: &mut Gd<GSSimNetWriter>) {
        let tick = server_roster::int(input, "tick");
        let delta = input.get("delta").to::<f64>();
        {
            let mut native = writer.bind_mut();
            native.bits.write_bits(tick, 32);
            native.bits.write_float_range(delta, 0., 0.5, 12);
        }
        self.write_body(input, writer);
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
            let delta = input.get("delta").try_to_relaxed::<f64>().unwrap_or(0.0);
            w.write_float_range(delta, 0.0, 0.5, 12);
            let own = self.script_writer()?;
            let mut own = own.try_cast::<GSSimNetWriter>().ok()?;
            self.write_body(&mut input, &mut own);
            let native = own.bind();
            if native.bits.overflowed {
                return None;
            }
            w.write_run(&native.bits.bytes, 0, native.bits.bit_pos as i64);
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

fn write_by(native: &Gd<GSSimInputWire>, input: &mut Obj, writer: &mut Gd<GSSimNetWriter>) -> bool {
    let mut body = Writer::new();
    if !native.bind().write_into(input, &mut body) {
        return false;
    }
    writer
        .bind_mut()
        .bits
        .write_run(&body.bytes, 0, body.bit_pos as i64);
    true
}

static INPUT: Stock = Stock::new(
    "gs_net_input.gd",
    &[
        "round_trip",
        "neutralised",
        "_neutralise",
        "_read",
        "_write",
        "read",
        "write",
        "sanitise",
        "_sanitise",
        "_equals",
    ],
);
const ROUND: u32 = 1;
const NEUTRAL: u32 = 2;
const CLEAR: u32 = 4;
const READ_BODY: u32 = 8;
const WRITE_BODY: u32 = 16;
const READ: u32 = 32;
const WRITE: u32 = 64;
const SANITISE: u32 = 128;
const CLAMP: u32 = 256;

thread_local! {
    static KINDS:Kinds=Kinds::default();
    static MEMBERS:RefCell<HashMap<InstanceId,Vec<StringName>>>=RefCell::default();
}

fn clear(input: &mut Obj) {
    if crate::fc_command::neutralise(input) {
        return;
    }
    if INPUT.own(input) & CLEAR != 0 {
        input.call("_neutralise", &[]);
        return;
    }
    let Some(script) = input.get_script() else {
        return;
    };
    let id = script.instance_id();
    let names = MEMBERS.with(|cache| {
        let mut cache = cache.borrow_mut();
        cache
            .entry(id)
            .or_insert_with(|| {
                input
                    .get_property_list()
                    .iter_shared()
                    .filter_map(|prop| {
                        let usage = prop.get("usage")?.try_to::<i64>().ok()?;
                        let kind = prop.get("type")?.try_to::<i64>().ok()?;
                        if usage & 4096 == 0 || !matches!(kind, 0 | 24) {
                            return None;
                        }
                        // The list names properties with Strings, which a strict read as a StringName refuses.
                        prop.get("name")?.try_to_relaxed::<StringName>().ok()
                    })
                    .collect()
            })
            .clone()
    });
    for name in names {
        if let Ok(mut member) = input.get(&name).try_to::<Obj>()
            && member.has_method("neutralise")
        {
            member.call("neutralise", &[]);
        }
    }
}

pub(crate) fn sanitise(input: &mut Obj, rate: i64) {
    if INPUT.own(input) & SANITISE != 0 {
        input.call("sanitise", &[rate.to_variant()]);
        return;
    }
    if crate::fc_command::sanitise(input, rate) {
        return;
    }
    let delta = input
        .get("delta")
        .to::<f64>()
        .clamp(0.0, 2.0 / rate.max(1) as f64);
    input.set("delta", &delta.to_variant());
    if INPUT.own(input) & CLAMP != 0 {
        input.call("_sanitise", &[]);
    }
}

fn fresh(input: &Obj) -> Option<Obj> {
    object(&input.get_script()?.call("new", &[]))
}

/// `input` as `GSNetInput.write` writes it.
fn written(kinds: &Kinds, input: &mut Obj) -> Option<PackedByteArray> {
    let mut writer = kinds.script_writer()?.try_cast::<GSSimNetWriter>().ok()?;
    let hooks = INPUT.own(input);
    if hooks & WRITE != 0 {
        input.call("write", &[writer.to_variant()]);
    } else {
        kinds.write_one(input, &mut writer);
    }
    Some(PackedByteArray::from(writer.bind().bits.bytes.as_slice()))
}

fn through(kinds: &Kinds, input: &mut Obj, target: &mut Obj) -> Option<()> {
    let hooks = INPUT.own(input);
    let bytes = written(kinds, input)?;
    let mut reader = kinds
        .script_reader(&bytes)?
        .try_cast::<GSSimNetReader>()
        .ok()?;
    if hooks & READ != 0 {
        target.call("read", &[reader.to_variant()]);
    } else {
        kinds.read_one(target, &mut reader);
    }
    Some(())
}

pub(crate) fn round_trip(input: &mut Obj) {
    if INPUT.own(input) & ROUND != 0 {
        input.call("round_trip", &[]);
        return;
    }
    KINDS.with(|kinds| {
        let kind = kinds.of(input);
        if let Some(writer) = kind.writer {
            if crate::fc_command::packs(input) {
                if writer.bind().copy(input.clone(), input.clone()) {
                    return;
                }
            }
            if let Some(fresh) = fresh(input)
                && writer.bind().round_trip(input.clone(), fresh)
            {
                return;
            }
        }
        // By a layout it is read into a new command, as the server reads it; the members held are the caller's.
        if kind.reader.is_some()
            && let Some(mut target) = fresh(input)
        {
            if through(kinds, input, &mut target).is_some() {
                for name in ["tick", "delta"] {
                    input.set(name, &target.get(name));
                }
                for head in &kind.heads {
                    input.set(head, &target.get(head));
                }
            }
            return;
        }
        let mut target = input.clone();
        let _ = through(kinds, input, &mut target);
    });
}

pub(crate) fn neutralised(input: &mut Obj, tick: i64) -> Option<Obj> {
    if INPUT.own(input) & NEUTRAL != 0 {
        return object(&input.call("neutralised", &[tick.to_variant()]));
    }
    let mut new = fresh(input)?;
    KINDS.with(|kinds| {
        if !kinds.copy(input, &new) {
            match kinds.of(input).reader {
                Some(reader) if INPUT.own(input) & READ == 0 => {
                    let bytes = written(kinds, input)?;
                    reader.bind().read_one(bytes, new.clone());
                }
                _ => through(kinds, input, &mut new)?,
            }
        }
        Some(())
    })?;
    new.set("tick", &tick.to_variant());
    clear(&mut new);
    Some(new)
}

#[derive(GodotClass)]
#[class(base=RefCounted,init,tool)]
pub struct GSSimNetInput {
    #[var]
    tick: i64,
    #[var]
    delta: f64,
}

#[godot_api]
impl GSSimNetInput {
    #[func(gd_self)]
    fn stock_layout(this: Gd<Self>) -> PackedFloat64Array {
        crate::fc_command::layout(&this.upcast())
            .map_or_else(PackedFloat64Array::new, |pair| pair.0)
    }

    #[func(gd_self)]
    fn stock_names(this: Gd<Self>) -> PackedStringArray {
        crate::fc_command::layout(&this.upcast()).map_or_else(PackedStringArray::new, |pair| pair.1)
    }

    #[func(gd_self)]
    fn write(this: Gd<Self>, mut writer: Gd<GSSimNetWriter>) {
        KINDS.with(|k| k.write_one(&mut this.upcast(), &mut writer));
    }

    #[func(gd_self)]
    fn read(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        KINDS.with(|k| k.read_one(&mut this.upcast(), &mut reader));
    }

    #[func(gd_self)]
    fn write_body(this: Gd<Self>, mut writer: Gd<GSSimNetWriter>) {
        KINDS.with(|k| k.write_layout(&mut this.upcast(), &mut writer));
    }

    #[func(gd_self)]
    fn read_body(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        KINDS.with(|k| k.read_body(&mut this.upcast(), &mut reader));
    }

    #[func(gd_self)]
    fn round_trip(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "round_trip");
        round_trip(&mut this.upcast());
    }

    #[func(gd_self)]
    fn equals(this: Gd<Self>, other: Option<Obj>) -> bool {
        let Some(other) = other else {
            return false;
        };
        let mut input = this.upcast::<Object>();
        if INPUT.own(&input) & 512 != 0 {
            return input.call("_equals", vslice![other]).booleanize();
        }
        crate::fc_command::equal(&input, &other)
    }
    #[func(gd_self)]
    fn _equals(this: Gd<Self>, other: Option<Obj>) -> bool {
        other.is_some_and(|o| crate::fc_command::equal(&this.upcast(), &o))
    }
    #[func(gd_self)]
    fn neutral_copy(this: Gd<Self>, tick: i64) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "neutralised");
        neutralised(&mut this.upcast(), tick)
    }

    #[func(gd_self)]
    fn neutral_body(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_neutralise");
        clear(&mut this.upcast());
    }

    #[func(gd_self)]
    fn sanitise(this: Gd<Self>, tick_rate: i64) {
        let _entered = crate::stock::entered(&this, "sanitise");
        sanitise(&mut this.upcast(), tick_rate);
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
    object(&held).or_else(|| object(&super::peers::buffer(net, peer)))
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
    pub(crate) fn read(&self, bytes: &PackedByteArray, make: &Callable) -> Vec<Obj> {
        self.kinds.read(bytes, make)
    }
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
        let end = reader
            .get("_end_bits")
            .try_to_relaxed::<i64>()
            .unwrap_or(-1);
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
    fn write(this: Gd<Self>, writer: Gd<Object>, inputs: AnyArray) {
        crate::calls::hit("GSSimNetInputs.write");
        let Ok(mut native) = writer.try_cast::<GSSimNetWriter>() else {
            return;
        };
        let Some(w) = this.bind().kinds.write(&inputs) else {
            native.bind_mut().bits.overflowed = true;
            return;
        };
        native
            .bind_mut()
            .bits
            .write_run(&w.bytes, 0, w.bit_pos as i64);
    }
}
