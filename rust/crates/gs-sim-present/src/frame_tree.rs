//! A recording's call tree, summed a frame at a time: gs-profiler's `GSProfilerTree.add_frame` (`_roots`, `_sum`, `_pid`).
//!
//! The script names the nodes and builds the reports; this owns the ids, sums and per-frame samples.

use std::collections::HashMap;

const PHYSICS: i64 = 1;
const SCRIPTS: i64 = 2;
const STEP: i64 = 3;
const PROCESS: i64 = 4;
const RENDER: i64 = 5;
const WAIT: i64 = 6;
/// Traced span names have keys from here up; below are the engine roots.
pub const OFFSET: i64 = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Span {
    start: i64,
    end: i64,
    key: i64,
}

/// One node's totals over the recording.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    pub parent: i32,
    pub key: i64,
    pub incl_us: i64,
    pub excl_us: i64,
    pub calls: i64,
    pub max_us: i64,
    /// Its inclusive time in each frame it ran in.
    pub samples: Vec<i64>,
}

#[derive(Clone, Copy, Debug, Default)]
struct Sum {
    incl: i64,
    excl: i64,
    calls: i64,
}

/// The tree, with the scratch one frame needs.
#[derive(Debug, Default)]
pub struct FrameTree {
    pub nodes: Vec<Node>,
    pub frames: i64,
    child: HashMap<(i32, i64), i32>,
    roots: Vec<Span>,
    spans: Vec<Span>,
    parent: Vec<Option<usize>>,
    stack: Vec<usize>,
    ids: Vec<i32>,
    sums: Vec<Sum>,
    seen: Vec<i32>,
}

impl FrameTree {
    /// Adds one frame: `w` the record's five stamps, `events` (start, end, name) triples in end order and `ticks`
    /// (tick start, scripts end) pairs. Writes the frame flat as id, incl, excl, calls; false (and nothing) with no usable stamps.
    pub fn add_frame(
        &mut self,
        w: &[i64],
        events: &[i64],
        ticks: &[i64],
        flat: &mut Vec<i64>,
    ) -> bool {
        flat.clear();
        if w.len() < 5 || w[0] <= 0 || w[4] <= w[0] {
            return false;
        }
        self.fill_roots(w, ticks);
        self.merge(w[0], w[4], events);
        self.link();
        self.sum(flat);
        true
    }

    /// Frame, process, render, wait, physics and per-tick scripts and step intervals, in end order.
    fn fill_roots(&mut self, w: &[i64], ticks: &[i64]) {
        let (w0, w1, pre) = (w[0], w[4], w[2]);
        let out = &mut self.roots;
        out.clear();
        let mut push = |start, end, key| out.push(Span { start, end, key });
        let inside = |t: &&[i64; 2]| t[0] >= w0 && t[0] <= w1;
        let mut live = ticks.as_chunks::<2>().0.iter().filter(inside).peekable();
        let ticked = live.peek().is_some();
        let first = live.peek().map_or(w1, |t| t[0]);
        let post = if w[3] > 0 { w[3] } else { first };
        push(w0, if pre > 0 { pre } else { first }, PROCESS);
        if pre > 0 {
            push(pre, post, RENDER);
            if first > post {
                push(post, first, WAIT);
            }
        }
        while let Some(&[start, end]) = live.next() {
            let next = live.peek().map_or(w1, |t| t[0]);
            let tail = if end >= start && end <= next {
                end
            } else {
                next
            };
            push(start, tail, SCRIPTS);
            if next > tail {
                push(tail, next, STEP);
            }
        }
        if ticked {
            push(first, w1, PHYSICS);
        }
        push(w0, w1, 0);
    }

    /// Roots and events merged by end time, the event first on a tie; events are clipped to the frame.
    fn merge(&mut self, w0: i64, w1: i64, events: &[i64]) {
        self.spans.clear();
        let mut events = events.as_chunks::<3>().0.iter().peekable();
        for root in &self.roots {
            while let Some(e) = events.next_if(|e| e[1] <= root.end) {
                self.spans.extend(clipped(e, w0, w1));
            }
            self.spans.push(*root);
        }
        for e in events {
            self.spans.extend(clipped(e, w0, w1));
        }
    }

    /// Each span's parent: everything finished before a span and started inside it is its child.
    fn link(&mut self) {
        self.parent.clear();
        self.parent.resize(self.spans.len(), None);
        self.stack.clear();
        for (i, span) in self.spans.iter().enumerate() {
            while let Some(top) = self
                .stack
                .pop_if(|top| self.spans[*top].start >= span.start)
            {
                self.parent[top] = Some(i);
            }
            self.stack.push(i);
        }
    }

