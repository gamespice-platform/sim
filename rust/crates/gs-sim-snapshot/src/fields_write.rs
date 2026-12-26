//! The other half of [`crate::fields`]: a message body written by its layout, each field as the
//! `GSNetWriter` method its kind stands for. What a layout cannot say (a list, a constant row, a
//! value its field cannot hold) is refused, and the caller's script writes.

use crate::Writer;
use crate::fields::{Field, FieldKind, FieldValue};

/// Writes `fields` with the values `get` gives, asked for a row with a property (`named`) only.
///
/// A [`FieldKind::Flag`] without a property is set when the first row with one behind it holds
/// zero or more: an absent value is -1. False, with part of the body written, for what cannot be
/// written this way.
pub fn write(
    w: &mut Writer,
    fields: &[Field],
    named: &[bool],
    get: &mut dyn FnMut(usize) -> Option<FieldValue>,
) -> bool {
    write_rows(w, fields, named, get).is_some()
}

fn write_rows(
    w: &mut Writer,
    fields: &[Field],
    named: &[bool],
    get: &mut dyn FnMut(usize) -> Option<FieldValue>,
) -> Option<()> {
    // The `Uint`s written, for the `When`s behind them; a row passed over tests as zero.
    let mut written = vec![0; fields.len()];
    let mut i = 0;
    while i < fields.len() {
        let f = &fields[i];
        let rows = f.bits.max(0) as usize;
        match f.kind {
            FieldKind::Flag => {
                let set = if *named.get(i)? {
                    bool_of(get(i)?)?
                } else {
                    let first = (i + 1..=i + rows).find(|&k| named.get(k) == Some(&true))?;
                    int_of(get(first)?)? >= 0
                };
                w.write_bits(set as i64, 1);
                if !set {
                    i += rows;
                }
            }
            FieldKind::When => {
                if written[i - f.min as usize] & f.max as i64 == 0 {
                    i += rows;
                }
            }
            _ if !*named.get(i)? => return None,
            _ => written[i] = write_one(w, f, get(i)?)?,
        }
        i += 1;
    }
    (!w.overflowed).then_some(())
}

/// Writes one field and gives its whole number, zero for another kind.
fn write_one(w: &mut Writer, f: &Field, value: FieldValue) -> Option<i64> {
    match f.kind {
        FieldKind::Uint => {
            let v = int_of(value)?;
            // Scripts clamp, mask or cut such a value, each its own way.
            if v < 0 || (f.bits < 63 && v >> f.bits.max(0) != 0) {
                return None;
            }
            w.write_bits(v, f.bits);
            return Some(v);
        }
        FieldKind::Bool => w.write_bits(bool_of(value)? as i64, 1),
        FieldKind::Varint => {
            let v = int_of(value)?.checked_sub(f.min as i64)?;
            if v < 0 {
                return None;
            }
            w.write_varint(v);
        }
        FieldKind::Svarint => w.write_svarint(int_of(value)?),
        FieldKind::FloatRange => w.write_float_range(float_of(value)?, f.min, f.max, f.bits),
        FieldKind::Float32 => w.write_float32(float_of(value)?),
        FieldKind::Angle => w.write_angle(float_of(value)?, f.bits),
        FieldKind::Vec2Range => {
            let FieldValue::Vec2(v) = value else {
                return None;
            };
            for axis in v {
                w.write_float_range(axis as f64, f.min, f.max, f.bits);
            }
        }
        FieldKind::Vec3Range => {
            let FieldValue::Vec3(v) = value else {
                return None;
            };
            w.write_vec3_range(v, f.min, f.max, f.bits);
        }
        FieldKind::Vec3F32 => {
            let FieldValue::Vec3(v) = value else {
                return None;
            };
            for axis in v {
                w.write_float32(axis as f64);
            }
        }
        FieldKind::Quat => {
            let FieldValue::Quat(q) = value else {
                return None;
            };
            w.write_quaternion(q, f.bits);
        }
        _ => return None,
    }
    Some(0)
}

fn int_of(value: FieldValue) -> Option<i64> {
    match value {
        FieldValue::Int(v) => Some(v),
        _ => None,
    }
}

fn bool_of(value: FieldValue) -> Option<bool> {
    match value {
        FieldValue::Bool(v) => Some(v),
        _ => None,
    }
}

