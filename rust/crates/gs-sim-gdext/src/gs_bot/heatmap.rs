//! The demo heatmap's weighted roam list, keyed by the original points and
//! the number of folded episodes. Keep the density grid out of per-bot asks.
use crate::{
    game_frame::{float, num, obj},
    stock::Stock,
};
use godot::prelude::*;
type Obj = Gd<Object>;
fn whole(o: &Obj, key: &str) -> i64 {
    o.get(key).try_to().unwrap_or_default()
}
fn grids(heat: &Obj, label: &GString) -> Vec<VarDictionary> {
    let cells = crate::any_dict::element(&heat.get("_cells"));
    cells
        .iter_shared()
        .filter(|(key, _)| label.is_empty() || key.stringify() == *label)
        .filter_map(|(_, v)| v.try_to::<VarDictionary>().ok())
        .collect()
}

fn weight(heat: &Obj, grids: &[VarDictionary], cell: Vector2i) -> f64 {
    let mut samples = 0;
    let mut episodes = 0;
    let mut weight = 0.;
    for grid in grids {
        let Some(row) = grid.get(cell).and_then(|v| v.try_to::<VarArray>().ok()) else {
            continue;
        };
        weight += float(&row.at(0));
        samples += row.at(1).try_to_relaxed::<i64>().unwrap_or_default();
        episodes += row.at(3).try_to_relaxed::<i64>().unwrap_or_default();
    }
    if samples < whole(heat, "min_count") || episodes < whole(heat, "min_episodes") {
        0.
    } else {
        weight
    }
}

fn top(heat: &Obj, grids: &[VarDictionary], label: &GString) -> f64 {
    let mut cache = crate::any_dict::element(&heat.get("_max_weight"));
    if let Some(value) = cache.get(label) {
        return float(&value);
    }
    let mut best = 0.0f64;
    let mut seen = std::collections::HashSet::new();
    for grid in grids {
        for (cell, _) in grid.iter_shared() {
            if let Ok(cell) = cell.try_to::<Vector2i>()
                && seen.insert((cell.x, cell.y))
            {
                best = best.max(weight(heat, grids, cell));
            }
        }
    }
    cache.set(label, best);
    best
}
fn weighted(
    heat: &Obj,
    points: PackedVector3Array,
    label: GString,
    max_copies: i64,
) -> PackedVector3Array {
    let grids = grids(heat, &label);
    let best = top(heat, &grids, &label);
    let size = num(heat, "cell_size");
    if best <= 0. || max_copies <= 1 || size <= 0. {
        return points;
    }
    let mut out = PackedVector3Array::new();
    for &point in points.as_slice() {
        let cell = Vector2i::new(
            (point.x as f64 / size).floor() as i32,
            (point.z as f64 / size).floor() as i32,
        );
        let copies =
            1 + ((max_copies - 1) as f64 * weight(heat, &grids, cell) / best).round() as i64;
        for _ in 0..copies {
            out.push(point);
        }
    }
    out
}

pub(crate) fn places(stats: &mut Obj, points: Variant) -> Variant {
    static STATS: Stock = Stock::new("fc_demo_stats.gd", &["weight_waypoints"]);
    if !STATS.extends(stats) || STATS.own(stats) != 0 {
        return stats.call("weight_waypoints", &[points]);
    }
    stock_places(stats, points)
}

fn stock_places(stats: &mut Obj, points: Variant) -> Variant {
    static HEAT: Stock = Stock::new(
        "gs_bot_demo_heatmap.gd",
        &[
            "weighted",
            "weight_at",
            "episode_count",
            "_top",
            "_row",
            "_cell_of",
        ],
    );
    let Some(heat) = obj(stats, "heatmap") else {
        return points;
    };
    if !HEAT.extends(&heat) || HEAT.own(&heat) != 0 {
        return heat
            .clone()
            .call("weighted", &[points, GString::new().to_variant()]);
    }
    let count = whole(&heat, "_episodes");
    if count == 0 {
        return points;
    }
    let stamp = godot::global::hash(&points) ^ count.wrapping_mul(7919);
    let mut cache = stats
        .get("_roam_cache")
        .try_to::<VarArray>()
        .unwrap_or_default();
    if cache.len() == 2 && cache.at(0) == stamp.to_variant() {
        return cache.at(1);
    }
    let rows = weighted(
        &heat,
        points.try_to().unwrap_or_default(),
        GString::new(),
        4,
    );
    cache = varray![stamp, &rows];
    stats.set("_roam_cache", &cache.to_variant());
    cache.at(1)
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimDemoHeatmap {}

#[godot_api]
impl GSSimDemoHeatmap {
    #[func]
    fn weight(
        heat: Obj,
        points: PackedVector3Array,
        label: GString,
        max_copies: i64,
    ) -> PackedVector3Array {
        weighted(&heat, points, label, max_copies)
    }
    #[func]
    fn places(mut stats: Obj, points: PackedVector3Array) -> PackedVector3Array {
        stock_places(&mut stats, points.to_variant())
            .try_to()
            .unwrap_or_default()
    }
}
