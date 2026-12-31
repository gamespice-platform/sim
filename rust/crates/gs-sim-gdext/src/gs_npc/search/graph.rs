//! A filter's AStar and straight-line snapshot share the same point and
//! edge order. The cached AStar also owns smoothing and connectivity data.
use crate::any_dict::AnySet as _;
use crate::{
    game_frame::{num, obj},
    navline::GSSimNavLine,
    stock::Stock,
};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{AStar3D, Engine};
use godot::prelude::*;

type Obj = Gd<Object>;
static GRAPH: Stock = Stock::new(
    "gs_npc_nav_graph.gd",
    &["_native_for", "neighbours", "_native_key", "_bind_line"],
);
static ZZ: Stock = Stock::new(
    "zz_nav_graph.gd",
    &["_native_for", "neighbours", "_relaxed"],
);
static DATA: Stock = Stock::new("gs_npc_nav_data.gd", &["area_of", "flags_of", "cut_edges"]);
static FILTER: Stock = Stock::new(
    "gs_npc_nav_filter.gd",
    &["passes", "cost_multiplier", "area_cost"],
);
static LINE: Stock = Stock::new("gs_npc_nav_line.gd", &["bind"]);
const NARROW: i64 = 1 << 12;

fn table(node: &Obj, field: &str) -> AnyDictionary {
    node.get(field).to()
}

fn slots(this: &Obj, field: &str, index: i64) -> PackedInt32Array {
    table(this, field)
        .get(index)
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}

fn extend(out: &mut PackedInt32Array, items: PackedInt32Array) {
    for &to in items.as_slice() {
        if !out.contains(to) {
            out.push(to);
        }
    }
}

pub(crate) fn neighbours(nav: &Obj, index: i64, building: bool, bot: bool) -> PackedInt32Array {
    let mut base = slots(nav, "_adjacency", index);
    if !ZZ.extends(nav) {
        return base;
    }
    if !bot && let Some(data) = obj(nav, "data") {
        let points = data.get("points").to::<PackedVector3Array>();
        let Some(here) = points.get(index as usize) else {
            return base;
        };
        let steep = num(nav, "steep") as f32;
        let climb = nav.get("allow_climb").booleanize();
        let cut = |to: i32| {
            points.get(to as usize).is_some_and(|point| {
                let rise = point.y - here.y;
                (building && rise.abs() > steep) || (rise > steep && !climb)
            })
        };
        if base.as_slice().iter().copied().any(cut) {
            base = base
                .as_slice()
                .iter()
                .copied()
                .filter(|&to| !cut(to))
                .collect();
        }
    }
    if building {
        return base;
    }
    if bot {
        extend(&mut base, slots(nav, "_ladder", index));
    } else if table(nav, "_linked").contains_key(index) {
        extend(&mut base, slots(nav, "_down", index));
        if nav.get("allow_climb").booleanize() {
            extend(&mut base, slots(nav, "_up", index));
        }
        if nav.get("allow_ladders").booleanize() {
            extend(&mut base, slots(nav, "_ladder", index));
        }
    }
    extend(&mut base, slots(nav, "_tele", index));
    base
}

fn key(nav: &mut Obj, data: &Obj, filter: &Variant) -> GString {
    if GRAPH.own(nav) & 4 != 0 {
        return nav.call("_native_key", vslice![*filter]).to();
    }
    stock_key(data, filter)
}

/// `GSNpcNavGraph._native_key` itself.
pub(crate) fn stock_key(data: &Obj, filter: &Variant) -> GString {
    let prefix = if let Ok(f) = filter.try_to::<Obj>() {
        format!(
            "{}|{}|{}|{}",
            f.get("include_flags"),
            f.get("exclude_flags"),
            f.get("avoid_cost"),
            f.get("area_costs")
        )
    } else {
        "-".to_owned()
    };
    let count = data.get("points").to::<PackedVector3Array>().len();
    let edges = data.get("edges").to::<PackedInt32Array>().len();
    GString::from(format!("{prefix}|{count}|{edges}").as_str())
}

struct Costs {
    filter: Option<Obj>,
    weights: PackedFloat32Array,
    avoid: f64,
    include: i64,
    exclude: i64,
    custom: bool,
    areas: PackedInt32Array,
    flags: PackedInt32Array,
    custom_data: bool,
}

impl Costs {
    fn of(data: &Obj, filter: &Variant) -> Self {
        let filter = filter.try_to::<Obj>().ok();
        let value = |name: &str| filter.as_ref().map_or_else(Variant::nil, |f| f.get(name));
        let custom = filter
            .as_ref()
            .is_some_and(|f| !FILTER.extends(f) || FILTER.own(f) != 0);
        Self {
            weights: value("area_costs").try_to().unwrap_or_default(),
            include: value("include_flags").try_to().unwrap_or_default(),
            exclude: value("exclude_flags").try_to().unwrap_or_default(),
            avoid: filter.as_ref().map_or(1., |f| num(f, "avoid_cost")),
            custom,
            filter,
            areas: data.get("areas").to(),
            flags: data.get("flags").to(),
            custom_data: !DATA.extends(data) || DATA.own(data) & 3 != 0,
        }
    }

