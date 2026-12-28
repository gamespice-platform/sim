//! What a flying projectile (`GSSimFlights`) meets when bodies are on its line, and the flat maps it flies over.
//!
//! A sweep leaves out the shooter for a moment after the launch and for as long as the missile is still inside them, and
//! the team-mates it was launched inside until it has left them. The boxes are read from the combat manager's sets, once
//! a tick and only when some line needs them.

use godot::prelude::*;
use gs_sim_trace::Found as FlatFound;
use gs_sim_weapon::bullet::{Found, V3, WorldHit, WorldTrace, trace_ray};
use gs_sim_weapon::rig::set_contains;

use crate::flat_trace::GSSimFlatBvh;
use crate::gs_combat::resolve::{Bodies, KEYS, struck};

/// How long a shooter's own body is left out.
#[derive(Clone, Copy)]
pub(crate) struct Grace {
    /// Seconds after the launch, for one on a fuse; one that goes off on contact gets a single tick.
    pub thrown: f64,
    /// Seconds a missile still inside its shooter may stay so.
    pub inside: f64,
    /// How far off a surface an impact goes off.
    pub lift: f64,
}

impl Default for Grace {
    fn default() -> Self {
        Self {
            thrown: 0.12,
            inside: 0.5,
            lift: 0.05,
        }
    }
}

/// The bodies a projectile passes through, and whose it is.
#[derive(Default)]
pub(crate) struct Passing {
    pub owner: i64,
    /// The sets that held the launch point; one is dropped for good once the projectile is out of it.
    pub sets: Vec<Gd<Node3D>>,
    /// They are left out for the whole flight.
    pub all: bool,
}

/// One tick of one projectile's flight.
pub(crate) struct Line {
    pub from: V3,
    pub direction: V3,
    pub distance: f64,
    pub age: i64,
    pub fused: bool,
}

/// What a line met first.
pub(crate) struct Contact {
    pub point: Vector3,
    /// Zero when what was met did not say.
    pub normal: Vector3,
    /// The set of the body, for one that sticks to it.
    pub body: Option<Gd<Node3D>>,
}

/// The combat manager's bodies for one tick of flights.
pub(crate) struct Sweeper {
    manager: Option<Gd<Object>>,
    bodies: Option<Bodies>,
    grace: Grace,
    tick_seconds: f64,
}

impl Sweeper {
    pub(crate) fn new(manager: Option<Gd<Object>>, grace: Grace, delta: f64) -> Self {
        Self {
            manager: manager.filter(Gd::is_instance_valid),
            bodies: None,
            grace,
            tick_seconds: delta.max(0.0001),
        }
    }

    /// Whether there are bodies to meet at all.
    pub(crate) fn armed(&self) -> bool {
        self.manager.is_some()
    }

    /// The nearest of the world and the bodies on the line.
    pub(crate) fn sweep(
        &mut self,
        world: &mut dyn WorldTrace,
        line: &Line,
        passing: &mut Passing,
    ) -> Option<Contact> {
        let manager = self.manager.as_ref()?;
        let (grace, tick) = (self.grace, self.tick_seconds);
        KEYS.with(|k| {
            let bodies = self
                .bodies
                .get_or_insert_with(|| Bodies::gather(k, manager));
            let ticks = if line.fused {
                ((grace.thrown / tick).round() as i64).max(1)
            } else {
                1
            };
            let mut skip = vec![false; bodies.sets.len()];
            let holds = |bodies: &mut Bodies, at: usize| {
                if bodies.sets[at].pending {
                    bodies.fill(k, at);
                }
                set_contains(&bodies.sets[at], line.from)
            };
            if passing.owner != 0
                && let Some(at) = bodies.ids.iter().position(|id| *id == passing.owner)
            {
                skip[at] = line.age <= ticks
                    || (line.age as f64 * tick <= grace.inside && holds(bodies, at));
            }
            let all = passing.all;
            passing.sets.retain(|set| {
                if !set.is_instance_valid() {
                    return false;
                }
                let at = bodies.nodes.iter().position(|node| node == set);
                let keep = all || line.age <= ticks || at.is_some_and(|at| holds(bodies, at));
                if let Some(at) = at
                    && keep
                {
                    skip[at] = true;
                }
                keep
            });
            bodies.ready(k, line.from, line.direction, line.distance);
            let found = trace_ray(
                world,
                &mut bodies.sets,
                &skip,
                line.from,
                line.direction,
                line.distance,
            )?;
            Some(match found {
                Found::World { hit, .. } => Contact {
                    point: vector(hit.point),
                    normal: vector(hit.normal),
                    body: None,
                },
                Found::Body {
                    set, point, normal, ..
                } => Contact {
                    point: vector(point),
                    normal: vector(normal),
                    body: Some(bodies.nodes[set].clone()),
                },
            })
        })
    }
}

/// The world of a map that is a floor and boxes (`GSTraceFlat`), over the box walk its trace built.
#[derive(Clone)]
pub(crate) struct FlatWorld {
    pub bvh: Option<Gd<GSSimFlatBvh>>,
    /// Each box as `position` then `position + size`.
    pub corners: PackedVector3Array,
    /// Negative infinity is no floor.
    pub floor_y: f64,
}

impl FlatWorld {
    pub(crate) fn ray(&self, from: V3, direction: V3, limit: f64) -> Option<WorldHit> {
        let found = match &self.bvh {
            Some(bvh) => bvh.bind().world_ray(self.floor_y, from, direction, limit),
            None => gs_sim_trace::Bvh::new(&[]).world_ray(self.floor_y, from, direction, limit),
        };
        let start = vector(from);
        let at = |t: f64| start + vector(direction) * t as f32;
        match found {
            FlatFound::Miss => None,
            FlatFound::Floor(t) => Some(struck(t, at(t), Vector3::UP)),
            FlatFound::Box(i, t) => {
                let point = at(t);
                let corners = self.corners.as_slice();
                let normal = match (corners.get(2 * i), corners.get(2 * i + 1)) {
                    (Some(low), Some(high)) => face(*low, *high, point),
                    _ => Vector3::ZERO,
                };
                Some(struck(t, point, normal))
            }
        }
    }
}

/// The face of a box a point is on: the axis it is furthest out along, the first on a tie.
fn face(low: Vector3, high: Vector3, point: Vector3) -> Vector3 {
    let half = (high - low) * 0.5;
    let offset = point - (low + half);
    let out = |offset: f32, half: f32| (f64::from(offset) / f64::from(half).max(0.0001)) as f32;
    let scaled = [
        out(offset.x, half.x),
        out(offset.y, half.y),
        out(offset.z, half.z),
    ];
    let mut axis = 0;
    for a in 1..3 {
        if scaled[a].abs() > scaled[axis].abs() {
            axis = a;
        }
    }
    let mut normal = [0.0; 3];
    if scaled[axis] != 0.0 {
        normal[axis] = scaled[axis].signum();
    }
    vector(normal)
}

fn vector(v: V3) -> Vector3 {
    Vector3::new(v[0], v[1], v[2])
}
