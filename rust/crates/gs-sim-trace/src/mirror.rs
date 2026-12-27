//! A map's static collision as a bounding-volume hierarchy over convex pieces: ray, box sweep and
//! point contents without a physics server. Built once at map load from the scene's shapes (or
//! read back from a baked blob, [`Mirror::to_bytes`]), then read-only and shared across threads.
//! Moving bodies (doors, platforms, loose props) are dynamic lists, re-posed as they move
//! ([`crate::moving`]). Rays and point contents match Godot Physics within float noise. A box sweep over a
//! mirror built [`Mirror::with_shapes`] is Godot's `cast_motion` to the bit ([`crate::gjk`]): the
//! shapes are visited by where the swept box first nears them and the walk stops once no later
//! shape can end nearer; without shapes it is the pieces' exact contact.

use crate::gjk::{CLEAR, F3, GShape, Mover, cast_aabb, narrow};
use crate::moving::Moving;
use crate::piece::{Piece, V3, add, scale, sub, unit};
use crate::sat::{Capsule, Rest, solve};
use std::cell::{Cell, RefCell};
use std::sync::RwLock;

/// Per-thread scratch for box sweeps: candidate shapes by entry, and a concave shape's faces.
struct Scratch {
    cands: Vec<(f64, usize)>,
    faces: Vec<(u32, f64)>,
}

thread_local! {
    static SCRATCH: RefCell<Scratch> = const {
        RefCell::new(Scratch { cands: Vec::new(), faces: Vec::new() })
    };
}

const LEAF: usize = 4;

/// `TEST_MOTION_MARGIN_MIN_VALUE`: `rest_info`'s least margin, the one the motor's probes use.
const REST_MARGIN: f32 = 0.0001;

/// Slack on the capsule's bounds when picking shapes to test: past the margin and float noise.
const NEAR: f64 = 0.001;

/// The first thing a query met.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// How far along the motion, 0 to 1.
    pub fraction: f64,
    /// The surface normal, facing the ray or box.
    pub normal: V3,
    /// Which piece: static index, or `statics + i` for dynamic piece `i`.
    pub piece: usize,
    /// The box started overlapping (box sweeps only).
    pub start_solid: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Node {
    pub lo: V3,
    pub hi: V3,
    /// Leaf: first entry in `order`; inner: index of the right child (the left is the next node).
    pub first: usize,
    /// Pieces in a leaf; 0 for an inner node.
    pub count: usize,
}

/// A map's collision mirror.
#[derive(Debug, Default)]
pub struct Mirror {
    pieces: Vec<Piece>,
    nodes: Vec<Node>,
    order: Vec<usize>,
    dynamic: RwLock<Moving<Piece>>,
    shapes: Vec<GShape>,
    shape_nodes: Vec<Node>,
    shape_order: Vec<usize>,
    dynamic_shapes: RwLock<Moving<GShape>>,
}

/// A hierarchy over `bounds` (any order): its nodes and the leaf order.
pub(crate) fn tree(bounds: &[[V3; 2]]) -> (Vec<Node>, Vec<usize>) {
    let mut nodes = Vec::new();
    let mut order: Vec<usize> = (0..bounds.len()).collect();
    if !bounds.is_empty() {
        build(bounds, &mut nodes, &mut order, 0, bounds.len());
    }
    (nodes, order)
}

fn build(
    bounds: &[[V3; 2]],
    nodes: &mut Vec<Node>,
    order: &mut [usize],
    first: usize,
    count: usize,
) -> usize {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for &i in &order[first..first + count] {
        for a in 0..3 {
            lo[a] = lo[a].min(bounds[i][0][a]);
            hi[a] = hi[a].max(bounds[i][1][a]);
        }
    }
    let at = nodes.len();
    nodes.push(Node {
        lo,
        hi,
        first,
        count,
    });
    if count <= LEAF {
        return at;
    }
    let ext = sub(hi, lo);
    let axis = (0..3).fold(0, |b, a| if ext[a] > ext[b] { a } else { b });
    let centre = |i: usize| bounds[i][0][axis] + bounds[i][1][axis];
    let half = count / 2;
    order[first..first + count]
        .select_nth_unstable_by(half, |a, b| centre(*a).total_cmp(&centre(*b)));
    build(bounds, nodes, order, first, half);
    let right = build(bounds, nodes, order, first + half, count - half);
    nodes[at].first = right;
    nodes[at].count = 0;
    at
}

