//! The engine's corridor funnel (`_query_task_post_process_corridorfunnel`): the corners of the way through the
//! polygons a search found, pulled tight.

use crate::Way;
use crate::geometry::{plane_segment, segment_closest, turn};
use crate::mesh::RouteMesh;
use crate::nearest::On;
use crate::search::{NONE, Scratch};
use gs_sim_math::Vec3;

const UP: Vec3 = Vec3 {
    x: 0.0,
    y: 1.0,
    z: 0.0,
};

struct Funnel<'a> {
    mesh: &'a RouteMesh,
    scratch: &'a Scratch,
    way: &'a mut Way,
    /// Polygon steps left before the mesh is taken for broken.
    left: usize,
}

/// Writes the corners from `begin` to `end` into `way`. `None` past the bound on steps.
pub(crate) fn corners(
    mesh: &RouteMesh,
    scratch: &Scratch,
    begin: On,
    end: On,
    way: &mut Way,
) -> Option<()> {
    let left = 64 * mesh.nodes() + 1024;
    let mut funnel = Funnel {
        mesh,
        scratch,
        way,
        left,
    };
    funnel.pull(end)?;
    if funnel.way.points.last() != Some(&begin.at) {
        funnel.push(begin.at, begin.polygon);
    }
    way.points.reverse();
    way.rides.reverse();
    Some(())
}

impl Funnel<'_> {
    fn push(&mut self, at: Vec3, polygon: u32) {
        self.way.push(at, self.mesh.ride(polygon));
    }

    /// The edge `polygon` was entered through and the polygon before it.
    fn behind(&self, polygon: u32) -> (Vec3, Vec3, u32) {
        let node = &self.scratch.nodes[polygon as usize];
        (node.start, node.end, node.back)
    }

    fn step(&mut self) -> Option<()> {
        self.left = self.left.checked_sub(1)?;
        Some(())
    }

    fn pull(&mut self, end: On) -> Option<()> {
        let mut apex_poly = end.polygon;
        let (start, stop, back) = self.behind(apex_poly);
        if back != NONE && end.at.is_equal_approx(segment_closest(end.at, start, stop)) {
            apex_poly = back;
        }
        self.push(end.at, end.polygon);
        let mut apex = end.at;
        let (mut left_portal, mut right_portal) = (apex, apex);
        let (mut left_poly, mut right_poly) = (apex_poly, apex_poly);
        let mut at = apex_poly;
        while at != NONE {
            self.step()?;
            let (mut left, mut right, _) = self.behind(at);
            if turn(apex, left, right) < 0.0 {
                std::mem::swap(&mut left, &mut right);
            }
            let mut turned = false;
            if turn(apex, left_portal, left) >= 0.0 {
                if left_portal == apex || turn(apex, left, right_portal) > 0.0 {
                    left_poly = at;
                    left_portal = left;
                } else {
                    self.clip(apex_poly, right_portal, right_poly)?;
                    apex = right_portal;
                    apex_poly = right_poly;
                    turned = true;
                }
            }
            if !turned && turn(apex, right_portal, right) <= 0.0 {
                if right_portal == apex || turn(apex, right, left_portal) < 0.0 {
                    right_poly = at;
                    right_portal = right;
                } else {
                    self.clip(apex_poly, left_portal, left_poly)?;
                    apex = left_portal;
                    apex_poly = left_poly;
                    turned = true;
                }
            }
            if turned {
                at = apex_poly;
                left_poly = apex_poly;
                right_poly = apex_poly;
                left_portal = apex;
                right_portal = apex;
                self.push(apex, apex_poly);
            }
            at = self.behind(at).2;
        }
        Some(())
    }

    /// `_query_task_clip_path`: a corner wherever the straight way to `to` crosses into another polygon, so the way
    /// follows the ground.
    fn clip(&mut self, from: u32, to: Vec3, last: u32) -> Option<()> {
        let &origin = self.way.points.last()?;
        if origin.is_equal_approx(to) {
            return Some(());
        }
        let normal = (origin - to).cross(UP);
        if normal == (Vec3::new(0.0, 0.0, 0.0)) {
            return Some(());
        }
        let normal = normal.normalized();
        let d = normal.dot(origin);
        let mut at = from;
        while at != last {
            self.step()?;
            let (start, end, back) = self.behind(at);
            if back == NONE {
                break;
            }
            at = back;
            if start.is_equal_approx(end) {
                continue;
            }
            let Some(on) = plane_segment(normal, d, start, end) else {
                continue;
            };
            let near_last = |p: &Vec3| on.is_equal_approx(*p);
            if !on.is_equal_approx(to) && !self.way.points.last().is_some_and(near_last) {
                self.push(on, at);
            }
        }
        Some(())
    }
}
