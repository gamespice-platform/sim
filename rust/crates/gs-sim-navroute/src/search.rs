//! The engine's A* over the polygons (`_query_task_build_path_corridor`).

use crate::geometry::{distance_squared, face_closest, segment_closest};
use crate::heap::{self, OUT};
use crate::mesh::{RouteMesh, Step, fans};
use crate::nearest::On;
use gs_sim_math::Vec3;

/// The engine stops widening a search after so many polygons (`path_search_max_polygons`) and goes to the nearest one
/// reached.
pub(crate) const POLYGONS_MAX: usize = 4096;

/// No polygon behind this one.
pub(crate) const NONE: u32 = u32::MAX;

const ORIGIN: Vec3 = Vec3 {
    x: 0.0,
    y: 0.0,
    z: 0.0,
};

/// One polygon in a search (the engine's `NavigationPoly`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Node {
    /// The search it was last written in.
    search: u32,
    /// Its place in the heap.
    pub slot: u32,
    /// The polygon it was entered from, and through which edge.
    pub back: u32,
    pub start: Vec3,
    pub end: Vec3,
    pub entry: Vec3,
    pub traveled: f32,
    pub to_end: f32,
}

const FRESH: Node = Node {
    search: 0,
    slot: OUT,
    back: NONE,
    start: ORIGIN,
    end: ORIGIN,
    entry: ORIGIN,
    traveled: f32::MAX,
    to_end: 0.0,
};

/// What a search writes in, kept between searches: one per thread, any mesh.
#[derive(Debug, Default)]
pub struct Scratch {
    pub(crate) nodes: Vec<Node>,
    heap: Vec<u32>,
    search: u32,
}

impl Scratch {
    /// Forgets every polygon.
    fn renew(&mut self, count: usize) {
        heap::clear(&mut self.heap, &mut self.nodes);
        if self.nodes.len() < count {
            self.nodes.resize(count, FRESH);
        }
        self.search = self.search.wrapping_add(1);
        if self.search == 0 {
            self.nodes.fill(FRESH);
            self.search = 1;
        }
    }

    fn node(&mut self, id: u32) -> &mut Node {
        let node = &mut self.nodes[id as usize];
        if node.search != self.search {
            *node = FRESH;
            node.search = self.search;
        }
        node
    }

    fn begin(&mut self, count: usize, begin: On) {
        self.renew(count);
        let node = self.node(begin.polygon);
        node.entry = begin.at;
        node.start = begin.at;
        node.end = begin.at;
        node.traveled = 0.0;
    }
}

/// What a search came to.
pub(crate) enum Found {
    /// Straight to this point of the polygon it began on.
    Straight(Vec3),
    /// Along the polygons behind this one, in the scratch.
    Corridor(On),
}

/// The farthest a search got.
struct Reached {
    polygon: Option<u32>,
    distance: f32,
}

impl RouteMesh {
    pub(crate) fn search(
        &self,
        begin: On,
        end: On,
        target: Vec3,
        most: usize,
        scratch: &mut Scratch,
    ) -> Found {
        scratch.begin(self.nodes(), begin);
        let mut end = end;
        let mut at = begin.polygon;
        let mut reached = Reached {
            polygon: None,
            distance: f32::MAX,
        };
        let mut reachable = true;
        let mut seen = 0;
        loop {
            self.widen(at, end.at, scratch);
            seen += 1;
            // A held mesh is searched to its end: "short" has to mean no way, not a search given up.
            if seen == most && !self.has_held() {
                heap::clear(&mut scratch.heap, &mut scratch.nodes);
            }
            let Some(next) = heap::pop(&mut scratch.heap, &mut scratch.nodes) else {
                let (true, Some(polygon)) = (reachable, reached.polygon) else {
                    break;
                };
                reachable = false;
                let mut nearest = (f32::MAX, end.at);
                self.nearer(polygon, target, &mut nearest);
                if !self.held(begin.polygon) && self.nearer(begin.polygon, target, &mut nearest) {
                    return Found::Straight(nearest.1);
                }
                end = On {
                    polygon,
                    at: nearest.1,
                };
                scratch.begin(self.nodes(), begin);
                at = begin.polygon;
                continue;
            };
            at = next;
            if reachable && !self.held(at) {
                let d = distance_squared(scratch.nodes[at as usize].entry, target);
                if d < reached.distance {
                    reached = Reached {
                        polygon: Some(at),
                        distance: d,
                    };
                }
            }
            if at == end.polygon && !self.held(at) {
                return Found::Corridor(end);
            }
        }
        let mut nearest = (f32::MAX, end.at);
        self.nearer(begin.polygon, target, &mut nearest);
        Found::Straight(nearest.1)
    }

    /// Takes the polygons one step from `at` that are nearer this way.
    fn widen(&self, at: u32, end: Vec3, scratch: &mut Scratch) {
        let from = *scratch.node(at);
        let cost = self.cost(at);
        let free = !self.held(at);
        for &Step {
            to,
            start,
            end: stop,
        } in self.steps(at)
        {
            if free && self.held(to) {
                continue;
            }
            let entry = segment_closest(from.entry, start, stop);
            let traveled = from.entry.distance_to(entry) * cost + from.traveled;
            let node = scratch.node(to);
            if traveled < node.traveled {
                node.back = at;
                node.start = start;
                node.end = stop;
                node.traveled = traveled;
                node.to_end = entry.distance_to(end) * self.cost(to);
                node.entry = entry;
                let slot = node.slot;
                if slot == OUT {
                    heap::push(&mut scratch.heap, &mut scratch.nodes, to);
                } else {
                    heap::shift(&mut scratch.heap, &mut scratch.nodes, slot as usize);
                }
            }
        }
    }

    /// Puts the point of `polygon` nearest to `target` in `nearest` (squared distance, point) when it is nearer.
    fn nearer(&self, polygon: u32, target: Vec3, nearest: &mut (f32, Vec3)) -> bool {
        let before = nearest.0;
        for [a, b, c] in fans(self.corners(polygon)) {
            let on = face_closest(a, b, c, target);
            let d = distance_squared(on, target);
            if d < nearest.0 {
                *nearest = (d, on);
            }
        }
        nearest.0 < before
    }
}
