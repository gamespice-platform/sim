//! Count every choke a route crosses, keep the busiest ones, and link each
//! hold to the next selected choke on the way to a post.
use super::GSSimZzHordeTick;
use super::{Obj, Stock, obj, rows};
use godot::prelude::*;

static NOTES: Stock = Stock::new(
    "zz_nav_notes.gd",
    &["_choose_chokes", "_link_chokes", "_stand_behind"],
);
static ANNOTATIONS: Stock = Stock::new("gs_npc_ai_nav_annotations.gd", &["cover_from"]);
static DATA: Stock = Stock::new("gs_npc_nav_data.gd", &["is_navigable", "nearest_point"]);

fn gap(a: Vector3, b: Vector3) -> f32 {
    Vector2::new(a.x - b.x, a.z - b.z).length()
}

fn covered(annotations: &mut Obj, choke: Vector3, behind: Vector3) -> Vec<Vector3> {
    if !ANNOTATIONS.extends(annotations) || ANNOTATIONS.own(annotations) != 0 {
        return rows(&annotations.call("cover_from", vslice![choke, behind, 3.5f64, "low"]))
            .iter()
            .map(|v| crate::any_dict::element(v).at("at").to())
            .collect();
    }
    let mut found = Vec::new();
    for raw in rows(&annotations.get("spots")) {
        let spot = crate::any_dict::element(&raw);
        let at = spot.at("at").to::<Vector3>();
        let distance = at.distance_to(behind);
        let mask = spot.get("low").map_or(0, |v| v.to::<i64>());
        if distance > 3.5 || mask == 0 || gap(at, choke) < 1. {
            continue;
        }
        let way = choke - at;
        let angle = f64::from(way.z).atan2(f64::from(way.x));
        let index = (angle / (std::f64::consts::TAU / 8.)).round() as i32;
        if mask & (1 << index.rem_euclid(8)) != 0 {
            found.push((distance, at))
        }
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.into_iter().map(|(_, at)| at).collect()
}

fn navigable(data: &mut Obj, at: Vector3) -> bool {
    #[cfg(feature = "navbuild")]
    if DATA.extends(data) && DATA.own(data) == 0 {
        crate::navpoints::ensure(data);
        if let Ok(points) = data
            .get("_native_points")
            .try_to::<Gd<crate::navpoints::GSSimNavPoints>>()
        {
            return points.bind().nearest(at, 1.) >= 0;
        }
    }
    data.call("is_navigable", vslice![at, 1.0f64]).booleanize()
}

fn stand(
    notes: &Obj,
    graph: &Variant,
    path: &PackedVector3Array,
    distance: f32,
    choke: Vector3,
) -> Vector3 {
    let mut walked = 0.;
    let mut behind = path[path.len() - 1];
    for pair in path.as_slice().windows(2) {
        walked += pair[0].distance_to(pair[1]);
        if walked >= distance + 4. {
            behind = pair[1];
            break;
        }
    }
    let Some(mut annotations) = obj(notes, "annotations") else {
        return behind;
    };
    let Some(mut data) = graph.try_to::<Obj>().ok().and_then(|g| obj(&g, "data")) else {
        return behind;
    };
    for candidate in covered(&mut annotations, choke, behind) {
        if (2.5..=9.).contains(&gap(candidate, choke))
            && (candidate.y - behind.y).abs() <= 1.2
            && navigable(&mut data, candidate)
        {
            return candidate;
        }
    }
    behind
}

pub(super) fn choose(notes: &mut Obj, graph: &Variant) {
    if NOTES.own(notes) != 0 {
        notes.call("_choose_chokes", std::slice::from_ref(graph));
        return;
    }
    stock(notes, graph);
}

fn stock(notes: &Obj, graph: &Variant) {
    let all = notes.get("all_chokes").to::<Array<VarDictionary>>();
    let routes = notes.get("routes").to::<Array<PackedVector3Array>>();
    let mut chosen = notes.get("chokes").to::<Array<VarDictionary>>();
    let mut count = vec![0usize; all.len()];
    let mut order = vec![0f64; all.len()];
    let mut picked = Vec::new();
    let mut passes = Vec::with_capacity(routes.len());
    for path in routes.iter_shared() {
        let mut along = vec![0f32; path.len()];
        for (i, pair) in path.as_slice().windows(2).enumerate() {
            along[i + 1] = along[i] + pair[0].distance_to(pair[1]);
        }
        let length = along.last().copied().unwrap_or_default().max(0.001);
        let mut crosses = Vec::new();
        for (i, choke) in all.iter_shared().enumerate() {
            let at = choke.at("at").to::<Vector3>();
            let mut best = f32::INFINITY;
            let mut nearest = 0;
            for (j, &point) in path.as_slice().iter().enumerate() {
                let d = gap(point, at);
                if d < best && (point.y - at.y).abs() < 2.5 {
                    best = d;
                    nearest = j;
                }
            }
            if best > 2.5 {
                continue;
            }
            if count[i] == 0 {
                picked.push(i);
            }
            count[i] += 1;
            order[i] += f64::from(along[nearest]) / f64::from(length);
            crosses.push((along[nearest], i));
        }
        crosses.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        passes.push(crosses);
    }
    picked.sort_by_key(|&i| std::cmp::Reverse(count[i]));
    picked.truncate(14);
    let mean = |i: usize| order[i] / count[i] as f64;
    picked.sort_by(|&a, &b| mean(a).total_cmp(&mean(b)));
    let mut indices = vec![None; all.len()];
    for i in picked {
        let choke = all.at(i);
        indices[i] = Some(chosen.len());
        chosen.push(&vdict!{
            "at"=>&choke.at("at"),"width"=>super::float(&choke.at("width")),"traffic"=>super::float(&choke.at("traffic")),
            "order"=>mean(i),"routes"=>count[i] as i64,"hold"=>Vector3::INF,"fallback"=>-1i64,"overrun"=>false,"source"=>i as i64
        });
    }
    for (path, crosses) in routes.iter_shared().zip(passes) {
        for (j, &(distance, i)) in crosses.iter().enumerate() {
            let Some(index) = indices[i] else { continue };
            let mut entry = chosen.at(index);
            if entry.at("hold").to::<Vector3>() == Vector3::INF {
                let at = entry.at("at").to::<Vector3>();
                entry.set("hold", stand(notes, graph, &path, distance, at));
            }
            if entry.at("fallback").to::<i64>() < 0
                && let Some(next) = crosses[j + 1..]
                    .iter()
                    .filter_map(|(_, i)| indices[*i])
                    .find(|&n| n != index)
            {
                entry.set("fallback", next as i64);
            }
        }
    }
}

#[godot_api(secondary)]
impl GSSimZzHordeTick {
    #[func]
    fn choose_chokes(notes: Obj, graph: Variant) {
        stock(&notes, &graph);
    }
}
