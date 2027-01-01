//! `GSSimInputRead`: gs-net's `GSNetInput.read_batch` for a command that declares its wire layout.
//! One call reads a packet's ticks, deltas and every command's fields, and sets them on the
//! commands. The script stays the fallback and the specification; the values are the same to the
//! bit, and where reading stopped too.

use std::cell::RefCell;

use godot::prelude::*;
use gs_sim_snapshot::Reader;
use gs_sim_snapshot::fields::{self, Field, FieldValue};

use crate::net_bits::to_variant;

/// The highest tick a batch can hold: `GSNetInput.MAX_TICK`.
pub(crate) const MAX_TICK: i64 = 0xFFFF_FFFF;

/// One command script's layout.
#[derive(Default)]
pub(crate) struct Command {
    pub rows: Vec<Field>,
    pub names: Vec<GString>,
    /// The property each row sets, none for a row that is only read.
    pub paths: Vec<Option<NodePath>>,
}

/// One command as read: its tick, its delta, its fields.
pub(crate) struct Read {
    pub tick: i64,
    delta: f64,
    values: Vec<(usize, FieldValue)>,
}

impl Command {
    /// The rows of a layout with one name per row; none for a layout this library does not know.
    pub fn parse(layout: &PackedFloat64Array, names: &PackedStringArray) -> Option<Command> {
        let rows = fields::parse(layout.as_slice())?;
        if rows.is_empty() || rows.len() != names.len() {
            return None;
        }
        let names = names.to_vec();
        let paths = names
            .iter()
            .map(|n| (!n.is_empty()).then(|| NodePath::from(&n.to_string())))
            .collect();
        Some(Command { rows, names, paths })
    }

    /// Reads a delta and the fields. False when the packet ran out or a count was over its limit.
    pub fn read(&self, r: &mut Reader<'_>, tick: i64) -> (Read, bool) {
        let delta = r.read_float_range(0.0, 0.5, 12);
        let mut values = Vec::with_capacity(self.rows.len());
        let ok = fields::read(r, &self.rows, &mut values);
        (
            Read {
                tick,
                delta,
                values,
            },
            ok,
        )
    }

    pub fn apply(&self, read: Read, input: &mut Gd<Object>) {
        let fc = crate::fc_command::packs(input);
        if fc {
            crate::fc_command::clear_optional(input);
        } else if crate::fc_command::reads_view(input) {
            crate::fc_command::clear_view(input);
        }
        input.set("tick", &read.tick.to_variant());
        input.set("delta", &read.delta.to_variant());
        for (row, value) in read.values {
            if let Some(path) = &self.paths[row] {
                input.set_indexed(path, &to_variant(value, &self.names));
            }
        }
        if fc {
            crate::fc_command::finish_read(input);
        }
    }
}

/// Reads the commands of one script.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimInputRead {
    command: RefCell<Command>,
}

#[godot_api]
impl GSSimInputRead {
    /// Keeps a command's [param layout] (`GSNetReader.read_fields` rows) and the property each row
    /// sets, one of [param names] per row: `move`, `move:yaw` for a member's, empty for none.
    /// False for a layout this library does not know.
    #[func]
    pub(crate) fn configure(&self, layout: PackedFloat64Array, names: PackedStringArray) -> bool {
        crate::calls::hit("GSSimInputRead.configure");
        let Some(command) = Command::parse(&layout, &names) else {
            return false;
        };
        *self.command.borrow_mut() = command;
        true
    }

    /// The [param count] commands of a batch, [param bit_pos] just past its count: the commands
    /// read whole, then where reading stopped and whether it ran out. The first is set on
    /// [param first], each later one on what [param make] returns.
    #[func]
    fn read_batch(
        &self,
        bytes: PackedByteArray,
        bit_pos: i64,
        end_bits: i64,
        count: i64,
        first: Gd<Object>,
        make: Callable,
    ) -> VarArray {
        crate::calls::hit("GSSimInputRead.read_batch");
        let mut r = Reader::at(bytes.as_slice(), bit_pos, end_bits);
        let (read, whole) = self.batch(&mut r, count, first, &make);
        let mut inputs = VarArray::new();
        for input in &read {
            inputs.push(&input.to_variant());
        }
        let mut out = VarArray::new();
        out.push(&inputs.to_variant());
        out.push(&r.bit_pos.to_variant());
        out.push(&(!whole || r.exhausted).to_variant());
        out
    }

    /// `GSNetInput.read` of one command, tick in full, into [param input]. True when it was whole.
    #[func]
    pub(crate) fn read_one(&self, bytes: PackedByteArray, input: Gd<Object>) -> bool {
        crate::calls::hit("GSSimInputRead.read_one");
        self.read_into(&bytes, input)
    }
}

impl GSSimInputRead {
    /// [`GSSimInputRead::read_one`], uncounted.
    pub(crate) fn read_into(&self, bytes: &PackedByteArray, mut input: Gd<Object>) -> bool {
        let command = self.command.borrow();
        let mut r = Reader::at(bytes.as_slice(), 0, -1);
        let tick = r.read_bits(32);
        let (read, ok) = command.read(&mut r, tick);
        command.apply(read, &mut input);
        ok
    }
}

impl GSSimInputRead {
    pub(crate) fn body(&self, r: &mut Reader, input: &mut Gd<Object>) {
        let command = self.command.borrow();
        let mut values = Vec::with_capacity(command.rows.len());
        let ok = fields::read(r, &command.rows, &mut values);
        let read = Read {
            tick: input.get("tick").to(),
            delta: input.get("delta").to(),
            values,
        };
        command.apply(read, input);
        r.exhausted |= !ok;
    }

    /// The `count` commands `r` stands at, `first` and then what `make` returns, and whether none ran out.
    pub(crate) fn batch(
        &self,
        r: &mut Reader<'_>,
        count: i64,
        first: Gd<Object>,
        make: &Callable,
    ) -> (Vec<Gd<Object>>, bool) {
        crate::calls::hit("GSSimInputRead.read_batch");
        let command = self.command.borrow();
        let mut inputs = Vec::new();
        let mut first = Some(first);
        let mut tick = -1;
        for _ in 0..count {
            if tick < 0 {
                tick = r.read_bits(32);
            } else {
                let step = r.read_varint().max(1);
                if step > MAX_TICK - tick {
                    break;
                }
                tick += step;
            }
            let (read, ok) = command.read(r, tick);
            if !ok {
                return (inputs, false);
            }
            let made = first
                .take()
                .or_else(|| make.call(&[]).try_to::<Gd<Object>>().ok());
            let Some(mut input) = made else {
                break;
            };
            command.apply(read, &mut input);
            inputs.push(input);
        }
        (inputs, true)
    }
}
