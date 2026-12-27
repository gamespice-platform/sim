//! Whole-graph passes for editing and inspecting a navigation graph (gs-npc `GSNpcNavEdits`, the nav editor):
//! manual edits replayed by position, the connectivity check, and the window of points an editor draws and picks.
//!
//! Edits name points by where they are, never by index: a regenerated graph numbers its points differently, and an
//! edit whose point is no longer there is reported as stale instead of landing on a stranger.

use gs_sim_math::Vec3;
use std::collections::{HashMap, HashSet};

pub const OP_ADD: i32 = 0;
pub const OP_REMOVE: i32 = 1;
pub const OP_CONNECT: i32 = 2;
pub const OP_DISCONNECT: i32 = 3;
pub const OP_FLAG: i32 = 4;
pub const OP_UNFLAG: i32 = 5;
pub const OP_AREA: i32 = 6;

/// An added point this close to a live one is that point (a regenerate may place one where the edit did).
const SAME: f32 = 0.25;

#[derive(Clone, Copy, Debug)]
pub struct Op {
    pub kind: i32,
    pub a: Vec3,
    pub b: Vec3,
    pub value: i32,
}

#[derive(Clone, Debug, Default)]
pub struct Graph {
    pub points: Vec<Vec3>,
    pub areas: Vec<i32>,
    pub flags: Vec<i32>,
    /// Pairs, two-way.
    pub edges: Vec<i32>,
}

#[derive(Debug, Default)]
pub struct Applied {
    pub graph: Graph,
    pub applied: usize,
    /// The indices into the op list that found nothing to act on.
    pub stale: Vec<i32>,
}

/// The live point nearest [p] within [across] on the plane and [up] in height.
fn find(points: &[Vec3], dead: &[bool], p: Vec3, across: f32, up: f32) -> Option<usize> {
    let mut best = None;
    let mut best_d = f32::MAX;
    for (i, q) in points.iter().enumerate() {
        if dead[i] || (q.y - p.y).abs() > up {
            continue;
        }
        let (dx, dy, dz) = (q.x - p.x, q.y - p.y, q.z - p.z);
        let flat = dx * dx + dz * dz;
        if flat > across * across {
            continue;
        }
        let d = flat + dy * dy;
        if d < best_d {
            best_d = d;
            best = Some(i);
        }
    }
    best
}

fn key(a: usize, b: usize) -> (usize, usize) {
    if a < b { (a, b) } else { (b, a) }
}

