//! Ground a side keeps off: a copy of the mesh with every polygon cut along the boxes, the pieces inside them held. A
//! walk never enters a held piece; one that begins on one may leave it.

use std::collections::HashMap;

use crate::mesh::{Bad, RouteMesh, Step};
use crate::reach::Reach;
use crate::search::POLYGONS_MAX;
use crate::{Scratch, Way};
use gs_sim_math::Vec3;

/// A box of ground, its lowest and highest corners: feet inside it are where the side must not be.
pub type Hold = (Vec3, Vec3);

/// A piece or a doorway narrower than this is none, metres.
const THIN: f32 = 0.01;

/// The first tag of a cut; below it a tag is the edge of the whole polygon.
const CUT: u32 = 1 << 31;

/// Part of a polygon: its corners, and the line each edge (from that corner on) lies on.
#[derive(Clone, Debug)]
struct Piece {
    corners: Vec<(Vec3, u32)>,
    held: bool,
}

/// One side of a box: the ground past `at` along x or z, upward or downward.
#[derive(Clone, Copy)]
struct Wall {
    along_x: bool,
    sign: f32,
    at: f32,
}

impl Wall {
    fn around((lo, hi): Hold) -> [Self; 4] {
        let wall = |along_x, sign, at| Self { along_x, sign, at };
        [
            wall(true, -1.0, lo.x),
            wall(true, 1.0, hi.x),
            wall(false, -1.0, lo.z),
            wall(false, 1.0, hi.z),
        ]
    }

    /// How far outside the wall `p` is.
    fn past(self, p: Vec3) -> f32 {
        (if self.along_x { p.x } else { p.z } - self.at) * self.sign
    }
}

impl Piece {
    fn whole(corners: &[Vec3]) -> Self {
        let corners = corners.iter().zip(0..).map(|(&at, i)| (at, i)).collect();
        Self {
            corners,
            held: false,
        }
    }

    fn span(&self, of: impl Fn(Vec3) -> f32) -> (f32, f32) {
        self.corners
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &(at, _)| {
                (lo.min(of(at)), hi.max(of(at)))
            })
    }

    /// The part on one side of the wall, its new edge tagged `tag`.
    fn part(&self, wall: Wall, outer: bool, tag: u32) -> Self {
        let past = |at: Vec3| if outer { wall.past(at) } else { -wall.past(at) };
        let mut corners = Vec::with_capacity(self.corners.len() + 2);
        for (i, &(a, line)) in self.corners.iter().enumerate() {
            let (b, _) = self.corners[(i + 1) % self.corners.len()];
            let (da, db) = (past(a), past(b));
            if da >= 0.0 {
                // an edge that leaves from the wall itself goes on along the cut
                corners.push((a, if da == 0.0 && db < 0.0 { tag } else { line }));
            }
            if (da > 0.0 && db < 0.0) || (da < 0.0 && db > 0.0) {
                let on = a + (b - a).times(da / (da - db));
                corners.push((on, if da > 0.0 { tag } else { line }));
            }
        }
        Self {
            corners,
            held: false,
        }
    }

    /// Cuts the hold out into `pieces`, the part inside it held; the whole piece when they do not meet.
    fn cut(self, hold: Hold, tags: &mut u32, pieces: &mut Vec<Self>) {
        let mut rest = self.clone();
        let mut outer = Vec::new();
        for wall in Wall::around(hold) {
            let (least, most) = rest.span(|at| wall.past(at));
            if least > -THIN {
                pieces.push(self);
                return;
            }
            if most < THIN {
                continue;
            }
            outer.push(rest.part(wall, true, *tags));
            rest = rest.part(wall, false, *tags);
            *tags += 1;
        }
        let (low, high) = rest.span(|at| at.y);
        if low > hold.1.y || high < hold.0.y {
            pieces.push(self);
            return;
        }
        rest.held = true;
        pieces.append(&mut outer);
        pieces.push(rest);
    }

    /// Its edges on this line.
    fn edges(&self, line: u32) -> impl Iterator<Item = (Vec3, Vec3)> + '_ {
        let count = self.corners.len();
        (0..count)
            .filter(move |&i| self.corners[i].1 == line)
            .map(move |i| (self.corners[i].0, self.corners[(i + 1) % count].0))
    }
}

