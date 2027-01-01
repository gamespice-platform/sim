//! Lifetime rank is computed over the baseline and the just-settled session.
//! The stored session remains a delta and must never include its own baseline.
use super::{GSSimStatTally, tracker};
use crate::{
    game_frame::{float, num, obj},
    stock::Stock,
};
use godot::builtin::AnyArray;
use godot::prelude::*;

type Obj = Gd<Object>;
static RANK: Stock = Stock::new(
    "gs_stats_rank.gd",
    &[
        "publish_lifetime",
        "publish",
        "score",
        "weighted",
        "has_score",
        "qualifies",
        "rating_of",
        "_file",
        "_value",
    ],
);
static VALUES: Stock = Stock::new("gs_stats_values.gd", &["to_dictionary", "merge_from"]);
static DEF: Stock = Stock::new("gs_stats_def.gd", &["merge"]);

fn value(values: &VarDictionary, key: &Variant) -> f64 {
    let name = key.stringify();
    values
        .get(&name)
        .or_else(|| values.get(&StringName::from(&name)))
        .map_or(0., |v| float(&v))
}

fn weighted(rank: &Obj, values: &VarDictionary) -> f64 {
    let mut total = num(rank, "offset");
    let terms = rank.get("terms").to::<AnyArray>();
    for term in terms
        .iter_shared()
        .map(|row| crate::any_dict::element(&row))
    {
        let mut v = value(values, &term.get("stat").unwrap_or_default());
        if let Some(per) = term
            .get("per")
            .filter(|v| !v.is_nil() && !v.stringify().is_empty())
        {
            let by = value(values, &per);
            v = if by == 0. { 0. } else { v / by };
        }
        let mut points = term.get("weight").map_or(0., |n| float(&n)) * v;
        let cap = term.get("cap").map_or(0., |n| float(&n));
        if cap > 0. {
            points = points.clamp(-cap, cap)
        }
        total += points;
    }
    total * num(rank, "scale")
}

fn combine(rank: &Obj, id: &Variant, session: &Obj, schema: Option<Obj>) -> Option<VarDictionary> {
    if !VALUES.extends(session) || VALUES.own(session) != 0 {
        return None;
    }
    let base = rank
        .get("baselines")
        .to::<VarDictionary>()
        .get(id)
        .and_then(|v| v.try_to::<Obj>().ok());
    let mut merged = VarDictionary::new();
    if let Some(base) = base {
        if !VALUES.extends(&base) || VALUES.own(&base) != 0 {
            return None;
        }
        for (key, value) in base.get("values").to::<VarDictionary>().iter_shared() {
            merged.set(&key.stringify(), float(&value));
        }
    }
    for (id, reading) in session.get("values").to::<VarDictionary>().iter_shared() {
        let key = id.stringify();
        let next = float(&reading);
        let previous = merged.get(&key).map(|v| float(&v));
        let kind = if let Some(mut schema) = schema.clone() {
            let Some(def) = tracker::stat(&mut schema, &StringName::from(&key)) else {
                continue;
            };
            if !DEF.extends(&def) || DEF.own(&def) != 0 {
                return None;
            }
            num(&def, "kind") as i64
        } else {
            0
        };
        let total = previous.map_or(next, |old| match kind {
            0 => old + next,
            2 => old.max(next),
            3 => old.min(next),
            _ => next,
        });
        merged.set(&key, total);
    }
    Some(merged)
}

pub(crate) fn publish(
    rank: &mut Obj,
    id: &Variant,
    session: &Obj,
    schema: Option<Obj>,
) -> Option<f64> {
    if !RANK.extends(rank) || RANK.own(rank) != 0 {
        return None;
    }
    let values = combine(rank, id, session, schema)?;
    let score = if rank.get("mode").stringify() == "elo" {
        rank.get("ratings")
            .to::<VarDictionary>()
            .get(id)
            .map_or_else(|| num(rank, "elo_start"), |v| float(&v))
    } else {
        let minimum = rank.get("min_stat");
        if !minimum.stringify().is_empty() && value(&values, &minimum) < num(rank, "min_value") {
            return Some(f64::NAN);
        }
        weighted(rank, &values)
    };
    let callback = rank.get("record_fn").to::<Callable>();
    if callback.is_valid() {
        callback.call(vslice![*id, rank.get("stat_id"), score.round()]);
    }
    Some(score)
}

#[godot_api(secondary)]
impl GSSimStatTally {
    #[func]
    fn weighted_rank(rank: Obj, values: VarDictionary) -> f64 {
        weighted(&rank, &values)
    }
    #[func]
    fn publish_rank(mut rank: Obj, id: Variant, session: Obj, schema: Option<Obj>) -> Variant {
        publish(&mut rank, &id, &session, schema).map_or_else(Variant::nil, |v| v.to_variant())
    }
}