/// The parameter of the segment `from + t * delta` where it enters the box, if it does within
/// `[0, limit]`.
fn seg_box(from: V3, inv: V3, lo: V3, hi: V3, limit: f64) -> Option<f64> {
    let (mut t0, mut t1) = (0.0_f64, limit);
    for a in 0..3 {
        if inv[a].is_infinite() {
            if from[a] < lo[a] || from[a] > hi[a] {
                return None;
            }
            continue;
        }
        let (mut n, mut f) = ((lo[a] - from[a]) * inv[a], (hi[a] - from[a]) * inv[a]);
        if n > f {
            std::mem::swap(&mut n, &mut f);
        }
        t0 = t0.max(n);
        t1 = t1.min(f);
        if t0 > t1 {
            return None;
        }
    }
    Some(t0)
}

fn inverse(delta: V3) -> V3 {
    delta.map(|d| if d == 0.0 { f64::INFINITY } else { 1.0 / d })
}

impl Mirror {
    /// A mirror over `pieces` (any order), with no dynamic entries.
    pub fn new(pieces: Vec<Piece>) -> Mirror {
        Mirror::with_shapes(pieces, Vec::new())
    }

    /// A mirror over `pieces` and the Godot `shapes` they were cut from (each naming its range
    /// of `pieces`), whose box sweep is Godot's `cast_motion`.
    pub fn with_shapes(pieces: Vec<Piece>, shapes: Vec<GShape>) -> Mirror {
        let bounds: Vec<[V3; 2]> = pieces.iter().map(|p| [p.lo, p.hi]).collect();
        let (nodes, order) = tree(&bounds);
        let bounds: Vec<[V3; 2]> = shapes.iter().map(|s| [s.lo, s.hi]).collect();
        let (shape_nodes, shape_order) = tree(&bounds);
        Mirror {
            pieces,
            nodes,
            order,
            dynamic: RwLock::new(Moving::default()),
            shapes,
            shape_nodes,
            shape_order,
            dynamic_shapes: RwLock::new(Moving::default()),
        }
    }

    /// The engine shape a [`Hit::piece`] came from.
    pub fn shape_of(&self, piece: usize) -> Option<u32> {
        let statics = self.len();
        if piece < statics {
            return self.pieces().get(piece).map(|p| p.shape);
        }
        let dynamic = self.dynamic.read().unwrap_or_else(|e| e.into_inner());
        dynamic.items().get(piece - statics).map(|p| p.shape)
    }

    /// The static Godot shapes, in the order given.
    pub fn shapes(&self) -> &[GShape] {
        &self.shapes
    }

    /// Replaces the dynamic shapes (posed); their piece ranges index the dynamic pieces.
    pub fn set_dynamic_shapes(&self, shapes: Vec<GShape>) {
        self.dynamic_shapes
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .edit(|all| *all = shapes);
    }

