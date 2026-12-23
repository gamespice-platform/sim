//! What Buses from Hell's bots ask of the bowl: `GSSimBusRoads` (the way round an obstacle, the clear floor),
//! `GSSimBusStreets` (the street route's grid and lines) and `GSSimBusLookout` (the block ahead, the nearest runner).
//!
//! Each answers as the script does, to the bit. The script keeps the ramp, the engine's path search and every decision.

use godot::builtin::AnyArray;
use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_buses::roads::{self, Disc, Flat, Roads};
use gs_sim_buses::streets::{Rect, Streets};

fn flat(v: Vector3) -> Flat {
    [v.x, v.z]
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
}

#[godot_api]
impl GSSimBusRoads {
    /// Holds a bowl of `radius`: upright obstacles, and `boxes` as x from, x to, z from, z to each. Returns how many
    /// obstacles.
    #[func]
    fn set_bowl(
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
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBusStreets {
    streets: Streets,
}

#[godot_api]
impl GSSimBusStreets {
    /// Lays the grid. Returns its solid cells as runs along the second axis: x, first z, how many.
    #[func]
    fn lay(
        &mut self,
        radius: f64,
        centres: PackedVector3Array,
        radii: PackedFloat32Array,
        slabs: Array<Rect2>,
        clearance: f64,
        cell: f64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimBusStreets.lay");
        let slabs: Vec<Rect> = slabs
            .iter_shared()
            .map(|slab| Rect {
                at: [slab.position.x, slab.position.y],
                size: [slab.size.x, slab.size.y],
            })
            .collect();
        self.streets = Streets::new(discs(&centres, &radii), &slabs, radius, clearance, cell);
        let runs: Vec<i32> = self.streets.runs().into_iter().flatten().collect();
        PackedInt32Array::from(runs)
    }

    /// The cells to search between, x and z of each; empty when the straight line is clear or an end is walled in.
    #[func]
    fn ends(&self, from: Vector3, to: Vector3, search: i32) -> PackedInt32Array {
        crate::calls::hit("GSSimBusStreets.ends");
        match self.streets.ends(flat(from), flat(to), search) {
            Some([a, b]) => PackedInt32Array::from([a[0], a[1], b[0], b[1]]),
            None => PackedInt32Array::new(),
        }
    }

    /// The path through `cells` pulled straight, at `to`'s height.
    #[func]
    fn pull(&self, from: Vector3, to: Vector3, cells: Array<Vector2i>) -> PackedVector3Array {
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
    fn set_blocks(&mut self, bodies: AnyArray) -> i64 {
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
    fn block_ahead(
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
