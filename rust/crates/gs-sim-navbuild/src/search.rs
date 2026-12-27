//! Godot's `AStar3D::get_id_path` over a packed copy of one filter's search graph, step for step: `f32` scores,
//! the same binary heap (`SortArray`'s push/pop, ties to the larger g), neighbours in the order the engine stores
//! them, disabled points skipped, and the same "closest point" a partial path ends on. What it drops is the
//! engine's linear `open_list.find` on every decrease-key and its pointer-chasing per point, which on a
//! 600 thousand point map were most of a 12-16 ms search.
//!
//! The graph is read-only after [`SearchGraph::new`] (bar [`SearchGraph::set_weight`] between searches), and the
//! per-search scratch is the caller's ([`Scratch`]), so worker threads share one graph.

use gs_sim_math::Vec3;

/// One filter's search graph: point `i` at `points[i]`, arrival weight `weights[i]`, `enabled[i]` false when the
/// filter keeps it out; its outgoing links are `links[starts[i] .. starts[i + 1]]`, in the engine's order.
pub struct SearchGraph {
    points: Vec<Vec3>,
    weights: Vec<f32>,
    enabled: Vec<bool>,
    starts: Vec<u32>,
    links: Vec<u32>,
}

/// A search's working arrays, sized to the graph on first use and reused: a point's scores only count when its
/// `open_pass` is this search's pass, so nothing is cleared between searches.
#[derive(Default)]
pub struct Scratch {
    pass: u32,
    open_pass: Vec<u32>,
    closed_pass: Vec<u32>,
    g: Vec<f32>,
    f: Vec<f32>,
    abs_g: Vec<f32>,
    abs_f: Vec<f32>,
    prev: Vec<u32>,
    /// Where each open point sits in `open` (the engine finds it by a linear scan).
    slot: Vec<u32>,
    open: Vec<u32>,
}

impl Scratch {
    fn begin(&mut self, n: usize) {
        if self.open_pass.len() != n || self.pass == u32::MAX {
            *self = Scratch {
                open_pass: vec![0; n],
                closed_pass: vec![0; n],
                g: vec![0.0; n],
                f: vec![0.0; n],
                abs_g: vec![0.0; n],
                abs_f: vec![0.0; n],
                prev: vec![0; n],
                slot: vec![0; n],
                ..Scratch::default()
            };
        }
        self.pass += 1;
        self.open.clear();
    }

    /// `SortPoints`: whether `a` is worse than `b` (larger f; on equal f, smaller g).
    #[inline]
    fn worse(&self, a: u32, b: u32) -> bool {
        let (fa, fb) = (self.f[a as usize], self.f[b as usize]);
        if fa > fb {
            true
        } else if fa < fb {
            false
        } else {
            self.g[a as usize] < self.g[b as usize]
        }
    }

    #[inline]
    fn put(&mut self, at: usize, point: u32) {
        self.open[at] = point;
        self.slot[point as usize] = at as u32;
    }

    /// `SortArray::push_heap(0, hole, 0, value)`.
    fn push_heap(&mut self, mut hole: usize, value: u32) {
        while hole > 0 {
            let parent = (hole - 1) / 2;
            let above = self.open[parent];
            if !self.worse(above, value) {
                break;
            }
            self.put(hole, above);
            hole = parent;
        }
        self.put(hole, value);
    }

    /// `SortArray::pop_heap(0, len)` followed by the engine's `remove_at(len - 1)`.
    fn pop_heap(&mut self) {
        let len = self.open.len();
        let last = len - 1;
        let value = self.open[last];
        // The top goes to the end and is removed; adjust_heap over the first `last` with the old end as value.
        let mut hole = 0usize;
        let mut second = 2;
        while second < last {
            if self.worse(self.open[second], self.open[second - 1]) {
                second -= 1;
            }
            let moved = self.open[second];
            self.put(hole, moved);
            hole = second;
            second = 2 * (second + 1);
        }
        if second == last {
            let moved = self.open[second - 1];
            self.put(hole, moved);
            hole = second - 1;
        }
        self.open.truncate(last);
        if last > 0 {
            self.push_heap(hole, value);
        }
    }
}

/// `Vector3::distance_to` in `f32`, summed in the engine's order.
#[inline]
fn distance(a: Vec3, b: Vec3) -> f32 {
    let (x, y, z) = (b.x - a.x, b.y - a.y, b.z - a.z);
    (x * x + y * y + z * z).sqrt()
}

impl SearchGraph {
    /// Each enabled point's two-way piece ([`crate::graph::joined_pieces`] over the connections as loaded).
    pub fn pieces(&self) -> Vec<i32> {
        let edges = crate::graph::Adjacency {
            starts: self.starts.clone(),
            targets: self.links.clone(),
        };
        crate::graph::joined_pieces(&edges, &self.enabled)
    }

