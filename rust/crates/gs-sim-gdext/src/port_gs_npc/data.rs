//! `GSSimNpcNavData`: `GSNpcNavData`'s point queries, cover choice and pruning, one call each over the document.

use godot::prelude::*;

use crate::navpoints::{self, GSSimNavPoints};

type Obj = Gd<Object>;

/// The document's point index, built when its points changed.
fn index(data: &mut Obj) -> Option<Gd<GSSimNavPoints>> {
    navpoints::ensure(data);
    data.get("_native_points")
        .try_to::<Gd<GSSimNavPoints>>()
        .ok()
}

/// A radius below zero means the document's own.
fn limit(data: &Obj, radius: f64) -> f64 {
    if radius < 0.0 {
        data.get("point_radius").to()
    } else {
        radius
    }
}

pub(crate) fn nearest(data: &mut Obj, p: Vector3, radius: f64) -> i64 {
    let limit = limit(data, radius);
    index(data).map_or(-1, |x| x.bind().nearest(p, limit))
}

/// Brings the area and flag arrays to the point count.
pub(crate) fn normalise(data: &mut Obj) {
    let count = data.get("points").to::<PackedVector3Array>().len();
    for name in ["areas", "flags"] {
        let mut list = data.get(name).to::<PackedInt32Array>();
        if list.len() != count {
            list.resize(count);
            data.set(name, &list.to_variant());
        }
    }
}

/// Adds cut segments to the document's meta, where the walk line tests look for them.
pub(crate) fn remember_cut(data: &mut Obj, cut: &PackedVector3Array) {
    if cut.is_empty() {
        return;
    }
    let mut meta = data.get("meta").to::<VarDictionary>();
    let mut all = meta
        .get("cut_edges")
        .and_then(|v| v.try_to::<PackedVector3Array>().ok())
        .unwrap_or_default();
    all.extend_array(cut);
    meta.set("cut_edges", &all.to_variant());
}

