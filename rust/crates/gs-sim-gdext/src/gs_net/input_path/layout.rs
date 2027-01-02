//! A command's layout and override checks are made once per script. A derived
//! reader or writer keeps control of the corresponding side of the wire.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use std::cell::Cell;

use super::{GSSimInputRead, GSSimInputWire, GSSimNetReader, GSSimNetWriter, Kind, Obj};
use godot::classes::{RandomNumberGenerator, RefCounted, Script};
use godot::prelude::*;
use gs_sim_snapshot::Writer;

thread_local! {
    static PROVING: Cell<bool> = const { Cell::new(false) };
}

/// Whether a writer is being compared with its script's `_write` now.
pub(super) fn proving() -> bool {
    PROVING.get()
}

/// The command's own properties [param names] sets, or sets a member of.
pub(super) fn heads(names: &PackedStringArray) -> Vec<StringName> {
    let mut heads = Vec::new();
    for name in names.as_slice().iter().filter(|n| !n.is_empty()) {
        let name = name.to_string();
        let head = StringName::from(name.split(':').next().unwrap_or_default());
        if !heads.contains(&head) {
            heads.push(head);
        }
    }
    heads
}

/// A script with a `_write` of its own is written by its layout only where both give the same bits, over [param input]
/// and over commands read from random bytes: a `_write` may clamp or skip what a layout cannot say.
fn proves(
    input: &Obj,
    script: &Gd<Script>,
    reader: &Gd<GSSimInputRead>,
    writer: &Gd<GSSimInputWire>,
) -> bool {
    // An override's `super` comes back here; the command it is proving is not proved inside itself.
    if PROVING.replace(true) {
        return false;
    }
    let same = compare(input, script, reader, writer).is_some();
    PROVING.set(false);
    same
}