    /// Parents come after their children, so walking backwards meets every parent first.
    fn sum(&mut self, flat: &mut Vec<i64>) {
        self.ids.clear();
        self.ids.resize(self.spans.len(), -1);
        for i in (0..self.spans.len()).rev() {
            let span = self.spans[i];
            let above = self.parent[i].map_or(-1, |p| self.ids[p]);
            let id = self.id_of(above, span.key);
            self.ids[i] = id;
            let us = span.end - span.start;
            let row = &mut self.sums[id as usize];
            if row.calls == 0 {
                self.seen.push(id);
            }
            row.incl += us;
            row.excl += us;
            row.calls += 1;
            if above >= 0 {
                self.sums[above as usize].excl -= us;
            }
        }
        self.frames += 1;
        for id in self.seen.drain(..) {
            let row = std::mem::take(&mut self.sums[id as usize]);
            let node = &mut self.nodes[id as usize];
            node.incl_us += row.incl;
            node.excl_us += row.excl;
            node.calls += row.calls;
            node.max_us = node.max_us.max(row.incl);
            node.samples.push(row.incl);
            flat.extend([i64::from(id), row.incl, row.excl, row.calls]);
        }
    }

    fn id_of(&mut self, parent: i32, key: i64) -> i32 {
        let nodes = &mut self.nodes;
        let sums = &mut self.sums;
        *self.child.entry((parent, key)).or_insert_with(|| {
            nodes.push(Node {
                parent,
                key,
                ..Node::default()
            });
            sums.push(Sum::default());
            nodes.len() as i32 - 1
        })
    }
}

fn clipped(e: &[i64; 3], w0: i64, w1: i64) -> Option<Span> {
    let (start, end) = (e[0].max(w0), e[1].min(w1));
    (end > start).then_some(Span {
        start,
        end,
        key: e[2] + OFFSET,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(tree: &FrameTree, path: &[i64]) -> Node {
        let mut id = -1;
        for key in path {
            id = tree.child[&(id, *key)];
        }
        tree.nodes[id as usize].clone()
    }

    #[test]
    fn spans_nest_by_time_under_the_roots() {
        let mut tree = FrameTree::default();
        let mut flat = Vec::new();
        // Process 100..200, render 200..300, wait 300..400, one tick 400..600 with scripts to 500.
        let events = [410, 420, 1, 405, 450, 0, 110, 150, 2];
        let w = [100, 0, 200, 300, 600];
        let sorted = [110, 150, 2, 410, 420, 1, 405, 450, 0];
        assert_ne!(events, sorted);
        assert!(tree.add_frame(&w, &sorted, &[400, 500], &mut flat));
        assert_eq!(at(&tree, &[0]).incl_us, 500);
        assert_eq!(at(&tree, &[0]).excl_us, 0);
        assert_eq!(at(&tree, &[0, PROCESS, OFFSET + 2]).incl_us, 40);
        assert_eq!(at(&tree, &[0, PROCESS]).excl_us, 60);
        assert_eq!(at(&tree, &[0, RENDER]).incl_us, 100);
        assert_eq!(at(&tree, &[0, WAIT]).incl_us, 100);
        let caller = at(&tree, &[0, PHYSICS, SCRIPTS, OFFSET]);
        assert_eq!((caller.incl_us, caller.excl_us), (45, 35));
        assert_eq!(
            at(&tree, &[0, PHYSICS, SCRIPTS, OFFSET, OFFSET + 1]).calls,
            1
        );
        assert_eq!(at(&tree, &[0, PHYSICS, STEP]).incl_us, 100);
        assert_eq!(flat.len(), tree.nodes.len() * 4);
        assert_eq!(flat[..4], [0, 500, 0, 1]);
    }

    #[test]
    fn a_second_frame_adds_to_the_same_nodes() {
        let mut tree = FrameTree::default();
        let mut flat = Vec::new();
        assert!(tree.add_frame(&[100, 0, 0, 0, 200], &[120, 130, 0], &[], &mut flat));
        assert!(tree.add_frame(&[200, 0, 0, 0, 400], &[210, 250, 0], &[], &mut flat));
        assert_eq!((tree.frames, tree.nodes.len()), (2, 3));
        let node = at(&tree, &[0, PROCESS, OFFSET]);
        assert_eq!((node.incl_us, node.max_us, node.calls), (50, 40, 2));
        assert_eq!(node.samples, [10, 40]);
    }

    #[test]
    fn spans_outside_the_frame_are_clipped_or_dropped() {
        let mut tree = FrameTree::default();
        let mut flat = Vec::new();
        let events = [10, 50, 0, 50, 150, 1, 190, 260, 2];
        assert!(tree.add_frame(&[100, 0, 0, 0, 200], &events, &[], &mut flat));
        assert_eq!(at(&tree, &[0, PROCESS, OFFSET + 1]).incl_us, 50);
        assert!(!tree.nodes.iter().any(|n| n.key == OFFSET));
        assert!(!tree.add_frame(&[100, 0, 0], &events, &[], &mut flat));
        assert!(!tree.add_frame(&[0, 0, 0, 0, 5], &events, &[], &mut flat));
        assert!(flat.is_empty());
    }
}