/// [graph] with [ops] replayed in order.
pub fn apply(mut graph: Graph, ops: &[Op], across: f32, up: f32) -> Applied {
    let n = graph.points.len();
    graph.areas.resize(n, 0);
    graph.flags.resize(n, 0);
    let mut dead = vec![false; n];
    let mut removed: HashSet<(usize, usize)> = HashSet::new();
    let mut added: Vec<(usize, usize)> = Vec::new();
    let mut present: HashSet<(usize, usize)> = graph
        .edges
        .as_chunks::<2>()
        .0
        .iter()
        .map(|e| key(e[0] as usize, e[1] as usize))
        .collect();
    let mut out = Applied::default();

    for (at, op) in ops.iter().enumerate() {
        let done = if op.kind == OP_ADD {
            if find(&graph.points, &dead, op.a, SAME, SAME).is_none() {
                graph.points.push(op.a);
                graph.areas.push(op.value);
                graph.flags.push(0);
                dead.push(false);
            }
            true
        } else {
            let a = find(&graph.points, &dead, op.a, across, up);
            match (op.kind, a) {
                (_, None) => false,
                (OP_REMOVE, Some(i)) => {
                    dead[i] = true;
                    true
                }
                (OP_CONNECT | OP_DISCONNECT, Some(i)) => {
                    match find(&graph.points, &dead, op.b, across, up) {
                        Some(j) if j != i => {
                            let k = key(i, j);
                            if op.kind == OP_CONNECT {
                                removed.remove(&k);
                                if present.insert(k) {
                                    added.push(k);
                                }
                            } else if present.remove(&k) {
                                removed.insert(k);
                            }
                            true
                        }
                        _ => false,
                    }
                }
                (OP_FLAG, Some(i)) => {
                    graph.flags[i] |= op.value;
                    true
                }
                (OP_UNFLAG, Some(i)) => {
                    graph.flags[i] &= !op.value;
                    true
                }
                (OP_AREA, Some(i)) => {
                    graph.areas[i] = op.value;
                    true
                }
                _ => false,
            }
        };
        if done {
            out.applied += 1;
        } else {
            out.stale.push(at as i32);
        }
    }

    // Compact the removed points away and renumber the edges.
    let mut remap = vec![-1i32; graph.points.len()];
    let mut kept = Graph::default();
    for (i, p) in graph.points.iter().enumerate() {
        if dead[i] {
            continue;
        }
        remap[i] = kept.points.len() as i32;
        kept.points.push(*p);
        kept.areas.push(graph.areas[i]);
        kept.flags.push(graph.flags[i]);
    }
    let old = graph
        .edges
        .as_chunks::<2>()
        .0
        .iter()
        .map(|e| (e[0] as usize, e[1] as usize));
    for (a, b) in old.chain(added.iter().copied()) {
        // An edge cut and made again is in both lists; `present` says whether it survived, once.
        if !present.remove(&key(a, b)) {
            continue;
        }
        if remap[a] >= 0 && remap[b] >= 0 {
            kept.edges.push(remap[a]);
            kept.edges.push(remap[b]);
        }
    }
    out.graph = kept;
    out
}

#[derive(Debug, Default, PartialEq)]
pub struct Check {
    /// Separate pieces with the direction of every edge ignored.
    pub pieces: usize,
    /// Points in the largest set that all reach each other.
    pub main: usize,
    /// Points that set cannot walk to.
    pub unreachable: Vec<i32>,
    /// Points it can walk to that cannot walk back.
    pub trapped: Vec<i32>,
}

/// Which points of a graph with two-way [edges] and [oneway] pairs are cut off from the largest connected set.
pub fn check(count: usize, edges: &[i32], oneway: &[i32]) -> Check {
    let mut fwd = vec![Vec::new(); count];
    let mut back = vec![Vec::new(); count];
    let mut link = |a: i32, b: i32| {
        let (a, b) = (a as usize, b as usize);
        if a < count && b < count {
            fwd[a].push(b as u32);
            back[b].push(a as u32);
        }
    };
    for e in edges.as_chunks::<2>().0.iter() {
        link(e[0], e[1]);
        link(e[1], e[0]);
    }
    for e in oneway.as_chunks::<2>().0.iter() {
        link(e[0], e[1]);
    }

    // Kosaraju, iterative: finishing order forwards, then one flood per component backwards.
    let mut order = Vec::with_capacity(count);
    let mut seen = vec![false; count];
    let mut stack: Vec<(usize, usize)> = Vec::new();
    for s in 0..count {
        if seen[s] {
            continue;
        }
        seen[s] = true;
        stack.push((s, 0));
        while let Some((at, next)) = stack.pop() {
            if next < fwd[at].len() {
                stack.push((at, next + 1));
                let t = fwd[at][next] as usize;
                if !seen[t] {
                    seen[t] = true;
                    stack.push((t, 0));
                }
            } else {
                order.push(at);
            }
        }
    }
    let mut comp = vec![usize::MAX; count];
    let mut sizes = Vec::new();
    let mut work = Vec::new();
    for &s in order.iter().rev() {
        if comp[s] != usize::MAX {
            continue;
        }
        let c = sizes.len();
        comp[s] = c;
        let mut size = 1;
        work.push(s);
        while let Some(at) = work.pop() {
            for &t in &back[at] {
                let t = t as usize;
                if comp[t] == usize::MAX {
                    comp[t] = c;
                    size += 1;
                    work.push(t);
                }
            }
        }
        sizes.push(size);
    }

    let mut out = Check::default();
    let Some(main) = (0..sizes.len()).max_by_key(|&c| (sizes[c], usize::MAX - c)) else {
        return out;
    };
    out.main = sizes[main];

    let flood = |next: &[Vec<u32>]| {
        let mut hit: Vec<bool> = comp.iter().map(|&c| c == main).collect();
        let mut work: Vec<usize> = (0..count).filter(|&i| hit[i]).collect();
        while let Some(at) = work.pop() {
            for &t in &next[at] {
                if !hit[t as usize] {
                    hit[t as usize] = true;
                    work.push(t as usize);
                }
            }
        }
        hit
    };
    let from_main = flood(&fwd);
    let to_main = flood(&back);
    for i in 0..count {
        if !from_main[i] {
            out.unreachable.push(i as i32);
        } else if !to_main[i] {
            out.trapped.push(i as i32);
        }
    }

    let mut weak = vec![false; count];
    for s in 0..count {
        if weak[s] {
            continue;
        }
        out.pieces += 1;
        weak[s] = true;
        work.push(s);
        while let Some(at) = work.pop() {
            for &t in fwd[at].iter().chain(back[at].iter()) {
                if !weak[t as usize] {
                    weak[t as usize] = true;
                    work.push(t as usize);
                }
            }
        }
    }
    out
}

