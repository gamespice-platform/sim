//! `GSSimBotNavPrep`: what `GSBotNav`'s edge searches and queries read of one bake, worked out a slice at a time:
//! the polygons, the sides on each edge, the islands and the grid of the point queries.

use godot::builtin::VarDictionary;
use godot::classes::NavigationMesh;
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_navjoin::topology;
use gs_sim_navpoly::PolyIndex;
use gs_sim_navpoly::islands::{Island, Islands};

use crate::navpoly::GSSimNavPoly;

#[derive(Default)]
enum Stage {
    #[default]
    Fetch,
    /// The edges, in one go (12 ms at 50 000 polygons).
    Edges,
    Sum(Islands),
    File,
    Done,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBotNavPrep {
    mesh: Option<Gd<NavigationMesh>>,
    vertices: PackedVector3Array,
    points: Vec<Vec3>,
    count: usize,
    at: usize,
    stage: Stage,
    polys: Vec<i32>,
    offsets: Vec<i32>,
    uses: Vec<i32>,
    roots: Vec<i32>,
    islands: Vec<Island>,
    island_of: Vec<i32>,
    index: Option<PolyIndex>,
    filed: Option<Gd<GSSimNavPoly>>,
}

#[godot_api]
impl GSSimBotNavPrep {
    /// Starts on [param mesh], from the first polygon.
    #[func]
    fn begin(&mut self, mesh: Gd<NavigationMesh>) {
        crate::calls::hit("GSSimBotNavPrep.begin");
        self.vertices = mesh.get_vertices();
        self.points = self
            .vertices
            .as_slice()
            .iter()
            .map(|v| Vec3::new(v.x, v.y, v.z))
            .collect();
        self.count = usize::try_from(mesh.get_polygon_count()).unwrap_or(0);
        self.at = 0;
        self.stage = Stage::Fetch;
        self.polys = Vec::new();
        self.offsets = vec![0];
        self.uses = Vec::new();
        self.roots = Vec::new();
        self.islands = Vec::new();
        self.island_of = Vec::new();
        self.index = None;
        self.filed = None;
        self.mesh = Some(mesh);
    }

    /// Works until all is done (true) or the clock passes [param until_usec] (false; 0 runs it out), looking at it
    /// every [param count] polygons. The edges are never begun in a slice that did something else first.
    #[func]
    pub(crate) fn step(&mut self, count: i64, until_usec: i64) -> bool {
        crate::calls::hit("GSSimBotNavPrep.step");
        let chunk = usize::try_from(count).unwrap_or(0).max(1);
        let clock = godot::classes::Time::singleton();
        let mut worked = false;
        loop {
            match self.stage {
                Stage::Done => return true,
                Stage::Edges if worked && until_usec > 0 => return false,
                _ => self.work(chunk),
            }
            worked = true;
            if until_usec > 0
                && !matches!(self.stage, Stage::Done)
                && clock.get_ticks_usec() as i64 >= until_usec
            {
                return false;
            }
        }
    }

    #[func]
    pub(crate) fn vertices(&self) -> PackedVector3Array {
        self.vertices.clone()
    }

    #[func]
    pub(crate) fn polys(&self) -> PackedInt32Array {
        PackedInt32Array::from(self.polys.as_slice())
    }

    #[func]
    pub(crate) fn offsets(&self) -> PackedInt32Array {
        PackedInt32Array::from(self.offsets.as_slice())
    }

    /// Per corner slot: the polygon sides on the edge from that corner to the next. Empty on a mesh with bad corners.
    #[func]
    pub(crate) fn uses(&self) -> PackedInt32Array {
        PackedInt32Array::from(self.uses.as_slice())
    }

    /// Per polygon: the lowest polygon of its island.
    #[func]
    pub(crate) fn roots(&self) -> PackedInt32Array {
        PackedInt32Array::from(self.roots.as_slice())
    }

    #[func]
    pub(crate) fn island_of(&self) -> PackedInt32Array {
        PackedInt32Array::from(self.island_of.as_slice())
    }

    /// The islands, biggest first, as `GSBotNav.islands` hands them out.
    #[func]
    pub(crate) fn islands(&self) -> Array<VarDictionary> {
        let v3 = |v: Vec3| Vector3::new(v.x, v.y, v.z);
        self.islands
            .iter()
            .enumerate()
            .map(|(index, island)| {
                let mut row = VarDictionary::new();
                row.set("index", index as i64);
                row.set("area", island.area);
                row.set(
                    "polygons",
                    &PackedInt32Array::from(island.polygons.as_slice()),
                );
                row.set("bounds", Aabb::new(v3(island.at), v3(island.size)));
                row.set("centre", v3(island.centre));
                row
            })
            .collect()
    }

    /// The point queries over the same polygons, or null when the mesh has none.
    #[func]
    pub(crate) fn index(&self) -> Option<Gd<GSSimNavPoly>> {
        self.filed.clone()
    }
}

impl GSSimBotNavPrep {
    /// The next `chunk` polygons of the stage it is at.
    fn work(&mut self, chunk: usize) {
        let end = (self.at + chunk).min(self.count);
        match &mut self.stage {
            Stage::Fetch => {
                if let Some(mesh) = &self.mesh {
                    for i in self.at..end {
                        self.polys
                            .extend_from_slice(mesh.get_polygon(i as i32).as_slice());
                        self.offsets.push(self.polys.len() as i32);
                    }
                }
                self.at = end;
                if end == self.count {
                    self.mesh = None;
                    self.stage = Stage::Edges;
                }
            }
            Stage::Edges => {
                let corners: Vec<[f32; 3]> = self.points.iter().map(|p| [p.x, p.y, p.z]).collect();
                self.at = 0;
                if let Ok((roots, uses)) = topology(&corners, &self.polys, &self.offsets) {
                    self.roots = roots;
                    self.uses = uses;
                    self.stage = Stage::Sum(Islands::new());
                } else {
                    // a corner past the vertices: no island and no query, as an empty mesh
                    self.uses = vec![0; self.polys.len()];
                    self.roots = (0..self.count as i32).collect();
                    self.island_of = vec![-1; self.count];
                    self.stage = Stage::Done;
                }
            }
            Stage::Sum(sums) => {
                let mut corners = Vec::new();
                for i in self.at..end {
                    corners.clear();
                    let slots = self.offsets[i] as usize..self.offsets[i + 1] as usize;
                    corners.extend(self.polys[slots].iter().map(|&c| self.points[c as usize]));
                    sums.add(i as i32, self.roots[i], &corners);
                }
                self.at = end;
                if end == self.count {
                    let sums = std::mem::take(sums);
                    (self.islands, self.island_of) = sums.finish(self.count);
                    self.index = PolyIndex::new(&self.points, &self.polys, &self.offsets).ok();
                    self.stage = Stage::File;
                }
            }
            Stage::File => {
                if self.index.as_mut().is_none_or(|index| index.file(chunk)) {
                    let island_of = self.island_of.clone();
                    self.filed = self
                        .index
                        .take()
                        .map(|index| GSSimNavPoly::of(index, island_of));
                    self.points = Vec::new();
                    self.stage = Stage::Done;
                }
            }
            Stage::Done => {}
        }
    }
}