fn compare(
    input: &Obj,
    script: &Gd<Script>,
    reader: &Gd<GSSimInputRead>,
    writer: &Gd<GSSimInputWire>,
) -> Option<()> {
    let made = super::script(super::WRITER)?;
    let mut random = RandomNumberGenerator::new_gd();
    random.set_seed(2);
    for sample in 0..17 {
        let mut command = if sample == 0 {
            input.clone()
        } else {
            let command = super::object(&script.clone().upcast::<Object>().call("new", &[]))?;
            let bytes: Vec<u8> = (0..96).map(|_| (random.randi() & 0xff) as u8).collect();
            reader
                .bind()
                .read_into(&PackedByteArray::from(bytes.as_slice()), command.clone());
            command
        };
        let mut native = Writer::new();
        if !writer.bind().write_into(&mut command, &mut native) {
            return None;
        }
        let own = super::object(&made.clone().call("new", &[]))?
            .try_cast::<GSSimNetWriter>()
            .ok()?;
        command.call("_write", &[own.to_variant()]);
        let own = own.bind();
        if own.bits.bit_pos != native.bit_pos || own.bits.bytes != native.bytes {
            return None;
        }
    }
    Some(())
}
fn declared(script: &Gd<Script>, name: &str) -> usize {
    script
        .clone()
        .get_script_method_list()
        .iter_shared()
        .filter(|row| row.get("name").is_some_and(|v| v.stringify() == name))
        .count()
}
fn custom(script: &Gd<Script>, owner: &Gd<Script>, names: &[&str]) -> bool {
    names
        .iter()
        .any(|name| declared(script, name) > declared(owner, name))
}
pub(super) fn describe(input: &Obj, script: &Gd<Script>, mut report: Option<&mut Obj>) -> Kind {
    let mut input = input.clone();
    let layout = input
        .call("_wire_layout", &[])
        .try_to::<PackedFloat64Array>()
        .unwrap_or_default();
    let mut names = input
        .call("_wire_names", &[])
        .try_to::<PackedStringArray>()
        .unwrap_or_default();
    if layout.len() != names.len() * 4 || names.as_slice().iter().any(|n| *n == "ok") {
        godot_error!(
            "GSNetInput: _wire_names() needs one name per _wire_layout() row, none of them named ok."
        );
        names = PackedStringArray::new()
    }
    if let Some(owner) = report.as_deref_mut() {
        owner.set("layout", &layout.to_variant());
        owner.set("names", &names.to_variant());
        let paths = owner.get("_paths");
        let heads = owner.get("_heads");
        for name in names.as_slice() {
            paths.call("append", vslice![NodePath::from(name)]);
            if !name.is_empty() {
                let name = name.to_string();
                let head = StringName::from(name.split(':').next().unwrap_or_default());
                if !heads.call("has", vslice![head]).booleanize() {
                    heads.call("append", vslice![head]);
                }
            }
        }
    }
    if names.is_empty() {
        return Kind::default();
    }
    let mut owner = script.clone();
    while let Some(base) = owner.get_base_script() {
        if custom(&owner, &base, &["_wire_layout"]) {
            break;
        }
        owner = base;
    }
    let reads = !custom(script, &owner, &["read", "_read"]);
    let writes = reads && !custom(script, &owner, &["write", "_write"]);
    if let Some(report) = report.as_deref_mut() {
        report.set("_describes", &reads.to_variant());
        report.set("_may_write", &writes.to_variant());
    }
    if !reads {
        return Kind::default();
    }
    let reader = GSSimInputRead::new_gd();
    if !reader.bind().configure(layout.clone(), names.clone()) {
        return Kind::default();
    }
    let by_row = input.has_method("native_row") && input.has_method("native_targets");
    while let Some(base) = owner.get_base_script() {
        owner = base
    }
    let heads = heads(&names);
    let candidate = GSSimInputWire::new_gd();
    let plain = candidate
        .bind()
        .configure(layout, names, script.to_variant(), by_row)
        .then_some(candidate.clone());
    let writer = plain.clone().filter(|writer| {
        writes
            && (by_row
                || !custom(script, &owner, &["_write"])
                || proves(&input, script, &reader, writer))
    });
    if let Some(report) = report {
        report.set("_reader", &reader.to_variant());
        report.set("_writer", &writer.to_variant());
    }
    Kind {
        reader: Some(reader),
        writer,
        plain,
        heads,
    }
}
fn writer(owner: &Obj) -> Option<Gd<GSSimInputWire>> {
    owner.get("_writer").try_to().ok()
}
#[derive(GodotClass)]
#[class(base=RefCounted,init,tool)]
pub struct GSSimNetInputLayout {
    base: Base<RefCounted>,
}
#[godot_api]
impl GSSimNetInputLayout {
    #[func(gd_self)]
    fn _prepare_layout(this: Gd<Self>, input: Obj, script: Gd<Script>) {
        describe(&input, &script, Some(&mut this.upcast()));
    }
    #[func(gd_self)]
    fn is_native(this: Gd<Self>) -> bool {
        this.upcast::<Object>().get("_reader").booleanize()
    }
    #[func(gd_self)]
    fn writes(this: Gd<Self>) -> bool {
        writer(&this.upcast()).is_some()
    }
    #[func(gd_self)]
    fn describes(this: Gd<Self>) -> bool {
        this.upcast::<Object>().get("_describes").booleanize()
    }
    #[func(gd_self)]
    fn read_one(this: Gd<Self>, bytes: PackedByteArray, input: Obj) {
        if let Ok(reader) = this
            .upcast::<Object>()
            .get("_reader")
            .try_to::<Gd<GSSimInputRead>>()
        {
            reader.bind().read_one(bytes, input);
        }
    }
    #[func(gd_self)]
    fn round_trip(this: Gd<Self>, input: Obj, fresh: Obj) -> bool {
        writer(&this.upcast()).is_some_and(|w| w.bind().round_trip(input, fresh))
    }
    #[func(gd_self)]
    fn copy(this: Gd<Self>, input: Obj, fresh: Obj) -> bool {
        writer(&this.upcast()).is_some_and(|w| w.bind().copy(input, fresh))
    }
    #[func(gd_self)]
    fn adopt(this: Gd<Self>, mut input: Obj, fresh: Obj) {
        for key in ["tick", "delta"] {
            input.set(key, &fresh.get(key))
        }
        for name in this
            .upcast::<Object>()
            .get("_heads")
            .to::<Array<StringName>>()
            .iter_shared()
        {
            input.set(&name, &fresh.get(&name))
        }
    }
    #[func(gd_self)]
    fn read_fields(this: Gd<Self>, mut from: Gd<GSSimNetReader>, mut input: Obj) {
        let owner = this.upcast::<Object>();
        let names = owner.get("names").to::<PackedStringArray>();
        let fields = from
            .bind_mut()
            .read_fields(owner.get("layout").to(), names.clone());
        for name in names.as_slice() {
            if let Some(value) = fields.get(name) {
                input.set_indexed(&NodePath::from(name), &value)
            }
        }
    }
}
