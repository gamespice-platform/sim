//! gs-npc `GSNpcNavReach`: what a nav graph's points reach, asked per piece. A graph's `_pieces_reached` is asked
//! once a piece; `connected` only for a subclass that names no pieces, and `passes` only for a filter subclass.
//! Search workers call [`GSSimNavReach::nearest`] side by side.

use std::collections::HashMap;
use std::sync::Mutex;

use godot::prelude::*;

use crate::navpoints::GSSimNavPoints;

/// A graph's component labels grouped by piece, kept on the graph as meta and regrouped when the labels change.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNavGroups {
    labels: PackedInt32Array,
    first: PackedInt32Array,
    order: PackedInt32Array,
}

static LOCK: Mutex<()> = Mutex::new(());

const META: &str = "gs_component_groups";

/// Piece `p`'s points are `order[first[p]..first[p + 1]]`, in index order (a counting sort; -1 is in no piece).
fn group(labels: &[i32]) -> (Vec<i32>, Vec<i32>) {
    let count = labels.len();
    let mut first = vec![0i32; count + 1];
    for &label in labels {
        if label >= 0 && (label as usize) < count {
            first[label as usize + 1] += 1;
        }
    }
    for label in 0..count {
        first[label + 1] += first[label];
    }
    let mut order = vec![0i32; first[count] as usize];
    let mut at = first.clone();
    for (i, &label) in labels.iter().enumerate() {
        if label >= 0 && (label as usize) < count {
            order[at[label as usize] as usize] = i as i32;
            at[label as usize] += 1;
        }
    }
    (first, order)
}

fn packed(object: &Gd<Object>, name: &str) -> PackedInt32Array {
    object.get(name).try_to().unwrap_or_default()
}

fn component_groups(
    graph: &mut Gd<Object>,
    labels: &PackedInt32Array,
) -> (PackedInt32Array, PackedInt32Array) {
    let _held = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if graph.has_meta(META)
        && let Ok(kept) = graph.get_meta(META).try_to::<Gd<GSSimNavGroups>>()
    {
        let kept = kept.bind();
        if kept.labels.as_slice() == labels.as_slice() {
            return (kept.first.clone(), kept.order.clone());
        }
    }
    let (first, order) = group(labels.as_slice());
    let first = PackedInt32Array::from(first.as_slice());
    let order = PackedInt32Array::from(order.as_slice());
    let mut kept = GSSimNavGroups::new_gd();
    {
        let mut k = kept.bind_mut();
        k.labels = labels.clone();
        k.first = first.clone();
        k.order = order.clone();
    }
    graph.set_meta(META, &kept.to_variant());
    (first, order)
}

fn pieces_reached(graph: &mut Gd<Object>, label: i32) -> PackedInt32Array {
    static ZZ: crate::stock::Stock =
        crate::stock::Stock::new("zz_nav_graph.gd", &["_pieces_reached"]);
    if ZZ.extends(graph) && ZZ.own(graph) == 0 {
        let reach = graph.get("_reach").to::<PackedInt64Array>();
        if reach.is_empty() {
            return PackedInt32Array::new();
        }
        return GSSimNavReach {}.row_pieces(
            reach,
            graph.get("_reach_words").to(),
            i64::from(label),
        );
    }
    static GRAPH: crate::stock::Stock =
        crate::stock::Stock::new("gs_npc_nav_graph.gd", &["_pieces_reached", "connected"]);
    if GRAPH.extends(graph) && GRAPH.own(graph) & 1 == 0 {
        // A subclass with its own connected() that names no pieces is asked point by point.
        return if GRAPH.own(graph) == 0 {
            PackedInt32Array::from(&[label])
        } else {
            PackedInt32Array::new()
        };
    }
    graph
        .call("_pieces_reached", &[i64::from(label).to_variant()])
        .try_to()
        .unwrap_or_default()
}

