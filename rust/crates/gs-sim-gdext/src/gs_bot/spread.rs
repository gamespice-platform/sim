//! Deterministic, farthest-point waypoint picks for the baked mesh.
use super::navigation;
use crate::random::{mix, unit_at};
use godot::prelude::*;
type Obj = Gd<Object>;

pub(crate) fn roam(nav: &Obj) -> PackedVector3Array {
    let hash = b"roam".iter().fold(0xcbf29ce484222325u64, |v, b| {
        (v ^ u64::from(*b)).wrapping_mul(1099511628211)
    });
    let key = mix(7919 ^ hash);
    let mut counter = 0;
    spread(nav, 24, 6., || {
        let draw = unit_at(key, counter);
        counter += 1;
        draw
    })
}

pub(super) fn spread(
    nav: &Obj,
    count: usize,
    min_gap: f32,
    mut draw: impl FnMut() -> f64,
) -> PackedVector3Array {
    let mut out = PackedVector3Array::new();
    let Some(mesh) = navigation::mesh(nav) else {
        return out;
    };
    let area = crate::game_frame::num(nav, "_total_area");
    let areas = nav
        .get("_areas")
        .try_to::<PackedFloat32Array>()
        .unwrap_or_default();
    if count == 0
        || area <= 0.
        || areas.is_empty()
        || !navigation::map(nav).is_some_and(|map| map.is_valid())
    {
        return out;
    }
    let vertices = mesh.get_vertices();
    // the main island is the only one drawn from, so the islands are found first when no join has yet
    if nav
        .get("_island_of")
        .try_to::<PackedInt32Array>()
        .is_ok_and(|islands| islands.is_empty())
    {
        nav.clone().call("islands", &[]);
    }
    let index = navigation::index(nav);
    let islands = nav
        .get("_island_of")
        .try_to::<PackedInt32Array>()
        .unwrap_or_default();
    let mut candidates = Vec::with_capacity(count * 8);
    for _ in 0..count * 8 {
        let pick = draw() * area;
        let polygon = areas
            .as_slice()
            .partition_point(|&a| (a as f64) < pick)
            .min(areas.len() - 1);
        let poly = mesh.get_polygon(polygon as i32);
        if poly.len() < 3 {
            continue;
        }
        // drawn for a triangle too: the script's stream moves on whatever the range
        let fan = 1 + (draw() * (poly.len() - 2) as f64) as usize;
        let a = vertices[poly[0] as usize];
        let b = vertices[poly[fan] as usize];
        let c = vertices[poly[fan + 1] as usize];
        let (mut u, mut v) = (draw(), draw());
        if u + v > 1. {
            u = 1. - u;
            v = 1. - v;
        }
        let at = a + (b - a) * u as f32 + (c - a) * v as f32;
        if !islands.is_empty() {
            let poly = index
                .as_ref()
                .map_or(polygon as i64, |index| index.bind().polygon_at(at, 0.6));
            if islands.get(poly as usize) != Some(0) {
                continue;
            }
        }
        candidates.push(at);
    }
    if candidates.is_empty() {
        return out;
    }
    let mut gaps = vec![f32::INFINITY; candidates.len()];
    let mut next = 0;
    while out.len() < count {
        let chosen = candidates[next];
        out.push(chosen);
        let mut far = -1.;
        for (i, at) in candidates.iter().enumerate() {
            gaps[i] = gaps[i].min(at.distance_to(chosen));
            if gaps[i] > far {
                far = gaps[i];
                next = i;
            }
        }
        if far < min_gap {
            break;
        }
    }
    out
}
