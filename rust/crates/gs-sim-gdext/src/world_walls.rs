//! [`GSSimWorld`]'s walls, what each shooter was shown, and the game's say over a damage.
//!
//! The walls are the collision mirror when the game keeps one, or the engine's own space ([method
//! GSSimWorld.set_space]): there a ray is the script's `intersect_ray` with the script's mask, on one reused query, and
//! what a collider is made of is asked of the script once per collider.

use std::collections::HashMap;

use godot::classes::{PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D, World3D};
use godot::prelude::*;
use gs_sim_weapon::bullet::{V3, WorldHit, add, distance, scale, sub};
use gs_sim_world::{FlatWalls, MirrorWalls, Shown, Standing, Surface, Walls};

use crate::trace_mirror::GSSimTraceMirror;
use crate::world::GSSimWorld;

/// A ball that is its own wall: solid to a shot unless it comes from inside.
#[derive(Clone, Copy, Debug, Default)]
struct Glass {
    centre: Vector3,
    radius: f64,
    /// The layers of the ball.
    mask: u32,
    /// The layers of everything else.
    world_mask: u32,
    blocks_shots: bool,
}

impl Glass {
    /// The layers a shot from `from` meets.
    fn shot_mask(&self, from: Vector3, mask: u32) -> u32 {
        if self.mask == 0 {
            mask
        } else if self.blocks_shots && f64::from(from.distance_to(self.centre)) < self.radius {
            mask | self.mask
        } else {
            mask & !(self.mask & !self.world_mask)
        }
    }
}

/// The engine's space as [`Walls`].
pub(crate) struct SpaceWalls {
    world: Gd<World3D>,
    /// Asked for once per call of the world, not per ray.
    space: Option<Gd<PhysicsDirectSpaceState3D>>,
    query: Gd<PhysicsRayQueryParameters3D>,
    shot_mask: u32,
    sight_mask: u32,
    glass: Glass,
    /// `(collider) -> [material, resistance, ricochet, sheet, pane]`.
    surface: Callable,
    known: HashMap<i64, Surface>,
}

fn gv(v: V3) -> Vector3 {
    Vector3::new(v[0], v[1], v[2])
}

pub(crate) fn surface(row: &[f64; 5]) -> Surface {
    Surface {
        material: row[0] as i64,
        resistance: row[1],
        ricochet: row[2] != 0.0,
        sheet: row[3],
        pane: row[4] != 0.0,
    }
}

impl SpaceWalls {
    fn cast(&mut self, from: V3, direction: V3, max: f64, mask: u32) -> Option<VarDictionary> {
        let space = self.space.as_mut()?;
        self.query.set_from(gv(from));
        self.query.set_to(gv(add(from, scale(direction, max))));
        self.query.set_collision_mask(mask);
        let hit = space.intersect_ray(&self.query);
        (!hit.is_empty()).then_some(hit)
    }

    fn made_of(&mut self, hit: &VarDictionary) -> Surface {
        let id = hit
            .get("collider_id")
            .and_then(|v| v.try_to_relaxed::<i64>().ok())
            .unwrap_or(0);
        if let Some(known) = self.known.get(&id) {
            return *known;
        }
        let collider = hit.get("collider").unwrap_or_default();
        let row = self.surface.call(&[collider]);
        let made = row
            .try_to::<PackedFloat64Array>()
            .ok()
            .and_then(|r| r.as_slice().first_chunk::<5>().map(surface));
        if made.is_none() {
            godot_error!("GSSimWorld: the surface callable must answer five numbers");
        }
        let made = made.unwrap_or_default();
        self.known.insert(id, made);
        made
    }
}

impl Walls for SpaceWalls {
    fn ray(&mut self, from: V3, direction: V3, max: f64) -> Option<WorldHit> {
        let mask = self.glass.shot_mask(gv(from), self.shot_mask);
        let hit = self.cast(from, direction, max, mask)?;
        let vector = |name: &str| hit.get(name).and_then(|v| v.try_to::<Vector3>().ok());
        let (point, normal) = (vector("position")?, vector("normal")?);
        let made = self.made_of(&hit);
        let point = [point.x, point.y, point.z];
        Some(WorldHit {
            distance: f64::from(distance(from, point)),
            point,
            normal: [normal.x, normal.y, normal.z],
            material: made.material,
            resistance: made.resistance,
            ricochet: made.ricochet,
            sheet: made.sheet,
            pane: made.pane,
        })
    }

