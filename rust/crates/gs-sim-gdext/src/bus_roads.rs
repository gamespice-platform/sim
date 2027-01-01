//! What Buses from Hell's bots ask of the bowl: `GSSimBusRoads` (the way round an obstacle, the clear floor),
//! `GSSimBusStreets` (the street route's grid and lines) and `GSSimBusLookout` (the block ahead, the nearest runner).
//!
//! The game keeps the engine's path search.

use std::rc::Rc;

use godot::builtin::AnyArray;
use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_buses::ramp::{Ramp, Slab};
use gs_sim_buses::roads::{self, Disc, Flat, Roads};
use gs_sim_buses::streets::{Asked, Cell, Rect, Streets};

fn flat(v: Vector3) -> Flat {
    [v.x, v.z]
}

fn spot(v: Vector3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

fn vector([x, y, z]: [f32; 3]) -> Vector3 {
    Vector3::new(x, y, z)
}

fn discs(centres: &PackedVector3Array, radii: &PackedFloat32Array) -> Vec<Disc> {
    centres
        .as_slice()
        .iter()
        .zip(radii.as_slice())
        .map(|(at, radius)| Disc {
            at: flat(*at),
            radius: *radius,
        })
        .collect()
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBusRoads {
    roads: Roads,
    ramp: Ramp,
}

#[godot_api]
impl GSSimBusRoads {
    /// Holds a bowl of `radius`: upright obstacles, and `boxes` as x from, x to, z from, z to each. Returns how many
    /// obstacles.
    #[func]
    pub(crate) fn set_bowl(
        &mut self,
        centres: PackedVector3Array,
        radii: PackedFloat32Array,
        radius: f64,
        boxes: PackedFloat64Array,
    ) -> i64 {
        crate::calls::hit("GSSimBusRoads.set_bowl");
        self.roads = Roads {
            discs: discs(&centres, &radii),
            boxes: boxes.as_slice().as_chunks().0.to_vec(),
            radius,
        };
        self.roads.discs.len() as i64
    }

    /// `target`, or the point beside the first obstacle in the way of a bus that has to pass `clearance` off it.
    #[func]
    fn round(&self, from: Vector3, target: Vector3, clearance: f64) -> Vector3 {
        crate::calls::hit("GSSimBusRoads.round");
        match self.roads.round(flat(from), flat(target), clearance) {
            Some([x, z]) => Vector3::new(x, target.y, z),
            None => target,
        }
    }

    /// The clear floor round `at`, in metres.
    #[func]
    fn clear_at(&self, at: Vector3) -> f64 {
        crate::calls::hit("GSSimBusRoads.clear_at");
        self.roads.clear_at(flat(at))
    }

    /// Holds the ramp: `up` the normal of its top, `on` a point on it, `foot` where it meets the floor. Without
    /// `standing` the bowl has no ramp.
    #[func]
    pub(crate) fn set_ramp(
        &mut self,
        standing: bool,
        up: Vector3,
        on: Vector3,
        foot: Vector3,
        radius: f64,
    ) {
        crate::calls::hit("GSSimBusRoads.set_ramp");
        self.ramp = Ramp {
            slab: standing.then(|| Slab {
                up: spot(up),
                on: spot(on),
            }),
            foot: spot(foot),
            radius,
        };
    }

    /// `target`, moved aside when the straight line at it goes through an obstacle or the ramp.
    #[func]
    fn steer_around(&self, from: Vector3, target: Vector3, clearance: f64) -> Vector3 {
        crate::calls::hit("GSSimBusRoads.steer_around");
        vector(
            self.ramp
                .steer_around(&self.roads, spot(from), spot(target), clearance),
        )
    }

    /// Whether a bus at `from` has to go up the ramp to get at `target`.
    #[func]
    fn ramp_bound(&self, from: Vector3, target: Vector3) -> bool {
        crate::calls::hit("GSSimBusRoads.ramp_bound");
        self.ramp.bound(spot(from), spot(target))
    }

    /// Whether a bus at `from` is on the ramp or in the strip in front of its foot.
    #[func]
    fn lining_up(&self, from: Vector3) -> bool {
        crate::calls::hit("GSSimBusRoads.lining_up");
        self.ramp.lining_up(spot(from))
    }

    /// Where in front of the ramp's foot a bus turns round.
    #[func]
    fn turn_point(&self) -> Vector3 {
        crate::calls::hit("GSSimBusRoads.turn_point");
        vector(self.ramp.turn_point(&self.roads))
    }
}

impl GSSimBusRoads {
    /// A copy of the bowl for one tick, so that nothing here is borrowed while a script answers.
    pub(crate) fn ground(&self) -> (Roads, Ramp) {
        (self.roads.clone(), self.ramp)
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBusStreets {
    streets: Streets,
}

#[godot_api]
impl GSSimBusStreets {
    /// Lays the grid. Returns its solid cells as runs along the second axis: x, first z, how many.
    #[allow(clippy::too_many_arguments)]
    #[func]
    pub(crate) fn lay(
        &mut self,
        radius: f64,
        centres: PackedVector3Array,
        radii: PackedFloat32Array,
        slabs: Array<Rect2>,
        clearance: f64,
        cell: f64,
        asked: VarDictionary,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimBusStreets.lay");
        let slabs: Vec<Rect> = slabs
            .iter_shared()
            .map(|slab| Rect {
                at: [slab.position.x, slab.position.y],
                size: [slab.size.x, slab.size.y],
            })
            .collect();
        let asked = (!asked.is_empty()).then(|| Rc::new(Script::new(&asked)) as Rc<dyn Asked>);
        self.streets = Streets::asking(
            discs(&centres, &radii),
            &slabs,
            radius,
            clearance,
            cell,
            asked,
        );
        let runs: Vec<i32> = self.streets.runs().into_iter().flatten().collect();
        PackedInt32Array::from(runs)
    }

    /// The cells to search between, x and z of each; empty when the straight line is clear or an end is walled in.
    #[func]
    pub(crate) fn ends(&self, from: Vector3, to: Vector3, search: i32) -> PackedInt32Array {
        crate::calls::hit("GSSimBusStreets.ends");
        match self.streets.ends(flat(from), flat(to), search) {
            Some([a, b]) => PackedInt32Array::from([a[0], a[1], b[0], b[1]]),
            None => PackedInt32Array::new(),
        }
    }

    /// The path through `cells` pulled straight, at `to`'s height.
    #[func]
    pub(crate) fn pull(
        &self,
        from: Vector3,
        to: Vector3,
        cells: Array<Vector2i>,
    ) -> PackedVector3Array {
        crate::calls::hit("GSSimBusStreets.pull");
        let cells: Vec<[i32; 2]> = cells.iter_shared().map(|cell| [cell.x, cell.y]).collect();
        let stops: Vec<Vector3> = self
            .streets
            .pull(flat(from), &cells)
            .into_iter()
            .map(|[x, z]| Vector3::new(x, to.y, z))
            .collect();
        PackedVector3Array::from(stops)
    }
}

/// The route script's own methods, only those it defines.
#[derive(Debug)]
struct Script {
    clear: Option<Callable>,
    farthest: Option<Callable>,
    hits: Option<Callable>,
    cell_of: Option<Callable>,
    centre: Option<Callable>,
    open_near: Option<Callable>,
}

impl Script {
    fn new(asked: &VarDictionary) -> Self {
        let own = |name: &str| asked.get(name).and_then(|v| v.try_to::<Callable>().ok());
        Self {
            clear: own("_clear"),
            farthest: own("_farthest_from_origin"),
            hits: own("_segment_hits_rect"),
            cell_of: own("_cell_of"),
            centre: own("_centre"),
            open_near: own("_open_near"),
        }
    }
}

fn point([x, z]: [f32; 2]) -> Variant {
    Vector2::new(x, z).to_variant()
}

fn square([x, z]: Cell) -> Variant {
    Vector2i::new(x, z).to_variant()
}

impl Asked for Script {
    fn clear(&self, a: [f32; 2], b: [f32; 2]) -> Option<bool> {
        let own = self.clear.as_ref()?;
        own.call(&[point(a), point(b)]).try_to().ok()
    }

    fn farthest(&self, a: [f32; 2], b: [f32; 2]) -> Option<f64> {
        let own = self.farthest.as_ref()?;
        own.call(&[point(a), point(b)]).try_to().ok()
    }

    fn hits(&self, a: [f32; 2], b: [f32; 2], rect: Rect) -> Option<bool> {
        let own = self.hits.as_ref()?;
        let rect = Rect2::new(
            Vector2::new(rect.at[0], rect.at[1]),
            Vector2::new(rect.size[0], rect.size[1]),
        );
        own.call(&[point(a), point(b), rect.to_variant()])
            .try_to()
            .ok()
    }

    fn cell_of(&self, at: [f32; 2]) -> Option<Cell> {
        let own = self.cell_of.as_ref()?;
        let cell: Vector2i = own.call(&[point(at)]).try_to().ok()?;
        Some([cell.x, cell.y])
    }

    fn centre(&self, cell: Cell) -> Option<[f32; 2]> {
        let own = self.centre.as_ref()?;
        let at: Vector2 = own.call(&[square(cell)]).try_to().ok()?;
        Some([at.x, at.y])
    }

    fn open_near(&self, cell: Cell) -> Option<Option<Cell>> {
        let own = self.open_near.as_ref()?;
        let found: Vector2i = own.call(&[square(cell)]).try_to().ok()?;
        Some((found.x >= 0).then_some([found.x, found.y]))
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBusLookout {
    blocks: Vec<Gd<Node3D>>,
    feet: Vec<[f32; 3]>,
}

#[godot_api]
impl GSSimBusLookout {
    /// Holds the bodies a bus cannot break, until the next call.
    #[func]
    pub(crate) fn set_blocks(&mut self, bodies: AnyArray) -> i64 {
        crate::calls::hit("GSSimBusLookout.set_blocks");
        self.blocks = bodies
            .iter_shared()
            .filter_map(|body| body.try_to::<Gd<Node3D>>().ok())
            .collect();
        self.blocks.len() as i64
    }

    /// Where the nearest held block lies across the way of a bus at `at` facing the level unit `forward`: under `reach`
    /// ahead, no further than `to_goal`, within `half` of its line. `Vector3.INF` with none.
    #[func]
    pub(crate) fn block_ahead(
        &self,
        at: Vector3,
        forward: Vector3,
        reach: f64,
        to_goal: f64,
        half: f64,
    ) -> Vector3 {
        crate::calls::hit("GSSimBusLookout.block_ahead");
        let places: Vec<Vector3> = self
            .blocks
            .iter()
            .filter(|body| body.is_instance_valid() && body.is_inside_tree())
            .map(|body| body.get_global_position())
            .collect();
        let points = places.iter().map(|place| flat(*place));
        roads::ahead(points, flat(at), flat(forward), reach, to_goal, half)
            .map_or(Vector3::splat(f32::INFINITY), |row| places[row])
    }

    /// Holds where the runners stand.
    #[func]
    fn set_feet(&mut self, feet: PackedVector3Array) {
        crate::calls::hit("GSSimBusLookout.set_feet");
        self.feet.clear();
        self.feet
            .extend(feet.as_slice().iter().map(|p| [p.x, p.y, p.z]));
    }

    /// The row of the held feet nearest `to`, the first of equals; -1 with none.
    #[func]
    fn nearest(&self, to: Vector3) -> i64 {
        crate::calls::hit("GSSimBusLookout.nearest");
        roads::nearest(self.feet.iter().copied(), [to.x, to.y, to.z]).map_or(-1, |row| row as i64)
    }
}
