//! `GSSimFlights`: Fatal Contact's rockets and grenades in flight (`fc_projectiles.gd`). It holds where each is, flies
//! the ones whose sweep meets nothing, and hands back only the ones the script must act on: a fuse or a life that ran
//! out, a body's bounds on the line, a wall for one that goes off on contact. A grenade's bounce or stop on the world is
//! made here (`set_touch`); bounces off bodies, detonations and what a sweep leaves out stay with the script.

use godot::classes::{PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;
use gs_sim_weapon::bullet::V3;
use gs_sim_weapon::flights::{Bounce, Flight, Move};
use gs_sim_weapon::homing::{Homing, steer};

use crate::shots::GSSimShots;

struct Row {
    id: i64,
    flight: Flight,
    /// The body it is stuck to, and where on it.
    on: Option<(Gd<Node3D>, Vector3)>,
    /// It passes through bodies it was launched inside, a list the script prunes: the script sweeps it.
    passes: bool,
    /// Its radius and whether it sticks, for one that bounces or stops on the world here; `None` leaves that to the script.
    touch: Option<(f64, bool)>,
    /// The mark it is guided at, where on it, and how its seeker flies.
    homing: Option<(Gd<Node3D>, Vector3, Homing)>,
}

/// What a sweep met of the world.
enum Met {
    Nothing,
    /// Something a script ray named, or a hit without its place.
    Something,
    At(Vector3, Vector3),
}

/// What a sweep asks the world, for one tick.
struct World<'a> {
    space: Option<Gd<PhysicsDirectSpaceState3D>>,
    query: Gd<PhysicsRayQueryParameters3D>,
    blocked: &'a Callable,
}

impl World<'_> {
    /// What solid is on the line. A script world ray answers when there is one, else the space.
    fn hit(&mut self, from: Vector3, direction: Vector3, distance: f64) -> Met {
        if self.blocked.is_valid() {
            let args = [
                from.to_variant(),
                direction.to_variant(),
                distance.to_variant(),
            ];
            let got = self.blocked.call(&args);
            // `[point, normal]` of the contact, or a plain bool from a game that does not say where.
            if let Ok(contact) = got.try_to::<PackedVector3Array>() {
                return match contact.as_slice() {
                    [] => Met::Nothing,
                    [point, normal] if *normal != Vector3::ZERO => Met::At(*point, *normal),
                    _ => Met::Something,
                };
            }
            return if got.booleanize() {
                Met::Something
            } else {
                Met::Nothing
            };
        }
        let Some(space) = &mut self.space else {
            return Met::Nothing;
        };
        self.query.set_from(from);
        self.query.set_to(from + direction * distance as f32);
        let hit = space.intersect_ray(&self.query);
        if hit.is_empty() {
            return Met::Nothing;
        }
        let of = |key: &str| hit.get(key).and_then(|v| v.try_to::<Vector3>().ok());
        match (of("position"), of("normal")) {
            (Some(point), Some(normal)) => Met::At(point, normal),
            _ => Met::Something,
        }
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
    bounce: Bounce,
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

/// Turns a guided one toward its mark before it flies.
fn guide(row: &mut Row, delta: f64) {
    let Some((mark, offset, homing)) = &row.homing else {
        return;
    };
    if !row.flight.resting && mark.is_instance_valid() && mark.is_inside_tree() {
        let to = v3(mark.get_global_position() + *offset);
        row.flight.velocity = steer(row.flight.velocity, row.flight.position, to, homing, delta);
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
                bounces: 0,
            },
            on: None,
            passes,
            touch: None,
            homing: None,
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

    /// This one bounces off the world, or with [param sticks] stops on it, in [method tick] while it has a fuse.
    #[func]
    fn set_touch(&mut self, id: i64, radius: f64, sticks: bool) {
        crate::calls::hit("GSSimFlights.set_touch");
        if let Some(r) = self.row_mut(id) {
            r.touch = Some((radius, sticks));
        }
    }

    /// How they bounce: speed kept into the surface and along it, the speed they stop below on a floor, and the bounces
    /// they stop after (0 for no limit).
    #[func]
    fn set_bounce(&mut self, bounce: f64, friction: f64, rest_speed: f64, max_bounces: i64) {
        crate::calls::hit("GSSimFlights.set_bounce");
        self.bounce = Bounce {
            bounce,
            friction,
            rest_speed,
            max_bounces,
            ..self.bounce
        };
    }

    /// A floor met slower than `impact` metres a second into it is rolled along, keeping `keep` of its speed each
    /// contact, instead of bounced off; 0 for never.
    #[func]
    fn set_roll(&mut self, impact: f64, keep: f64) {
        crate::calls::hit("GSSimFlights.set_roll");
        self.bounce.roll_impact = impact;
        self.bounce.roll_keep = keep;
    }

    #[func]
    fn set_bounces(&mut self, id: i64, bounces: i64) {
        crate::calls::hit("GSSimFlights.set_bounces");
        if let Some(r) = self.row_mut(id) {
            r.flight.bounces = bounces;
        }
    }

    #[func]
    fn bounces_of(&self, id: i64) -> i64 {
        crate::calls::hit("GSSimFlights.bounces_of");
        self.row(id).map_or(0, |r| r.flight.bounces)
    }

    #[func]
    fn is_resting(&self, id: i64) -> bool {
        crate::calls::hit("GSSimFlights.is_resting");
        self.row(id).is_some_and(|r| r.flight.resting)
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

    /// Guides this one at [param mark] (at [param offset] from its origin), turning [param turn] radians a second;
    /// [param loft] above 0 is a top attack that high. A mark that is gone leaves it flying straight.
    #[func]
    fn set_homing(&mut self, id: i64, mark: Gd<Node3D>, offset: Vector3, turn: f64, loft: f64) {
        crate::calls::hit("GSSimFlights.set_homing");
        if let Some(r) = self.row_mut(id) {
            r.homing = Some((mark, offset, Homing { turn, loft }));
        }
    }

    /// Flies everything one tick. `[index, what]` pairs, last projectile first, for the ones the script must act on.
    ///
    /// [param damp] is what a fused one keeps of its speed. [param shots] has the hitbox sets posed for now; without it
    /// every sweep is the script's. The world is [param blocked] (`func(from, direction, distance)` returning the contact as `[point, normal]`, empty for none, or a bool) when valid,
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
        let (mut rows, query, bounce) = {
            let mut me = this.bind_mut();
            let query = me
                .query
                .get_or_insert_with(PhysicsRayQueryParameters3D::new_gd)
                .clone();
            (std::mem::take(&mut me.rows), query, me.bounce)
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
            guide(row, delta);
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
                    let met = if bodies {
                        Met::Something
                    } else {
                        world.hit(at, along, distance)
                    };
                    let swept = match (met, row.touch) {
                        (Met::Nothing, _) => {
                            row.flight.advance(step);
                            distance
                        }
                        (Met::At(point, normal), Some((radius, sticks))) if row.flight.fuse > 0 => {
                            row.flight
                                .touch(v3(point), v3(normal), radius, sticks, &bounce);
                            f64::from(at.distance_to(point))
                        }
                        _ => {
                            say(Self::SWEEP);
                            continue;
                        }
                    };
                    if watched {
                        seen.push([at.to_variant(), along.to_variant(), swept.to_variant()]);
                    }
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