    fn clear(&mut self, from: V3, to: V3) -> bool {
        let away = f64::from(distance(from, to));
        let mask = self.sight_mask & !self.glass.mask;
        away <= 0.0001
            || self
                .cast(from, scale(sub(to, from), 1.0 / away), away, mask)
                .is_none()
    }
}

/// The world's walls: the floor and boxes or the engine's space when it was given one, else the mirror.
#[derive(Default)]
pub(crate) struct MapWalls {
    mirror: MirrorWalls,
    space: Option<SpaceWalls>,
    flat: Option<FlatWalls>,
}

impl MapWalls {
    pub(crate) fn set_flat(&mut self, flat: FlatWalls) {
        self.space = None;
        self.flat = Some(flat);
    }

    /// Before the first ray of a call.
    pub(crate) fn ready(&mut self) {
        if let Some(held) = &mut self.space {
            held.space = held.world.get_direct_space_state();
        }
    }
}

impl Walls for MapWalls {
    fn ray(&mut self, from: V3, direction: V3, max: f64) -> Option<WorldHit> {
        match (&mut self.flat, &mut self.space) {
            (Some(flat), _) => flat.ray(from, direction, max),
            (None, Some(space)) => space.ray(from, direction, max),
            (None, None) => self.mirror.ray(from, direction, max),
        }
    }

    fn clear(&mut self, from: V3, to: V3) -> bool {
        match (&mut self.flat, &mut self.space) {
            (Some(flat), _) => flat.clear(from, to),
            (None, Some(space)) => space.clear(from, to),
            (None, None) => self.mirror.clear(from, to),
        }
    }
}

/// Where each shooter of this call was shown the others, by player and shooter. One shooter has one view a tick.
#[derive(Default)]
pub(crate) struct Screens(HashMap<(i64, i64), (V3, f64)>);

impl Shown for Screens {
    fn feet(&self, player: i64, shooter: i64, _view: f64) -> Option<V3> {
        self.0.get(&(player, shooter)).map(|s| s.0)
    }

    fn crouch(&self, player: i64, shooter: i64, _view: f64) -> f64 {
        self.0.get(&(player, shooter)).map_or(-1.0, |s| s.1)
    }
}

impl GSSimWorld {
    /// Every shooter from use `from` on whose shot looks back, with the tick it saw.
    pub(crate) fn views(&self, from: usize, until: usize) -> Vec<(i64, f64)> {
        let mut views: Vec<(i64, f64)> = Vec::new();
        if self.shown.is_none() {
            return views;
        }
        for shot in self.world.fired.iter().take(until).skip(from) {
            let shooter = self.id_of(shot.player);
            if views.iter().any(|v| v.0 == shooter) {
                continue;
            }
            if let (_, Some(view)) = self.world.combat.view_of(shot, self.tick) {
                views.push((shooter, view));
            }
        }
        views
    }

    /// Asks the game what the shooters of `views` were shown. Before the player table is borrowed: the script may read
    /// it.
    pub(crate) fn screens(&self, views: &[(i64, f64)]) -> Screens {
        let mut held = Screens::default();
        let Some(ask) = &self.shown else {
            return held;
        };
        for &(shooter, view) in views {
            let rows = ask.call(&[shooter.to_variant(), view.to_variant()]);
            let Ok(rows) = rows.try_to::<PackedFloat64Array>() else {
                godot_error!("GSSimWorld: the shown callable must answer a PackedFloat64Array");
                return held;
            };
            for r in rows.as_slice().as_chunks::<5>().0 {
                let feet = [r[1] as f32, r[2] as f32, r[3] as f32];
                held.0.insert((r[0] as i64, shooter), (feet, r[4]));
            }
        }
        held
    }
}

#[godot_api(secondary)]
impl GSSimWorld {
    /// The map's collision, and which layers stop a shot and a line of sight. Again after a map change: the shapes are
    /// shared, moving ones are where `sync_dynamic` last put them, so a map with movers sends it every tick.
    #[func]
    fn set_walls(&mut self, mirror: Gd<GSSimTraceMirror>, shot_mask: i64, sight_mask: i64) {
        crate::calls::hit("GSSimWorld.set_walls");
        self.walls.space = None;
        self.walls.flat = None;
        self.walls.mirror.mirror = Some(mirror.bind().mirror());
        self.walls.mirror.shot_mask = shot_mask as u32;
        self.walls.mirror.sight_mask = sight_mask as u32;
    }

