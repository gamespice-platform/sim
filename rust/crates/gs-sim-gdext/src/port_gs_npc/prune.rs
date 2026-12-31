//! `GSSimNpcPrune`: `GSNpcNavPrune` whole. The pruner's Callables (a game's physics tests) are the only script calls.

use std::collections::HashSet;
use std::f64::consts::TAU;

use godot::prelude::*;

use super::data;

type Obj = Gd<Object>;

const NUDGE_STEP: f64 = 0.05;
const NUDGE_DIRECTIONS: usize = 16;
const COLUMN_RINGS: [f64; 3] = [0.5, 0.75, 1.0];
const COLUMN_DIRECTIONS: usize = 8;

#[derive(Clone, Copy, PartialEq)]
enum State {
    Drop,
    Strict,
    Loose,
}

fn point_hit(test: &Callable, p: Vector3) -> bool {
    test.call(&[p.to_variant()]).booleanize()
}

fn edge_hit(test: &Callable, a: Vector3, b: Vector3) -> bool {
    test.call(&[a.to_variant(), b.to_variant()]).booleanize()
}

fn around(step: usize, directions: usize) -> Vector3 {
    let angle = TAU * step as f64 / directions as f64;
    Vector3::new(angle.cos() as f32, 0.0, angle.sin() as f32)
}

/// Where to drop or climb: straight under the high end, straight over the low end, then rings round each.
fn columns(high: Vector3, low: Vector3, reach: f64) -> impl Iterator<Item = Vector3> {
    [high, low]
        .into_iter()
        .chain([high, low].into_iter().flat_map(move |centre| {
            COLUMN_RINGS
                .into_iter()
                .take_while(move |r| *r <= reach + 0.001)
                .flat_map(move |r| {
                    (0..COLUMN_DIRECTIONS)
                        .map(move |d| centre + around(d, COLUMN_DIRECTIONS) * r as f32)
                })
        }))
}

fn leg_blocked(edge: &Callable, a: Vector3, b: Vector3) -> bool {
    f64::from(a.distance_squared_to(b)) > 1e-6 && edge_hit(edge, a, b)
}

fn level_change_blocked(
    edge: &Callable,
    point: &Callable,
    a: Vector3,
    b: Vector3,
    climb: f64,
    reach: f64,
) -> bool {
    if !edge.is_valid() || !edge_hit(edge, a, b) {
        return false;
    }
    if f64::from((a.y - b.y).abs()) <= climb {
        return true;
    }
    let (high, low) = if a.y > b.y { (a, b) } else { (b, a) };
    let test_point = point.is_valid();
    !columns(high, low, reach).any(|column| {
        let top = Vector3::new(column.x, high.y, column.z);
        let bottom = Vector3::new(column.x, low.y, column.z);
        !(test_point && (point_hit(point, top) || point_hit(point, bottom)))
            && !leg_blocked(edge, high, top)
            && !edge_hit(edge, top, bottom)
            && !leg_blocked(edge, bottom, low)
    })
}

/// Joined pieces of a graph. `union(a, b)` keeps b's root.
struct Pieces(Vec<usize>);

impl Pieces {
    fn new(count: usize) -> Self {
        Self((0..count).collect())
    }

    fn find(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }

    fn union(&mut self, a: usize, b: usize) -> bool {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra == rb {
            return false;
        }
        self.0[ra] = rb;
        true
    }
}

fn ends(edge: [i32; 2]) -> (usize, usize) {
    (edge[0] as usize, edge[1] as usize)
}

fn key(edge: [i32; 2]) -> (i32, i32) {
    (edge[0].min(edge[1]), edge[0].max(edge[1]))
}

/// The loose edges that join pieces the strict ones left apart, shortest first, with loose points left hanging off
/// one piece trimmed away. Returns the edges and how many loose points stay; the rest become dropped.
fn joining(
    state: &mut [State],
    strict: &[[i32; 2]],
    mut loose: Vec<([i32; 2], f32)>,
) -> (Vec<[i32; 2]>, i64) {
    let mut pieces = Pieces::new(state.len());
    for &edge in strict {
        let (a, b) = ends(edge);
        pieces.union(a, b);
    }
    loose.sort_by(|x, y| x.1.total_cmp(&y.1));
    let mut degree = vec![0_u32; state.len()];
    let mut kept: Vec<[i32; 2]> = Vec::new();
    for (edge, _) in loose {
        let (a, b) = ends(edge);
        if pieces.union(a, b) {
            degree[a] += 1;
            degree[b] += 1;
            kept.push(edge);
        }
    }
    loop {
        let before = kept.len();
        kept.retain(|&edge| {
            let (a, b) = ends(edge);
            let hangs = (state[a] == State::Loose && degree[a] <= 1)
                || (state[b] == State::Loose && degree[b] <= 1);
            if hangs {
                degree[a] -= 1;
                degree[b] -= 1;
            }
            !hangs
        });
        if kept.len() == before {
            break;
        }
    }
    let mut joined = 0;
    for (s, d) in state.iter_mut().zip(&degree) {
        if *s == State::Loose {
            if *d > 0 {
                joined += 1;
            } else {
                *s = State::Drop;
            }
        }
    }
    (kept, joined)
}