/// The part of the edge `there` that lies along `here`.
fn shared(here: (Vec3, Vec3), there: (Vec3, Vec3)) -> Option<(Vec3, Vec3)> {
    let run = there.1 - there.0;
    let length = run.length();
    if length < THIN {
        return None;
    }
    let along = |at: Vec3| (at - there.0).dot(run) / length;
    let (a, b) = (along(here.0), along(here.1));
    let (from, to) = (a.min(b).max(0.0), a.max(b).min(length));
    (to - from > THIN).then(|| {
        (
            there.0 + run.times(from / length),
            there.0 + run.times(to / length),
        )
    })
}

impl RouteMesh {
    /// This mesh with the holds cut out of it, without links.
    pub(crate) fn without(&self, holds: &[Hold]) -> Result<Self, Bad> {
        let mut tags = CUT;
        // the pieces of each polygon, and the id of its first one
        let mut parts: Vec<(u32, Vec<Piece>)> = Vec::with_capacity(self.count());
        let mut count = 0;
        for id in 0..self.count() as u32 {
            let mut pieces = vec![Piece::whole(self.corners(id))];
            for &hold in holds {
                for piece in std::mem::take(&mut pieces) {
                    if piece.held {
                        pieces.push(piece);
                    } else {
                        piece.cut(hold, &mut tags, &mut pieces);
                    }
                }
            }
            let first = count;
            count += pieces.len() as u32;
            parts.push((first, pieces));
        }
        let mut inside = Vec::with_capacity(count as usize);
        for id in 0..self.count() as u32 {
            self.join_parts(id, &parts, &mut inside);
        }
        let pieces = parts.iter().flat_map(|(_, pieces)| pieces);
        Self::from_parts(
            pieces.map(|p| (p.corners.iter().map(|c| c.0), p.held)),
            inside,
        )
    }

    /// The steps out of every piece of polygon `id`: through its old edges, then through the cuts.
    fn join_parts(&self, id: u32, parts: &[(u32, Vec<Piece>)], inside: &mut Vec<Vec<Step>>) {
        let (first, pieces) = &parts[id as usize];
        let mut met: HashMap<u32, usize> = HashMap::new();
        let mut doors = Vec::new();
        for step in self.own_steps(id).iter().filter(|step| step.to != id) {
            // two polygons are joined both ways at once, so the nth step there has the nth step back for its edge here
            let nth = met.entry(step.to).or_default();
            let back = self.own_steps(step.to).iter().filter(|s| s.to == id);
            if let Some(back) = back.clone().nth(*nth) {
                let here = self.line_of(id, back);
                doors.push((here, self.line_of(step.to, step), step));
            }
            *nth += 1;
        }
        for (i, piece) in pieces.iter().enumerate() {
            let mut steps = Vec::new();
            for &(here, there, step) in &doors {
                let (other, others) = &parts[step.to as usize];
                if pieces.len() == 1 && others.len() == 1 {
                    steps.push(Step {
                        to: *other,
                        ..*step
                    });
                    continue;
                }
                for (to, part) in (*other..).zip(others) {
                    piece.join(here, part, there, to, &mut steps);
                }
            }
            for (j, part) in pieces.iter().enumerate().filter(|&(j, _)| j != i) {
                for &(_, line) in piece.corners.iter().filter(|c| c.1 >= CUT) {
                    piece.join(line, part, line, first + j as u32, &mut steps);
                }
            }
            inside.push(steps);
        }
    }

    /// Which edge of polygon `id` this step crosses.
    fn line_of(&self, id: u32, step: &Step) -> u32 {
        let corners = self.corners(id);
        (0..corners.len())
            .find(|&i| corners[i] == step.start && corners[(i + 1) % corners.len()] == step.end)
            .map_or(u32::MAX, |i| i as u32)
    }
}

