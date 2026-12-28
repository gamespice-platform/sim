//! A mirror's moving things (doors, platforms, physics props) with a hierarchy over their boxes,
//! so a map with hundreds of loose props costs a query no more than the few it nears. A short
//! list is walked straight through, in order.

use crate::gjk::GShape;
use crate::mirror::{Node, tree};
use crate::piece::{Piece, V3};

/// Up to this many are walked in order; the hierarchy pays for itself above it.
const SHORT: usize = 16;

/// How many edits in place only refit the hierarchy's boxes before it is built anew: things that
/// moved far leave it loose, never wrong.
const REFITS: u32 = 64;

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
    refits: u32,
}

impl<T> Default for Moving<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            nodes: Vec::new(),
            order: Vec::new(),
            refits: 0,
        }
    }
}

impl<T: Boxed> Moving<T> {
    pub fn items(&self) -> &[T] {
        &self.items
    }

    /// Holds `items` from now on.
    pub fn set(&mut self, items: Vec<T>) {
        self.items = items;
        self.build();
    }

    /// Lets `change` move the things, then fits the hierarchy to where they are now.
    pub fn edit(&mut self, change: impl FnOnce(&mut [T])) {
        change(&mut self.items);
        if self.refits >= REFITS {
            self.build();
        } else {
            self.refits += 1;
            self.refit();
        }
    }

    /// The same hierarchy with boxes that hold what is in them now. Children come after their node.
    fn refit(&mut self) {
        for at in (0..self.nodes.len()).rev() {
            let node = self.nodes[at];
            let mut lo = [f64::INFINITY; 3];
            let mut hi = [f64::NEG_INFINITY; 3];
            let mut hold = |[l, h]: [V3; 2]| {
                for a in 0..3 {
                    lo[a] = lo[a].min(l[a]);
                    hi[a] = hi[a].max(h[a]);
                }
            };
            if node.count > 0 {
                for &i in &self.order[node.first..node.first + node.count] {
                    hold(self.items[i].bounds());
                }
            } else {
                for child in [self.nodes[at + 1], self.nodes[node.first]] {
                    hold([child.lo, child.hi]);
                }
            }
            (self.nodes[at].lo, self.nodes[at].hi) = (lo, hi);
        }
    }

    fn build(&mut self) {
        self.refits = 0;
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

#[cfg(test)]
mod tests {
    use super::*;

    struct Cube(V3);

    impl Boxed for Cube {
        fn bounds(&self) -> [V3; 2] {
            [self.0.map(|x| x - 0.5), self.0.map(|x| x + 0.5)]
        }
    }

    fn near(all: &Moving<Cube>, at: V3) -> Vec<usize> {
        let mut found = Vec::new();
        all.each(
            |lo, hi| (0..3).all(|a| lo[a] <= at[a] + 3.0 && hi[a] >= at[a] - 3.0),
            |i, _| {
                found.push(i);
                false
            },
        );
        found.sort_unstable();
        found
    }

    #[test]
    fn things_that_moved_are_found_where_they_are() {
        let place = |i: usize, t: usize| {
            let far = if i % 7 == 0 { t as f64 * 1.7 } else { 0.0 };
            [
                (i % 20) as f64 * 2.0 + far,
                0.0,
                (i / 20) as f64 * 2.0 - far,
            ]
        };
        let mut all = Moving::default();
        all.set((0..300).map(|i| Cube(place(i, 0))).collect());
        // Past `REFITS`, so both ways of fitting are met.
        for t in 1..150 {
            all.edit(|cubes| {
                for (i, c) in cubes.iter_mut().enumerate() {
                    c.0 = place(i, t);
                }
            });
            for i in [0, 7, 8, 150, 294] {
                let at = place(i, t);
                let want: Vec<usize> = (0..300)
                    .filter(|&j| (0..3).all(|a| (place(j, t)[a] - at[a]).abs() <= 3.5))
                    .collect();
                assert_eq!(near(&all, at), want, "tick {t}, cube {i}");
            }
        }
    }
}