pub(super) fn connected(graph: &mut Gd<Object>, a: i64, b: i64) -> bool {
    static GRAPH: crate::stock::Stock =
        crate::stock::Stock::new("gs_npc_nav_graph.gd", &["connected"]);
    static ZZ: crate::stock::Stock = crate::stock::Stock::new("zz_nav_graph.gd", &["connected"]);
    let zz = ZZ.extends(graph) && ZZ.own(graph) == 0;
    if zz || (GRAPH.extends(graph) && GRAPH.own(graph) == 0) {
        let labels = packed(graph, "_component");
        let (Some(from), Some(to)) = (labels.get(a as usize), labels.get(b as usize)) else {
            return false;
        };
        if from == to {
            return true;
        }
        if !zz || from < 0 || to < 0 {
            return false;
        }
        let reach = graph.get("_reach").to::<PackedInt64Array>();
        let words = graph.get("_reach_words").to::<i64>();
        let at = i64::from(from) * words + i64::from(to >> 6);
        return reach
            .get(at as usize)
            .is_some_and(|word| word & (1i64 << (to & 63)) != 0);
    }
    graph
        .call("connected", &[a.to_variant(), b.to_variant()])
        .try_to_relaxed()
        .unwrap_or(false)
}

/// `GSNpcNavFilter.passes`, read once a search; a subclass is asked point by point.
enum Passes {
    All,
    Base {
        include: i64,
        exclude: i64,
        costs: PackedFloat32Array,
    },
    Own(Gd<Object>),
}

impl Passes {
    fn of(filter: Option<Gd<Object>>) -> Self {
        let Some(filter) = filter else {
            return Self::All;
        };
        let base = filter
            .get_script()
            .is_some_and(|s| s.get_path().to_string().ends_with("/gs_npc_nav_filter.gd"));
        if !base {
            return Self::Own(filter);
        }
        Self::Base {
            include: filter.get("include_flags").try_to_relaxed().unwrap_or(0),
            exclude: filter.get("exclude_flags").try_to_relaxed().unwrap_or(0),
            costs: filter.get("area_costs").try_to().unwrap_or_default(),
        }
    }