impl Piece {
    fn join(&self, here: u32, other: &Self, there: u32, to: u32, steps: &mut Vec<Step>) {
        for mine in self.edges(here) {
            for theirs in other.edges(there) {
                if let Some((start, end)) = shared(mine, theirs) {
                    steps.push(Step { to, start, end });
                }
            }
        }
    }
}

/// The ride links as they were given.
#[derive(Debug, Default)]
struct Rides {
    from: Vec<Vec3>,
    to: Vec<Vec3>,
    ids: Vec<i32>,
    costs: Vec<f32>,
}

impl Rides {
    fn attach(&self, mesh: &mut RouteMesh) -> bool {
        mesh.set_links(&self.from, &self.to, &self.ids, &self.costs)
    }
}

/// A map's mesh, and the same without the ground each side keeps off.
#[derive(Debug, Default)]
pub struct Sides {
    plain: RouteMesh,
    reach: Reach,
    rides: Rides,
    kept: HashMap<i32, RouteMesh>,
}

impl Sides {
    pub fn new(plain: RouteMesh) -> Self {
        Self {
            reach: Reach::new(&plain),
            plain,
            ..Self::default()
        }
    }

    /// The mesh of those who keep off nothing.
    pub fn plain(&self) -> &RouteMesh {
        &self.plain
    }

    /// [`RouteMesh::set_links`] on every side's mesh.
    pub fn set_links(&mut self, from: &[Vec3], to: &[Vec3], ids: &[i32], costs: &[f32]) -> bool {
        self.rides = Rides {
            from: from.to_vec(),
            to: to.to_vec(),
            ids: ids.to_vec(),
            costs: costs.to_vec(),
        };
        for mesh in self.kept.values_mut() {
            self.rides.attach(mesh);
        }
        let taken = self.rides.attach(&mut self.plain);
        self.reach.set_links(&self.plain);
        taken
    }

    /// Replaces what `side` keeps off; nothing, on no holds. How many polygons it is held from.
    pub fn avoid(&mut self, side: i32, holds: &[Hold]) -> Result<usize, Bad> {
        self.kept.remove(&side);
        if holds.is_empty() {
            return Ok(0);
        }
        let mut mesh = self.plain.without(holds)?;
        let held = mesh.held_count();
        if held > 0 {
            self.rides.attach(&mut mesh);
            self.kept.insert(side, mesh);
        }
        Ok(held)
    }

    /// Whether `side` keeps off any ground.
    pub fn avoids(&self, side: i32) -> bool {
        self.kept.contains_key(&side)
    }

    /// The point of the mesh nearest to `at`; `at` itself without a mesh.
    pub fn closest(&self, at: Vec3) -> Vec3 {
        self.plain.nearest(at).map_or(at, |on| on.at)
    }

    /// Whether there is a walk from `from` to `to`, both taken to the mesh, over rides too and whatever a side keeps
    /// off. No search.
    pub fn joined(&self, from: Vec3, to: Vec3) -> bool {
        let ends = self.plain.nearest(from).zip(self.plain.nearest(to));
        ends.is_some_and(|(a, b)| self.reach.joins(a.polygon, b.polygon))
    }

    /// Whether `way` ends away from a goal that can be walked to: its search was given up.
    fn cut_short(&self, way: &Way, from: Vec3, to: Vec3) -> bool {
        let Some(&end) = way.points.last().filter(|_| way.short) else {
            return false;
        };
        self.plain.count() > POLYGONS_MAX
            && end.distance_to(to) > 1.0
            && end.distance_to(self.closest(to)) > 1.0
            && self.joined(from, to)
    }

    /// [`RouteMesh::way`] for `side`. A goal that can be walked to is searched for to the end.
    pub fn way(&self, side: i32, from: Vec3, to: Vec3, scratch: &mut Scratch) -> Option<Way> {
        if let Some(mesh) = self.kept.get(&side) {
            return mesh.way(from, to, scratch);
        }
        let way = self.plain.way(from, to, scratch)?;
        if self.cut_short(&way, from, to) {
            return self.plain.way_within(from, to, usize::MAX, scratch);
        }
        Some(way)
    }
}
