//! A message body read by a layout: gs-net's `GSNetReader.read_fields`. A layout is rows of
//! `(kind, bits, min, max)`; the caller holds one name per row. Each field is read exactly as the
//! `GSNetReader` method it stands for. Reading is the untrusted side: a list stops at the first
//! read past the end, so a corrupt count costs nothing.

use crate::Reader;

/// Values per layout row.
pub const ROW: usize = 4;

/// One row's kind, by the number `GSNetReader.Field` gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Uint,
    Bool,
    /// `min` is added to the value read.
    Varint,
    Svarint,
    FloatRange,
    Float32,
    Vec3Range,
    Vec3F32,
    /// At most `bits` bytes.
    Str,
    Angle,
    Quat,
    /// Reading stops here, still ok, when fewer than `bits` bits are left.
    Optional,
    /// A varint count (at most `min`, 0 for no limit), then the next `bits` rows for each item.
    List,
    /// The same count, then a key row and a value row for each pair.
    Map,
    /// One bit. Clear: the next `bits` rows were not written and are passed over.
    Flag,
    /// Two `FloatRange`s.
    Vec2Range,
    /// Nothing on the wire: the next `bits` rows were written only if the `Uint` read `min` rows
    /// back shares a bit with `max`, and are passed over otherwise.
    When,
    /// A varint count plus `min` (at most `max`, 0 for no limit), then the next `bits` rows for
    /// each item, its values in order. A `Flag` among them is not one of the values.
    Tuples,
}

/// One layout row.
#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub kind: FieldKind,
    pub bits: i64,
    pub min: f64,
    pub max: f64,
}

/// One value read.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldValue {
    Int(i64),
    Bool(bool),
    Float(f64),
    Vec2([f32; 2]),
    Vec3([f32; 3]),
    Quat([f32; 4]),
    Str(Vec<u8>),
    /// Each item's `(row, value)` pairs.
    List(Vec<Vec<(usize, FieldValue)>>),
    Map(Vec<(FieldValue, FieldValue)>),
    Tuples(Vec<Vec<FieldValue>>),
}

/// The rows of a layout; `None` for an unknown kind, a ragged length, a group that runs past the
/// end or holds another group, a flag whose rows run past the end or cut a group, or a `When` that
/// tests no `Uint` outside a group.
pub fn parse(layout: &[f64]) -> Option<Vec<Field>> {
    use FieldKind::*;
    const KINDS: [FieldKind; 18] = [
        Uint, Bool, Varint, Svarint, FloatRange, Float32, Vec3Range, Vec3F32, Str, Angle, Quat,
        Optional, List, Map, Flag, Vec2Range, When, Tuples,
    ];
    if !layout.len().is_multiple_of(ROW) {
        return None;
    }
    let mut fields = Vec::with_capacity(layout.len() / ROW);
    for row in layout.as_chunks::<ROW>().0 {
        fields.push(Field {
            kind: *KINDS.get(row[0] as usize)?,
            bits: row[1] as i64,
            min: row[2],
            max: row[3],
        });
    }
    // Where the rows of the flags around a row end, innermost last.
    let mut ends = vec![fields.len()];
    for (i, f) in fields.iter().enumerate() {
        while ends.len() > 1 && ends.last() == Some(&i) {
            ends.pop();
        }
        let room = ends[ends.len() - 1] - (i + 1);
        if matches!(f.kind, Flag | When | Tuples) {
            let rows = usize::try_from(f.bits).ok()?;
            if rows > room {
                return None;
            }
            if f.kind == When && !tests_a_uint(&fields, i) {
                return None;
            }
            if f.kind == Tuples
                && (rows == 0
                    || fields[i + 1..i + 1 + rows]
                        .iter()
                        .any(|g| matches!(g.kind, List | Map | Optional | When | Tuples)))
            {
                return None;
            }
            ends.push(i + 1 + rows);
            continue;
        }
        let span = span_of(f);
        if span > room {
            return None;
        }
        if span == 0 {
            if matches!(f.kind, List) {
                return None;
            }
            continue;
        }
        let inner = fields.get(i + 1..i + 1 + span)?;
        if inner
            .iter()
            .any(|g| matches!(g.kind, List | Map | Optional | Flag | When | Tuples))
        {
            return None;
        }
    }
    Some(fields)
}

