//! A mirror's moving things (doors, platforms, physics props) with a hierarchy over their boxes,
//! so a map with hundreds of loose props costs a query no more than the few it nears. A short
//! list is walked straight through, in order.

use crate::gjk::GShape;
use crate::mirror::{Node, tree};
use crate::piece::{Piece, V3};

/// Up to this many are walked in order; the hierarchy pays for itself above it.
const SHORT: usize = 16;

/// Something with an axis-aligned box in world space.
pub(crate) trait Boxed {
    fn bounds(&self) -> [V3; 2];
}

impl Boxed for Piece {
    fn bounds(&self) -> [V3; 2] {
        [self.lo, self.hi]
    }
}

impl Boxed for GShape {
    fn bounds(&self) -> [V3; 2] {
        [self.lo, self.hi]
    }
}

/// The things, posed in world space, and the hierarchy over them (empty for a short list).
#[derive(Debug)]
pub(crate) struct Moving<T> {
    items: Vec<T>,
    nodes: Vec<Node>,
    order: Vec<usize>,
}

impl<T> Default for Moving<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            nodes: Vec::new(),
            order: Vec::new(),
        }
    }
}

impl<T: Boxed> Moving<T> {
    pub fn items(&self) -> &[T] {
        &self.items
    }

    /// Lets `change` edit the things, then fits the hierarchy to where they are now.
    pub fn edit(&mut self, change: impl FnOnce(&mut Vec<T>)) {
        change(&mut self.items);
        self.nodes.clear();
        self.order.clear();
        if self.items.len() > SHORT {
            let bounds: Vec<[V3; 2]> = self.items.iter().map(T::bounds).collect();
            (self.nodes, self.order) = tree(&bounds);
        }
    }

    /// Hands `visit` everything whose box `reach` accepts, with its index, until it returns true.
    pub fn each(
        &self,
        mut reach: impl FnMut(V3, V3) -> bool,
        mut visit: impl FnMut(usize, &T) -> bool,
    ) {
        if self.nodes.is_empty() {
            for (i, item) in self.items.iter().enumerate() {
                let [lo, hi] = item.bounds();
                if reach(lo, hi) && visit(i, item) {
                    return;
                }
            }
            return;
        }
        let mut stack = [0usize; 64];
        let mut top = 1;
        while top > 0 {
            top -= 1;
            let idx = stack[top];
            let node = self.nodes[idx];
            if !reach(node.lo, node.hi) {
                continue;
            }
            if node.count > 0 {
                for &i in &self.order[node.first..node.first + node.count] {
                    let [lo, hi] = self.items[i].bounds();
                    if reach(lo, hi) && visit(i, &self.items[i]) {
                        return;
                    }
                }
            } else if top + 2 <= stack.len() {
                stack[top] = node.first;
                stack[top + 1] = idx + 1;
                top += 2;
            }
        }
    }
}