    fn read(&mut self, data: &Obj, index: usize) -> (f64, bool) {
        let Some(filter) = self.filter.as_mut() else {
            return (1., true);
        };
        let (area, flags) = if self.custom_data {
            let mut data = data.clone();
            (
                data.call("area_of", vslice![index as i64]).to::<i64>(),
                data.call("flags_of", vslice![index as i64]).to::<i64>(),
            )
        } else {
            (
                i64::from(self.areas.get(index).unwrap_or(0)),
                i64::from(self.flags.get(index).unwrap_or(0)),
            )
        };
        if self.custom {
            return (
                filter.call("cost_multiplier", vslice![area, flags]).to(),
                filter.call("passes", vslice![area, flags]).booleanize(),
            );
        }
        let cost = f64::from(self.weights.get(area as usize).unwrap_or(1.));
        let pass = cost > 0.
            && flags & self.exclude == 0
            && (self.include == 0 || flags & self.include != 0);
        (
            if flags & 4 != 0 {
                cost * self.avoid
            } else {
                cost
            },
            pass,
        )
    }
}

fn connect(astar: &mut Gd<AStar3D>, nav: &Obj, field: &str) {
    for (from, row) in table(nav, field).iter_shared() {
        let from = from.to::<i64>();
        for &to in row.to::<PackedInt32Array>().as_slice() {
            let to = i64::from(to);
            if astar.has_point(from) && astar.has_point(to) {
                astar
                    .connect_points_ex(from, to)
                    .bidirectional(false)
                    .done();
            }
        }
    }
}

fn patch(nav: &Obj, astar: &mut Gd<AStar3D>, points: &PackedVector3Array, bot: bool) {
    let mut patched = table(nav, "_patched");
    let id = astar.instance_id().to_i64();
    if patched.contains_key(id) {
        return;
    }
    patched.set(id, true);
    connect(astar, nav, "_tele");
    if !bot {
        let steep = num(nav, "steep") as f32;
        let climb = nav.get("allow_climb").booleanize();
        for (index, point) in points.as_slice().iter().enumerate() {
            for &to in slots(nav, "_adjacency", index as i64).as_slice() {
                let Some(next) = points.get(to as usize) else {
                    continue;
                };
                let rise = next.y - point.y;
                if rise < -steep || (rise > steep && climb) {
                    astar
                        .connect_points_ex(index as i64, i64::from(to))
                        .bidirectional(false)
                        .done();
                }
            }
        }
        connect(astar, nav, "_down");
        if climb {
            connect(astar, nav, "_up");
        }
    }
    if bot || nav.get("allow_ladders").booleanize() {
        connect(astar, nav, "_ladder");
    }
}

fn build(nav: &mut Obj, data: &Obj, filter: &Variant) -> Option<Gd<AStar3D>> {
    let mut cache = table(nav, "_native");
    let key = key(nav, data, filter);
    let zz = ZZ.extends(nav);
    let bot = zz && *filter == nav.get("bot_filter");
    let points = data.get("points").to::<PackedVector3Array>();
    if let Some(mut astar) = cache.get(&key).and_then(|v| v.try_to::<Gd<AStar3D>>().ok()) {
        if zz {
            patch(nav, &mut astar, &points, bot);
        }
        return Some(astar);
    }
    let mut astar = AStar3D::new_gd();
    let bad = table(nav, "_bad");
    let mut costs = Costs::of(data, filter);
    if !points.is_empty() {
        astar.reserve_space(points.len() as i64);
    }
    for (index, &point) in points.as_slice().iter().enumerate() {
        let (mut cost, pass) = costs.read(data, index);
        if let Some(row) = bad
            .get(index as i64)
            .and_then(|v| v.try_to::<AnyArray>().ok())
        {
            cost *= row.get(1).map_or(1., |v| crate::game_frame::float(&v));
        }
        astar
            .add_point_ex(index as i64, point)
            .weight_scale(cost as f32)
            .done();
        if !pass {
            astar.set_point_disabled(index as i64);
        }
    }
    let custom = if zz {
        ZZ.own(nav) & 2 != 0
    } else {
        GRAPH.own(nav) & 2 != 0
    };
    if zz && custom {
        nav.set("_building", &true.to_variant());
        nav.set("_steep_cut", &(!bot).to_variant());
    }
    for index in 0..points.len() {
        let from = index as i64;
        let edges = if custom {
            nav.call("neighbours", vslice![from])
                .to::<PackedInt32Array>()
        } else {
            neighbours(nav, from, true, bot)
        };
        for &to in edges.as_slice() {
            if i64::from(to) > from {
                astar.connect_points(from, i64::from(to));
            }
        }
    }
    if zz && custom {
        nav.set("_building", &false.to_variant());
        nav.set("_steep_cut", &false.to_variant());
    }
    cache.set(&key, &astar);
    if zz {
        patch(nav, &mut astar, &points, bot);
    }
    Some(astar)
}