/// Metres a window's quantised coordinate steps by.
const STEP: f32 = 0.02;

/// The most edges a window carries, so its packed form stays inside one editor message.
const WINDOW_EDGES: usize = 800;

/// The part of a graph around one spot, small enough to send to an editor.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Window {
    pub centre: Vec3,
    pub points: Vec<Vec3>,
    pub flags: Vec<u16>,
    /// (a, b, one-way from a to b) by window index.
    pub edges: Vec<(u16, u16, bool)>,
}

/// The nearest [max] points within [range] of [centre] and the edges among them.
pub fn window(
    points: &[Vec3],
    flags: &[i32],
    edges: &[i32],
    oneway: &[i32],
    centre: Vec3,
    range: f32,
    max: usize,
) -> Window {
    let range = range.clamp(1.0, 600.0);
    let mut near: Vec<(f32, usize)> = points
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            let (dx, dy, dz) = (p.x - centre.x, p.y - centre.y, p.z - centre.z);
            let d = dx * dx + dy * dy + dz * dz;
            (d <= range * range).then_some((d, i))
        })
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    near.truncate(max.min(u16::MAX as usize));

    let mut at: HashMap<usize, u16> = HashMap::with_capacity(near.len());
    let mut out = Window {
        centre,
        ..Window::default()
    };
    for (slot, &(_, i)) in near.iter().enumerate() {
        at.insert(i, slot as u16);
        out.points.push(points[i]);
        out.flags.push(flags.get(i).copied().unwrap_or(0) as u16);
    }
    for (list, one) in [(edges, false), (oneway, true)] {
        for e in list.as_chunks::<2>().0.iter() {
            if out.edges.len() >= WINDOW_EDGES {
                break;
            }
            if let (Some(&a), Some(&b)) = (at.get(&(e[0] as usize)), at.get(&(e[1] as usize))) {
                out.edges.push((a, b, one));
            }
        }
    }
    out
}

