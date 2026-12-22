//! `GSSimFlights`: Fatal Contact's rockets and grenades in flight (`fc_projectiles.gd`). It holds where each is, flies
//! the ones whose sweep meets nothing, and hands back only the ones the script must act on: a fuse or a life that ran
//! out, a wall, a body's bounds on the line. Bounces, detonations and what a sweep leaves out stay with the script.

use godot::classes::{PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;
use gs_sim_weapon::bullet::V3;
use gs_sim_weapon::flights::{Flight, Move};

use crate::shots::GSSimShots;

struct Row {
    id: i64,
    flight: Flight,
    /// The body it is stuck to, and where on it.
    on: Option<(Gd<Node3D>, Vector3)>,
    /// It passes through bodies it was launched inside, a list the script prunes: the script sweeps it.
    passes: bool,
}

/// What a sweep asks the world, for one tick.
struct World<'a> {
    space: Option<Gd<PhysicsDirectSpaceState3D>>,
    query: Gd<PhysicsRayQueryParameters3D>,
    blocked: &'a Callable,
}

impl World<'_> {
    /// Whether anything solid is on the line. A script world ray answers when there is one, else the space.
    fn hit(&mut self, from: Vector3, direction: Vector3, distance: f64) -> bool {
        if self.blocked.is_valid() {
            let args = [
                from.to_variant(),
                direction.to_variant(),
                distance.to_variant(),
            ];
            return self.blocked.call(&args).booleanize();
        }
        let Some(space) = &mut self.space else {
            return false;
        };
        self.query.set_from(from);
        self.query.set_to(from + direction * distance as f32);
        !space.intersect_ray(&self.query).is_empty()
    }
}

fn v3(v: Vector3) -> V3 {
    [v.x, v.y, v.z]
}

fn vector(v: V3) -> Vector3 {
    Vector3::new(v[0], v[1], v[2])
}

/// Every projectile in flight, in launch order.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFlights {
    rows: Vec<Row>,
    query: Option<Gd<PhysicsRayQueryParameters3D>>,
}

impl GSSimFlights {
    fn row(&self, id: i64) -> Option<&Row> {
        self.rows.iter().find(|r| r.id == id)
    }

    fn row_mut(&mut self, id: i64) -> Option<&mut Row> {
        self.rows.iter_mut().find(|r| r.id == id)
    }
}

/// Moves a resting projectile with the body it is stuck to; a body that is gone leaves it where it was.
fn follow(row: &mut Row) {
    let Some((body, offset)) = &row.on else {
        return;
    };
    if body.is_instance_valid() && body.is_inside_tree() {
        row.flight.position = v3(body.get_global_position() + *offset);
    } else {
        row.on = None;
    }
}

#[godot_api]
impl GSSimFlights {
    /// Raised when a call here changes shape.
    #[constant]
    const API: i64 = 1;
    /// [method tick]: it goes off where it is, by its fuse.
    #[constant]
    const DUE: i64 = 1;
    /// [method tick]: aged and accelerated, but not moved: the script sweeps it.
    #[constant]
    const SWEEP: i64 = 2;
    /// [method tick]: moved, and its life is over.
    #[constant]
    const OVER: i64 = 3;

    /// Takes a projectile in, last in the order. [param times] is `[age, fuse, life]` in ticks.
    #[func]
    fn add(
        &mut self,
        id: i64,
        position: Vector3,
        velocity: Vector3,
        times: PackedInt64Array,
        gravity_scale: f64,
        passes: bool,
    ) {
        crate::calls::hit("GSSimFlights.add");
        let t = |i: usize| times.get(i).unwrap_or(0);
        self.rows.push(Row {
            id,
            flight: Flight {
                position: v3(position),
                velocity: v3(velocity),
                age: t(0),
                fuse: t(1),
                life: t(2),
                gravity_scale,
                resting: false,
            },
            on: None,
            passes,
        });
    }

