//! The rows of a seat table: `[target, op, source, a, b, c]`, dotted paths, read once.
//!
//! | op | the target gets |
//! | --- | --- |
//! | `copy` | the source |
//! | `clamp` | the integer held between `a` and `b` |
//! | `clampf` | the number held between `a` and `b` |
//! | `offset` | the integer plus `a`, held between `b` and `c` when both are given |
//! | `mask` | the integer's bits `a` |
//! | `ceil` | the number rounded up, held between `a` and `b` |
//! | `float` | the source as a number |
//! | `least` | the number, at least `a` |
//! | `above` | whether the number is over `a` (0 without one) |
//! | `equals` | whether the integer is `a` |
//! | `any` | the source or the path `a` |
//! | `and_not` | the source and not the path `a` |
//! | `pick` | `a` when the source is true, else `b` |
//! | `bits` | whether the integer has any of the bits `a` |
//! | `ask` | the source method's answer, with the argument `a` if there is one; false without its object |
//! | `ask_clamp` | the source method's integer answer held between `a` and `b`; 0 without its object |
//! | `index` | where the source is in the list `a`; 0 when it is not |
//! | `entry` | the entry of the list `a` the integer names, the nearest one for an integer outside it |
//! | `pack` | several integers in one: the source is a list of `[path, shift, most]`, each held between 0 and `most` |
//! | `part` | the integer shifted down by `a`, its bits `b` |
//! | `scaled` | the number times `a`, rounded, held between `b` and `c`; 0 unless the path `d` is true |
//! | `unscaled` | the integer over `a`; `b` when it is not above 0 |
//!
//! A row whose object is null does nothing, except the two that ask a method.

use crate::roster_tick::{field, put};
use godot::builtin::AnyArray;
use godot::prelude::*;
use gs_sim_math::clampf;

type Obj = Gd<Object>;

/// A dotted path: the objects on the way and the last name.
struct Path {
    way: Vec<StringName>,
    last: StringName,
}

impl Path {
    fn read(text: &str) -> Self {
        let mut names: Vec<StringName> = text.split('.').map(StringName::from).collect();
        let last = names.pop().unwrap_or_default();
        Self { way: names, last }
    }

    /// The object the last name belongs to.
    fn holder(&self, root: &Obj) -> Option<Obj> {
        let mut at = root.clone();
        for name in &self.way {
            at = field::<Obj>(&at, name)?;
        }
        Some(at)
    }

    fn value(&self, root: &Obj) -> Option<Variant> {
        Some(self.holder(root)?.get(&self.last))
    }

    fn truth(&self, root: &Obj) -> bool {
        self.value(root).is_some_and(|v| v.booleanize())
    }
}

enum Op {
    Copy,
    Clamp(i64, i64),
    ClampF(f64, f64),
    Offset(i64, i64, i64),
    Mask(i64),
    Ceil(i64, i64),
    Float,
    Least(f64),
    Above(f64),
    Equals(i64),
    Any(Path),
    AndNot(Path),
    Pick(Variant, Variant),
    Bits(i64),
    Ask(Option<Variant>),
    AskClamp(i64, i64),
    Index(Vec<Variant>),
    Entry(Vec<Variant>),
    Pack(Vec<(Path, i64, i64)>),
    Part(i64, i64),
    Scaled {
        by: f64,
        low: i64,
        high: i64,
        gate: Path,
    },
    Unscaled(f64, f64),
}

pub(super) struct Row {
    target: Path,
    source: Path,
    op: Op,
}

/// A number whether the script holds an int, a float or a bool.
pub(super) fn number(v: &Variant) -> f64 {
    v.try_to::<f64>()
        .or_else(|_| v.try_to::<i64>().map(|n| n as f64))
        .or_else(|_| v.try_to::<bool>().map(|b| f64::from(u8::from(b))))
        .unwrap_or(0.0)
}

/// GDScript's `int(...)` of the same.
pub(super) fn whole(v: &Variant) -> i64 {
    v.try_to::<i64>().unwrap_or_else(|_| number(v) as i64)
}

impl Row {
    fn read(row: &AnyArray) -> Option<Self> {
        let text = |i: usize| row.get(i).map(|v| v.stringify().to_string());
        let int = |i: usize| row.get(i).map(|v| whole(&v));
        let float = |i: usize| row.get(i).map(|v| number(&v));
        let list = |i: usize| -> Option<Vec<Variant>> {
            let list = row.get(i)?.try_to::<AnyArray>().ok()?;
            Some(list.iter_shared().collect())
        };
        let (low, high) = (int(3).unwrap_or(0), int(4).unwrap_or(i64::MAX));
        let op = match text(1)?.as_str() {
            "copy" => Op::Copy,
            "clamp" => Op::Clamp(low, high),
            "clampf" => Op::ClampF(float(3)?, float(4)?),
            "offset" => Op::Offset(low, int(4).unwrap_or(i64::MIN), int(5).unwrap_or(i64::MAX)),
            "mask" => Op::Mask(low),
            "ceil" => Op::Ceil(low, high),
            "float" => Op::Float,
            "least" => Op::Least(float(3)?),
            "above" => Op::Above(float(3).unwrap_or(0.0)),
            "equals" => Op::Equals(low),
            "any" => Op::Any(Path::read(&text(3)?)),
            "and_not" => Op::AndNot(Path::read(&text(3)?)),
            "pick" => Op::Pick(row.get(3)?, row.get(4)?),
            "bits" => Op::Bits(low),
            "ask" => Op::Ask(row.get(3)),
            "ask_clamp" => Op::AskClamp(low, high),
            "index" => Op::Index(list(3)?),
            "entry" => Op::Entry(list(3).filter(|l| !l.is_empty())?),
            "pack" => Op::Pack(list(2)?.iter().map(Self::part).collect::<Option<_>>()?),
            "part" => Op::Part(int(3)?, int(4)?),
            "scaled" => Op::Scaled {
                by: float(3)?,
                low: int(4)?,
                high: int(5)?,
                gate: Path::read(&text(6)?),
            },
            "unscaled" => Op::Unscaled(float(3)?, float(4)?),
            _ => return None,
        };
        Some(Self {
            target: Path::read(&text(0)?),
            source: if matches!(op, Op::Pack(_)) {
                Path::read("")
            } else {
                Path::read(&text(2)?)
            },
            op,
        })
    }

