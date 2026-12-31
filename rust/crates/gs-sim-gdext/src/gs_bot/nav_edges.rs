//! `GSSimBotNavEdges`: `GSBotNav`'s searches for edges between floors (drops, hops, stitches, lifts) over one prepared bake,
//! a slice at a time with their own physics rays. The script gives the space and turns what [method take] hands out
//! into rides.

use std::collections::{HashMap, HashSet};

use godot::classes::{
    NavigationServer3D, PhysicsDirectSpaceState3D, PhysicsPointQueryParameters3D,
    PhysicsRayQueryParameters3D, Time,
};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_navpoly::stitch::{Pair, Rims};

use crate::navpoly::GSSimNavPoly;

/// Polygons or points between two looks at the clock where no ray is cast.
const LOOK: usize = 64;

/// Metres between samples of the second look along the rims of an island no hop leads out of: a window is narrower
/// than the first look's step.
const WAY_OUT_SPACING: f64 = 0.35;
/// The reaches of that look, nearest first: over a sill onto the ground right behind it.
const WAY_OUT_REACHES: [f64; 5] = [0.9, 1.6, 2.0, 2.75, 3.5];
/// Half the width that must be clear to the landing, in metres.
const WAY_OUT_HALF: f32 = 0.3;
/// The grid that keeps two ways out apart, so one window does not use them all up.
const WAY_OUT_APART: f64 = 1.5;
/// Ways out kept per pair of islands.
const WAY_OUT_KEPT: usize = 4;

/// Metres past a lift's edge the floor it leads to is looked for.
const LIFT_EXITS: [f64; 3] = [0.5, 0.9, 1.3];
const SIDES: [Vec3; 4] = [
    Vec3::new(1.0, 0.0, 0.0),
    Vec3::new(-1.0, 0.0, 0.0),
    Vec3::new(0.0, 0.0, 1.0),
    Vec3::new(0.0, 0.0, -1.0),
];

fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn gd(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

fn lift(v: Vec3, y: f32) -> Vec3 {
    Vec3::new(v.x, v.y + y, v.z)
}

fn across(a: Vec3, b: Vec3) -> f64 {
    let x = (f64::from(a.x) - f64::from(b.x)) as f32;
    let z = (f64::from(a.z) - f64::from(b.z)) as f32;
    f64::from((x * x + z * z).sqrt())
}

fn past(until_usec: i64) -> bool {
    until_usec > 0 && Time::singleton().get_ticks_usec() as i64 >= until_usec
}

/// One slice's physics queries, the query objects reused.
struct Rays {
    space: Option<Gd<PhysicsDirectSpaceState3D>>,
    ray: Gd<PhysicsRayQueryParameters3D>,
    point: Gd<PhysicsPointQueryParameters3D>,
}

impl Rays {
    fn new(space: Option<Gd<PhysicsDirectSpaceState3D>>, exclude: &Array<Rid>) -> Self {
        let mut ray = PhysicsRayQueryParameters3D::new_gd();
        ray.set_exclude(exclude);
        let mut point = PhysicsPointQueryParameters3D::new_gd();
        point.set_exclude(exclude);
        Self { space, ray, point }
    }

    /// The first solid from `a` to `b`; none without a space.
    fn hit(&mut self, a: Vec3, b: Vec3) -> Option<Vec3> {
        let space = self.space.as_mut()?;
        self.ray.set_from(gd(a));
        self.ray.set_to(gd(b));
        let hit = space.intersect_ray(&self.ray);
        hit.get("position").map(|p| v3(p.to::<Vector3>()))
    }

    /// Whether a point a little above `feet` lies inside a solid: a scrap of mesh a bake leaves in a wall's
    /// footprint, which no body stands on or reaches.
    fn buried(&mut self, feet: Vec3) -> bool {
        let Some(space) = self.space.as_mut() else {
            return false;
        };
        self.point.set_position(gd(lift(feet, 0.5)));
        !space
            .intersect_point_ex(&self.point)
            .max_results(1)
            .done()
            .is_empty()
    }
}

/// The islands that no chain of `joined` pairs leads out of to the main island (0).
fn cut_off(joined: &HashSet<(i32, i32)>, islands: impl Iterator<Item = i32>) -> HashSet<i32> {
    let mut home = HashSet::from([0]);
    loop {
        let more: Vec<i32> = joined
            .iter()
            .filter(|(from, to)| home.contains(to) && !home.contains(from))
            .map(|&(from, _)| from)
            .collect();
        if more.is_empty() {
            break;
        }
        home.extend(more);
    }
    islands.filter(|i| *i >= 0 && !home.contains(i)).collect()
}

/// What a drop or a hop may be.
#[derive(Clone, Default)]
struct Reach {
    reaches: Vec<f64>,
    min_drop: f64,
    max_drop: f64,
}

#[derive(Default)]
enum Stage {
    #[default]
    Idle,
    /// Rim samples of polygon, corner and sample along it.
    Rim(usize, usize, usize),
    /// The open borders filed, then ranked, then linked.
    Border(usize, Rims),
    Rank(usize, Rims),
    Link(usize, Vec<Pair>),
    Done,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBotNavEdges {
    #[init(val = Rid::Invalid)]
    map: Rid,
    index: Option<Gd<GSSimNavPoly>>,
    points: Vec<Vec3>,
    polys: PackedInt32Array,
    offsets: PackedInt32Array,
    uses: PackedInt32Array,
    island_of: PackedInt32Array,
    reach: Reach,
    spacing: f64,
    other_island: bool,
    max_rise: f64,
    cell_height: f64,
    limit: usize,
    added: usize,
    cells: HashSet<[i64; 6]>,
    joined: HashSet<(i32, i32)>,
    /// The islands the second look goes round; none during the first.
    stuck: HashSet<i32>,
    ways_out: HashMap<(i32, i32), usize>,
    looked_twice: bool,
    found: Vec<Vector3>,
    stage: Stage,
}

#[godot_api]
impl GSSimBotNavEdges {
    /// The bake to search: the server's [param map], the point queries ([param index], null asks the server), and
    /// `GSSimBotNavPrep`'s tables.
    #[allow(clippy::too_many_arguments)]
    #[func]
    pub(crate) fn over(
        &mut self,
        map: Rid,
        index: Option<Gd<GSSimNavPoly>>,
        vertices: PackedVector3Array,
        polys: PackedInt32Array,
        offsets: PackedInt32Array,
        uses: PackedInt32Array,
        island_of: PackedInt32Array,
    ) {
        crate::calls::hit("GSSimBotNavEdges.over");
        self.map = map;
        self.index = index;
        self.points = vertices.as_slice().iter().map(|v| v3(*v)).collect();
        self.polys = polys;
        self.offsets = offsets;
        self.uses = uses;
        self.island_of = island_of;
        self.added = 0;
        self.found.clear();
        self.stage = Stage::Done;
    }

    /// Starts on the drops or hops ([param other_island]; those then look closer round the islands left without a way
    /// out): a landing [param min_drop] to [param max_drop] metres below a rim, [param reaches]
    /// metres out, looked for every [param spacing] metres. Past [param limit] (0 = none) only an edge that joins two
    /// islands nothing joined yet.
    #[func]
    pub(crate) fn begin_falls(
        &mut self,
        reaches: PackedFloat64Array,
        min_drop: f64,
        max_drop: f64,
        spacing: f64,
        other_island: bool,
        limit: i64,
    ) {
        crate::calls::hit("GSSimBotNavEdges.begin_falls");
        self.reach = Reach {
            reaches: reaches.to_vec(),
            min_drop,
            max_drop,
        };
        self.spacing = spacing;
        self.other_island = other_island;
        self.limit = usize::try_from(limit).unwrap_or(0);
        self.cells.clear();
        self.joined.clear();
        self.stuck.clear();
        self.ways_out.clear();
        self.looked_twice = false;
        self.stage = Stage::Rim(0, 0, 0);
    }

    /// Starts on the stitches: islands whose rims come within [param max_gap] metres sideways and [param max_rise] up.
    #[func]
    pub(crate) fn begin_stitches(
        &mut self,
        max_gap: f64,
        max_rise: f64,
        cell_height: f64,
        limit: i64,
    ) {
        crate::calls::hit("GSSimBotNavEdges.begin_stitches");
        self.max_rise = max_rise;
        self.cell_height = cell_height;
        self.limit = usize::try_from(limit).unwrap_or(0);
        // fewer than two islands has nothing to join, whatever the rim holds
        self.stage = if self.island_of.as_slice().iter().any(|&i| i > 0) {
            Stage::Border(0, Rims::new(max_gap, max_rise, cell_height))
        } else {
            Stage::Done
        };
    }

    /// Finds the way up of every lift in [param rows], three each: the middle of its top at rest, half its size, and its
    /// climb as `y`. From its shaft's floor to the floor at the top of each side that has one; [method take] has them.
    #[func]
    pub(crate) fn begin_lifts(&mut self, rows: PackedVector3Array) {
        crate::calls::hit("GSSimBotNavEdges.begin_lifts");
        for &[top, half, climb] in rows.as_slice().as_chunks::<3>().0 {
            self.lift(v3(top), v3(half), climb.y);
        }
    }

    /// Works until the search is over (true) or the clock passes [param until_usec] (false; 0 runs it out), at least
    /// one sample per call. [param space] null sees across everything; [param exclude] are bodies the rays ignore.
    #[func]
    pub(crate) fn step(
        &mut self,
        space: Option<Gd<PhysicsDirectSpaceState3D>>,
        exclude: Array<Rid>,
        until_usec: i64,
    ) -> bool {
        crate::calls::hit("GSSimBotNavEdges.step");
        let mut rays = Rays::new(space, &exclude);
        loop {
            let stage = std::mem::replace(&mut self.stage, Stage::Done);
            self.stage = match stage {
                Stage::Idle | Stage::Done => return true,
                Stage::Rim(i, k, s) => self.rim(&mut rays, (i, k, s), until_usec),
                Stage::Border(i, rims) => self.border(i, rims, until_usec),
                Stage::Rank(i, rims) => Self::rank(i, rims, until_usec),
                Stage::Link(i, pairs) => self.link(&mut rays, i, pairs, until_usec),
            };
            if matches!(self.stage, Stage::Done) {
                if self.look_again(&rays) {
                    self.stage = Stage::Rim(0, 0, 0);
                    continue;
                }
                return true;
            }
            if past(until_usec) {
                return false;
            }
        }
    }

    /// The edges found since the last call: from and to, end to end.
    #[func]
    pub(crate) fn take(&mut self) -> PackedVector3Array {
        crate::calls::hit("GSSimBotNavEdges.take");
        PackedVector3Array::from(std::mem::take(&mut self.found))
    }

    /// The landing [method step] would take off [param rim] facing [param out], or `Vector3.INF`.
    #[allow(clippy::too_many_arguments)]
    #[func]
    fn landing(
        &self,
        space: Option<Gd<PhysicsDirectSpaceState3D>>,
        exclude: Array<Rid>,
        rim: Vector3,
        out: Vector3,
        min_drop: f64,
        max_drop: f64,
        reaches: PackedFloat64Array,
    ) -> Vector3 {
        crate::calls::hit("GSSimBotNavEdges.landing");
        let reach = Reach {
            reaches: reaches.to_vec(),
            min_drop,
            max_drop,
        };
        self.land(
            &mut Rays::new(space, &exclude),
            &reach,
            v3(rim),
            v3(out),
            None,
        )
        .map_or(Vector3::INF, gd)
    }

    /// Whether [param feet] is inside a solid body.
    #[func]
    fn buried(
        &self,
        space: Option<Gd<PhysicsDirectSpaceState3D>>,
        exclude: Array<Rid>,
        feet: Vector3,
    ) -> bool {
        crate::calls::hit("GSSimBotNavEdges.buried");
        Rays::new(space, &exclude).buried(v3(feet))
    }
}

impl GSSimBotNavEdges {
    fn polygon(&self, i: usize) -> std::ops::Range<usize> {
        let offsets = self.offsets.as_slice();
        offsets[i] as usize..offsets[i + 1] as usize
    }

    /// Polygons to go through: none when the prep had nothing to say about their sides.
    fn count(&self) -> usize {
        if self.uses.is_empty() {
            0
        } else {
            self.offsets.len().saturating_sub(1)
        }
    }

    fn island_at(&self, at: Vec3) -> i32 {
        self.index
            .as_ref()
            .map_or(-1, |index| index.bind().island_at(at))
    }

    fn server(&self, at: Vec3) -> Vec3 {
        v3(NavigationServer3D::singleton().map_get_closest_point(self.map, gd(at)))
    }

    /// The mesh within a metre of `at`.
    fn near(&self, at: Vec3) -> Option<Vec3> {
        if let Some(index) = &self.index {
            return index.bind().near(at);
        }
        let near = self.server(at);
        ((near - at).length_squared() < 1.0).then_some(near)
    }

    /// Starts the hops' second look, once: finer, along the rims of the islands that lead nowhere. Whether it did.
    fn look_again(&mut self, rays: &Rays) -> bool {
        if !self.other_island || self.looked_twice || rays.space.is_none() {
            return false;
        }
        self.looked_twice = true;
        self.stuck = cut_off(&self.joined, self.island_of.as_slice().iter().copied());
        self.reach.reaches = WAY_OUT_REACHES.to_vec();
        self.spacing = WAY_OUT_SPACING;
        self.cells.clear();
        !self.stuck.is_empty()
    }

    /// Whether a body, not only a ray, passes from `rim` to over `spot`.
    fn wide(rays: &mut Rays, rim: Vec3, spot: Vec3, out: Vec3) -> bool {
        let over = lift(Vec3::new(spot.x, rim.y, spot.z), 1.0);
        [-WAY_OUT_HALF, WAY_OUT_HALF].into_iter().all(|side| {
            let aside = Vec3::new(-out.z * side, 0.0, out.x * side);
            rays.hit(lift(rim, 1.0) + aside, over + aside).is_none()
        })
    }

    fn rim(
        &mut self,
        rays: &mut Rays,
        (mut i, mut k0, mut s0): (usize, usize, usize),
        until_usec: i64,
    ) -> Stage {
        let count = self.count();
        let mut fresh = true;
        while i < count {
            if !self.stuck.is_empty() && !self.stuck.contains(&self.island_of.get(i).unwrap_or(-1))
            {
                (i, k0, s0) = (i + 1, 0, 0);
                continue;
            }
            let slots = self.polygon(i);
            let corners: Vec<Vec3> = self.polys.as_slice()[slots.clone()]
                .iter()
                .map(|&c| self.points[c as usize])
                .collect();
            let mut centre = Vec3::new(0.0, 0.0, 0.0);
            for &corner in &corners {
                centre = centre + corner;
            }
            centre = centre.div_scalar(corners.len() as f64);
            for k in k0..corners.len() {
                if self.uses.as_slice()[slots.start + k] != 1 {
                    continue;
                }
                let pa = corners[k];
                let along = corners[(k + 1) % corners.len()] - pa;
                let mut out = Vec3::new(along.z, 0.0, -along.x).normalized();
                if out.dot(Vec3::new(pa.x - centre.x, 0.0, pa.z - centre.z)) < 0.0 {
                    out = -out;
                }
                let steps = ((f64::from(along.length()) / self.spacing) as usize).max(1);
                for s in (if k == k0 { s0 } else { 0 })..steps {
                    // the deadline per rim sample, each a handful of rays: one long side can outlast a frame
                    if !fresh && past(until_usec) {
                        return Stage::Rim(i, k, s);
                    }
                    fresh = false;
                    let rim = pa + along.scale((s as f64 + 0.5) / steps as f64);
                    self.sample(rays, rim, out);
                }
            }
            k0 = 0;
            s0 = 0;
            i += 1;
        }
        Stage::Done
    }

    fn sample(&mut self, rays: &mut Rays, rim: Vec3, out: Vec3) {
        if rays.buried(rim) {
            return;
        }
        let from = self.other_island.then(|| self.island_at(rim));
        let Some(found) = self.land(rays, &self.reach, rim, out, from) else {
            return;
        };
        if rays.buried(found) {
            return;
        }
        let grid = if self.stuck.is_empty() {
            self.spacing
        } else {
            WAY_OUT_APART
        };
        let cell = |v: f32| (f64::from(v) / grid).round() as i64;
        // per pair of islands: two floors a metre apart under one rim must not shadow each other
        let pair = (self.island_at(rim), self.island_at(found));
        let key = [
            cell(rim.x),
            f64::from(rim.y).round() as i64 / 3,
            cell(found.x),
            cell(found.z),
            i64::from(pair.0),
            i64::from(pair.1),
        ];
        if self.cells.contains(&key) {
            return;
        }
        // polygons come in mesh order, so stopping at the limit left the rest of a big map without a link
        if self.limit > 0
            && self.added >= self.limit
            && (pair.0 == pair.1 || pair.0 < 0 || pair.1 < 0 || self.joined.contains(&pair))
        {
            return;
        }
        if !self.stuck.is_empty() {
            let kept = self.ways_out.get(&pair).copied().unwrap_or(0);
            if pair.0 < 0
                || pair.1 < 0
                || kept >= WAY_OUT_KEPT
                || !Self::wide(rays, rim, found, out)
            {
                return;
            }
            self.ways_out.insert(pair, kept + 1);
        }
        self.cells.insert(key);
        self.joined.insert(pair);
        self.edge(rim, found);
    }

    /// The mesh by `at`, no further off than `reach` to the side and `height` up or down.
    fn by(&self, at: Vec3, reach: f64, height: f32) -> Option<Vec3> {
        let near = self.near(at).unwrap_or_else(|| self.server(at));
        (across(near, at) < reach && (near.y - at.y).abs() < height).then_some(near)
    }

    fn lift(&mut self, top: Vec3, half: Vec3, rise: f32) {
        // a bake without the lift has the shaft's floor, which lies under it
        let Some(from) = self
            .by(top, 0.9, 0.8)
            .or_else(|| self.by(lift(top, half.y * -2.0), 0.9, 0.8))
        else {
            return;
        };
        for side in SIDES {
            let edge = lift(top, rise) + side.scale(f64::from(half.dot(side).abs()));
            let floor = LIFT_EXITS
                .iter()
                .find_map(|&out| self.by(edge + side.scale(out), 0.4, 0.5));
            if let Some(to) = floor {
                self.edge(from, to);
            }
        }
    }

    fn edge(&mut self, from: Vec3, to: Vec3) {
        self.found.push(gd(from));
        self.found.push(gd(to));
        self.added += 1;
    }

    /// The floor a step off `rim` along `out` ends on; `from` is the island it must leave.
    fn land(
        &self,
        rays: &mut Rays,
        reach: &Reach,
        rim: Vec3,
        out: Vec3,
        from: Option<i32>,
    ) -> Option<Vec3> {
        let below = (-reach.max_drop - 1.0) as f32;
        let fits = |spot: Vec3| {
            let fall = f64::from(rim.y) - f64::from(spot.y);
            fall >= reach.min_drop && fall <= reach.max_drop
        };
        for &far in &reach.reaches {
            let column = rim + out.scale(far);
            if rays.space.is_some() {
                // the ground under the column, however much mesh lies nearer than it
                let column_up = lift(column, 1.0);
                if rays.hit(lift(rim, 1.0), column_up).is_some() {
                    continue;
                }
                let Some(ground) = rays.hit(column_up, lift(column_up, below)) else {
                    continue;
                };
                let Some(spot) = self.near(ground) else {
                    continue;
                };
                // the nearest mesh can lie behind a wall the column stopped short of
                if rays.hit(lift(ground, 0.5), lift(spot, 0.5)).is_some() {
                    continue;
                }
                if fits(spot)
                    && across(spot, ground) < 0.6
                    && (f64::from(spot.y) - f64::from(ground.y)).abs() < 0.8
                    && from.is_none_or(|island| self.island_at(spot) != island)
                {
                    return Some(spot);
                }
                continue;
            }
            for depth in [reach.min_drop + 0.3, 3.0, 6.0, 10.0, 16.0, 24.0] {
                if depth > reach.max_drop {
                    break;
                }
                let probe = lift(column, (-depth) as f32);
                let near = self.near(probe).unwrap_or_else(|| self.server(probe));
                if fits(near) && across(near, column) < 0.6 {
                    return Some(near);
                }
            }
        }
        None
    }

    fn border(&self, mut i: usize, mut rims: Rims, until_usec: i64) -> Stage {
        let count = self.count();
        while i < count {
            let slots = self.polygon(i);
            let corners = &self.polys.as_slice()[slots.clone()];
            let island = self.island_of.get(i).unwrap_or(-1);
            for k in 0..corners.len() {
                if self.uses.as_slice()[slots.start + k] == 1 {
                    let next = corners[(k + 1) % corners.len()];
                    rims.add(
                        island,
                        self.points[corners[k] as usize],
                        self.points[next as usize],
                    );
                }
            }
            i += 1;
            if i.is_multiple_of(LOOK) && past(until_usec) {
                return Stage::Border(i, rims);
            }
        }
        Stage::Rank(0, rims)
    }

    fn rank(mut i: usize, mut rims: Rims, until_usec: i64) -> Stage {
        while i < rims.len() {
            rims.rank(i);
            i += 1;
            if i.is_multiple_of(LOOK) && past(until_usec) {
                return Stage::Rank(i, rims);
            }
        }
        Stage::Link(0, rims.finish())
    }

    /// One ride per island pair (two when the rise allows) through the closest pair of points that sees across.
    fn link(&mut self, rays: &mut Rays, mut i: usize, pairs: Vec<Pair>, until_usec: i64) -> Stage {
        let rounded = self.max_rise + self.cell_height + 0.01;
        while i < pairs.len() {
            // the closest may lie through a wall (a doorway's jamb); the next closest that sees across is the link
            let seen = pairs[i]
                .at
                .iter()
                .copied()
                .find(|&(a, b)| rays.hit(lift(a, 0.9), lift(b, 0.9)).is_none());
            i += 1;
            if let Some((v, w)) = seen
                && !rays.buried(v)
                && !rays.buried(w)
            {
                let (low, high) = if v.y <= w.y { (v, w) } else { (w, v) };
                self.edge(high, low);
                let mut rise = f64::from(high.y) - f64::from(low.y);
                if rise > self.max_rise && rise <= rounded {
                    // the solid floors' own heights, which the bake rounds to its cell height
                    let top = rays.hit(lift(high, 0.5), lift(high, -0.5));
                    let foot = rays.hit(lift(low, 0.5), lift(low, -0.5));
                    if let (Some(top), Some(foot)) = (top, foot) {
                        rise = f64::from(top.y) - f64::from(foot.y);
                    }
                }
                if rise <= self.max_rise {
                    self.edge(low, high);
                }
                if self.limit > 0 && self.added >= self.limit {
                    return Stage::Done;
                }
            }
            if i < pairs.len() && past(until_usec) {
                return Stage::Link(i, pairs);
            }
        }
        Stage::Done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_island_is_cut_off_until_a_chain_leads_to_the_main_one() {
        let joined = HashSet::from([(1, 2), (2, 0), (0, 3), (4, 5)]);
        let mut stuck: Vec<i32> = cut_off(&joined, -1..6).into_iter().collect();
        stuck.sort_unstable();
        assert_eq!(stuck, [3, 4, 5]);
    }
}