/// Whether the row the `When` at `at` tests is a `Uint` that is no part of a group.
fn tests_a_uint(fields: &[Field], at: usize) -> bool {
    let back = fields[at].min as usize;
    if back == 0 || back > at || fields[at - back].kind != FieldKind::Uint {
        return false;
    }
    !(0..at - back).any(|g| g + span_of(&fields[g]) >= at - back)
}

/// How many of the rows after `f` belong to it.
fn span_of(f: &Field) -> usize {
    match f.kind {
        FieldKind::List | FieldKind::Tuples => f.bits.max(0) as usize,
        FieldKind::Map => 2,
        _ => 0,
    }
}

fn read_one(r: &mut Reader<'_>, f: &Field) -> FieldValue {
    match f.kind {
        FieldKind::Bool => FieldValue::Bool(r.read_bits(1) == 1),
        FieldKind::Varint => FieldValue::Int(r.read_varint().wrapping_add(f.min as i64)),
        FieldKind::Svarint => FieldValue::Int(r.read_svarint()),
        FieldKind::FloatRange => FieldValue::Float(r.read_float_range(f.min, f.max, f.bits)),
        FieldKind::Float32 => FieldValue::Float(r.read_float32()),
        FieldKind::Vec2Range => {
            let x = r.read_float_range(f.min, f.max, f.bits) as f32;
            let y = r.read_float_range(f.min, f.max, f.bits) as f32;
            FieldValue::Vec2([x, y])
        }
        FieldKind::Vec3Range => FieldValue::Vec3(r.read_vec3_range(f.min, f.max, f.bits)),
        FieldKind::Vec3F32 => {
            let x = r.read_float32() as f32;
            let y = r.read_float32() as f32;
            let z = r.read_float32() as f32;
            FieldValue::Vec3([x, y, z])
        }
        FieldKind::Str => FieldValue::Str(r.read_bytes(f.bits)),
        FieldKind::Angle => FieldValue::Float(r.read_angle(f.bits)),
        FieldKind::Quat => FieldValue::Quat(r.read_quaternion(f.bits)),
        // Groups are read by `read`; `parse` lets none reach here.
        FieldKind::Uint
        | FieldKind::Optional
        | FieldKind::List
        | FieldKind::Map
        | FieldKind::Flag
        | FieldKind::When
        | FieldKind::Tuples => FieldValue::Int(r.read_bits(f.bits)),
    }
}

/// Reads `fields` in order into `(row, value)` pairs. False when the body ended early or a count
/// was over its limit; what was read is then not to be trusted.
pub fn read(r: &mut Reader<'_>, fields: &[Field], out: &mut Vec<(usize, FieldValue)>) -> bool {
    let mut i = 0;
    while i < fields.len() {
        let f = &fields[i];
        let span = span_of(f);
        let inner = i + 1..i + 1 + span;
        match f.kind {
            FieldKind::Optional => {
                if r.exhausted || r.end - r.bit_pos < f.bits {
                    break;
                }
            }
            FieldKind::Flag => {
                let set = r.read_bits(1) == 1;
                out.push((i, FieldValue::Bool(set)));
                if !set {
                    i += f.bits as usize;
                }
            }
            FieldKind::When => {
                let tested = i - f.min as usize;
                // A row passed over tests as zero.
                let value = match out.iter().rev().find(|v| v.0 == tested) {
                    Some((_, FieldValue::Int(value))) => *value,
                    _ => 0,
                };
                if value & f.max as i64 == 0 {
                    i += f.bits as usize;
                }
            }
            FieldKind::Tuples => {
                let written = r.read_varint();
                let limit = f.max as i64;
                let count = match written.checked_add(f.min as i64) {
                    Some(n) if written >= 0 && (limit <= 0 || n <= limit) => n,
                    _ => return false,
                };
                if r.exhausted {
                    return false;
                }
                out.push((i, FieldValue::Tuples(read_tuples(r, &fields[inner], count))));
            }
            FieldKind::List | FieldKind::Map => {
                let count = r.read_varint();
                if r.exhausted || count < 0 || (f.min > 0.0 && count > f.min as i64) {
                    return false;
                }
                let value = if f.kind == FieldKind::List {
                    FieldValue::List(read_list(r, &fields[inner], i + 1, count))
                } else {
                    FieldValue::Map(read_map(r, &fields[inner], count))
                };
                out.push((i, value));
            }
            _ => out.push((i, read_one(r, f))),
        }
        i += 1 + span;
    }
    !r.exhausted
}

