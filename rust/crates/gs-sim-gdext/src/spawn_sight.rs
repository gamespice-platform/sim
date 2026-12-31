//! `GSSimSpawnSight`: whether any enemy sees a spawn site, over a map whose shots ask the physics space.
//! Fatal Contact's `fc_player_stack_calls.gd` `_traced_sight` (`GSTrace.ray` through `FcGlassTrace._world_ray`) is the
//! specification: the same rays, the first enemy that sees ends the question, each pair is asked once a tick.
//! A map of a floor and boxes (`GSTraceFlat`) is asked through its own box walk instead (`begin_flat`).

use godot::builtin::AnyArray;
use godot::classes::{
    PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D, RandomNumberGenerator,
};
use godot::prelude::*;
use std::collections::HashMap;

use crate::flat_trace::GSSimFlatBvh;

/// How much of a ray's end is forgiven, in metres.
const SLACK: f64 = 0.05;

/// `GSMapGlassSight.shot_mask`: a ray from inside the cell meets the glass, one from outside passes it.
#[derive(Clone)]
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
    /// The boxes and the floor's height, instead of a space.
    flat: Option<(Gd<GSSimFlatBvh>, f64)>,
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
    pub(crate) fn begin(
        &mut self,
        tick: i64,
        space: Gd<PhysicsDirectSpaceState3D>,
        mask: u32,
        exclude: Array<Rid>,
        eye: f64,
        watched: bool,
    ) {
        crate::calls::hit("GSSimSpawnSight.begin");
        self.at_tick(tick);
        self.flat = None;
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

    /// [method begin] over a flat trace: its box walk [param bvh] and the ground at [param floor_y] (`-INF` for none).
    #[func]
    pub(crate) fn begin_flat(&mut self, tick: i64, bvh: Gd<GSSimFlatBvh>, floor_y: f64, eye: f64) {
        crate::calls::hit("GSSimSpawnSight.begin_flat");
        self.at_tick(tick);
        self.space = None;
        self.flat = Some((bvh, floor_y));
        self.eye = Vector3::new(0.0, eye as f32, 0.0);
        self.cell = None;
        self.watched = false;
        self.rays.clear();
    }

    /// The jail cell of this [method begin]: `GSMapGlassSight`'s members, [param blocks] being its `block_shots`.
    #[func]
    pub(crate) fn cell(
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

    /// `GSSpawnScoring.pick_scatter`'s draws: a site by weight, asked for sight, struck and redrawn while an enemy sees it, up to
    /// [param budget] draws (0 = no limit); then one of the seen by its distance to the nearest enemy. [param rng] is rolled as
    /// the script rolls it. Returns the site's index (-1 for none), the draws made, and 1 when every one drawn was seen.
    #[func]
    pub(crate) fn draw_clear(
        &mut self,
        weights: PackedFloat64Array,
        total: f64,
        sites: PackedVector3Array,
        enemies: PackedVector3Array,
        budget: i64,
        mut rng: Gd<RandomNumberGenerator>,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimSpawnSight.draw_clear");
        let at = sites.as_slice();
        let near: Vec<[f32; 3]> = enemies.as_slice().iter().map(|e| [e.x, e.y, e.z]).collect();
        let n = weights.len().min(at.len());
        let drawn = gs_sim_spawn::draw_clear(
            &mut weights.as_slice()[..n].to_vec(),
            total,
            budget,
            || f64::from(rng.randf()),
            |i| {
                enemies
                    .as_slice()
                    .iter()
                    .any(|from| self.pair(*from, at[i]))
            },
            |i| gs_sim_spawn::nearest([at[i].x, at[i].y, at[i].z], &near),
        );
        PackedFloat64Array::from([
            drawn.site.map_or(-1.0, |i| i as f64),
            drawn.draws as f64,
            f64::from(u8::from(drawn.all_seen)),
        ])
    }

    /// Whether an enemy standing at [param from] sees a site at [param to].
    #[func]
    pub(crate) fn sees(&mut self, from: Vector3, to: Vector3) -> bool {
        crate::calls::hit("GSSimSpawnSight.sees");
        self.pair(from, to)
    }

    /// The rays asked since the last call or [method begin], three vectors each: origin, direction, and (length, 0, 0) up to
    /// what it met. For the trace's `ray_observer`.
    /// Tells `observer` the rays kept since [method begin] or the last call. When it is the dropped weapons' own
    /// (`ours`), their rays are asked here and only a hit reaches `drops`; a game's own observer gets every ray.
    #[func]
    pub(crate) fn tell_sight_rays(
        &mut self,
        observer: Callable,
        ours: Callable,
        drops: Option<Gd<Object>>,
    ) {
        crate::calls::hit("GSSimSpawnSight.tell_sight_rays");
        let rays = std::mem::take(&mut self.rays);
        let rays = rays.as_slice();
        let drops = drops.filter(|d| d.is_instance_valid() && observer == ours);
        let Some(mut drops) = drops else {
            for r in rays.as_chunks::<3>().0 {
                observer.call(&[r[0].to_variant(), r[1].to_variant(), r[2].x.to_variant()]);
            }
            return;
        };
        let native = drops.get("_rays").try_to::<Gd<Object>>();
        #[cfg(feature = "weapon")]
        let count = crate::weapon_ticks::drops::count(&mut drops);
        #[cfg(not(feature = "weapon"))]
        let count = drops.call("count", &[]).to::<i64>();
        if rays.is_empty() || count == 0 {
            return;
        }
        let Ok(mut native) = native else { return };
        for r in rays.as_chunks::<3>().0 {
            shove(&mut drops, &mut native, r[0], r[1], r[2].x);
        }
    }

    #[func]
    fn take_rays(&mut self) -> PackedVector3Array {
        crate::calls::hit("GSSimSpawnSight.take_rays");
        std::mem::take(&mut self.rays)
    }
}

/// Shoves the first weapon of `drops` a ray of `far` metres crosses; `boxes` are gs-sim's of that layer.
pub(crate) fn shove(
    drops: &mut Gd<Object>,
    boxes: &mut Gd<Object>,
    from: Vector3,
    dir: Vector3,
    far: real,
) {
    let seg = dir * far;
    let length = seg.length();
    if length < 0.0001 {
        return;
    }
    #[cfg(feature = "weapon")]
    let row = if let Ok(mut rays) = boxes.clone().try_cast::<crate::drop_rays::GSSimDropRays>() {
        rays.bind().raycast(from, from + seg)
    } else {
        return;
    };
    #[cfg(not(feature = "weapon"))]
    let row = boxes
        .call("raycast", &vslice![from, from + seg])
        .try_to::<PackedFloat64Array>()
        .unwrap_or_default();
    if let [id, along, ..] = *row.as_slice() {
        let point = from + seg / length * along as real;
        #[cfg(feature = "weapon")]
        crate::weapon_ticks::drops::hit(drops, id as i64, point, dir, 3.0);
        #[cfg(not(feature = "weapon"))]
        drops.call("hit", &vslice![id as i64, point, dir, 3.0f64]);
    }
}

impl GSSimSpawnSight {
    fn at_tick(&mut self, tick: i64) {
        if tick != self.tick || tick < 0 {
            self.tick = tick;
            self.known.clear();
        }
    }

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
        if let Some((bvh, floor_y)) = &self.flat {
            return clear_of_boxes(&bvh.bind(), *floor_y, eye, span);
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

/// `GSTraceFlat.line_of_sight` to a point [`SLACK`] short of the span's end: the world ray meets nothing.
fn clear_of_boxes(bvh: &GSSimFlatBvh, floor_y: f64, eye: Vector3, span: Vector3) -> bool {
    let length = f64::from(span.length());
    let offset = (eye + span * (((length - SLACK) / length) as f32)) - eye;
    let distance = offset.length();
    if f64::from(distance) <= 0.0001 {
        return true;
    }
    let direction = offset / distance;
    let found = bvh.world_ray(
        floor_y,
        [eye.x, eye.y, eye.z],
        [direction.x, direction.y, direction.z],
        f64::from(distance),
    );
    matches!(found, gs_sim_trace::Found::Miss)
}
