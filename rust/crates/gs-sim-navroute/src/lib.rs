//! `NavigationServer3D`'s path query (Godot 4.7.2: `nav_mesh_queries_3d.cpp`, corridor funnel) over the one region and
//! the ride links a `GSBotNav` holds, in the engine's order and in its 32-bit floats, so both give the same corners.

mod avoid;
mod funnel;
mod geometry;
mod heap;
mod mesh;
mod nearest;
mod reach;
mod search;

pub use avoid::{Hold, Sides};
pub use mesh::{Bad, Cells, RouteMesh};
pub use search::Scratch;

use gs_sim_math::Vec3;

/// A way found: its corners, and per corner the link polygon's ride id (-1 on the mesh).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Way {
    pub points: Vec<Vec3>,
    pub rides: Vec<i32>,
    /// It ends as near the goal as could be, not on it.
    pub short: bool,
}

impl Way {
    fn push(&mut self, at: Vec3, ride: i32) {
        self.points.push(at);
        self.rides.push(ride);
    }

    /// Keeps the first of a run of one ride: a link is reported on both of its ends.
    fn mark_starts(&mut self) {
        for i in (1..self.rides.len()).rev() {
            if self.rides[i] >= 0 && self.rides[i - 1] == self.rides[i] {
                self.rides[i] = -1;
            }
        }
    }
}

impl RouteMesh {
    /// The way from `from` to `to`, both taken to the mesh; empty when there is none. `None` when the funnel ran past
    /// its bound (a broken mesh): ask the engine.
    pub fn way(&self, from: Vec3, to: Vec3, scratch: &mut Scratch) -> Option<Way> {
        self.way_within(from, to, search::POLYGONS_MAX, scratch)
    }

    /// [`RouteMesh::way`], given up after `most` polygons.
    pub(crate) fn way_within(
        &self,
        from: Vec3,
        to: Vec3,
        most: usize,
        scratch: &mut Scratch,
    ) -> Option<Way> {
        let mut way = Way::default();
        let (Some(begin), Some(end)) = (self.nearest(from), self.nearest(to)) else {
            return Some(way);
        };
        if begin.polygon == end.polygon && !self.held(end.polygon) {
            way.push(begin.at, -1);
            way.push(end.at, -1);
            return Some(way);
        }
        match self.search(begin, end, to, most, scratch) {
            search::Found::Straight(at) => {
                way.push(begin.at, -1);
                way.push(at, -1);
                way.short = true;
            }
            search::Found::Corridor(last) => {
                way.short = last.polygon != end.polygon;
                funnel::corners(self, scratch, begin, last, &mut way)?;
                way.mark_starts();
            }
        }
        Some(way)
    }
}

#[cfg(test)]
mod tests;