fn float_of(value: FieldValue) -> Option<f64> {
    match value {
        FieldValue::Float(v) => Some(v),
        FieldValue::Int(v) => Some(v as f64),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Reader;
    use crate::fields::{parse, read};

    /// Every kind this writes, a named flag around another, a `When`, and a flag with no property.
    const LAYOUT: [f64; 64] = [
        0.0, 8.0, 0.0, 0.0, // 0 buttons
        1.0, 0.0, 0.0, 0.0, // 1
        2.0, 0.0, 1.0, 0.0, // 2 varint, one more than sent
        3.0, 0.0, 0.0, 0.0, // 3
        4.0, 9.0, -90.0, 90.0, // 4
        5.0, 0.0, 0.0, 0.0, // 5
        9.0, 12.0, 0.0, 0.0, // 6
        15.0, 10.0, -1.0, 1.0, // 7
        6.0, 11.0, -8.0, 8.0, // 8
        7.0, 0.0, 0.0, 0.0, // 9
        10.0, 9.0, 0.0, 0.0, // 10
        14.0, 1.0, 0.0, 0.0, // 11 flag with a property
        0.0, 6.0, 0.0, 0.0, // 12
        16.0, 1.0, 13.0, 5.0, // 13 when buttons & 5
        0.0, 4.0, 0.0, 0.0, // 14
        14.0, 0.0, 0.0, 0.0, // 15 an empty flag with a property
    ];

    /// Bits of a fixed generator, so every read is some value the layout can hold.
    fn noise(seed: u64) -> Vec<u8> {
        let mut s = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        (0..128)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                (s >> 32) as u8
            })
            .collect()
    }

    #[test]
    fn what_is_read_is_written_back() {
        let fields = parse(&LAYOUT).unwrap();
        let mut named = [true; 16];
        named[13] = false;
        for seed in 1..400 {
            let bytes = noise(seed);
            let mut first = Vec::new();
            assert!(read(&mut Reader::new(&bytes), &fields, &mut first));
            // Written once, a value is on its field's grid and must come back the same.
            let mut w = Writer::new();
            let mut get = |row: usize| first.iter().find(|v| v.0 == row).map(|v| v.1.clone());
            assert!(write(&mut w, &fields, &named, &mut get), "seed {seed}");
            let mut second = Vec::new();
            let mut r = Reader::new(&w.bytes);
            assert!(read(&mut r, &fields, &mut second));
            assert_eq!(r.bit_pos as usize, w.bit_length());
            let rows = |v: &[(usize, FieldValue)]| v.iter().map(|p| p.0).collect::<Vec<_>>();
            assert_eq!(rows(&first), rows(&second));
            for (a, b) in first.iter().zip(&second) {
                // The top step of an angle is a full turn, which is written as no turn.
                if (a.0, &a.1) == (6, &FieldValue::Float(360.0)) {
                    assert_eq!(b.1, FieldValue::Float(0.0), "seed {seed}");
                    continue;
                }
                // A rotation is normalised and a float may be NaN.
                if !matches!(a.0, 5 | 9 | 10) {
                    assert_eq!(a, b, "seed {seed}");
                }
            }
        }
    }

    #[test]
    fn a_flag_without_a_property_is_set_by_the_value_behind_it() {
        let fields = parse(&[14.0, 1.0, 0.0, 0.0, 0.0, 4.0, 0.0, 0.0]).unwrap();
        for (value, bits) in [(-1, 1), (0, 5), (9, 5)] {
            let mut w = Writer::new();
            let mut get = |_: usize| Some(FieldValue::Int(value));
            assert!(write(&mut w, &fields, &[false, true], &mut get));
            assert_eq!(w.bit_length(), bits);
            assert_eq!(w.bytes[0] & 1, (value >= 0) as u8);
        }
    }

    #[test]
    fn what_a_layout_cannot_say_is_refused() {
        let refused = |layout: &[f64], named: &[bool], value: FieldValue| {
            let fields = parse(layout).unwrap();
            let mut get = |_: usize| Some(value.clone());
            !write(&mut Writer::new(), &fields, named, &mut get)
        };
        let uint = [0.0, 4.0, 0.0, 0.0];
        assert!(refused(&uint, &[true], FieldValue::Int(16)));
        assert!(refused(&uint, &[true], FieldValue::Int(-1)));
        assert!(refused(&uint, &[true], FieldValue::Float(1.0)));
        assert!(refused(&uint, &[false], FieldValue::Int(1)));
        assert!(!refused(&uint, &[true], FieldValue::Int(15)));
        let varint = [2.0, 0.0, 1.0, 0.0];
        assert!(refused(&varint, &[true], FieldValue::Int(0)));
        let list = [12.0, 1.0, 0.0, 0.0, 0.0, 4.0, 0.0, 0.0];
        assert!(refused(&list, &[true, false], FieldValue::List(vec![])));
    }
}
