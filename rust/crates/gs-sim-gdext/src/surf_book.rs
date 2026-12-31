//! A ride book ranks recorded rides ahead of seeds once its target is met. The draw
//! uses the same counter and single-precision weights as GSRandomStream.next_weighted.
use crate::game_frame::obj;
use crate::names::{names, read, read_dict};
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
static BOOK: Stock = Stock::new(
    "gs_bot_ride_book.gd",
    &["ranked", "choose", "recorded_count"],
);
static STREAM: Stock = Stock::new("gs_random_stream.gd", &["next_weighted", "next_unit"]);
names!(Keys { edges = "_edges", config, score, source, top, target, floor_weight });
thread_local! { static KEYS: Keys = Keys::default(); }

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRideBook {
    base: Base<RefCounted>,
}

#[godot_api]
impl GSSimRideBook {
    #[func(gd_self)]
    fn recorded_count(this: Gd<Self>, key: GString) -> i64 {
        let book = this.upcast::<Object>();
        KEYS.with(|k| {
            entries(&book, &key, k)
                .iter()
                .filter(|row| recorded(row, k))
                .count() as i64
        })
    }

    #[func(gd_self)]
    fn ranked(this: Gd<Self>, key: GString) -> VarArray {
        let book = this.upcast::<Object>();
        KEYS.with(|k| {
            ranked(&book, &key, k)
                .into_iter()
                .map(|row| row.to_variant())
                .collect()
        })
    }

    #[func(gd_self)]
    fn choose(this: Gd<Self>, key: GString, rng: Obj) -> VarDictionary {
        draw(&this.upcast(), &key, rng, false)
    }
}

fn entries(book: &Obj, key: &GString, k: &Keys) -> Vec<VarDictionary> {
    let Some(rows) = read_dict(book, &k.edges)
        .get(key)
        .and_then(|v| v.try_to::<VarArray>().ok())
    else {
        return Vec::new();
    };
    rows.iter_shared()
        .filter_map(|row| row.try_to().ok())
        .collect()
}

fn recorded(row: &VarDictionary, k: &Keys) -> bool {
    row.get(&k.source)
        .and_then(|value| value.try_to::<GString>().ok())
        .is_some_and(|value| value == "recorded")
}

fn score(row: &VarDictionary, k: &Keys) -> f64 {
    row.get(&k.score)
        .map_or(0.0, |v| crate::game_frame::float(&v))
}

fn ranked(book: &Obj, key: &GString, k: &Keys) -> Vec<VarDictionary> {
    let mut rows = entries(book, key, k);
    let Some(config) = obj(book, "config") else {
        return rows;
    };
    let count = rows.iter().filter(|row| recorded(row, k)).count() as i64;
    let first = count >= read::<i64>(&config, &k.target);
    rows.sort_by(|a, b| {
        let source = recorded(b, k).cmp(&recorded(a, k));
        if first && !source.is_eq() {
            return source;
        }
        let left = score(a, k);
        let right = score(b, k);
        if godot::global::is_equal_approx(left, right) {
            source
        } else {
            right.total_cmp(&left)
        }
    });
    rows
}

fn draw(book: &Obj, key: &GString, mut rng: Obj, recordings: bool) -> VarDictionary {
    KEYS.with(|k| {
        let Some(config) = obj(book, "config") else {
            return VarDictionary::new();
        };
        let mut rows = ranked(book, key, k);
        if recordings && !rows.iter().any(|row| recorded(row, k)) {
            return VarDictionary::new();
        }
        rows.truncate(read::<i64>(&config, &k.top).max(0) as usize);
        if rows.is_empty() {
            return VarDictionary::new();
        }
        let floor = read::<f64>(&config, &k.floor_weight);
        let weights: Vec<f32> = rows
            .iter()
            .map(|row| (score(row, k).max(0.0) + floor) as f32)
            .collect();
        let total: f64 = weights
            .iter()
            .copied()
            .filter(|w| *w > 0.0)
            .map(f64::from)
            .sum();
        let index = if total <= 0.0 {
            0
        } else if STREAM.own(&rng) != 0 || !STREAM.extends(&rng) {
            let weights = PackedFloat32Array::from(weights.as_slice());
            rng.call("next_weighted", &[weights.to_variant()])
                .try_to::<i64>()
                .unwrap_or(0)
                .max(0) as usize
        } else {
            let mut roll = crate::random::next_unit(&mut rng) * total;
            let mut last = 0;
            for (i, weight) in weights.into_iter().enumerate() {
                if weight <= 0.0 {
                    continue;
                }
                last = i;
                roll -= f64::from(weight);
                if roll <= 0.0 {
                    break;
                }
            }
            last
        };
        rows.get(index)
            .filter(|row| !recordings || recorded(row, k))
            .cloned()
            .unwrap_or_default()
    })
}

pub(crate) fn pick(rides: &mut Obj, edge: i64) -> VarDictionary {
    static RIDES: Stock = Stock::new("fc_surf_rides.gd", &["pick"]);
    if RIDES.own(rides) != 0 || !RIDES.extends(rides) {
        return rides
            .call("pick", &[edge.to_variant()])
            .try_to()
            .unwrap_or_default();
    }
    let Some(key) = rides
        .get("_edge_keys")
        .try_to::<godot::builtin::AnyDictionary>()
        .ok()
        .and_then(|keys| keys.get(edge))
        .and_then(|key| key.try_to::<GString>().ok())
    else {
        return VarDictionary::new();
    };
    let (Some(mut book), Some(rng)) = (obj(rides, "book"), obj(rides, "rng")) else {
        return VarDictionary::new();
    };
    if key.is_empty() {
        return VarDictionary::new();
    }
    if BOOK.own(&book) != 0 || !BOOK.extends(&book) {
        if book
            .call("recorded_count", &[key.to_variant()])
            .try_to::<i64>()
            .unwrap_or_default()
            == 0
        {
            return VarDictionary::new();
        }
        let row = book
            .call("choose", &[key.to_variant(), rng.to_variant()])
            .try_to::<VarDictionary>()
            .unwrap_or_default();
        return KEYS.with(|k| {
            if recorded(&row, k) {
                row
            } else {
                VarDictionary::new()
            }
        });
    }
    draw(&book, &key, rng, true)
}
