//! Snap directed jumps to the closest point on the same level, then build
//! the unfiltered, complete routes from spawn sites to posts.
use super::GSSimZzHordeTick;
use super::{Obj, Stock, flag, obj};
use godot::prelude::*;
static GRAPH: Stock = Stock::new(
    "zz_nav_graph.gd",
    &["add_drop", "add_climb", "_append", "_clear_native"],
);
static DATA: Stock = Stock::new("gs_npc_nav_data.gd", &["nearest_point_where"]);

fn point(data: &mut Obj, points: &PackedVector3Array, at: Vector3) -> Option<i32> {
    #[cfg(feature = "navbuild")]
    if DATA.extends(data) && DATA.own(data) == 0 {
        crate::navpoints::ensure(data);
        if let Ok(table) = data
            .get("_native_points")
            .try_to::<Gd<crate::navpoints::GSSimNavPoints>>()
        {
            let near = table.bind().ranked(at, 1.6);
            return near
                .as_slice()
                .iter()
                .copied()
                .find(|i| (points[*i as usize].y - at.y).abs() < 0.9);
        }
    }
    let mut best = 1.6;
    let mut index = None;
    for (i, point) in points.as_slice().iter().enumerate() {
        if (point.y - at.y).abs() >= 0.9 {
            continue;
        }
        let distance = point.distance_to(at);
        if distance <= best && (index.is_none() || distance < best) {
            best = distance;
            index = Some(i as i32);
        }
    }
    index
}

fn collect(notes: &Obj) {
    let Some(annotations) = obj(notes, "annotations") else {
        return;
    };
    let mut drops = notes.get("_drops").to::<VarArray>();
    let mut climbs = notes.get("_climbs").to::<VarArray>();
    drops.clear();
    climbs.clear();
    for link in annotations
        .get("links")
        .to::<Array<VarDictionary>>()
        .iter_shared()
    {
        let rows = match link.at("kind").to::<i64>() {
            0 => &mut drops,
            1 => &mut climbs,
            _ => continue,
        };
        rows.push(&varray![&link.at("from"), &link.at("to")].to_variant());
    }
}

fn pairs(notes: &mut Obj, graph: &Obj, blocked: &Callable) -> VarArray {
    let Some(mut data) = obj(graph, "data") else {
        return varray![&PackedInt32Array::new(), &PackedInt32Array::new()];
    };
    let points = data.get("points").to::<PackedVector3Array>();
    let mut drops = PackedInt32Array::new();
    let mut climbs = PackedInt32Array::new();
    let enabled = obj(notes, "_config").is_some_and(|config| flag(&config, "zombie_drops"));
    for (name, out) in [("_drops", &mut drops), ("_climbs", &mut climbs)] {
        if name == "_drops" && !enabled {
            continue;
        }
        for raw in notes.get(name).to::<VarArray>().iter_shared() {
            let row = raw.to::<VarArray>();
            let Some(a) = point(&mut data, &points, row.at(0).to()) else {
                continue;
            };
            let Some(b) = point(&mut data, &points, row.at(1).to()) else {
                continue;
            };
            if a == b {
                continue;
            }
            let (from, to) = (points[a as usize], points[b as usize]);
            if name == "_drops" && (from.y - to.y).abs() <= 0.8 {
                continue;
            }
            if blocked.is_valid() && blocked.call(vslice![from, to]).booleanize() {
                continue;
            }
            out.push(a);
            out.push(b);
        }
    }
    notes.set("drops_applied", &(drops.len() as i64 / 2).to_variant());
    notes.set("climbs_applied", &(climbs.len() as i64 / 2).to_variant());
    varray![&drops, &climbs]
}

fn append(graph: &mut Obj, pairs: &PackedInt32Array, field: &str, count: &str) {
    let mut rows = graph.get(field).to::<VarDictionary>();
    let mut linked = graph.get("_linked").to::<VarDictionary>();
    for pair in pairs.as_slice().as_chunks::<2>().0 {
        let (a, b) = (pair[0], pair[1]);
        let mut list = rows.get(a).map_or_else(PackedInt32Array::new, |v| v.to());
        if !list.as_slice().contains(&b) {
            list.push(b);
            rows.set(a, &list);
        }
        linked.set(a, true);
        linked.set(b, true);
    }
    let total = super::int(graph, count) + pairs.len() as i64 / 2;
    graph.set(count, &total.to_variant());
}

fn put(graph: &mut Obj, drops: &PackedInt32Array, climbs: &PackedInt32Array) {
    if GRAPH.extends(graph) && GRAPH.own(graph) == 0 {
        append(graph, drops, "_down", "drop_count");
        append(graph, climbs, "_up", "up_count");
        let count = (drops.len() + climbs.len()) as i64 / 2;
        if count > 0 {
            graph.call("_clear_native", vslice![true]);
            let epoch = super::int(graph, "_link_epoch") + count - 1;
            graph.set("_link_epoch", &epoch.to_variant());
        }
    } else {
        for (name, links) in [("add_drop", drops), ("add_climb", climbs)] {
            for pair in links.as_slice().as_chunks::<2>().0 {
                graph.call(name, vslice![pair[0], pair[1]]);
            }
        }
    }
    graph.call("relabel", &[]);
}

fn routes(
    graph: &mut Obj,
    origins: &PackedVector3Array,
    homes: &PackedVector3Array,
    mut out: Array<PackedVector3Array>,
) {
    let saved = graph.get("filter");
    graph.set("filter", &Variant::nil());
    for &origin in origins.as_slice() {
        for &home in homes.as_slice() {
            #[cfg(all(feature = "navbuild", feature = "npc_ai_think"))]
            let path = crate::gs_npc::search::single(graph, origin, home, 2.5, true, false, 0);
            #[cfg(not(all(feature = "navbuild", feature = "npc_ai_think")))]
            let path: Option<PackedVector3Array> = None;
            let path = path.unwrap_or_else(|| {
                graph
                    .call("find_path", vslice![origin, home, 2.5f64, true])
                    .to()
            });
            if path.len() >= 3 && !flag(graph, "last_partial") {
                out.push(&path);
            }
        }
    }
    graph.set("filter", &saved);
}

#[godot_api(secondary)]
impl GSSimZzHordeTick {
    #[func]
    fn collect_links(notes: Obj) {
        collect(&notes)
    }
    #[func]
    fn link_pairs(mut notes: Obj, graph: Obj, blocked: Callable) -> VarArray {
        pairs(&mut notes, &graph, &blocked)
    }
    #[func]
    fn put_links(mut graph: Obj, drops: PackedInt32Array, climbs: PackedInt32Array) {
        put(&mut graph, &drops, &climbs)
    }
    #[func]
    fn routes_on(
        mut graph: Obj,
        origins: PackedVector3Array,
        homes: PackedVector3Array,
        out: Array<PackedVector3Array>,
    ) {
        routes(&mut graph, &origins, &homes, out)
    }
}