fn read_list(
    r: &mut Reader<'_>,
    rows: &[Field],
    first: usize,
    count: i64,
) -> Vec<Vec<(usize, FieldValue)>> {
    let mut items = Vec::new();
    for _ in 0..count {
        let item = rows
            .iter()
            .enumerate()
            .map(|(k, f)| (first + k, read_one(r, f)))
            .collect();
        if r.exhausted {
            break;
        }
        items.push(item);
    }
    items
}

fn read_tuples(r: &mut Reader<'_>, rows: &[Field], count: i64) -> Vec<Vec<FieldValue>> {
    let mut items = Vec::new();
    for _ in 0..count {
        let mut item = Vec::with_capacity(rows.len());
        let mut k = 0;
        while k < rows.len() {
            if rows[k].kind != FieldKind::Flag {
                item.push(read_one(r, &rows[k]));
            } else if r.read_bits(1) == 0 {
                k += rows[k].bits as usize;
            }
            k += 1;
        }
        if r.exhausted {
            break;
        }
        items.push(item);
    }
    items
}

fn read_map(r: &mut Reader<'_>, rows: &[Field], count: i64) -> Vec<(FieldValue, FieldValue)> {
    let mut pairs = Vec::new();
    for _ in 0..count {
        let pair = (read_one(r, &rows[0]), read_one(r, &rows[1]));
        if r.exhausted {
            break;
        }
        pairs.push(pair);
    }
    pairs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Writer;

    const UINT: f64 = 0.0;
    const BOOL: f64 = 1.0;
    const VARINT: f64 = 2.0;
    const SVARINT: f64 = 3.0;
    const VEC3: f64 = 6.0;
    const STR: f64 = 8.0;
    const OPTIONAL: f64 = 11.0;
    const LIST: f64 = 12.0;
    const MAP: f64 = 13.0;
    const FLAG: f64 = 14.0;
    const VEC2: f64 = 15.0;
    const WHEN: f64 = 16.0;
    const TUPLES: f64 = 17.0;

    fn run(bytes: &[u8], layout: &[f64]) -> (bool, Vec<(usize, FieldValue)>, i64) {
        let fields = parse(layout).unwrap();
        let mut r = Reader::at(bytes, 0, -1);
        let mut out = Vec::new();
        let ok = read(&mut r, &fields, &mut out);
        (ok, out, r.bit_pos)
    }

    const HIT: [f64; 28] = [
        VARINT, 0.0, 0.0, 0.0, UINT, 12.0, 0.0, 0.0, VEC3, 20.0, -4096.0, 4096.0, BOOL, 0.0, 0.0,
        0.0, BOOL, 0.0, 0.0, 0.0, OPTIONAL, 8.0, 0.0, 0.0, VARINT, 0.0, -1.0, 0.0,
    ];

    fn hit(shot: Option<i64>) -> Vec<u8> {
        let mut w = Writer::new();
        w.write_varint(300);
        w.write_bits(57, 12);
        w.write_vec3_range([1.0, -2.0, 3.0], -4096.0, 4096.0, 20);
        w.write_bits(1, 1);
        w.write_bits(0, 1);
        if let Some(tick) = shot {
            w.write_varint(tick + 1);
        }
        w.bytes
    }

    #[test]
    fn a_hit_reads_as_its_fields_and_an_old_one_stops_at_the_optional() {
        let (ok, out, _) = run(&hit(Some(1000)), &HIT);
        assert!(ok);
        assert_eq!(out[0], (0, FieldValue::Int(300)));
        assert_eq!(out[1], (1, FieldValue::Int(57)));
        assert_eq!(out[3], (3, FieldValue::Bool(true)));
        assert_eq!(out[5], (6, FieldValue::Int(1000)));
        let (ok, out, _) = run(&hit(None), &HIT);
        assert!(ok);
        assert_eq!(out.len(), 5);
    }

    #[test]
    fn every_truncation_is_refused_without_a_panic() {
        // Ending exactly after the required fields is an old sender's hit, so stop before it.
        for len in 0..hit(None).len() {
            assert!(!run(&hit(None)[..len], &HIT).0, "{len}");
        }
    }

    #[test]
    fn groups_read_their_items_and_refuse_a_corrupt_count() {
        let layout = [
            LIST, 2.0, 512.0, 0.0, VARINT, 0.0, 0.0, 0.0, SVARINT, 0.0, 0.0, 0.0, MAP, 0.0, 0.0,
            0.0, STR, 32.0, 0.0, 0.0, VARINT, 0.0, 0.0, 0.0,
        ];
        let mut w = Writer::new();
        w.write_varint(2);
        for (a, b) in [(1, -5), (2, 6)] {
            w.write_varint(a);
            w.write_svarint(b);
        }
        w.write_varint(1);
        w.write_bytes(b"key");
        w.write_varint(9);
        let (ok, out, pos) = run(&w.bytes, &layout);
        assert!(ok);
        assert_eq!(pos, w.bit_length() as i64);
        assert_eq!(
            out[0].1,
            FieldValue::List(vec![
                vec![(1, FieldValue::Int(1)), (2, FieldValue::Int(-5))],
                vec![(1, FieldValue::Int(2)), (2, FieldValue::Int(6))],
            ])
        );
        assert_eq!(
            out[1],
            (
                3,
                FieldValue::Map(vec![(FieldValue::Str(b"key".to_vec()), FieldValue::Int(9))])
            )
        );
        let mut over = Writer::new();
        over.write_varint(513);
        assert!(!run(&over.bytes, &layout).0);
        let mut huge = Writer::new();
        huge.write_varint(0);
        huge.write_varint(i64::MAX);
        assert!(!run(&huge.bytes, &layout).0);
    }

    #[test]
    fn a_clear_flag_passes_over_its_rows() {
        // A view lag, and inside it a back and a span, as the shooters' commands write them.
        let layout = [
            FLAG, 4.0, 0.0, 0.0, UINT, 9.0, 0.0, 0.0, FLAG, 2.0, 0.0, 0.0, UINT, 5.0, 0.0, 0.0,
            UINT, 6.0, 0.0, 0.0, VEC2, 10.0, -1.0, 1.0,
        ];
        for (lag, view) in [(false, false), (true, false), (true, true)] {
            let mut w = Writer::new();
            let mut rows = vec![0];
            w.write_bits(lag as i64, 1);
            if lag {
                w.write_bits(300, 9);
                w.write_bits(view as i64, 1);
                rows.extend([1, 2]);
                if view {
                    w.write_bits(17, 5);
                    w.write_bits(40, 6);
                    rows.extend([3, 4]);
                }
            }
            w.write_float_range(-1.0, -1.0, 1.0, 10);
            w.write_float_range(1.0, -1.0, 1.0, 10);
            rows.push(5);
            let (ok, out, pos) = run(&w.bytes, &layout);
            assert!(ok);
            assert_eq!(pos, w.bit_length() as i64);
            assert_eq!(out.iter().map(|v| v.0).collect::<Vec<_>>(), rows);
            assert_eq!(out[0].1, FieldValue::Bool(lag));
            assert_eq!(out[out.len() - 1].1, FieldValue::Vec2([-1.0, 1.0]));
        }
    }

    #[test]
    fn a_flag_over_the_end_or_over_part_of_a_group_is_refused() {
        let flag = |rows: f64| [FLAG, rows, 0.0, 0.0];
        let uint = [UINT, 4.0, 0.0, 0.0];
        let list = [LIST, 1.0, 0.0, 0.0];
        assert!(parse(&[flag(1.0), uint].concat()).is_some());
        assert!(parse(&[flag(2.0), uint].concat()).is_none());
        assert!(parse(&[flag(-1.0), uint].concat()).is_none());
        assert!(parse(&[flag(1.0), list, uint].concat()).is_none());
        assert!(parse(&[flag(2.0), list, uint].concat()).is_some());
        assert!(parse(&[flag(1.0), flag(1.0), uint].concat()).is_none());
        assert!(parse(&[list, flag(0.0)].concat()).is_none());
        assert!(parse(&[flag(0.0), flag(1.0), uint].concat()).is_some());
    }

    #[test]
    fn rows_behind_a_when_are_read_only_with_its_bits_set() {
        let layout = [
            UINT, 13.0, 0.0, 0.0, BOOL, 0.0, 0.0, 0.0, WHEN, 1.0, 2.0, 5.0, UINT, 6.0, 0.0, 0.0,
            UINT, 3.0, 0.0, 0.0,
        ];
        for (buttons, sent) in [(0, false), (2, false), (1, true), (4, true), (7, true)] {
            let mut w = Writer::new();
            w.write_bits(buttons, 13);
            w.write_bits(1, 1);
            if sent {
                w.write_bits(33, 6);
            }
            w.write_bits(5, 3);
            let (ok, out, pos) = run(&w.bytes, &layout);
            assert!(ok);
            assert_eq!(pos, w.bit_length() as i64);
            let rows = out.iter().map(|v| v.0).collect::<Vec<_>>();
            assert_eq!(
                rows,
                if sent {
                    vec![0, 1, 3, 4]
                } else {
                    vec![0, 1, 4]
                }
            );
            assert_eq!(out[out.len() - 1].1, FieldValue::Int(5));
        }
        // The tested row passed over by a clear flag counts as zero.
        let behind = [
            FLAG, 1.0, 0.0, 0.0, UINT, 4.0, 0.0, 0.0, WHEN, 1.0, 1.0, 15.0, UINT, 4.0, 0.0, 0.0,
        ];
        assert_eq!(run(&[0], &behind).1.len(), 1);
    }

    /// A shooter's targets: id, back, span, and an ease behind a flag.
    const TARGETS: [f64; 32] = [
        TUPLES, 7.0, 1.0, 0.0, VARINT, 0.0, 0.0, 0.0, VARINT, 0.0, 0.0, 0.0, VARINT, 0.0, 0.0, 0.0,
        FLAG, 3.0, 0.0, 0.0, SVARINT, 0.0, 0.0, 0.0, SVARINT, 0.0, 0.0, 0.0, SVARINT, 0.0, 0.0,
        0.0,
    ];

    #[test]
    fn tuples_hold_each_items_values_without_its_flags() {
        let mut w = Writer::new();
        w.write_varint(1);
        for v in [7, 12, 8] {
            w.write_varint(v);
        }
        w.write_bits(0, 1);
        for v in [9, 14, 300] {
            w.write_varint(v);
        }
        w.write_bits(1, 1);
        for v in [120, -3, -387] {
            w.write_svarint(v);
        }
        let ints = |v: &[i64]| v.iter().map(|n| FieldValue::Int(*n)).collect::<Vec<_>>();
        let (ok, out, pos) = run(&w.bytes, &TARGETS);
        assert!(ok);
        assert_eq!(pos, w.bit_length() as i64);
        let items = vec![ints(&[7, 12, 8]), ints(&[9, 14, 300, 120, -3, -387])];
        assert_eq!(out, vec![(0, FieldValue::Tuples(items))]);
        for len in 0..w.bytes.len() {
            assert!(!run(&w.bytes[..len], &TARGETS).0, "{len}");
        }
        for count in [i64::MAX, i64::MAX - 1, -1, -2, 1000] {
            let mut forged = Writer::new();
            forged.write_varint(count);
            assert!(!run(&forged.bytes, &TARGETS).0, "{count}");
        }
        let mut limited = TARGETS;
        limited[3] = 1.0;
        assert!(!run(&w.bytes, &limited).0);
    }

    #[test]
    fn a_when_without_a_uint_and_tuples_holding_a_group_are_refused() {
        let when = |rows: f64, back: f64| [WHEN, rows, back, 1.0];
        let tuples = |rows: f64| [TUPLES, rows, 0.0, 0.0];
        let flag = |rows: f64| [FLAG, rows, 0.0, 0.0];
        let uint = [UINT, 4.0, 0.0, 0.0];
        let list = [LIST, 1.0, 0.0, 0.0];
        assert!(parse(&[uint, when(1.0, 1.0), uint].concat()).is_some());
        assert!(parse(&[uint, when(2.0, 1.0), uint].concat()).is_none());
        assert!(parse(&[uint, when(1.0, 0.0), uint].concat()).is_none());
        assert!(parse(&[uint, when(1.0, 2.0), uint].concat()).is_none());
        assert!(parse(&[flag(0.0), when(1.0, 1.0), uint].concat()).is_none());
        assert!(parse(&[list, uint, when(1.0, 1.0), uint].concat()).is_none());
        assert!(parse(&[tuples(0.0), uint].concat()).is_none());
        assert!(parse(&[tuples(2.0), uint].concat()).is_none());
        assert!(parse(&[tuples(2.0), flag(1.0), uint].concat()).is_some());
        assert!(parse(&[tuples(1.0), flag(1.0), uint].concat()).is_none());
        assert!(parse(&[tuples(2.0), list, uint].concat()).is_none());
        assert!(parse(&[uint, tuples(2.0), when(0.0, 1.0), uint].concat()).is_none());
    }

    #[test]
    fn a_bad_layout_is_refused() {
        assert!(parse(&[0.0, 1.0]).is_none());
        assert!(parse(&[99.0, 1.0, 0.0, 0.0]).is_none());
        assert!(parse(&[LIST, 2.0, 0.0, 0.0, VARINT, 0.0, 0.0, 0.0]).is_none());
    }
}