    fn passes(&mut self, area: i32, flags: i32) -> bool {
        match self {
            Self::All => true,
            Self::Base {
                include,
                exclude,
                costs,
            } => {
                let flags = i64::from(flags);
                if *exclude != 0 && (flags & *exclude) != 0 {
                    return false;
                }
                if *include != 0 && (flags & *include) == 0 {
                    return false;
                }
                usize::try_from(area)
                    .ok()
                    .and_then(|a| costs.as_slice().get(a))
                    .is_none_or(|&cost| cost > 0.0)
            }
            Self::Own(filter) => filter
                .call(
                    "passes",
                    &[i64::from(area).to_variant(), i64::from(flags).to_variant()],
                )
                .try_to_relaxed()
                .unwrap_or(false),
        }
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNavReach {}

#[godot_api]
impl GSSimNavReach {
    /// `GSNpcNavPieces.grouped`: `[first, order]` for [param labels].
    #[func]
    fn grouped(&self, labels: PackedInt32Array) -> VarArray {
        crate::calls::hit("GSSimNavReach.grouped");
        let (first, order) = group(labels.as_slice());
        [
            PackedInt32Array::from(first.as_slice()).to_variant(),
            PackedInt32Array::from(order.as_slice()).to_variant(),
        ]
        .into_iter()
        .collect()
    }

    /// Piece [param label] and every piece its row of [param reach] ([param words] wide, a bit a piece) names.
    #[func]
    fn row_pieces(&self, reach: PackedInt64Array, words: i64, label: i64) -> PackedInt32Array {
        crate::calls::hit("GSSimNavReach.row_pieces");
        let mut out = vec![label as i32];
        if label >= 0 && words > 0 {
            let start = (label * words) as usize;
            if let Some(row) = reach.as_slice().get(start..start + words as usize) {
                for (w, &bits) in row.iter().enumerate() {
                    let mut left = bits as u64;
                    while left != 0 {
                        let piece = (w * 64) as i64 + i64::from(left.trailing_zeros());
                        if piece != label {
                            out.push(piece as i32);
                        }
                        left &= left - 1;
                    }
                }
            }
        }
        PackedInt32Array::from(out.as_slice())
    }

    /// For each of [param froms], 1 when it reaches any of [param tos], else 0.
    #[func]
    pub(crate) fn reaching(
        &self,
        mut graph: Gd<Object>,
        froms: PackedInt32Array,
        tos: PackedInt32Array,
    ) -> PackedByteArray {
        crate::calls::hit("GSSimNavReach.reaching");
        let mut out = vec![0u8; froms.len()];
        if froms.is_empty() || tos.is_empty() {
            return PackedByteArray::from(out.as_slice());
        }
        let component = packed(&graph, "_component");
        let component = component.as_slice();
        let piece_of = |i: i32| {
            usize::try_from(i)
                .ok()
                .and_then(|i| component.get(i))
                .copied()
                .filter(|&p| p >= 0)
        };
        let by_piece = component
            .first()
            .is_some_and(|&c| !pieces_reached(&mut graph, c.max(0)).is_empty());
        let to_pieces: std::collections::HashSet<i32> =
            tos.as_slice().iter().filter_map(|&b| piece_of(b)).collect();
        let mut memo: HashMap<i32, u8> = HashMap::new();
        let any = |graph: &mut Gd<Object>, a: i32| {
            u8::from(
                tos.as_slice()
                    .iter()
                    .any(|&b| connected(graph, i64::from(a), i64::from(b))),
            )
        };
        for (i, &a) in froms.as_slice().iter().enumerate() {
            if !by_piece {
                out[i] = any(&mut graph, a);
                continue;
            }
            let Some(piece) = piece_of(a) else {
                continue;
            };
            out[i] = match memo.get(&piece) {
                Some(&known) => known,
                None => {
                    let reached = pieces_reached(&mut graph, piece);
                    let known = if reached.is_empty() {
                        any(&mut graph, a)
                    } else {
                        u8::from(reached.as_slice().iter().any(|p| to_pieces.contains(p)))
                    };
                    memo.insert(piece, known);
                    known
                }
            };
        }
        PackedByteArray::from(out.as_slice())
    }

    /// The point [param start] reaches nearest [param to] (a partial path's end). [param groups] (a filtered search's
    /// `GSNpcNavPieces`) stands in for the graph's `connected` when given. Rings out from the goal, or reads the reached
    /// pieces' points once that is fewer.
    #[func]
    pub(super) fn nearest(
        &self,
        mut graph: Gd<Object>,
        start: i64,
        to: Vector3,
        groups: Option<Gd<Object>>,
    ) -> i64 {
        crate::calls::hit("GSSimNavReach.nearest");
        let Ok(mut data) = graph.get("data").try_to::<Gd<Object>>() else {
            return start;
        };
        let at = usize::try_from(start).ok();

        // The reached pieces, and every point's piece.
        let mut own = -1;
        let mut reached: Vec<i32> = Vec::new();
        let mut labels = PackedInt32Array::new();
        let mut first = PackedInt32Array::new();
        let mut order = PackedInt32Array::new();
        let mut by_piece = false;
        let given = groups.map(|g| {
            if let Ok(native) = g.clone().try_cast::<GSSimNavGroups>() {
                let rows = native.bind();
                return (rows.labels.clone(), rows.first.clone(), rows.order.clone());
            }
            (
                packed(&g, "labels"),
                packed(&g, "first"),
                packed(&g, "order"),
            )
        });
        let given_label = given
            .as_ref()
            .and_then(|g| at.and_then(|i| g.0.as_slice().get(i)))
            .copied()
            .filter(|&l| l >= 0);

        if let (Some(label), Some(g)) = (given_label, given) {
            own = label;
            reached.push(own);
            (labels, first, order) = g;
            by_piece = true;
        } else {
            let component = packed(&graph, "_component");
            if let Some(&label) = at.and_then(|i| component.as_slice().get(i))
                && label >= 0
            {
                own = label;
                reached = pieces_reached(&mut graph, own).as_slice().to_vec();
                if !reached.is_empty() {
                    (first, order) = component_groups(&mut graph, &component);
                    labels = component;
                    by_piece = true;
                }
            }
        }

        // The largest ring the scan reads (doubling below 4 096 m): nothing further ends a partial path.
        let grid = data.get("grid_spacing").to::<f64>();
        let spacing = if grid > 0.0 {
            grid
        } else {
            data.get("point_radius").to()
        };
        let mut radius = spacing.max(1.0) * 2.0;
        let mut limit = -1.0;
        let mut r = radius;
        while r < 4096.0 {
            limit = r;
            r *= 2.0;
        }
        if limit < 0.0 {
            return start;
        }

        crate::navpoints::ensure(&mut data);
        let Ok(native) = data.get("_native_points").try_to::<Gd<GSSimNavPoints>>() else {
            return start;
        };
        let native = native.bind();
        let Some(index) = native.point_index() else {
            return start;
        };
        let points: PackedVector3Array = data.get("points").try_to().unwrap_or_default();
        let areas = packed(&data, "areas");
        let flags = packed(&data, "flags");
        let mut filter = Passes::of(
            graph
                .get("filter")
                .try_to::<Option<Gd<Object>>>()
                .unwrap_or(None),
        );
        let mut passes = |i: usize| {
            filter.passes(
                areas.as_slice().get(i).copied().unwrap_or(0),
                flags.as_slice().get(i).copied().unwrap_or(0),
            )
        };

        let mut reach_size: i64 = 0;
        let mut mask: Vec<bool> = Vec::new();
        let (labels, first, order) = (labels.as_slice(), first.as_slice(), order.as_slice());
        let span = |label: i32| {
            let l = usize::try_from(label).ok()?;
            Some(*first.get(l)? as usize..*first.get(l + 1)? as usize)
        };
        if by_piece {
            for &label in &reached {
                reach_size += span(label).map_or(0, |s| s.len() as i64);
            }
            if reached.len() > 1 {
                mask = vec![false; first.len()];
                for &label in &reached {
                    if let Some(m) = usize::try_from(label).ok().and_then(|l| mask.get_mut(l)) {
                        *m = true;
                    }
                }
            }
        }

        let goal = crate::navpoints::v3(to);
        let mut scanned: i64 = 0;
        let mut ring = Vec::new();
        while radius < 4096.0 {
            if by_piece && scanned >= reach_size {
                let limit_sq = limit * limit;
                let mut best: Option<(f64, i64)> = None;
                for &label in &reached {
                    let Some(s) = span(label) else {
                        continue;
                    };
                    for &point in order.get(s).unwrap_or_default() {
                        let i = point as usize;
                        if !passes(i) {
                            continue;
                        }
                        let Some(p) = points.as_slice().get(i) else {
                            continue;
                        };
                        let d = f64::from(p.distance_squared_to(to));
                        let better =
                            best.is_none_or(|(b, j)| d < b || (d == b && i64::from(point) < j));
                        if d <= limit_sq && better {
                            best = Some((d, i64::from(point)));
                        }
                    }
                }
                return best.map_or(start, |(_, i)| i);
            }

            // Nearest first, ties by index: the first one reached and passed is the answer.
            index.ranked(goal, radius, &mut ring);
            scanned += ring.len() as i64;
            for &(_, point) in &ring {
                let i = point as usize;
                let reachable = if !by_piece {
                    connected(&mut graph, start, i64::from(point))
                } else if mask.is_empty() {
                    labels.get(i) == Some(&own)
                } else {
                    labels
                        .get(i)
                        .and_then(|&l| usize::try_from(l).ok())
                        .and_then(|l| mask.get(l))
                        .copied()
                        .unwrap_or(false)
                };
                if reachable && passes(i) {
                    return i64::from(point);
                }
            }
            radius *= 2.0;
        }
        start
    }
}

pub(super) fn filtered(
    astar: &mut Gd<godot::classes::AStar3D>,
    labels: &PackedInt32Array,
) -> Gd<Object> {
    const KEY: &str = "gs_native_piece_groups";
    if astar.has_meta(KEY)
        && let Ok(held) = astar.get_meta(KEY).try_to::<Gd<Object>>()
    {
        return held;
    }
    let (first, order) = group(labels.as_slice());
    let mut grouped = GSSimNavGroups::new_gd();
    {
        let mut rows = grouped.bind_mut();
        rows.labels = labels.clone();
        rows.first = PackedInt32Array::from(first.as_slice());
        rows.order = PackedInt32Array::from(order.as_slice());
    }
    astar.set_meta(KEY, &grouped.to_variant());
    grouped.upcast()
}
