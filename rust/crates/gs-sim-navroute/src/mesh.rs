//! The polygons, which of them touch, and the ride links between them, as the engine's region and map builders join
//! them.

use std::collections::HashMap;

use crate::geometry::{distance_squared, face_closest};
use gs_sim_math::Vec3;

/// The engine's smallest cell (`NAV_MESH_CELL_SIZE_MIN`).
const CELL_MIN: f32 = 0.01;
/// How far a link's end may be from the mesh (`GSBotNav.LINK_RADIUS`), squared.
const LINK_RADIUS_SQUARED: f32 = 1.5 * 1.5;
/// The side of a cell of the polygon grid, metres.
const CELL: f32 = 4.0;
/// A polygon is filed in every cell within this of its box, so all of them this near a point are in the point's cell.
pub(crate) const PAD: f32 = 1.6;
/// Cells one mesh may fill, and how far from the origin it may reach: past them it is no map.
const CELLS_MAX: i64 = 4_000_000;
const FAR: f32 = 100_000.0;

/// Why a mesh is not taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bad {
    Offsets,
    Corner,
    Vertex,
    TooLarge,
}

/// The map's rasterizer: `cell_size`, `cell_height` and `merge_rasterizer_cell_scale`.
#[derive(Clone, Copy, Debug)]
pub struct Cells {
    pub size: f32,
    pub height: f32,
    pub merge: f32,
}

/// A step to a neighbour through the edge between.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Step {
    pub to: u32,
    pub start: Vec3,
    pub end: Vec3,
}

#[derive(Clone, Copy, Debug)]
struct Link {
    corners: [Vec3; 4],
    ride: i32,
    cost: f32,
}

/// One region's polygons and the links; polygon ids go on into the links.
#[derive(Debug, Default)]
pub struct RouteMesh {
    corners: Vec<Vec3>,
    offsets: Vec<u32>,
    pub(crate) boxes: Vec<(Vec3, Vec3)>,
    inside: Vec<Vec<Step>>,
    outside: Vec<Vec<Step>>,
    links: Vec<Link>,
    grid: HashMap<(i32, i32), Vec<u32>>,
    /// The polygons, then the links, no walk may enter; empty when there are none.
    held: Vec<bool>,
}

type PointKey = (u32, u32, u32);

fn cell_of(v: f32) -> i32 {
    (v / CELL).floor() as i32
}

/// `NavRegionBuilder3D::get_point_key`, 21, 22 and 21 bits.
fn point_key(at: Vec3, cell: Vec3) -> PointKey {
    let part = |v: f32, by: f32, bits: u32| ((v / by).floor() as i32 as u32) & ((1 << bits) - 1);
    (
        part(at.x, cell.x, 21),
        part(at.y, cell.y, 22),
        part(at.z, cell.z, 21),
    )
}

impl RouteMesh {
    /// The polygons `polys[offsets[i]..offsets[i + 1]]` over `vertices`.
    pub fn new(
        vertices: &[Vec3],
        polys: &[i32],
        offsets: &[i32],
        cells: Cells,
    ) -> Result<Self, Bad> {
        let mut mesh = Self::default();
        mesh.take(vertices, polys, offsets)?;
        mesh.join(cells);
        mesh.file()?;
        mesh.outside = vec![Vec::new(); mesh.count()];
        Ok(mesh)
    }

    fn take(&mut self, vertices: &[Vec3], polys: &[i32], offsets: &[i32]) -> Result<(), Bad> {
        let near = |v: f32| v.is_finite() && v.abs() < FAR;
        if !vertices.iter().all(|v| near(v.x) && near(v.y) && near(v.z)) {
            return Err(Bad::Vertex);
        }
        let covers = offsets.first() == Some(&0)
            && offsets.last().copied() == i32::try_from(polys.len()).ok();
        if offsets.len() < 2 || !covers {
            return Err(Bad::Offsets);
        }
        self.offsets.push(0);
        for pair in offsets.windows(2) {
            let range = usize::try_from(pair[0]).map_err(|_| Bad::Offsets)?
                ..usize::try_from(pair[1]).map_err(|_| Bad::Offsets)?;
            let slots = polys.get(range).ok_or(Bad::Offsets)?;
            let mut corners = Vec::with_capacity(slots.len());
            // the engine gives a polygon of fewer than three corners none at all
            for &slot in slots.iter().filter(|_| slots.len() > 2) {
                let at = usize::try_from(slot).ok().and_then(|i| vertices.get(i));
                let &at = at.ok_or(Bad::Corner)?;
                corners.push(at);
            }
            self.add(corners.into_iter());
        }
        Ok(())
    }