    /// What the mirror's shapes are made of, rows of `[shape, material, resistance, ricochet, sheet, pane]`; shape -1
    /// is every shape without a row. Replaces the rows held.
    #[func]
    fn set_surfaces(&mut self, rows: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimWorld.set_surfaces");
        let (rows, rest) = rows.as_slice().as_chunks::<6>();
        if !rest.is_empty() {
            return false;
        }
        let walls = &mut self.walls.mirror;
        walls.surfaces.clear();
        walls.plain = Surface::default();
        for [shape, row @ ..] in rows {
            if *shape < 0.0 {
                walls.plain = surface(row);
            } else {
                walls.surfaces.insert(*shape as u32, surface(row));
            }
        }
        true
    }

    /// The engine's own space as the walls, instead of a mirror: the script's rays exactly. [param surface] is
    /// `(collider) -> PackedFloat64Array [material, resistance, ricochet, sheet, pane]`, asked once per collider; it must
    /// not call this world or its player table. Again after a map change, which also forgets the colliders.
    #[func]
    pub(crate) fn set_space(
        &mut self,
        world: Gd<World3D>,
        shot_mask: i64,
        sight_mask: i64,
        surface: Callable,
    ) {
        crate::calls::hit("GSSimWorld.set_space");
        let mut query = PhysicsRayQueryParameters3D::new_gd();
        query.set_collide_with_areas(false);
        query.set_collide_with_bodies(true);
        query.set_hit_from_inside(false);
        self.walls.flat = None;
        self.walls.space = Some(SpaceWalls {
            world,
            space: None,
            query,
            shot_mask: shot_mask as u32,
            sight_mask: sight_mask as u32,
            glass: Glass::default(),
            surface,
            known: HashMap::new(),
        });
    }

    /// A ball of layer [param mask] that stops shots fired from inside it when [param blocks_shots], and never a line of
    /// sight. After [method set_space]; mask 0 is none.
    #[func]
    pub(crate) fn set_glass(
        &mut self,
        centre: Vector3,
        radius: f64,
        mask: i64,
        world_mask: i64,
        blocks_shots: bool,
    ) -> bool {
        crate::calls::hit("GSSimWorld.set_glass");
        let Some(space) = &mut self.walls.space else {
            return false;
        };
        space.glass = Glass {
            centre,
            radius,
            mask: mask as u32,
            world_mask: world_mask as u32,
            blocks_shots,
        };
        true
    }

    /// Who knows what a shooter's screen showed: `(shooter, view tick) -> PackedFloat64Array` of rows `[player, feet
    /// xyz, crouch or -1]`; a player without a row is asked of [method record]'s history. An empty callable is nobody.
    #[func]
    pub(crate) fn set_shown(&mut self, ask: Callable) {
        crate::calls::hit("GSSimWorld.set_shown");
        self.shown = ask.is_valid().then_some(ask);
    }

    /// The match's say over every damage: [param calm] hurts nobody (a warmup), and whether the world itself reaches a
    /// guarded spawn.
    #[func]
    pub(crate) fn set_calm(&mut self, calm: bool, world_passes_guard: bool) {
        crate::calls::hit("GSSimWorld.set_calm");
        self.world.combat.game.calm = calm;
        self.world.combat.game.world_passes_guard = world_passes_guard;
    }

    /// The game's say over player [param id]'s damage, when it changes: what it deals and takes is multiplied, [param
    /// safe] refuses all of it, and before tick [param guarded_until] only its own hurts it. Forgotten with the player.
    #[func]
    pub(crate) fn set_standing(
        &mut self,
        id: i64,
        dealt: f64,
        taken: f64,
        safe: bool,
        guarded_until: i64,
    ) {
        crate::calls::hit("GSSimWorld.set_standing");
        let standing = Standing {
            dealt,
            taken,
            safe,
            guarded_until,
        };
        self.world.combat.game.set(id, standing);
    }
}