    /// How many static pieces.
    pub fn len(&self) -> usize {
        self.pieces.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    /// The static pieces, in build order.
    pub fn pieces(&self) -> &[Piece] {
        &self.pieces
    }

    /// Replaces the dynamic pieces (already posed in world space).
    pub fn set_dynamic(&self, pieces: Vec<Piece>) {
        self.dynamic
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .edit(|all| *all = pieces);
    }

    /// Edits the dynamic pieces and shapes in place, as one step to every query: a few that moved
    /// among many that did not. Their number and order must not change.
    pub fn edit_dynamic(&self, change: impl FnOnce(&mut [Piece], &mut [GShape])) {
        // The order `cast_shapes` takes them in.
        let mut shapes = self
            .dynamic_shapes
            .write()
            .unwrap_or_else(|e| e.into_inner());
        let mut pieces = self.dynamic.write().unwrap_or_else(|e| e.into_inner());
        pieces.edit(|p| shapes.edit(|s| change(p, s)));
    }

    /// How many dynamic pieces.
    pub fn dynamic_len(&self) -> usize {
        self.dynamic
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .items()
            .len()
    }

    /// Walks the leaves whose box (grown by `grow`) the segment enters before the best hit so far;
    /// `test` answers a piece and returns its fraction when it is the new best.
    fn walk(
        &self,
        from: V3,
        delta: V3,
        grow: V3,
        mask: u32,
        mut test: impl FnMut(usize, &Piece, f64) -> Option<f64>,
    ) {
        let inv = inverse(delta);
        let mut best = 1.0_f64;
        let mut stack = [0usize; 64];
        let mut top = usize::from(!self.nodes.is_empty());
        while top > 0 {
            top -= 1;
            let idx = stack[top];
            let node = self.nodes[idx];
            let (lo, hi) = (sub(node.lo, grow), add(node.hi, grow));
            if seg_box(from, inv, lo, hi, best).is_none() {
                continue;
            }
            if node.count > 0 {
                for &i in &self.order[node.first..node.first + node.count] {
                    let p = &self.pieces[i];
                    if p.layer & mask != 0
                        && let Some(t) = test(i, p, best)
                    {
                        best = t;
                    }
                }
            } else if top + 2 <= stack.len() {
                stack[top] = node.first;
                stack[top + 1] = idx + 1;
                top += 2;
            }
        }
        let dynamic = self.dynamic.read().unwrap_or_else(|e| e.into_inner());
        let best = Cell::new(best);
        dynamic.each(
            |lo, hi| seg_box(from, inv, sub(lo, grow), add(hi, grow), best.get()).is_some(),
            |k, p| {
                if p.layer & mask != 0
                    && let Some(t) = test(self.pieces.len() + k, p, best.get())
                {
                    best.set(t);
                }
                false
            },
        );
    }

    /// The ray from `from` to `to` against every piece on `mask`: the nearest hit, if any.
    pub fn ray(&self, from: V3, to: V3, mask: u32) -> Option<Hit> {
        let delta = sub(to, from);
        let mut out = None;
        self.walk(from, delta, [0.0; 3], mask, |i, p, best| {
            let (t, normal) = p.ray(from, delta)?;
            if t >= best && out.is_some() {
                return None;
            }
            out = Some(Hit {
                fraction: t,
                normal,
                piece: i,
                start_solid: false,
            });
            Some(t)
        });
        out
    }

    /// The engine shapes on `mask` the box of `half` extents at `at` overlaps.
    fn inside_shapes(&self, at: V3, half: V3, mask: u32) -> Vec<u32> {
        let mut shapes = Vec::new();
        self.walk(at, [0.0; 3], half, mask, |_, p, _| {
            if !shapes.contains(&p.shape) && p.sweep(at, [0.0; 3], half).is_some() {
                shapes.push(p.shape);
            }
            None
        });
        shapes
    }

    /// The axis-aligned box of `half` extents centred at `from` moved by `motion`: the first
    /// contact, if any. As Godot's `cast_motion`, every shape the box starts inside of is
    /// ignored, so `start_solid` stays false for a box the mirror's shapes all came from. With
    /// shapes the fraction is Godot's safe fraction and the normal the pieces' contact normal.
    pub fn sweep(&self, from: V3, motion: V3, half: V3, mask: u32) -> Option<Hit> {
        let none = self.shapes.is_empty()
            && self
                .dynamic_shapes
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .items()
                .is_empty();
        if none {
            return self.sweep_pieces(from, motion, half, mask);
        }
        self.cast_shapes(from, motion, Mover::Box(narrow(half)), half, mask, |best| {
            let (low, _, s, moving) = best.filter(|b| b.0 < 1.0)?;
            Some(self.shape_hit(s, moving, from, motion, half, f64::from(low)))
        })
    }

    /// Godot's `cast_motion` of `mover` centred at `from` (identity basis) over the engine
    /// shapes on `mask`: the safe and unsafe fractions, (1, 1) when nothing is in the way.
    /// Shapes the mover starts inside of are ignored, as the engine does.
    pub fn cast_motion(&self, from: V3, motion: V3, mover: Mover, mask: u32) -> (f32, f32) {
        let half = mover.half().map(f64::from);
        self.cast_shapes(from, motion, mover, half, mask, |best| {
            best.filter(|b| b.0 < 1.0)
                .map_or((1.0, 1.0), |(low, hi, _, _)| (low, hi))
        })
    }

    /// Godot's `rest_info` for an upright capsule centred at `at` (identity basis) over the
    /// engine shapes on `mask`, at the engine's least margin: the deepest contact's point on the
    /// shape, its normal (shape towards capsule when they overlap) and the shape's index (statics
    /// first, then dynamic shapes), or `None`.
    pub fn rest_info(
        &self,
        at: V3,
        radius: f32,
        height: f32,
        mask: u32,
    ) -> Option<(F3, F3, usize)> {
        let q = Capsule {
            at: narrow(at),
            radius,
            height,
        };
        let mut rest = Rest::default();
        self.each_near(at, radius, height, mask, |i, s| {
            rest.feed(&q, s, REST_MARGIN, i);
            false
        });
        rest.shape.map(|i| (rest.point, rest.normal, i))
    }

    /// Godot's `intersect_shape` for the same capsule as a yes or no: whether any engine shape
    /// on `mask` overlaps it (no margin).
    pub fn intersect(&self, at: V3, radius: f32, height: f32, mask: u32) -> bool {
        let q = Capsule {
            at: narrow(at),
            radius,
            height,
        };
        let mut hit = false;
        self.each_near(at, radius, height, mask, |_, s| {
            hit = solve(&q, s, 0.0, None);
            hit
        });
        hit
    }

    /// Every engine shape on `mask` whose bounds come near the capsule's, statics by the tree
    /// then dynamic shapes, until `visit` returns true.
    fn each_near(
        &self,
        at: V3,
        radius: f32,
        height: f32,
        mask: u32,
        mut visit: impl FnMut(usize, &GShape) -> bool,
    ) {
        let half = [
            f64::from(radius),
            f64::from(height) * 0.5,
            f64::from(radius),
        ];
        let grow = add(half, [NEAR; 3]);
        let (lo, hi) = (sub(at, grow), add(at, grow));
        let near = |a: V3, b: V3| (0..3).all(|k| a[k] <= hi[k] && b[k] >= lo[k]);
        let mut stack = [0usize; 64];
        let mut top = usize::from(!self.shape_nodes.is_empty());
        while top > 0 {
            top -= 1;
            let idx = stack[top];
            let node = self.shape_nodes[idx];
            if !near(node.lo, node.hi) {
                continue;
            }
            if node.count > 0 {
                for &i in &self.shape_order[node.first..node.first + node.count] {
                    let s = &self.shapes[i];
                    if s.layer & mask != 0 && near(s.lo, s.hi) && visit(i, s) {
                        return;
                    }
                }
            } else if top + 2 <= stack.len() {
                stack[top] = node.first;
                stack[top + 1] = idx + 1;
                top += 2;
            }
        }
        let dynamic_shapes = self
            .dynamic_shapes
            .read()
            .unwrap_or_else(|e| e.into_inner());
        let statics = self.shapes.len();
        dynamic_shapes.each(near, |k, s| s.layer & mask != 0 && visit(statics + k, s));
    }

    /// The engine-shape cast both [`Self::sweep`] and [`Self::cast_motion`] run: `done` gets the
    /// best (safe, unsafe, shape, moving) found. `half` bounds `mover` for the entry culling.
    fn cast_shapes<R>(
        &self,
        from: V3,
        motion: V3,
        mover: Mover,
        half: V3,
        mask: u32,
        done: impl FnOnce(Option<(f32, f32, &GShape, bool)>) -> R,
    ) -> R {
        let dynamic_shapes = self
            .dynamic_shapes
            .read()
            .unwrap_or_else(|e| e.into_inner());
        let (f, m) = (narrow(from), narrow(motion));
        let aabb = cast_aabb(f, mover.half(), m);
        let inv = inverse(motion);
        let grow = add(half, [CLEAR; 3]);
        let entry = |lo: V3, hi: V3| seg_box(from, inv, sub(lo, grow), add(hi, grow), 1.0);
        let statics = self.shapes.len();
        let shape = |i: usize| {
            if i < statics {
                &self.shapes[i]
            } else {
                &dynamic_shapes.items()[i - statics]
            }
        };
        SCRATCH.with(|cell| {
            let mut guard = cell.borrow_mut();
            let Scratch { cands, faces } = &mut *guard;
            cands.clear();
            let mut stack = [0usize; 64];
            let mut top = usize::from(!self.shape_nodes.is_empty());
            while top > 0 {
                top -= 1;
                let idx = stack[top];
                let node = self.shape_nodes[idx];
                if entry(node.lo, node.hi).is_none() {
                    continue;
                }
                if node.count > 0 {
                    for &i in &self.shape_order[node.first..node.first + node.count] {
                        let s = &self.shapes[i];
                        if s.layer & mask != 0
                            && let Some(t) = entry(s.lo, s.hi)
                        {
                            cands.push((t, i));
                        }
                    }
                } else if top + 2 <= stack.len() {
                    stack[top] = node.first;
                    stack[top + 1] = idx + 1;
                    top += 2;
                }
            }
            dynamic_shapes.each(
                |lo, hi| entry(lo, hi).is_some(),
                |k, s| {
                    if s.layer & mask != 0
                        && let Some(t) = entry(s.lo, s.hi)
                    {
                        cands.push((t, statics + k));
                    }
                    false
                },
            );
            cands.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            // A shape first nearer than `t` ends its bisection no lower than `t` less the last
            // bracket (0.75 * 0.5^7 < CLEAR), so none past `best + CLEAR` can beat `best`.
            // Godot carries the last bisection fraction into the next shape's whole-motion test
            // (see `GShape::cast_carried`). Its broadphase order shifts as the BVH re-optimises,
            // so shapes skipped only by that test are retried with the best hit's carry.
            // That order is not reproducible from here: `GodotBroadPhase3DBVH` culls in tree
            // order, and the tree moves with every body's update (a leaf's items swap on each
            // removal, `incremental_optimize` reinserts one item a tick), players included. Only
            // a port of `BVH_Tree` fed every space update in Godot's order would match it, so
            // the casts a carry decides (the motor parity audit's `cast_diff`, under 0.1% of
            // casts on every FC map, some a whole bracket apart) stay a known gap.
            let mut best: Option<(f32, f32, usize)> = None;
            let mut carried = 1.0_f32;
            let mut retry = Vec::new();
            for &(t, i) in cands.iter() {
                if best.is_some_and(|(low, _, _)| t > f64::from(low) + CLEAR) {
                    break;
                }
                match shape(i).cast_mover(f, m, mover, &aabb, entry, faces, carried) {
                    Ok((low, hi, last)) => {
                        carried = last;
                        if best.is_none_or(|(b, _, _)| low < b) {
                            best = Some((low, hi, i));
                        }
                    }
                    Err(true) => retry.push((t, i)),
                    Err(false) => {}
                }
            }
            let mut tried = 1.0_f32;
            while let Some((low, _, _)) = best
                && carried < tried
            {
                tried = carried;
                for &(t, i) in &retry {
                    if t > f64::from(low) + CLEAR || best.is_some_and(|(_, _, b)| b == i) {
                        continue;
                    }
                    if let Ok((l, u, last)) =
                        shape(i).cast_mover(f, m, mover, &aabb, entry, faces, tried)
                        && best.is_none_or(|(b, _, _)| l < b)
                    {
                        best = Some((l, u, i));
                        carried = last;
                    }
                }
            }
            done(best.map(|(low, hi, i)| (low, hi, shape(i), i >= statics)))
        })
    }

    /// The hit on shape `s` at Godot's `fraction`: the normal of the nearest of its pieces.
    fn shape_hit(
        &self,
        s: &GShape,
        moving: bool,
        from: V3,
        motion: V3,
        half: V3,
        fraction: f64,
    ) -> Hit {
        let dynamic = self.dynamic.read().unwrap_or_else(|e| e.into_inner());
        let (pieces, base) = if moving {
            (dynamic.items(), self.pieces.len())
        } else {
            (&self.pieces[..], 0)
        };
        let [first, end] = s.pieces.map(|k| (k as usize).min(pieces.len()));
        let first = first.min(end);
        let mut normal = unit(scale(motion, -1.0)).unwrap_or([0.0, 1.0, 0.0]);
        let mut piece = base + first;
        let mut nearest = f64::INFINITY;
        for (k, p) in pieces[first..end].iter().enumerate() {
            if let Some((t, n, _)) = p.sweep(from, motion, half)
                && t < nearest
            {
                nearest = t;
                normal = n;
                piece = base + first + k;
            }
        }
        Hit {
            fraction,
            normal,
            piece,
            start_solid: false,
        }
    }

    /// [`Mirror::sweep`] over the pieces alone: their exact first contact.
    fn sweep_pieces(&self, from: V3, motion: V3, half: V3, mask: u32) -> Option<Hit> {
        let inside = self.inside_shapes(from, half, mask);
        let mut out = None;
        self.walk(from, motion, half, mask, |i, p, best| {
            if inside.contains(&p.shape) {
                return None;
            }
            let (t, normal, start_solid) = p.sweep(from, motion, half)?;
            if t >= best && out.is_some() {
                return None;
            }
            out = Some(Hit {
                fraction: t,
                normal,
                piece: i,
                start_solid,
            });
            Some(t)
        });
        out
    }

    /// The layers of every solid on `mask` that holds `p` (Source's point contents), 0 for none.
    pub fn point_contents(&self, p: V3, mask: u32) -> u32 {
        let mut layers = 0;
        let inside = |lo: V3, hi: V3| (0..3).all(|a| p[a] >= lo[a] - 1e-6 && p[a] <= hi[a] + 1e-6);
        let mut stack = [0usize; 64];
        let mut top = usize::from(!self.nodes.is_empty());
        while top > 0 {
            top -= 1;
            let idx = stack[top];
            let node = self.nodes[idx];
            if !inside(node.lo, node.hi) {
                continue;
            }
            if node.count > 0 {
                for &i in &self.order[node.first..node.first + node.count] {
                    let q = &self.pieces[i];
                    if q.layer & mask != 0 && q.contains(p) {
                        layers |= q.layer & mask;
                    }
                }
            } else if top + 2 <= stack.len() {
                stack[top] = node.first;
                stack[top + 1] = idx + 1;
                top += 2;
            }
        }
        let dynamic = self.dynamic.read().unwrap_or_else(|e| e.into_inner());
        dynamic.each(inside, |_, q| {
            if q.layer & mask != 0 && q.contains(p) {
                layers |= q.layer & mask;
            }
            false
        });
        layers
    }

    /// The point a hit lies at along `from` to `to`.
    pub fn at(from: V3, to: V3, fraction: f64) -> V3 {
        add(from, scale(sub(to, from), fraction))
    }
}