    /// A mesh of these polygons (corners, held) and the steps between them.
    pub(crate) fn from_parts<C: Iterator<Item = Vec3>>(
        parts: impl Iterator<Item = (C, bool)>,
        inside: Vec<Vec<Step>>,
    ) -> Result<Self, Bad> {
        let mut mesh = Self {
            offsets: vec![0],
            outside: vec![Vec::new(); inside.len()],
            inside,
            ..Self::default()
        };
        for (corners, held) in parts {
            mesh.add(corners);
            mesh.held.push(held);
        }
        mesh.file()?;
        Ok(mesh)
    }

    /// Adds one polygon.
    fn add(&mut self, corners: impl Iterator<Item = Vec3>) {
        let mut lo = Vec3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);
        let mut hi = -lo;
        for at in corners {
            self.corners.push(at);
            lo = Vec3::new(lo.x.min(at.x), lo.y.min(at.y), lo.z.min(at.z));
            hi = Vec3::new(hi.x.max(at.x), hi.y.max(at.y), hi.z.max(at.z));
        }
        self.boxes.push((lo, hi));
        self.offsets.push(self.corners.len() as u32);
    }

    /// Joins the polygons that share an edge, two to an edge, in the order the edges are first met.
    fn join(&mut self, cells: Cells) {
        let scale = cells.merge.clamp(CELL_MIN, 0.1);
        let flat = cells.size.max(CELL_MIN) * scale;
        let cell = Vec3::new(flat, cells.height.max(CELL_MIN) * scale, flat);
        let mut found: HashMap<(PointKey, PointKey), usize> = HashMap::new();
        let mut edges: Vec<(Step, Option<Step>)> = Vec::new();
        for polygon in 0..self.count() {
            let corners = self.corners(polygon as u32);
            for (i, &start) in corners.iter().enumerate() {
                let end = corners[(i + 1) % corners.len()];
                let (a, b) = (point_key(start, cell), point_key(end, cell));
                let step = Step {
                    to: polygon as u32,
                    start,
                    end,
                };
                let at = *found
                    .entry(if a <= b { (a, b) } else { (b, a) })
                    .or_insert(edges.len());
                match edges.get_mut(at) {
                    None => edges.push((step, None)),
                    Some((_, other @ None)) => *other = Some(step),
                    Some(_) => {}
                }
            }
        }
        self.inside = vec![Vec::new(); self.count()];
        for (one, other) in edges {
            if let Some(other) = other {
                self.inside[one.to as usize].push(other);
                self.inside[other.to as usize].push(one);
            }
        }
    }

    fn file(&mut self) -> Result<(), Bad> {
        let mut filled = 0_i64;
        for (id, (lo, hi)) in self.boxes.iter().enumerate() {
            if lo.x > hi.x {
                continue;
            }
            let (x0, x1) = (cell_of(lo.x - PAD), cell_of(hi.x + PAD));
            let (z0, z1) = (cell_of(lo.z - PAD), cell_of(hi.z + PAD));
            filled += i64::from(x1 - x0 + 1) * i64::from(z1 - z0 + 1);
            if filled > CELLS_MAX {
                return Err(Bad::TooLarge);
            }
            for x in x0..=x1 {
                for z in z0..=z1 {
                    self.grid.entry((x, z)).or_default().push(id as u32);
                }
            }
        }
        Ok(())
    }

    /// Replaces the ride links: each from `from[i]` to `to[i]`, `ids[i]` its ride and `costs[i]` its price a metre. A
    /// link with an end off the mesh joins nothing, as in the engine. False, and no links, on unequal lengths.
    pub fn set_links(&mut self, from: &[Vec3], to: &[Vec3], ids: &[i32], costs: &[f32]) -> bool {
        self.links.clear();
        for steps in &mut self.outside {
            steps.clear();
        }
        self.outside.truncate(self.count());
        self.held.truncate(self.count());
        if to.len() != from.len() || ids.len() != from.len() || costs.len() != from.len() {
            return false;
        }
        for i in 0..from.len() {
            let Some((first, start)) = self.link_end(from[i]) else {
                continue;
            };
            let Some((last, end)) = self.link_end(to[i]) else {
                continue;
            };
            let id = (self.count() + self.links.len()) as u32;
            self.links.push(Link {
                corners: [start, start, end, end],
                ride: ids[i],
                cost: costs[i],
            });
            if !self.held.is_empty() {
                self.held.push(self.held[last as usize]);
            }
            self.outside[first as usize].push(Step {
                to: id,
                start,
                end: start,
            });
            self.outside.push(vec![Step {
                to: last,
                start: end,
                end,
            }]);
        }
        true
    }

    /// Where a link's end meets the mesh.
    fn link_end(&self, at: Vec3) -> Option<(u32, Vec3)> {
        let mut nearest = LINK_RADIUS_SQUARED;
        let mut found = None;
        for &id in self.around(at) {
            for [a, b, c] in fans(self.corners(id)) {
                let on = face_closest(a, b, c, at);
                let d = distance_squared(on, at);
                if d < nearest {
                    nearest = d;
                    found = Some((id, on));
                }
            }
        }
        found
    }

    /// The polygons within [`PAD`] of `at`, and some more, in order.
    pub(crate) fn around(&self, at: Vec3) -> &[u32] {
        self.grid
            .get(&(cell_of(at.x), cell_of(at.z)))
            .map_or(&[], Vec::as_slice)
    }

    /// How many polygons the mesh has, links aside.
    pub fn count(&self) -> usize {
        self.boxes.len()
    }

    /// How many links joined.
    pub fn joined(&self) -> usize {
        self.links.len()
    }

    pub(crate) fn nodes(&self) -> usize {
        self.count() + self.links.len()
    }

    fn link(&self, id: u32) -> Option<&Link> {
        self.links.get((id as usize).checked_sub(self.count())?)
    }

    pub(crate) fn corners(&self, id: u32) -> &[Vec3] {
        match self.link(id) {
            Some(link) => &link.corners,
            None => {
                let at = id as usize;
                &self.corners[self.offsets[at] as usize..self.offsets[at + 1] as usize]
            }
        }
    }

    /// Whether a walk must not enter this polygon.
    pub(crate) fn held(&self, id: u32) -> bool {
        self.held.get(id as usize).copied().unwrap_or(false)
    }

    /// Whether this is a side's own mesh, cut by [`Sides::avoid`](crate::Sides::avoid).
    pub(crate) fn has_held(&self) -> bool {
        !self.held.is_empty()
    }

    /// How many polygons are held, links aside.
    pub(crate) fn held_count(&self) -> usize {
        let own = self.held.iter().take(self.count());
        own.filter(|&&held| held).count()
    }

    /// The price of a metre across the polygon.
    pub(crate) fn cost(&self, id: u32) -> f32 {
        self.link(id).map_or(1.0, |link| link.cost)
    }

    /// The ride a link polygon is, -1 for the mesh.
    pub(crate) fn ride(&self, id: u32) -> i32 {
        self.link(id).map_or(-1, |link| link.ride)
    }

    /// The steps to the polygons it touches.
    pub(crate) fn own_steps(&self, id: u32) -> &[Step] {
        &self.inside[id as usize]
    }

    /// The steps out of a polygon: its own edges first, then the links.
    pub(crate) fn steps(&self, id: u32) -> impl Iterator<Item = &Step> {
        let at = id as usize;
        let own = self.inside.get(at).map_or(&[][..], Vec::as_slice);
        let links = self.outside.get(at).map_or(&[][..], Vec::as_slice);
        own.iter().chain(links)
    }
}

/// The triangles of a polygon, fanned from its first corner as the engine does.
pub(crate) fn fans(corners: &[Vec3]) -> impl Iterator<Item = [Vec3; 3]> + '_ {
    corners
        .windows(2)
        .skip(1)
        .map(move |pair| [corners[0], pair[0], pair[1]])
}
