//! `GSSimSpawnSight`: whether any enemy sees a spawn site, over a map whose shots ask the physics space.
//! Fatal Contact's `fc_player_stack_calls.gd` `_traced_sight` (`GSTrace.ray` through `FcGlassTrace._world_ray`) is the
//! specification: the same rays, the first enemy that sees ends the question, each pair is asked once a tick.

use godot::builtin::AnyArray;
use godot::classes::{PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;
use std::collections::HashMap;

/// How much of a ray's end is forgiven, in metres.
const SLACK: f64 = 0.05;

/// `GSMapGlassSight.shot_mask`: a ray from inside the cell meets the glass, one from outside passes it.
pub(crate) struct Cell {
    pub(crate) glass_mask: u32,
    pub(crate) world_mask: u32,
    pub(crate) centre: Vector3,
    pub(crate) radius: f64,
    pub(crate) blocks: bool,
}

impl Cell {
    pub(crate) fn mask(&self, from: Vector3, mask: u32) -> u32 {
        if self.blocks && f64::from(from.distance_to(self.centre)) < self.radius {
            mask | self.glass_mask
        } else {
            mask & !(self.glass_mask & !self.world_mask)
        }
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSpawnSight {
    space: Option<Gd<PhysicsDirectSpaceState3D>>,
    query: Option<Gd<PhysicsRayQueryParameters3D>>,
    mask: u32,
    eye: Vector3,
    cell: Option<Cell>,
    #[init(val = -1)]
    tick: i64,
    known: HashMap<[u32; 6], bool>,
    watched: bool,
    rays: PackedVector3Array,
}

#[godot_api]
impl GSSimSpawnSight {
    /// Binds the questions of [param tick]: the map's [param space], the shots' [param mask] and [param exclude], and how high
    /// eyes and heads are. Answers are kept until the tick changes. With [param watched] the rays are kept for [method take_rays].
    #[func]
    fn begin(
        &mut self,
        tick: i64,
        space: Gd<PhysicsDirectSpaceState3D>,
        mask: u32,
        exclude: Array<Rid>,
        eye: f64,
        watched: bool,
    ) {
        crate::calls::hit("GSSimSpawnSight.begin");
        if tick != self.tick || tick < 0 {
            self.tick = tick;
            self.known.clear();
        }
        let query = self.query.get_or_insert_with(|| {
            let mut q = PhysicsRayQueryParameters3D::new_gd();
            q.set_collide_with_areas(false);
            q.set_collide_with_bodies(true);
            q.set_hit_from_inside(false);
            q
        });
        query.set_exclude(&exclude);
        self.space = Some(space);
        self.mask = mask;
        self.eye = Vector3::new(0.0, eye as f32, 0.0);
        self.cell = None;
        self.watched = watched;
        self.rays.clear();
    }

    /// The jail cell of this [method begin]: `GSMapGlassSight`'s members, [param blocks] being its `block_shots`.
    #[func]
    fn cell(
        &mut self,
        glass_mask: u32,
        world_mask: u32,
        centre: Vector3,
        radius: f64,
        blocks: bool,
    ) {
        crate::calls::hit("GSSimSpawnSight.cell");
        self.cell = (glass_mask != 0).then_some(Cell {
            glass_mask,
            world_mask,
            centre,
            radius,
            blocks,
        });
    }

    /// Whether any of [param enemies] (Vector3, at their feet) sees a site at [param at].
    #[func]
    fn seen_by_any(&mut self, at: Vector3, enemies: AnyArray) -> bool {
        crate::calls::hit("GSSimSpawnSight.seen_by_any");
        enemies
            .iter_shared()
            .any(|e| e.try_to::<Vector3>().is_ok_and(|from| self.pair(from, at)))
    }

    /// Whether an enemy standing at [param from] sees a site at [param to].
    #[func]
    fn sees(&mut self, from: Vector3, to: Vector3) -> bool {
        crate::calls::hit("GSSimSpawnSight.sees");
        self.pair(from, to)
    }

    /// The rays asked since the last call or [method begin], three vectors each: origin, direction, and (length, 0, 0) up to
    /// what it met. For the trace's `ray_observer`.
    #[func]
    fn take_rays(&mut self) -> PackedVector3Array {
        crate::calls::hit("GSSimSpawnSight.take_rays");
        std::mem::take(&mut self.rays)
    }
}

impl GSSimSpawnSight {
    fn pair(&mut self, from: Vector3, to: Vector3) -> bool {
        // `+ 0.0`: script's keys hold -0 and 0 for the same place.
        let key = [from.x, from.y, from.z, to.x, to.y, to.z].map(|v| (v + 0.0).to_bits());
        if let Some(&seen) = self.known.get(&key) {
            return seen;
        }
        let seen = self.ask(from, to);
        self.known.insert(key, seen);
        seen
    }

    fn ask(&mut self, from: Vector3, to: Vector3) -> bool {
        let eye = from + self.eye;
        let span = (to + self.eye) - eye;
        let length = span.length();
        if f64::from(length) <= SLACK {
            return true;
        }
        let (Some(space), Some(query)) = (&mut self.space, &mut self.query) else {
            return true;
        };
        let direction = span / length;
        let mask = self
            .cell
            .as_ref()
            .map_or(self.mask, |c| c.mask(eye, self.mask));
        query.set_collision_mask(mask);
        query.set_from(eye);
        query.set_to(eye + direction * length);
        let hit = space.intersect_ray(&*query);
        let met = hit
            .get("position")
            .and_then(|v| v.try_to::<Vector3>().ok())
            .map(|at| eye.distance_to(at));
        if self.watched {
            self.rays.push(eye);
            self.rays.push(direction);
            self.rays
                .push(Vector3::new(met.unwrap_or(length), 0.0, 0.0));
        }
        met.is_none_or(|d| f64::from(d) >= f64::from(length) - SLACK)
    }
}