pub(crate) fn forget_index(data: &mut Obj) {
    data.set("_native_points", &Variant::nil());
    data.set("_indexed_count", &(-1_i64).to_variant());
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcNavData {}

#[godot_api]
impl GSSimNpcNavData {
    /// Builds the bucket index now if the points changed.
    #[func]
    fn ensure(mut data: Obj) {
        crate::calls::hit("GSSimNpcNavData.ensure");
        navpoints::ensure(&mut data);
    }

    /// The nearest point to [param p] within [param radius] (below 0: the document's), or -1.
    #[func]
    fn nearest(mut data: Obj, p: Vector3, radius: f64) -> i64 {
        crate::calls::hit("GSSimNpcNavData.nearest");
        nearest(&mut data, p, radius)
    }

    /// The nearest point's position, or [param p] when there is none.
    #[func]
    fn snap(mut data: Obj, p: Vector3, radius: f64) -> Vector3 {
        crate::calls::hit("GSSimNpcNavData.snap");
        let i = nearest(&mut data, p, radius);
        if i < 0 {
            return p;
        }
        data.get("points")
            .to::<PackedVector3Array>()
            .get(i as usize)
            .unwrap_or(p)
    }

    /// The nearest point to each place, leaving out the places with none near.
    #[func]
    fn nearest_each(mut data: Obj, places: PackedVector3Array, radius: f64) -> PackedInt32Array {
        crate::calls::hit("GSSimNpcNavData.nearest_each");
        let limit = limit(&data, radius);
        index(&mut data).map_or_else(PackedInt32Array::new, |x| {
            x.bind().nearest_each(places, limit)
        })
    }

    /// The nearest point [param accept] (`func(index: int) -> bool`) says yes to, or -1. An invalid Callable takes
    /// every point.
    #[func]
    fn nearest_where(mut data: Obj, p: Vector3, radius: f64, accept: Callable) -> i64 {
        crate::calls::hit("GSSimNpcNavData.nearest_where");
        if !accept.is_valid() {
            return nearest(&mut data, p, radius);
        }
        let limit = limit(&data, radius);
        // Copied out before the rule runs: it may query the same document.
        let Some(near) = index(&mut data).map(|x| x.bind().ranked(p, limit)) else {
            return -1;
        };
        near.as_slice()
            .iter()
            .map(|&i| i64::from(i))
            .find(|i| accept.call(&[i.to_variant()]).booleanize())
            .unwrap_or(-1)
    }

    /// Every point within [param radius] of [param p], nearest first.
    #[func]
    fn within(mut data: Obj, p: Vector3, radius: f64) -> PackedInt32Array {
        crate::calls::hit("GSSimNpcNavData.within");
        if radius < 0.0 {
            return PackedInt32Array::new();
        }
        // Capped: the cell range of a radius past this would overflow.
        index(&mut data).map_or_else(PackedInt32Array::new, |x| {
            x.bind().ranked(p, radius.min(1.0e9))
        })
    }

    #[func]
    fn normalise(mut data: Obj) {
        crate::calls::hit("GSSimNpcNavData.normalise");
        normalise(&mut data);
    }

    /// The first edge entry that names no point, or -1.
    #[func]
    fn bad_edge(data: Obj) -> i64 {
        crate::calls::hit("GSSimNpcNavData.bad_edge");
        let count = data.get("points").to::<PackedVector3Array>().len() as i64;
        let edges = data.get("edges").to::<PackedInt32Array>();
        edges
            .as_slice()
            .iter()
            .position(|&e| i64::from(e) < 0 || i64::from(e) >= count)
            .map_or(-1, |i| i as i64)
    }

    /// `GSNpcNavData.prune`: drops the points and edges the two tests refuse and compacts the rest. Returns
    /// (points dropped, edges dropped).
    #[func]
    fn prune(mut data: Obj, point_blocked: Callable, edge_blocked: Callable) -> Vector2i {
        crate::calls::hit("GSSimNpcNavData.prune");
        normalise(&mut data);
        let points = data.get("points").to::<PackedVector3Array>();
        let edges = data.get("edges").to::<PackedInt32Array>();
        let test_point = point_blocked.is_valid();
        let test_edge = edge_blocked.is_valid();
        let keep: Vec<bool> = points
            .as_slice()
            .iter()
            .map(|p| !test_point || !point_blocked.call(&[p.to_variant()]).booleanize())
            .collect();
        let mut kept = Vec::new();
        for pair in edges.as_slice().as_chunks::<2>().0 {
            let (a, b) = (pair[0] as usize, pair[1] as usize);
            if !keep[a] || !keep[b] {
                continue;
            }
            let (from, to) = (points[a], points[b]);
            if !test_edge
                || !edge_blocked
                    .call(&[from.to_variant(), to.to_variant()])
                    .booleanize()
            {
                kept.push([pair[0], pair[1]]);
            }
        }
        super::prune::compact(&mut data, &keep, points.as_slice(), &kept)
    }

    /// The best spot covered from [param threat] near [param near], or -1: facing weighs eight metres of walk.
    #[func]
    fn best_cover(
        data: Obj,
        near: Vector3,
        threat: Vector3,
        max_distance: f64,
        wanted: i64,
        minimum_facing: f64,
    ) -> i64 {
        crate::calls::hit("GSSimNpcNavData.best_cover");
        let spots = data.get("cover_positions").to::<PackedVector3Array>();
        let normals = data.get("cover_normals").to::<PackedVector3Array>();
        let flags = data.get("cover_flags").to::<PackedInt32Array>();
        let max_sq = max_distance * max_distance;
        let mut best = (-1, f64::NEG_INFINITY);
        for (i, ((spot, normal), &flag)) in spots
            .as_slice()
            .iter()
            .zip(normals.as_slice())
            .zip(flags.as_slice())
            .enumerate()
        {
            if wanted != 0 && i64::from(flag) & wanted == 0 {
                continue;
            }
            let walk_sq = f64::from(spot.distance_squared_to(near));
            if walk_sq > max_sq {
                continue;
            }
            let to_threat = threat - *spot;
            if f64::from(to_threat.length_squared()) <= 0.0001 {
                continue;
            }
            let facing = f64::from(normal.dot(to_threat.normalized()));
            if facing < minimum_facing {
                continue;
            }
            let score = facing * 8.0 - walk_sq.sqrt();
            if score > best.1 {
                best = (i as i64, score);
            }
        }
        best.0
    }
}
