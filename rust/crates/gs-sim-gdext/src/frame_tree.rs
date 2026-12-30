//! `GSSimFrameTree`: gs-profiler's `GSProfilerTree.add_frame` (`gs_sim_present::frame_tree`), once a recorded frame.
//! The script names the nodes and builds the reports from the sums.

use godot::prelude::*;
use gs_sim_present::frame_tree::{FrameTree, Node};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFrameTree {
    tree: FrameTree,
    flat: Vec<i64>,
}

#[godot_api]
impl GSSimFrameTree {
    /// Adds one frame ([param usec] five stamps, [param events] start, end, name triples, [param ticks] tick start,
    /// scripts end pairs) and returns it flat as id, inclusive, exclusive, calls; empty with no usable stamps.
    #[func]
    fn add_frame(
        &mut self,
        usec: PackedInt64Array,
        events: PackedInt64Array,
        ticks: PackedInt64Array,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimFrameTree.add_frame");
        let (usec, events, ticks) = (usec.as_slice(), events.as_slice(), ticks.as_slice());
        let _used = self.tree.add_frame(usec, events, ticks, &mut self.flat);
        PackedInt64Array::from(self.flat.as_slice())
    }

    /// Nodes so far; ids run from 0 and a parent's is below its children's.
    #[func]
    fn size(&self) -> i64 {
        crate::calls::hit("GSSimFrameTree.size");
        self.tree.nodes.len() as i64
    }

    /// Parent id and key of every node from [param first] on. A key from 16 up is a span name's index plus 16.
    #[func]
    fn links(&self, first: i64) -> PackedInt64Array {
        crate::calls::hit("GSSimFrameTree.links");
        let from = usize::try_from(first).unwrap_or(0);
        let new = self.tree.nodes.iter().skip(from);
        new.flat_map(|n| [i64::from(n.parent), n.key]).collect()
    }

    /// Every node's total: [param what] 0 inclusive us, 1 exclusive us, 2 calls, 3 longest frame us, 4 frames it ran in.
    #[func]
    fn totals(&self, what: i64) -> PackedInt64Array {
        crate::calls::hit("GSSimFrameTree.totals");
        let read = |n: &Node| match what {
            0 => n.incl_us,
            1 => n.excl_us,
            2 => n.calls,
            3 => n.max_us,
            _ => n.samples.len() as i64,
        };
        self.tree.nodes.iter().map(read).collect()
    }

    /// Node [param id]'s inclusive us in each frame it ran in, in frame order.
    #[func]
    fn samples_of(&self, id: i64) -> PackedInt64Array {
        crate::calls::hit("GSSimFrameTree.samples_of");
        let node = usize::try_from(id)
            .ok()
            .and_then(|i| self.tree.nodes.get(i));
        node.map_or_else(PackedInt64Array::new, |n| {
            PackedInt64Array::from(n.samples.as_slice())
        })
    }
}

impl GSSimFrameTree {
    /// [method add_frame] for Rust, with the parent and key of every node past the first `known`.
    pub(crate) fn grown(
        &mut self,
        usec: &PackedInt64Array,
        events: &PackedInt64Array,
        ticks: &PackedInt64Array,
        known: i64,
    ) -> (PackedInt64Array, Vec<(i64, i64)>) {
        let (usec, events, ticks) = (usec.as_slice(), events.as_slice(), ticks.as_slice());
        let _used = self.tree.add_frame(usec, events, ticks, &mut self.flat);
        let new = self.tree.nodes.iter().skip(known.max(0) as usize);
        let links = new.map(|n| (i64::from(n.parent), n.key)).collect();
        (PackedInt64Array::from(self.flat.as_slice()), links)
    }
}