/// Cut edges, shortest first, that join two pieces each holding a required spot (never a piece with none: that would
/// put the junk the prune cut back).
fn bridges(
    state: &[State],
    moved: &[Vector3],
    edges: &[[i32; 2]],
    kept: &[[i32; 2]],
    required: &[Vector3],
    reach: f64,
) -> Vec<[i32; 2]> {
    let mut out = Vec::new();
    if required.is_empty() {
        return out;
    }
    let mut pieces = Pieces::new(state.len());
    for &edge in kept {
        let (a, b) = ends(edge);
        pieces.union(a, b);
    }
    let have: HashSet<(i32, i32)> = kept.iter().map(|&e| key(e)).collect();
    let mut flagged = HashSet::new();
    for &spot in required {
        let mut best = None;
        let mut best_d = reach * reach;
        for (i, p) in moved.iter().enumerate() {
            if state[i] == State::Strict {
                let d = f64::from(p.distance_squared_to(spot));
                if d < best_d {
                    best_d = d;
                    best = Some(i);
                }
            }
        }
        if let Some(i) = best {
            flagged.insert(pieces.find(i));
        }
    }
    let mut candidates: Vec<([i32; 2], f32)> = edges
        .iter()
        .filter(|&&edge| {
            let (a, b) = ends(edge);
            state[a] == State::Strict && state[b] == State::Strict && !have.contains(&key(edge))
        })
        .map(|&edge| {
            let (a, b) = ends(edge);
            (edge, moved[a].distance_squared_to(moved[b]))
        })
        .collect();
    candidates.sort_by(|x, y| x.1.total_cmp(&y.1));
    for (edge, _) in candidates {
        let (a, b) = ends(edge);
        let (ra, rb) = (pieces.find(a), pieces.find(b));
        if ra != rb && flagged.contains(&ra) && flagged.contains(&rb) {
            pieces.0[ra] = rb;
            out.push(edge);
        }
    }
    out
}

