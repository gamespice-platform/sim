//! `GSSimFlagFlight`: [`gs_sim_objective::fly`] over the map's physics space, with the rays `FcGlassTrace._world_ray` asks.

use godot::classes::{PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;
use gs_sim_objective::Flight;

use crate::flight_sweep::FlatWorld;
use crate::objective::{out3, vec3};
use crate::spawn_sight::Cell;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFlagFlight {
    space: Option<Gd<PhysicsDirectSpaceState3D>>,
    query: Option<Gd<PhysicsRayQueryParameters3D>>,
    mask: u32,
    cell: Option<Cell>,
    rules: Flight,
    /// A floor and boxes flown over instead of a space.
    flat: Option<FlatWorld>,
}

#[godot_api]
impl GSSimFlagFlight {
    /// The game's numbers: gravity, friction, bounce, the foot's radius, and how far above it the probes start.
    #[func]
    fn set_rules(&mut self, gravity: f64, friction: f64, bounce: f64, radius: f64, body_up: f64) {
        crate::calls::hit("GSSimFlagFlight.set_rules");
        self.rules = Flight {
            gravity,
            friction,
            bounce,
            radius,
            body_up,
        };
    }

    /// Binds this tick's flights: the map's [param space], the shots' [param mask] and [param exclude].
    #[func]
    pub(crate) fn begin(
        &mut self,
        space: Gd<PhysicsDirectSpaceState3D>,
        mask: u32,
        exclude: Array<Rid>,
    ) {
        crate::calls::hit("GSSimFlagFlight.begin");
        let query = self.query.get_or_insert_with(|| {
            let mut q = PhysicsRayQueryParameters3D::new_gd();
            q.set_collide_with_areas(false);
            q.set_collide_with_bodies(true);
            q.set_hit_from_inside(false);
            q
        });
        query.set_exclude(&exclude);
        self.flat = None;
        self.space = Some(space);
        self.mask = mask;
        self.cell = None;
    }

    /// The jail cell of this [method begin], as [method GSSimSpawnSight.cell].
    #[func]
    pub(crate) fn cell(
        &mut self,
        glass_mask: u32,
        world_mask: u32,
        centre: Vector3,
        radius: f64,
        blocks: bool,
    ) {
        crate::calls::hit("GSSimFlagFlight.cell");
        self.cell = (glass_mask != 0).then_some(Cell {
            glass_mask,
            world_mask,
            centre,
            radius,
            blocks,
        });
    }

    /// One step of a flag's foot: where it is, its velocity, and (1, 0, 0) once at rest. Empty before [method begin].
    #[func]
    fn fly(&mut self, at: Vector3, velocity: Vector3, delta: f64) -> PackedVector3Array {
        crate::calls::hit("GSSimFlagFlight.fly");
        if let Some(flat) = &self.flat {
            let ray = |from, direction, length: f64| {
                let (from, direction) = (out3(from), out3(direction));
                let hit = flat.ray(
                    [from.x, from.y, from.z],
                    [direction.x, direction.y, direction.z],
                    length,
                )?;
                let read = |v: [f32; 3]| vec3(Vector3::new(v[0], v[1], v[2]));
                Some((read(hit.point), read(hit.normal)))
            };
            let (at, vel, rest) =
                gs_sim_objective::fly(&self.rules, vec3(at), vec3(velocity), delta, ray);
            let rest = Vector3::new(f32::from(u8::from(rest)), 0.0, 0.0);
            return PackedVector3Array::from(&[out3(at), out3(vel), rest]);
        }
        let (Some(space), Some(query)) = (&mut self.space, &mut self.query) else {
            return PackedVector3Array::new();
        };
        let (mask, cell) = (self.mask, &self.cell);
        let ray = |from, direction, length: f64| {
            let (from, direction) = (out3(from), out3(direction));
            query.set_collision_mask(cell.as_ref().map_or(mask, |c| c.mask(from, mask)));
            query.set_from(from);
            query.set_to(from + direction * length as f32);
            let hit = space.intersect_ray(&*query);
            let read = |name: &str| hit.get(name)?.try_to::<Vector3>().ok().map(vec3);
            Some((read("position")?, read("normal")?))
        };
        let (at, vel, rest) =
            gs_sim_objective::fly(&self.rules, vec3(at), vec3(velocity), delta, ray);
        let rest = Vector3::new(f32::from(u8::from(rest)), 0.0, 0.0);
        PackedVector3Array::from(&[out3(at), out3(vel), rest])
    }
}

impl GSSimFlagFlight {
    /// [method begin] over a `GSTraceFlat`'s floor and boxes, with the game's [param ball] numbers.
    pub(crate) fn flat(ball: &[f64], world: FlatWorld) -> Option<Gd<Self>> {
        let &[gravity, friction, bounce, radius, body_up] = ball else {
            return None;
        };
        let mut made = Self::new_gd();
        let mut this = made.bind_mut();
        this.set_rules(gravity, friction, bounce, radius, body_up);
        this.flat = Some(world);
        drop(this);
        Some(made)
    }
}