    /// The graph, or `None` when the arrays do not fit together.
    pub fn new(
        points: Vec<Vec3>,
        weights: Vec<f32>,
        enabled: Vec<bool>,
        starts: Vec<u32>,
        links: Vec<u32>,
    ) -> Option<Self> {
        let n = points.len();
        if weights.len() != n || enabled.len() != n || starts.len() != n + 1 || starts[0] != 0 {
            return None;
        }
        if starts[n] as usize != links.len() || starts.windows(2).any(|w| w[1] < w[0]) {
            return None;
        }
        if links.iter().any(|&k| k as usize >= n) {
            return None;
        }
        Some(SearchGraph {
            points,
            weights,
            enabled,
            starts,
            links,
        })
    }

    pub fn len(&self) -> usize {
        self.points.len()
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// The engine's `set_point_weight_scale`. False when `index` is off the graph.
    pub fn set_weight(&mut self, index: usize, weight: f32) -> bool {
        match self.weights.get_mut(index) {
            Some(w) => {
                *w = weight;
                true
            }
            None => false,
        }
    }

    /// `AStar3D::get_id_path(start, goal, allow_partial)` into `out` (cleared first): start to goal, or start to
    /// the closest point reached when partial is allowed, or nothing.
    pub fn id_path(
        &self,
        start: usize,
        goal: usize,
        allow_partial: bool,
        s: &mut Scratch,
        out: &mut Vec<u32>,
    ) {
        out.clear();
        let n = self.points.len();
        if start >= n || goal >= n {
            return;
        }
        let (found, closest) = self.solve(start as u32, goal as u32, allow_partial, s);
        let end = if found {
            goal as u32
        } else {
            match closest {
                Some(c) if allow_partial => c,
                _ => return,
            }
        };
        let mut p = end;
        out.push(p);
        while p != start as u32 {
            p = s.prev[p as usize];
            out.push(p);
        }
        out.reverse();
    }

    /// `AStar3D::_solve`: whether the goal was reached, and `last_closest_point`.
    fn solve(
        &self,
        begin: u32,
        end: u32,
        allow_partial: bool,
        s: &mut Scratch,
    ) -> (bool, Option<u32>) {
        s.begin(self.points.len());
        let pass = s.pass;
        let mut closest: Option<u32> = None;
        if !self.enabled[begin as usize] {
            return (false, closest);
        }
        if begin == end {
            return (true, closest);
        }
        if !self.enabled[end as usize] && !allow_partial {
            return (false, closest);
        }
        let goal_at = self.points[end as usize];
        let b = begin as usize;
        let h = distance(self.points[b], goal_at);
        s.g[b] = 0.0;
        s.f[b] = h;
        s.abs_g[b] = 0.0;
        s.abs_f[b] = h;
        s.open.push(begin);
        s.slot[b] = 0;
        while let Some(&p) = s.open.first() {
            let pi = p as usize;
            let better = match closest {
                None => true,
                Some(c) => {
                    let c = c as usize;
                    s.abs_f[c] > s.abs_f[pi]
                        || (s.abs_f[c] >= s.abs_f[pi] && s.abs_g[c] > s.abs_g[pi])
                }
            };
            if better {
                closest = Some(p);
            }
            if p == end {
                return (true, closest);
            }
            s.pop_heap();
            s.closed_pass[pi] = pass;
            let (from, to) = (self.starts[pi] as usize, self.starts[pi + 1] as usize);
            for &e in &self.links[from..to] {
                let ei = e as usize;
                if !self.enabled[ei] || s.closed_pass[ei] == pass {
                    continue;
                }
                let tentative =
                    s.g[pi] + distance(self.points[pi], self.points[ei]) * self.weights[ei];
                let new_point = s.open_pass[ei] != pass;
                if new_point {
                    s.open_pass[ei] = pass;
                    s.open.push(e);
                } else if tentative >= s.g[ei] {
                    continue;
                }
                s.prev[ei] = p;
                s.g[ei] = tentative;
                s.f[ei] = tentative + distance(self.points[ei], goal_at);
                s.abs_g[ei] = tentative;
                s.abs_f[ei] = s.f[ei] - s.g[ei];
                let hole = if new_point {
                    s.open.len() - 1
                } else {
                    s.slot[ei] as usize
                };
                s.push_heap(hole, e);
            }
        }
        (false, closest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A grid `w` by `h`, 4-connected, with a few points disabled and weights varied.
    fn grid(w: usize, h: usize, seed: u64) -> SearchGraph {
        let mut rng = seed;
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };
        let n = w * h;
        let mut points = Vec::with_capacity(n);
        let mut weights = Vec::with_capacity(n);
        let mut enabled = Vec::with_capacity(n);
        for i in 0..n {
            points.push(Vec3::new(
                (i % w) as f32,
                (next() % 3) as f32 * 0.25,
                (i / w) as f32,
            ));
            weights.push(1.0 + (next() % 4) as f32 * 0.5);
            enabled.push(next() % 7 != 0);
        }
        let mut starts = vec![0u32];
        let mut links = Vec::new();
        for i in 0..n {
            let (x, z) = (i % w, i / w);
            if x + 1 < w {
                links.push((i + 1) as u32);
            }
            if z + 1 < h {
                links.push((i + w) as u32);
            }
            if x > 0 {
                links.push((i - 1) as u32);
            }
            if z > 0 {
                links.push((i - w) as u32);
            }
            starts.push(links.len() as u32);
        }
        SearchGraph::new(points, weights, enabled, starts, links).unwrap()
    }

    fn cost(g: &SearchGraph, path: &[u32]) -> f32 {
        path.windows(2)
            .map(|p| {
                distance(g.points[p[0] as usize], g.points[p[1] as usize])
                    * g.weights[p[1] as usize]
            })
            .sum()
    }

    /// Plain Dijkstra over the same costs: the reference optimum.
    fn best(g: &SearchGraph, start: usize, goal: usize) -> Option<f32> {
        let n = g.len();
        let mut d = vec![f32::INFINITY; n];
        let mut done = vec![false; n];
        d[start] = 0.0;
        loop {
            let mut u = usize::MAX;
            for i in 0..n {
                if !done[i] && d[i].is_finite() && (u == usize::MAX || d[i] < d[u]) {
                    u = i;
                }
            }
            if u == usize::MAX {
                return None;
            }
            if u == goal {
                return Some(d[u]);
            }
            done[u] = true;
            for &e in &g.links[g.starts[u] as usize..g.starts[u + 1] as usize] {
                let e = e as usize;
                if g.enabled[e] {
                    let c = d[u] + distance(g.points[u], g.points[e]) * g.weights[e];
                    if c < d[e] {
                        d[e] = c;
                    }
                }
            }
        }
    }

    #[test]
    fn finds_the_cheapest_path_or_none() {
        let g = grid(24, 18, 7);
        let mut s = Scratch::default();
        let mut out = Vec::new();
        let mut checked = 0;
        for start in (0..g.len()).step_by(13) {
            for goal in (0..g.len()).step_by(29) {
                if !g.enabled[start] || !g.enabled[goal] || start == goal {
                    continue;
                }
                g.id_path(start, goal, false, &mut s, &mut out);
                match best(&g, start, goal) {
                    None => assert!(out.is_empty()),
                    Some(b) => {
                        assert_eq!(
                            (out[0] as usize, *out.last().unwrap() as usize),
                            (start, goal)
                        );
                        for p in out.windows(2) {
                            let (a, b) = (p[0] as usize, p[1] as usize);
                            assert!(
                                g.links[g.starts[a] as usize..g.starts[a + 1] as usize]
                                    .contains(&(b as u32))
                            );
                        }
                        // The straight-line heuristic never overestimates with weights >= 1: optimal to rounding.
                        assert!(
                            (cost(&g, &out) - b).abs() <= 1e-3 * b.max(1.0),
                            "{} vs {}",
                            cost(&g, &out),
                            b
                        );
                    }
                }
                checked += 1;
            }
        }
        assert!(checked > 100);
    }

    #[test]
    fn partial_ends_on_the_closest_point_reached() {
        // Two rows joined by nothing: from the left row toward a goal in the right one.
        let points: Vec<Vec3> = (0..6).map(|i| Vec3::new(i as f32, 0.0, 0.0)).collect();
        let starts = vec![0, 1, 3, 4, 5, 6, 7];
        let links = vec![1, 0, 2, 1, 4, 3, 4];
        let g = SearchGraph::new(points, vec![1.0; 6], vec![true; 6], starts, links).unwrap();
        let mut s = Scratch::default();
        let mut out = Vec::new();
        g.id_path(0, 5, false, &mut s, &mut out);
        assert!(out.is_empty());
        g.id_path(0, 5, true, &mut s, &mut out);
        assert_eq!(out, vec![0, 1, 2]);
        g.id_path(3, 3, false, &mut s, &mut out);
        assert_eq!(out, vec![3]);
    }

    #[test]
    fn a_disabled_goal_is_only_a_partial_target() {
        let points: Vec<Vec3> = (0..3).map(|i| Vec3::new(i as f32, 0.0, 0.0)).collect();
        let g = SearchGraph::new(
            points,
            vec![1.0; 3],
            vec![true, true, false],
            vec![0, 1, 3, 4],
            vec![1, 0, 2, 1],
        )
        .unwrap();
        let mut s = Scratch::default();
        let mut out = Vec::new();
        g.id_path(0, 2, false, &mut s, &mut out);
        assert!(out.is_empty());
        g.id_path(0, 2, true, &mut s, &mut out);
        assert_eq!(out, vec![0, 1]);
    }

    #[test]
    fn rejects_arrays_that_do_not_fit() {
        let p = vec![Vec3::new(0.0, 0.0, 0.0); 2];
        assert!(
            SearchGraph::new(
                p.clone(),
                vec![1.0; 2],
                vec![true; 2],
                vec![0, 1, 2],
                vec![1, 5]
            )
            .is_none()
        );
        assert!(
            SearchGraph::new(p, vec![1.0; 1], vec![true; 2], vec![0, 1, 2], vec![1, 0]).is_none()
        );
    }
}
