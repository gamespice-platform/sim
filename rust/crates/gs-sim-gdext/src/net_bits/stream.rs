//! The stock wire classes share the snapshot codec. A reader borrows its packet for each
//! operation. A writer owns its bytes through the entire message, including nested frames.
// scripts read these properties by their underscore names
#![allow(non_snake_case)]
use godot::prelude::*;
use gs_sim_snapshot::{MAX_BYTES, Reader, Writer};

pub(crate) fn bits_for_step(min: f64, max: f64, step: f64) -> i64 {
    if step <= 0.0 || max <= min {
        return 32;
    }
    let gaps = ((max - min) / step).ceil() as u64;
    i64::from((u64::BITS - gaps.leading_zeros()).clamp(1, 32))
}

pub(crate) fn write_text(writer: &mut Writer, bytes: &str, max_bytes: i64) {
    let mut len = bytes.len().min(max_bytes.max(0) as usize);
    while !bytes.is_char_boundary(len) {
        len -= 1;
    }
    writer.write_bytes(&bytes.as_bytes()[..len]);
}

fn valid_width(bits: i64) -> bool {
    if !(1..=64).contains(&bits) {
        godot_error!("GSNet wire width must be 1..64, got {bits}");
        return false;
    }
    true
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNetReader {
    #[var]
    pub(crate) _bytes: PackedByteArray,
    #[var]
    pub(crate) _bit_pos: i64,
    #[var]
    #[init(val = -1)]
    pub(crate) _end_bits: i64,
    #[var]
    pub(crate) exhausted: bool,
}

impl GSSimNetReader {
    pub(crate) fn cursor<T>(&mut self, read: impl FnOnce(&mut Reader) -> T) -> T {
        let mut cursor = Reader::at(self._bytes.as_slice(), self._bit_pos, self._end_bits);
        cursor.exhausted = self.exhausted;
        let out = read(&mut cursor);
        self._bit_pos = cursor.bit_pos.max(self._bit_pos);
        self.exhausted = cursor.exhausted;
        out
    }

    fn end(&self) -> i64 {
        let full = self._bytes.len() as i64 * 8;
        if self._end_bits < 0 {
            full
        } else {
            self._end_bits.min(full)
        }
    }
}

#[godot_api]
impl GSSimNetReader {
    #[func]
    fn limit_bits(&mut self, bits: i64) {
        self._end_bits = bits.clamp(0, self._bytes.len() as i64 * 8);
    }

    #[func]
    fn bit_position(&self) -> i64 {
        self._bit_pos
    }

    #[func]
    fn bits_remaining(&self) -> i64 {
        self.end().saturating_sub(self._bit_pos).max(0)
    }

    #[func]
    fn bytes_remaining(&self) -> i64 {
        self.bits_remaining() >> 3
    }

    #[func]
    fn has_more(&self) -> bool {
        self.bits_remaining() > 0
    }

    #[func]
    fn at_end(&self) -> bool {
        self.bits_remaining() < 8
    }

    #[func]
    fn ok(&self) -> bool {
        !self.exhausted
    }

    #[func]
    fn seek_bits(&mut self, position: i64) {
        self._bit_pos = position.clamp(0, self.end());
    }

    #[func]
    fn reset(&mut self) {
        self._bit_pos = 0;
        self.exhausted = false;
    }

    #[func]
    fn align(&mut self) {
        self._bit_pos = self._bit_pos.saturating_add(7) & !7;
    }

    #[func]
    fn read_bits(&mut self, bits: i64) -> i64 {
        if !valid_width(bits) {
            return 0;
        }
        self.cursor(|r| r.read_bits(bits))
    }

    #[func]
    fn read_bool(&mut self) -> bool {
        self.read_bits(1) == 1
    }

    #[func]
    fn read_uint(&mut self, #[opt(default = 32)] bits: i64) -> i64 {
        self.read_bits(bits)
    }

    #[func]
    fn read_int(&mut self, #[opt(default = 32)] bits: i64) -> i64 {
        if !valid_width(bits) {
            return 0;
        }
        self.cursor(|r| r.read_int(bits))
    }

    #[func]
    fn read_varint(&mut self) -> i64 {
        self.cursor(|r| r.read_varint())
    }

    #[func]
    fn read_svarint(&mut self) -> i64 {
        self.cursor(|r| r.read_svarint())
    }

    #[func]
    fn read_float_range(&mut self, min_value: f64, max_value: f64, bits: i64) -> f64 {
        if max_value <= min_value {
            godot_error!("GSNetReader.read_float_range: max must exceed min");
            return min_value;
        }
        if !valid_width(bits) {
            return min_value;
        }
        self.cursor(|r| r.read_float_range(min_value, max_value, bits))
    }

    #[func]
    fn read_float_step(&mut self, min_value: f64, max_value: f64, step: f64) -> f64 {
        self.read_float_range(
            min_value,
            max_value,
            bits_for_step(min_value, max_value, step),
        )
    }

    #[func]
    fn read_angle(&mut self, #[opt(default = 9)] bits: i64) -> f64 {
        if !valid_width(bits) {
            return 0.0;
        }
        self.cursor(|r| r.read_angle(bits))
    }

    #[func]
    fn read_float32(&mut self) -> f64 {
        self.cursor(|r| r.read_float32())
    }

    #[func]
    fn read_vector2_range(&mut self, min_value: f64, max_value: f64, bits: i64) -> Vector2 {
        Vector2::new(
            self.read_float_range(min_value, max_value, bits) as f32,
            self.read_float_range(min_value, max_value, bits) as f32,
        )
    }

    #[func]
    fn read_vector3_range(&mut self, min_value: f64, max_value: f64, bits: i64) -> Vector3 {
        if !valid_width(bits) {
            return Vector3::ZERO;
        }
        let [x, y, z] = self.cursor(|r| r.read_vec3_range(min_value, max_value, bits));
        Vector3::new(x, y, z)
    }

    #[func]
    fn read_vector3_step(&mut self, min_value: f64, max_value: f64, step: f64) -> Vector3 {
        self.read_vector3_range(
            min_value,
            max_value,
            bits_for_step(min_value, max_value, step),
        )
    }

    #[func]
    fn read_direction(&mut self, #[opt(default = 12)] bits: i64) -> Vector3 {
        if !valid_width(bits) {
            return Vector3::UP;
        }
        let [x, y, z] = self.cursor(|r| r.read_direction(bits));
        Vector3::new(x, y, z)
    }

    #[func]
    fn read_quaternion(&mut self, #[opt(default = 9)] bits: i64) -> Quaternion {
        if !valid_width(bits) {
            return Quaternion::IDENTITY;
        }
        let [x, y, z, w] = self.cursor(|r| r.read_quaternion(bits));
        Quaternion::new(x, y, z, w)
    }

    #[func]
    fn read_transform(
        &mut self,
        min_value: f64,
        max_value: f64,
        #[opt(default = 16)] position_bits: i64,
        #[opt(default = 9)] rotation_bits: i64,
    ) -> Transform3D {
        let origin = self.read_vector3_range(min_value, max_value, position_bits);
        Transform3D::new(
            Basis::from_quaternion(self.read_quaternion(rotation_bits)),
            origin,
        )
    }

    #[func]
    fn read_bytes(&mut self, #[opt(default = 1048576)] max_bytes: i64) -> PackedByteArray {
        PackedByteArray::from(self.cursor(|r| r.read_bytes(max_bytes)))
    }

    #[func]
    fn read_string(&mut self, #[opt(default = 1024)] max_bytes: i64) -> GString {
        self.read_bytes(max_bytes).get_string_from_utf8()
    }

    #[func]
    pub(crate) fn read_fields(
        &mut self,
        layout: PackedFloat64Array,
        names: PackedStringArray,
    ) -> VarDictionary {
        let mut refused = VarDictionary::new();
        refused.set("ok", false);
        if self.exhausted {
            return refused;
        }
        let mut values = self.cursor(|r| super::unpack(r, &layout, &names));
        if values.is_empty() {
            godot_error!(
                "GSNetReader.read_fields: invalid layout ({} rows, {} names)",
                layout.len() >> 2,
                names.len()
            );
            self.exhausted = true;
            return refused;
        }
        self.exhausted = !values.get("ok").is_some_and(|v| v.booleanize());
        values.remove("bit_pos");
        values
    }

    #[func(gd_self)]
    fn take_body(this: Gd<Self>, bits: i64) -> Option<Gd<Object>> {
        crate::net_say::take_bits(&mut this.upcast(), bits)
            .try_to()
            .ok()
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNetWriter {
    pub(crate) bits: Writer,
    #[var(get = is_overflowed, no_set)]
    #[allow(dead_code)] // Scripts read the property; its getter answers from `bits`.
    overflowed: bool,
    #[var(get = bit_length, no_set)]
    _bit_pos: i64,
}

#[godot_api]
impl GSSimNetWriter {
    #[func]
    fn is_overflowed(&self) -> bool {
        self.bits.overflowed
    }

    #[func]
    fn bit_length(&self) -> i64 {
        self.bits.bit_pos as i64
    }

    #[func]
    fn byte_length(&self) -> i64 {
        self.bits.bytes.len() as i64
    }

    #[func]
    fn to_bytes(&self) -> PackedByteArray {
        PackedByteArray::from(self.bits.bytes.as_slice())
    }

    #[func]
    fn reset(&mut self) {
        self.bits.reset();
    }

    #[func]
    fn align(&mut self) {
        self.bits.align();
    }

    #[func]
    fn write_bits(&mut self, value: i64, bits: i64) {
        if valid_width(bits) {
            self.bits.write_bits(value, bits);
        }
    }

    #[func]
    fn write_bool(&mut self, value: bool) {
        self.bits.write_bits(i64::from(value), 1);
    }

    #[func]
    fn write_uint(&mut self, value: i64, #[opt(default = 32)] bits: i64) {
        self.write_bits(value, bits);
    }

    #[func]
    fn write_int(&mut self, value: i64, #[opt(default = 32)] bits: i64) {
        self.write_bits(value, bits);
    }

    #[func]
    fn write_varint(&mut self, value: i64) {
        if value < 0 {
            godot_error!("GSNetWriter.write_varint: negative value; use write_svarint");
        }
        self.bits.write_varint(value);
    }

    #[func]
    fn write_svarint(&mut self, value: i64) {
        self.bits.write_svarint(value);
    }

    #[func]
    fn write_float_range(&mut self, value: f64, min_value: f64, max_value: f64, bits: i64) {
        if max_value <= min_value {
            godot_error!("GSNetWriter.write_float_range: max must exceed min");
        }
        if valid_width(bits) {
            self.bits
                .write_float_range(value, min_value, max_value, bits);
        }
    }

    #[func]
    fn write_float_step(&mut self, value: f64, min_value: f64, max_value: f64, step: f64) {
        self.write_float_range(
            value,
            min_value,
            max_value,
            bits_for_step(min_value, max_value, step),
        );
    }

    #[func]
    fn write_angle(&mut self, degrees: f64, #[opt(default = 9)] bits: i64) {
        if valid_width(bits) {
            self.bits.write_angle(degrees, bits);
        }
    }

    #[func]
    fn write_float32(&mut self, value: f64) {
        self.bits.write_float32(value);
    }

    #[func]
    fn write_vector2_range(&mut self, value: Vector2, min_value: f64, max_value: f64, bits: i64) {
        self.write_float_range(value.x as f64, min_value, max_value, bits);
        self.write_float_range(value.y as f64, min_value, max_value, bits);
    }

    #[func]
    fn write_vector3_range(&mut self, value: Vector3, min_value: f64, max_value: f64, bits: i64) {
        if valid_width(bits) {
            self.bits
                .write_vec3_range([value.x, value.y, value.z], min_value, max_value, bits);
        }
    }

    #[func]
    fn write_vector3_step(&mut self, value: Vector3, min_value: f64, max_value: f64, step: f64) {
        self.write_vector3_range(
            value,
            min_value,
            max_value,
            bits_for_step(min_value, max_value, step),
        );
    }

    #[func]
    fn write_direction(&mut self, direction: Vector3, #[opt(default = 12)] bits: i64) {
        if valid_width(bits) {
            self.bits
                .write_direction([direction.x, direction.y, direction.z], bits);
        }
    }

    #[func]
    fn write_quaternion(&mut self, rotation: Quaternion, #[opt(default = 9)] bits: i64) {
        if valid_width(bits) {
            self.bits
                .write_quaternion([rotation.x, rotation.y, rotation.z, rotation.w], bits);
        }
    }

    #[func]
    fn write_transform(
        &mut self,
        transform: Transform3D,
        min_value: f64,
        max_value: f64,
        #[opt(default = 16)] position_bits: i64,
        #[opt(default = 9)] rotation_bits: i64,
    ) {
        self.write_vector3_range(transform.origin, min_value, max_value, position_bits);
        // The engine's get_rotation_quaternion: scale removed, a mirrored basis turned right way round.
        let mut turn = transform.basis.orthonormalized();
        if turn.determinant() < 0.0 {
            turn = Basis::from_cols(-turn.col_a(), -turn.col_b(), -turn.col_c());
        }
        self.write_quaternion(turn.get_quaternion(), rotation_bits);
    }

    #[func]
    fn write_bytes(&mut self, data: PackedByteArray) {
        self.bits.write_bytes(data.as_slice());
    }

    #[func]
    fn write_aligned_bytes(&mut self, data: PackedByteArray) {
        self.bits.align();
        self.bits.append_aligned(data.as_slice());
    }

    #[func]
    fn write_bit_run(&mut self, data: PackedByteArray, from_bit: i64, to_bit: i64) {
        if to_bit <= from_bit {
            return;
        }
        if from_bit < 0 || from_bit & 7 != self.bit_length() & 7 || to_bit > data.len() as i64 * 8 {
            godot_error!("GSNetWriter.write_bit_run: invalid source interval or alignment");
            return;
        }
        self.bits
            .write_run(data.as_slice(), from_bit, to_bit - from_bit);
    }

    #[func]
    fn write_shifted_run(&mut self, data: PackedByteArray, bits: i64) {
        if bits <= 0 {
            return;
        }
        if bits > data.len() as i64 * 8 {
            godot_error!(
                "GSNetWriter.write_shifted_run: {bits} bits from {} bytes",
                data.len()
            );
            return;
        }
        self.bits.write_run(data.as_slice(), 0, bits);
    }

    #[func]
    fn write_string(&mut self, value: GString, #[opt(default = 1024)] max_bytes: i64) {
        write_text(&mut self.bits, &value.to_string(), max_bytes);
    }

    #[func]
    fn bits_for_step(min_value: f64, max_value: f64, step: f64) -> i64 {
        bits_for_step(min_value, max_value, step)
    }

    #[func]
    fn reserve(&mut self, reserve_bytes: i64) {
        self.bits
            .bytes
            .reserve(reserve_bytes.clamp(0, MAX_BYTES as i64) as usize);
    }
}
