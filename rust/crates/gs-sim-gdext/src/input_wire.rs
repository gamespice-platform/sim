//! `GSSimInputWire`: the writing half of gs-net's `GSNetInput`. A client rounds every command it
//! predicts through the wire (`round_trip`), a silent player's is copied through it
//! (`neutralised`), and a packet writes its last commands again (`write_batch`): each is one call
//! here, properties read, bits written and read back, properties set. The script stays the
//! fallback and the specification; the bits and values are the same, and what this cannot write is
//! refused with nothing changed.

use std::cell::RefCell;

use godot::builtin::AnyArray;
use godot::prelude::*;
use gs_sim_snapshot::fields::{Field, FieldKind, FieldValue};
use gs_sim_snapshot::fields_write;
use gs_sim_snapshot::fps_command::FpsCommand;
use gs_sim_snapshot::{Reader, Writer};

use crate::input_read::Command;

/// How one command script's fields are written and read.
#[derive(Default)]
struct Wire {
    command: Command,
    /// Whether each row has a property.
    named: Vec<bool>,
    /// The command's own properties the rows set, or set a member of, each once.
    heads: Vec<StringName>,
    /// The command hands its fields over as a shooter's row (`native_row`, `native_targets`). Fatal Contact's own is read
    /// here instead.
    by_row: bool,
    /// The script described; a batch holding another's command is refused.
    script: Variant,
}

/// The kind of value a row's field takes from its property, strictly: a float property behind a
/// whole number is converted by the script in its own way.
fn field_value(field: &Field, value: &Variant) -> Option<FieldValue> {
    Some(match field.kind {
        FieldKind::Bool | FieldKind::Flag => FieldValue::Bool(value.try_to().ok()?),
        FieldKind::Uint | FieldKind::Varint | FieldKind::Svarint => {
            FieldValue::Int(value.try_to().ok()?)
        }
        FieldKind::FloatRange | FieldKind::Float32 | FieldKind::Angle => {
            FieldValue::Float(match value.try_to::<f64>() {
                Ok(v) => v,
                Err(_) => value.try_to::<i64>().ok()? as f64,
            })
        }
        FieldKind::Vec2Range => {
            let v: Vector2 = value.try_to().ok()?;
            FieldValue::Vec2([v.x, v.y])
        }
        FieldKind::Vec3Range | FieldKind::Vec3F32 => {
            let v: Vector3 = value.try_to().ok()?;
            FieldValue::Vec3([v.x, v.y, v.z])
        }
        FieldKind::Quat => {
            let q: Quaternion = value.try_to().ok()?;
            FieldValue::Quat([q.x, q.y, q.z, q.w])
        }
        _ => return None,
    })
}

/// Whether [param command]'s layout has the reticle's row.
fn command_reads_reticle(command: &Command) -> bool {
    command.names.contains(&GString::from("fire:reticle"))
}

impl Wire {
    /// The command's own fields. None for one this cannot write.
    fn fields(&self, w: &mut Writer, input: &mut Gd<Object>) -> Option<()> {
        if crate::fc_command::packs(input) {
            let (row, targets) = crate::fc_command::row(input)?;
            let mut command = FpsCommand::from_row(&row)?;
            command.reticle = Some(crate::shot_aim::reticle_of(&input.get("fire")));
            command.write(w, &targets);
            return (!w.overflowed).then_some(());
        }
        if self.by_row {
            let row: PackedFloat64Array = input.call("native_row", &[]).try_to().ok()?;
            let targets: PackedInt64Array = input.call("native_targets", &[]).try_to().ok()?;
            let mut own = FpsCommand::from_row(row.as_slice())?;
            // The layout reads an offset (`fire:reticle`): the row has none, the command's fire holds it.
            if command_reads_reticle(&self.command) {
                own.reticle = Some(crate::shot_aim::reticle_of(&input.get("fire")));
            }
            own.write(w, targets.as_slice());
            return (!w.overflowed).then_some(());
        }
        let command = &self.command;
        let mut get = |row: usize| {
            // A flag without a property asks for the row behind it, whose kind may be any.
            let value = input.get_indexed(command.paths[row].as_ref()?);
            if row == 5
                && crate::fc_command::shot_lag(input)
                && input
                    .get("move")
                    .try_to::<Gd<Object>>()
                    .is_ok_and(|movement| movement.get("buttons").to::<i64>() == 0)
            {
                return Some(FieldValue::Int(-1));
            }
            let field = field_value(&command.rows[row], &value)?;
            if let FieldValue::Int(n) = field {
                Some(FieldValue::Int(crate::fc_command::bounded_wire(
                    input,
                    &command.names[row],
                    n,
                    command.rows[row].bits,
                )))
            } else {
                Some(field)
            }
        };
        fields_write::write(w, &command.rows, &self.named, &mut get).then_some(())
    }

    /// `GSNetInput.write`: the tick, the delta, the fields.
    fn write(&self, input: &mut Gd<Object>) -> Option<Writer> {
        let mut w = Writer::new();
        w.write_bits(input.get("tick").try_to().ok()?, 32);
        w.write_float_range(input.get("delta").try_to().ok()?, 0.0, 0.5, 12);
        self.fields(&mut w, input)?;
        Some(w)
    }