    /// One `[path, shift, most]` of a `pack`.
    fn part(v: &Variant) -> Option<(Path, i64, i64)> {
        let part = v.try_to::<AnyArray>().ok()?;
        Some((
            Path::read(&part.get(0)?.stringify().to_string()),
            whole(&part.get(1)?),
            whole(&part.get(2)?),
        ))
    }

    /// A method's answer; `None` without its object.
    fn asked(&self, from: &Obj, with: Option<&Variant>) -> Option<Variant> {
        let mut holder = self.source.holder(from)?;
        if self.source.last == "is_carrying" && with.is_none() {
            static GRAB: crate::stock::Stock =
                crate::stock::Stock::new("gs_grav_gun.gd", &["is_carrying"]);
            if GRAB.extends(&holder) && GRAB.own(&holder) == 0 {
                return Some(holder.get("carried").try_to::<Obj>().is_ok().to_variant());
            }
        }
        Some(match with {
            Some(a) => holder.call(&self.source.last, std::slice::from_ref(a)),
            None => holder.call(&self.source.last, &[]),
        })
    }

    fn answer(&self, from: &Obj) -> Option<Variant> {
        match &self.op {
            Op::Ask(with) => {
                return Some(
                    self.asked(from, with.as_ref())
                        .unwrap_or_else(|| false.to_variant()),
                );
            }
            Op::AskClamp(low, high) => {
                let n = self.asked(from, None).map_or(0, |v| whole(&v));
                return Some(n.max(*low).min(*high).to_variant());
            }
            Op::Pack(parts) => {
                let packed = parts.iter().fold(0i64, |all, (path, shift, most)| {
                    let n = path.value(from).map_or(0, |v| whole(&v));
                    all | n.max(0).min(*most) << shift
                });
                return Some(packed.to_variant());
            }
            _ => {}
        }
        let v = self.source.value(from)?;
        Some(match &self.op {
            Op::Clamp(low, high) => whole(&v).max(*low).min(*high).to_variant(),
            Op::ClampF(low, high) => clampf(number(&v), *low, *high).to_variant(),
            Op::Offset(by, low, high) => (whole(&v) + by).max(*low).min(*high).to_variant(),
            Op::Mask(bits) => (whole(&v) & bits).to_variant(),
            Op::Ceil(low, high) => (number(&v).ceil() as i64).max(*low).min(*high).to_variant(),
            Op::Float => number(&v).to_variant(),
            Op::Least(low) => number(&v).max(*low).to_variant(),
            Op::Above(low) => (number(&v) > *low).to_variant(),
            Op::Equals(n) => (whole(&v) == *n).to_variant(),
            Op::Any(other) => (v.booleanize() || other.truth(from)).to_variant(),
            Op::AndNot(other) => (v.booleanize() && !other.truth(from)).to_variant(),
            Op::Pick(yes, no) => if v.booleanize() { yes } else { no }.clone(),
            Op::Bits(bits) => (whole(&v) & bits != 0).to_variant(),
            Op::Index(list) => {
                let at = list.iter().position(|entry| *entry == v).unwrap_or(0);
                i64::try_from(at).unwrap_or(0).to_variant()
            }
            Op::Entry(list) => {
                let at = usize::try_from(whole(&v)).unwrap_or(0);
                list[at.min(list.len() - 1)].clone()
            }
            Op::Part(shift, bits) => (whole(&v) >> shift & bits).to_variant(),
            Op::Scaled {
                by,
                low,
                high,
                gate,
            } => if gate.truth(from) {
                ((number(&v) * by).round() as i64).max(*low).min(*high)
            } else {
                0
            }
            .to_variant(),
            Op::Unscaled(by, other) => {
                let n = whole(&v);
                let real = if n > 0 { n as f64 / by } else { *other };
                real.to_variant()
            }
            Op::Copy | Op::Ask(_) | Op::AskClamp(..) | Op::Pack(_) => v,
        })
    }

    pub(super) fn run(&self, from: &Obj, to: &Obj) {
        let Some(value) = self.answer(from) else {
            return;
        };
        if let Some(mut holder) = self.target.holder(to) {
            put(&mut holder, &self.target.last, value);
        }
    }
}

/// Every readable row of a table; an unknown op is said out loud once, here, and its row left out.
pub(super) fn table(rows: &AnyArray) -> Vec<Row> {
    rows.iter_shared()
        .filter_map(|v| {
            let row = v.try_to::<AnyArray>().ok()?;
            let read = Row::read(&row);
            if read.is_none() {
                godot_error!("GSSimSeatWire: unreadable row {row:?}");
            }
            read
        })
        .collect()
}