pub(crate) fn engine(nav: &mut Obj, data: &Obj, filter: &Variant) -> Option<Gd<AStar3D>> {
    let custom = if ZZ.extends(nav) {
        ZZ.own(nav) & 1 != 0
    } else {
        !GRAPH.extends(nav) || GRAPH.own(nav) & 1 != 0
    };
    if custom {
        return nav.call("_native_for", vslice![*filter]).try_to().ok();
    }
    build(nav, data, filter)
}

pub(super) fn relaxed(nav: &mut Obj, filter: &Obj) -> Variant {
    if ZZ.own(nav) & 4 != 0 {
        return nav.call("_relaxed", vslice![*filter]);
    }
    relax(nav, filter)
}

fn relax(nav: &Obj, filter: &Obj) -> Variant {
    let mut cache = table(nav, "_relaxed_for");
    if let Some(value) = cache.get(filter) {
        return value;
    }
    let Some(mut class) = crate::zz_tick::global("GSNpcNavFilter") else {
        return Variant::nil();
    };
    let Ok(mut out) = class.call("new", &[]).try_to::<Obj>() else {
        return Variant::nil();
    };
    for field in ["area_costs", "include_flags", "avoid_cost"] {
        out.set(field, &filter.get(field));
    }
    out.set(
        "exclude_flags",
        &(filter.get("exclude_flags").to::<i64>() & !NARROW).to_variant(),
    );
    cache.set(filter, &out);
    out.to_variant()
}

pub(crate) fn bind(nav: &mut Obj, data: &Obj, astar: &mut Gd<AStar3D>) {
    let Some(line) = obj(nav, "_line") else {
        return;
    };
    if GRAPH.own(nav) & 8 != 0 || !LINE.extends(&line) || LINE.own(&line) != 0 {
        nav.call("_bind_line", vslice![*astar]);
        return;
    }
    stock_bind(line, nav, data, astar);
}

/// `GSNpcNavLine.bind` itself: points `line` at the walker for the graph's current filter.
pub(crate) fn stock_bind(mut line: Obj, nav: &mut Obj, data: &Obj, astar: &mut Gd<AStar3D>) {
    let filter = nav.get("filter");
    let memo = nav.get("memo_legs").booleanize();
    let walker = if memo && astar.has_meta("gs_line") {
        astar.get_meta("gs_line")
    } else {
        let points = data.get("points").to::<PackedVector3Array>();
        let mut passable = PackedByteArray::new();
        let mut starts = PackedInt32Array::new();
        let mut links = PackedInt32Array::new();
        let mut costs = Costs::of(data, &filter);
        let bot = ZZ.extends(nav) && filter == nav.get("bot_filter");
        let custom = if ZZ.extends(nav) {
            ZZ.own(nav) & 2 != 0
        } else {
            GRAPH.own(nav) & 2 != 0
        };
        for index in 0..points.len() {
            passable.push(u8::from(costs.read(data, index).1));
            starts.push(links.len() as i32);
            let neighbours = if custom {
                nav.call("neighbours", vslice![index as i64])
                    .to::<PackedInt32Array>()
            } else {
                neighbours(nav, index as i64, false, bot)
            };
            links.extend(neighbours.as_slice().iter().copied());
        }
        starts.push(links.len() as i32);
        let cuts = if DATA.own(data) & 4 != 0 {
            data.clone().call("cut_edges", &[]).to()
        } else {
            table(data, "meta")
                .get("cut_edges")
                .and_then(|v| v.try_to().ok())
                .unwrap_or_default()
        };
        let mut walker = GSSimNavLine::new_gd();
        let loaded = walker.bind_mut().load(
            points,
            passable,
            starts,
            links,
            cuts,
            num(data, "point_radius"),
            num(data, "grid_spacing"),
        );
        let value = if loaded {
            walker.to_variant()
        } else {
            false.to_variant()
        };
        line.set(
            "_loaded_frame",
            &(Engine::singleton().get_process_frames() as i64).to_variant(),
        );
        if memo {
            astar.set_meta("gs_line", &value);
        }
        value
    };
    if walker.try_to::<Gd<GSSimNavLine>>().is_ok() {
        line.set("_native_line", &walker);
        line.set("_native_filter", &filter);
    } else {
        line.set("_native_line", &Variant::nil());
        line.set("_native_filter", &Variant::nil());
    }
}

#[godot_api(secondary)]
impl GSSimNavLine {
    #[func]
    fn build_graph(mut nav: Obj, filter: Option<Obj>) -> Option<Gd<AStar3D>> {
        let data = obj(&nav, "data")?;
        build(&mut nav, &data, &filter.to_variant())
    }
    #[func]
    fn neighbours(nav: Obj, index: i64) -> PackedInt32Array {
        let building = nav.get("_building").booleanize();
        let bot = if building {
            !nav.get("_steep_cut").booleanize()
        } else {
            nav.get("filter") == nav.get("bot_filter")
        };
        neighbours(&nav, index, building, bot)
    }
    #[func]
    fn relax(nav: Obj, filter: Obj) -> Variant {
        relax(&nav, &filter)
    }
}