    /// `input` written, then read into `fresh`.
    fn copy(&self, input: &mut Gd<Object>, fresh: &mut Gd<Object>) -> Option<()> {
        let w = self.write(input)?;
        let mut r = Reader::new(&w.bytes);
        let tick = r.read_bits(32);
        let (read, ok) = self.command.read(&mut r, tick);
        if !ok {
            return None;
        }
        self.command.apply(read, fresh);
        Some(())
    }

    /// `GSNetInput.write_batch` of the last `most` of `inputs`.
    fn batch(&self, inputs: &AnyArray, most: usize) -> Option<Writer> {
        let count = inputs.len().min(most);
        let mut w = Writer::new();
        w.write_bits(count as i64, 4);
        let mut previous = -1;
        for i in inputs.len() - count..inputs.len() {
            let mut input: Gd<Object> = inputs.at(i).try_to().ok()?;
            if input.get("script") != self.script {
                return None;
            }
            let tick: i64 = input.get("tick").try_to().ok()?;
            if previous < 0 {
                w.write_bits(tick, 32);
            } else {
                w.write_varint(tick.wrapping_sub(previous).max(1));
            }
            previous = tick;
            w.write_float_range(input.get("delta").try_to().ok()?, 0.0, 0.5, 12);
            self.fields(&mut w, &mut input)?;
        }
        Some(w)
    }
}

/// Writes the commands of one script.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimInputWire {
    wire: RefCell<Wire>,
}

#[godot_api]
impl GSSimInputWire {
    /// Keeps the [param layout] and [param names] of [param script]'s commands, as
    /// [code]GSSimInputRead.configure[/code] takes them. [param by_row]: the command hands its
    /// fields over with [code]native_row()[/code] and [code]native_targets()[/code], as
    /// [code]GSSimInputBatch.push_command[/code] takes them, in place of a property per row. False
    /// for a layout this library does not know.
    #[func]
    pub(crate) fn configure(
        &self,
        layout: PackedFloat64Array,
        names: PackedStringArray,
        script: Variant,
        by_row: bool,
    ) -> bool {
        crate::calls::hit("GSSimInputWire.configure");
        let Some(command) = Command::parse(&layout, &names) else {
            return false;
        };
        let mut heads: Vec<StringName> = Vec::new();
        for name in command.names.iter().filter(|n| !n.is_empty()) {
            let name = name.to_string();
            let head = StringName::from(name.split(':').next().unwrap_or(""));
            if !heads.contains(&head) {
                heads.push(head);
            }
        }
        let named = command.paths.iter().map(Option::is_some).collect();
        *self.wire.borrow_mut() = Wire {
            command,
            named,
            heads,
            by_row,
            script,
        };
        true
    }

    /// `GSNetInput.write` of [param input]: its bytes, empty for one this cannot write.
    #[func]
    fn write_one(&self, mut input: Gd<Object>) -> PackedByteArray {
        crate::calls::hit("GSSimInputWire.write_one");
        match self.wire.borrow().write(&mut input) {
            Some(w) => PackedByteArray::from(w.bytes.as_slice()),
            None => PackedByteArray::new(),
        }
    }

    /// Reads what [param input] writes into [param fresh], a new command of its script. False,
    /// with neither changed, for one this cannot write.
    #[func]
    pub(crate) fn copy(&self, mut input: Gd<Object>, mut fresh: Gd<Object>) -> bool {
        crate::calls::hit("GSSimInputWire.copy");
        self.wire.borrow().copy(&mut input, &mut fresh).is_some()
    }

    /// [method copy], then gives [param input] what [param fresh] holds: its tick, its delta and
    /// each property the layout sets. The members it held are left as they were, being the
    /// caller's.
    #[func]
    pub(crate) fn round_trip(&self, mut input: Gd<Object>, mut fresh: Gd<Object>) -> bool {
        crate::calls::hit("GSSimInputWire.round_trip");
        let wire = self.wire.borrow();
        if wire.copy(&mut input, &mut fresh).is_none() {
            return false;
        }
        for name in ["tick", "delta"] {
            input.set(name, &fresh.get(name));
        }
        for head in &wire.heads {
            input.set(head, &fresh.get(head));
        }
        true
    }

    /// `GSNetInput.write_batch` of the last [param most] of [param inputs], from bit 0: the bytes
    /// and how many bits they hold. Empty for a command this cannot write or of another script.
    #[func]
    fn write_batch(&self, inputs: AnyArray, most: i64) -> VarArray {
        crate::calls::hit("GSSimInputWire.write_batch");
        let mut out = VarArray::new();
        if let Some(w) = self.wire.borrow().batch(&inputs, most.max(0) as usize) {
            out.push(&PackedByteArray::from(w.bytes.as_slice()).to_variant());
            out.push(&(w.bit_length() as i64).to_variant());
        }
        out
    }
}

impl GSSimInputWire {
    pub(crate) fn write_into(&self, input: &mut Gd<Object>, writer: &mut Writer) -> bool {
        self.wire.borrow().fields(writer, input).is_some()
    }

    /// The last `most` of `inputs` as one batch; none for a command this cannot write or of another script.
    pub(crate) fn batch(&self, inputs: &AnyArray, most: usize) -> Option<Writer> {
        crate::calls::hit("GSSimInputWire.write_batch");
        self.wire.borrow().batch(inputs, most)
    }
}