    #[func]
    fn remove(&mut self, id: i64) {
        crate::calls::hit("GSSimFlights.remove");
        self.rows.retain(|r| r.id != id);
    }

    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimFlights.clear");
        self.rows.clear();
    }

    #[func]
    fn position_of(&self, id: i64) -> Vector3 {
        crate::calls::hit("GSSimFlights.position_of");
        self.row(id)
            .map_or(Vector3::ZERO, |r| vector(r.flight.position))
    }

    #[func]
    fn velocity_of(&self, id: i64) -> Vector3 {
        crate::calls::hit("GSSimFlights.velocity_of");
        self.row(id)
            .map_or(Vector3::ZERO, |r| vector(r.flight.velocity))
    }

    #[func]
    fn age_of(&self, id: i64) -> i64 {
        crate::calls::hit("GSSimFlights.age_of");
        self.row(id).map_or(0, |r| r.flight.age)
    }

    #[func]
    fn set_position(&mut self, id: i64, position: Vector3) {
        crate::calls::hit("GSSimFlights.set_position");
        if let Some(r) = self.row_mut(id) {
            r.flight.position = v3(position);
        }
    }

    #[func]
    fn set_velocity(&mut self, id: i64, velocity: Vector3) {
        crate::calls::hit("GSSimFlights.set_velocity");
        if let Some(r) = self.row_mut(id) {
            r.flight.velocity = v3(velocity);
        }
    }

    /// Age, fuse and life, in ticks.
    #[func]
    fn set_times(&mut self, id: i64, age: i64, fuse: i64, life: i64) {
        crate::calls::hit("GSSimFlights.set_times");
        if let Some(r) = self.row_mut(id) {
            r.flight.age = age;
            r.flight.fuse = fuse;
            r.flight.life = life;
        }
    }

    /// Whether the script still has bodies this one passes through.
    #[func]
    fn set_passes(&mut self, id: i64, passes: bool) {
        crate::calls::hit("GSSimFlights.set_passes");
        if let Some(r) = self.row_mut(id) {
            r.passes = passes;
        }
    }

    /// It stopped: on the floor, or on [param body] at [param offset] from it.
    #[func]
    fn rest(&mut self, id: i64, body: Option<Gd<Node3D>>, offset: Vector3) {
        crate::calls::hit("GSSimFlights.rest");
        if let Some(r) = self.row_mut(id) {
            r.flight.resting = true;
            r.on = body.map(|b| (b, offset));
        }
    }

    /// Flies everything one tick. `[index, what]` pairs, last projectile first, for the ones the script must act on.
    ///
    /// [param damp] is what a fused one keeps of its speed. [param shots] has the hitbox sets posed for now; without it
    /// every sweep is the script's. The world is [param blocked] (`func(from, direction, distance) -> bool`) when valid,
    /// else [param space] by [param mask] and [param exclude], else empty. [param observer] is told every sweep made here.
    #[allow(clippy::too_many_arguments)]
    #[func(gd_self)]
    fn tick(
        mut this: Gd<Self>,
        delta: f64,
        gravity: f64,
        damp: f64,
        shots: Option<Gd<GSSimShots>>,
        space: Option<Gd<PhysicsDirectSpaceState3D>>,
        mask: u32,
        exclude: Array<Rid>,
        blocked: Callable,
        observer: Callable,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimFlights.tick");
        // Taken out, so a script world ray that reads a projectile meets no live borrow.
        let (mut rows, query) = {
            let mut me = this.bind_mut();
            let query = me
                .query
                .get_or_insert_with(PhysicsRayQueryParameters3D::new_gd)
                .clone();
            (std::mem::take(&mut me.rows), query)
        };
        let mut world = World {
            space,
            query,
            blocked: &blocked,
        };
        world.query.set_collision_mask(mask);
        world.query.set_exclude(&exclude);
        world.query.set_collide_with_areas(false);
        world.query.set_collide_with_bodies(true);
        world.query.set_hit_from_inside(false);

        let watched = observer.is_valid();
        let mut seen: Vec<[Variant; 3]> = Vec::new();
        let mut out: Vec<i32> = Vec::new();
        for (i, row) in rows.iter_mut().enumerate().rev() {
            let mut say = |what: i64| out.extend([i as i32, what as i32]);
            match row.flight.begin(delta, gravity, damp) {
                Move::Due => {
                    say(Self::DUE);
                    continue;
                }
                Move::Rest => follow(row),
                Move::Still => {}
                Move::Fly {
                    step,
                    direction,
                    distance,
                } => {
                    let from = row.flight.position;
                    let bodies = row.passes
                        || shots
                            .as_ref()
                            .is_none_or(|s| s.bind().meets(from, direction, distance));
                    let (at, along) = (vector(from), vector(direction));
                    if bodies || world.hit(at, along, distance) {
                        say(Self::SWEEP);
                        continue;
                    }
                    if watched {
                        seen.push([at.to_variant(), along.to_variant(), distance.to_variant()]);
                    }
                    row.flight.advance(step);
                }
            }
            if row.flight.life_over() {
                say(Self::OVER);
            }
        }
        this.bind_mut().rows = rows;
        for sweep in &seen {
            observer.call(sweep);
        }
        PackedInt32Array::from(out.as_slice())
    }
}