impl Window {
    /// Little-endian: centre (3 f32), point count, edge count (u16), points (3 i16 steps from the centre, u16 flags),
    /// edges (2 u16, the second's top bit set for one-way).
    pub fn pack(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16 + self.points.len() * 8 + self.edges.len() * 4);
        for v in [self.centre.x, self.centre.y, self.centre.z] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&(self.points.len() as u16).to_le_bytes());
        out.extend_from_slice(&(self.edges.len() as u16).to_le_bytes());
        let q = |v: f32| (v / STEP).round().clamp(-32768.0, 32767.0) as i16;
        for (p, f) in self.points.iter().zip(&self.flags) {
            for v in [
                p.x - self.centre.x,
                p.y - self.centre.y,
                p.z - self.centre.z,
            ] {
                out.extend_from_slice(&q(v).to_le_bytes());
            }
            out.extend_from_slice(&f.to_le_bytes());
        }
        for &(a, b, one) in &self.edges {
            out.extend_from_slice(&a.to_le_bytes());
            out.extend_from_slice(&(b | if one { 0x8000 } else { 0 }).to_le_bytes());
        }
        out
    }

    /// The window [pack] made, or nothing for bytes that are not one.
    pub fn unpack(bytes: &[u8]) -> Option<Window> {
        let f32_at = |o: usize| Some(f32::from_le_bytes(bytes.get(o..o + 4)?.try_into().ok()?));
        let u16_at = |o: usize| Some(u16::from_le_bytes(bytes.get(o..o + 2)?.try_into().ok()?));
        let centre = Vec3::new(f32_at(0)?, f32_at(4)?, f32_at(8)?);
        let (np, ne) = (u16_at(12)? as usize, u16_at(14)? as usize);
        if bytes.len() != 16 + np * 8 + ne * 4 {
            return None;
        }
        let mut out = Window {
            centre,
            ..Window::default()
        };
        for i in 0..np {
            let o = 16 + i * 8;
            let d = |k: usize| Some(f32::from(u16_at(o + k * 2)? as i16) * STEP);
            out.points.push(Vec3::new(
                centre.x + d(0)?,
                centre.y + d(1)?,
                centre.z + d(2)?,
            ));
            out.flags.push(u16_at(o + 6)?);
        }
        for i in 0..ne {
            let o = 16 + np * 8 + i * 4;
            let (a, b) = (u16_at(o)?, u16_at(o + 2)?);
            let (b, one) = (b & 0x7fff, b & 0x8000 != 0);
            if a as usize >= np || b as usize >= np {
                return None;
            }
            out.edges.push((a, b, one));
        }
        Some(out)
    }

    /// The point whose centre the ray from [from] along [dir] passes closest, within [radius].
    pub fn pick(&self, from: Vec3, dir: Vec3, radius: f32) -> Option<usize> {
        let len = (dir.x * dir.x + dir.y * dir.y + dir.z * dir.z).sqrt();
        if len <= 0.0 {
            return None;
        }
        let d = Vec3::new(dir.x / len, dir.y / len, dir.z / len);
        let mut best: Option<(f32, usize)> = None;
        for (i, p) in self.points.iter().enumerate() {
            let (x, y, z) = (p.x - from.x, p.y - from.y, p.z - from.z);
            let along = x * d.x + y * d.y + z * d.z;
            if along <= 0.0 {
                continue;
            }
            let off = x * x + y * y + z * z - along * along;
            // Among the points the ray passes, the nearest to the eye: the one seen in front.
            if off <= radius * radius && best.is_none_or(|(a, _)| along < a) {
                best = Some((along, i));
            }
        }
        best.map(|(_, i)| i)
    }

    /// Line-list vertices with a palette index each: 0 point, 1 flagged point, 2 selected, 3 edge, 4 one-way edge.
    pub fn lines(&self, selected: &[i32]) -> (Vec<Vec3>, Vec<u8>) {
        let mut verts = Vec::new();
        let mut colours = Vec::new();
        let mut line = |a: Vec3, b: Vec3, c: u8| {
            verts.push(a);
            verts.push(b);
            colours.push(c);
            colours.push(c);
        };
        // Lifted off the floor the points sit on.
        let up = |p: Vec3| Vec3::new(p.x, p.y + 0.15, p.z);
        for (i, p) in self.points.iter().enumerate() {
            let chosen = selected.contains(&(i as i32));
            let (c, r) = if chosen {
                (2, 0.45)
            } else if self.flags[i] != 0 {
                (1, 0.2)
            } else {
                (0, 0.15)
            };
            let m = up(*p);
            line(
                Vec3::new(m.x - r, m.y, m.z),
                Vec3::new(m.x + r, m.y, m.z),
                c,
            );
            line(
                Vec3::new(m.x, m.y, m.z - r),
                Vec3::new(m.x, m.y, m.z + r),
                c,
            );
            line(*p, Vec3::new(m.x, m.y + r, m.z), c);
        }
        for &(a, b, one) in &self.edges {
            let (a, b) = (up(self.points[a as usize]), up(self.points[b as usize]));
            line(a, b, if one { 4 } else { 3 });
        }
        (verts, colours)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(n: usize) -> Graph {
        Graph {
            points: (0..n)
                .map(|i| Vec3::new(i as f32 * 2.0, 0.0, 0.0))
                .collect(),
            areas: vec![0; n],
            flags: vec![0; n],
            edges: (1..n as i32).flat_map(|i| [i - 1, i]).collect(),
        }
    }

    fn op(kind: i32, ax: f32, bx: f32, value: i32) -> Op {
        Op {
            kind,
            a: Vec3::new(ax, 0.0, 0.0),
            b: Vec3::new(bx, 0.0, 0.0),
            value,
        }
    }

    #[test]
    fn edits_follow_positions_and_report_stale() {
        let ops = [
            op(OP_REMOVE, 2.0, 0.0, 0),
            op(OP_CONNECT, 0.0, 4.0, 0),
            op(OP_FLAG, 4.2, 0.0, 8),
            op(OP_ADD, 20.0, 0.0, 1),
            op(OP_CONNECT, 6.0, 20.0, 0),
            op(OP_REMOVE, 40.0, 0.0, 0),
            op(OP_DISCONNECT, 4.0, 6.0, 0),
            op(OP_CONNECT, 4.0, 6.0, 0),
        ];
        let got = apply(row(4), &ops, 0.8, 1.2);
        assert_eq!(got.stale, vec![5]);
        assert_eq!(got.applied, 7);
        assert_eq!(got.graph.points.len(), 4);
        assert_eq!(got.graph.flags, vec![0, 8, 0, 0]);
        assert_eq!(got.graph.areas, vec![0, 0, 0, 1]);
        assert_eq!(got.graph.edges, vec![1, 2, 0, 1, 2, 3]);
        // Replaying on the result changes nothing more.
        let again = apply(got.graph.clone(), &ops[1..5], 0.8, 1.2);
        assert_eq!(again.graph.edges, got.graph.edges);
        assert_eq!(again.graph.points.len(), 4);
    }

    #[test]
    fn check_finds_islands_and_one_way_traps() {
        // 0-1-2 two-way, 2 -> 3 one-way (a drop), 4 alone.
        let got = check(5, &[0, 1, 1, 2], &[2, 3]);
        assert_eq!(got.pieces, 2);
        assert_eq!(got.main, 3);
        assert_eq!(got.trapped, vec![3]);
        assert_eq!(got.unreachable, vec![4]);
        assert_eq!(check(0, &[], &[]), Check::default());
    }

    #[test]
    fn window_packs_picks_and_draws() {
        let g = row(10);
        let w = window(&g.points, &g.flags, &g.edges, &[0, 1], g.points[0], 5.0, 50);
        assert_eq!(w.points.len(), 3);
        assert_eq!(w.edges.len(), 3);
        let back = Window::unpack(&w.pack()).unwrap();
        assert_eq!(back.edges, w.edges);
        assert!((back.points[2].x - 4.0).abs() < 0.03);
        assert_eq!(Window::unpack(&[1, 2, 3]), None);
        let hit = back.pick(Vec3::new(2.0, 10.0, 0.0), Vec3::new(0.0, -1.0, 0.0), 0.5);
        assert_eq!(hit, Some(1));
        let (verts, colours) = back.lines(&[1]);
        assert_eq!(verts.len(), colours.len());
        assert_eq!(verts.len(), 3 * 6 + 3 * 2);
    }
}