/// Writes back only the kept points, where they moved to, and [param kept_edges] (indexes before compaction);
/// remembers every other edge that still has an end as a cut segment. Returns (points dropped, edges dropped).
pub(crate) fn compact(
    nav: &mut Obj,
    keep: &[bool],
    moved: &[Vector3],
    kept_edges: &[[i32; 2]],
) -> Vector2i {
    let old_points = nav.get("points").to::<PackedVector3Array>();
    let old_areas = nav.get("areas").to::<PackedInt32Array>();
    let old_flags = nav.get("flags").to::<PackedInt32Array>();
    let old_edges = nav.get("edges").to::<PackedInt32Array>();
    let mut remap = vec![-1_i32; keep.len()];
    let mut points = Vec::new();
    let mut areas = Vec::new();
    let mut flags = Vec::new();
    for (i, _) in keep.iter().enumerate().filter(|(_, k)| **k) {
        remap[i] = points.len() as i32;
        points.push(moved[i]);
        areas.push(old_areas[i]);
        flags.push(old_flags[i]);
    }
    let have: HashSet<(i32, i32)> = kept_edges.iter().map(|&e| key(e)).collect();
    let edges: Vec<i32> = kept_edges
        .iter()
        .flat_map(|e| [remap[e[0] as usize], remap[e[1] as usize]])
        .collect();
    let mut cut = Vec::new();
    for &edge in old_edges.as_slice().as_chunks::<2>().0 {
        let (a, b) = ends(edge);
        if (keep[a] || keep[b]) && !have.contains(&key(edge)) {
            cut.push(old_points[a]);
            cut.push(old_points[b]);
        }
    }
    let dropped = Vector2i::new(
        (old_points.len() - points.len()) as i32,
        (old_edges.len() as i32 - edges.len() as i32) / 2,
    );
    nav.set("points", &PackedVector3Array::from(points).to_variant());
    nav.set("areas", &PackedInt32Array::from(areas).to_variant());
    nav.set("flags", &PackedInt32Array::from(flags).to_variant());
    nav.set("edges", &PackedInt32Array::from(edges).to_variant());
    data::remember_cut(nav, &PackedVector3Array::from(cut));
    data::forget_index(nav);
    dropped
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcPrune {}

#[godot_api]
impl GSSimNpcPrune {
    #[func]
    fn level_change_blocked(
        edge: Callable,
        point: Callable,
        a: Vector3,
        b: Vector3,
        climb: f64,
        reach: f64,
    ) -> bool {
        crate::calls::hit("GSSimNpcPrune.level_change_blocked");
        level_change_blocked(&edge, &point, a, b, climb, reach)
    }

    /// `GSNpcNavPrune.apply`: prunes [param nav] in place with [param pruner]'s settings and writes its counts.
    #[func]
    fn apply(mut pruner: Obj, mut nav: Obj) -> Vector2i {
        crate::calls::hit("GSSimNpcPrune.apply");
        data::normalise(&mut nav);
        let test = |name: &str| pruner.get(name).to::<Callable>();
        let point = test("point_blocked");
        let edge = test("edge_blocked");
        let own_loose_point = test("loose_point_blocked");
        let own_loose_edge = test("loose_edge_blocked");
        let has_loose = own_loose_point.is_valid() || own_loose_edge.is_valid();
        let loose_point = if own_loose_point.is_valid() {
            own_loose_point
        } else {
            point.clone()
        };
        let loose_edge = if own_loose_edge.is_valid() {
            own_loose_edge
        } else {
            edge.clone()
        };
        let number = |name: &str| pruner.get(name).to::<f64>();
        let climb = number("climb");
        let reach = number("column_reach");
        let rings = (number("nudge") / NUDGE_STEP + 0.001).floor() as i64;
        let required = pruner.get("required").to::<PackedVector3Array>();
        let required_reach = number("required_reach");

        let points = nav.get("points").to::<PackedVector3Array>();
        let packed_edges = nav.get("edges").to::<PackedInt32Array>();
        let edges = packed_edges.as_slice().as_chunks::<2>().0;
        let mut moved = points.as_slice().to_vec();
        let mut nudged = 0_i64;
        let test_point = point.is_valid();
        let mut state: Vec<State> = moved
            .iter_mut()
            .map(|at| {
                let p = *at;
                if !test_point || !point_hit(&point, p) {
                    return State::Strict;
                }
                let clear = (1..=rings)
                    .flat_map(|ring| (0..NUDGE_DIRECTIONS).map(move |d| (ring, d)))
                    .map(|(ring, d)| {
                        p + around(d, NUDGE_DIRECTIONS) * (ring as f64 * NUDGE_STEP) as f32
                    })
                    .find(|spot| !point_hit(&point, *spot));
                if let Some(spot) = clear {
                    *at = spot;
                    nudged += 1;
                    State::Strict
                } else if has_loose && !point_hit(&loose_point, p) {
                    State::Loose
                } else {
                    State::Drop
                }
            })
            .collect();

        let mut kept: Vec<[i32; 2]> = Vec::new();
        let mut loose = Vec::new();
        for &pair in edges {
            let (a, b) = ends(pair);
            if state[a] == State::Drop || state[b] == State::Drop {
                continue;
            }
            let (from, to) = (moved[a], moved[b]);
            if state[a] == State::Strict
                && state[b] == State::Strict
                && !level_change_blocked(&edge, &point, from, to, climb, reach)
            {
                kept.push(pair);
            } else if has_loose
                && !level_change_blocked(&loose_edge, &loose_point, from, to, climb, reach)
            {
                loose.push((pair, from.distance_to(to)));
            }
        }

        let (joined, joined_points) = joining(&mut state, &kept, loose);
        kept.extend_from_slice(&joined);
        let bridged = bridges(
            &state,
            &moved,
            edges,
            &kept,
            required.as_slice(),
            required_reach,
        );
        kept.extend_from_slice(&bridged);
        for (name, value) in [
            ("nudged", nudged),
            ("joined_points", joined_points),
            ("joined_edges", joined.len() as i64),
            ("bridged_edges", bridged.len() as i64),
        ] {
            pruner.set(name, &value.to_variant());
        }
        let keep: Vec<bool> = state.iter().map(|s| *s != State::Drop).collect();
        compact(&mut nav, &keep, &moved, &kept)
    }
}
