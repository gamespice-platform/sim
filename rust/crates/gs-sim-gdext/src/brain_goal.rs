//! `GSSimBotMind`'s jobs: `GSBotGoal.plan` over the rows of `GSBotObjective`, and the ladder
//! ride (`GSBotClimb`), whose state lives here. The waypoints and the walkable snap are the
//! callables handed in; nothing else asks the engine.

use crate::brain::{GSSimBotMind, v3};
use godot::prelude::*;
use gs_sim_brain::climb::Climb;
use gs_sim_brain::goal::{Flags, Goal, Ground, Hill, In, Kind, Role};
use gs_sim_brain::memory::NOWHERE;
use gs_sim_brain::num::{Stream, Vec3};

const IO_LEN: usize = 25;

/// The world's two answers, asked when the plan needs them.
pub(crate) struct World {
    points: Callable,
    walkable: Callable,
    held: PackedVector3Array,
}

impl World {
    pub(crate) fn new(points: Callable, walkable: Callable) -> Self {
        Self {
            points,
            walkable,
            held: PackedVector3Array::new(),
        }
    }
}

impl Ground for World {
    fn count(&mut self) -> usize {
        self.held = if self.points.method_name() == Some(StringName::from("waypoints"))
            && let Some(mut world) = self.points.object()
        {
            crate::gs_bot::world::waypoints(&mut world)
        } else if self.points.is_valid() {
            self.points.call(&[]).try_to().unwrap_or_default()
        } else {
            PackedVector3Array::new()
        };
        self.held.len()
    }

    fn point(&self, i: usize) -> Vec3 {
        v3(self.held.as_slice()[i])
    }

    fn walkable(&mut self, at: Vec3) -> Vec3 {
        walkable_near(&self.walkable, at)
    }
}

/// The walkable point nearest `at`, [`NOWHERE`] without one (or without a world to ask).
pub(crate) fn walkable_near(world: &Callable, at: Vec3) -> Vec3 {
    if !world.is_valid() {
        return NOWHERE;
    }
    if world.method_name() == Some(StringName::from("walkable_near"))
        && let Some(mut owner) = world.object()
    {
        return v3(crate::gs_bot::world::walkable(
            &mut owner,
            Vector3::new(at.x, at.y, at.z),
        ));
    }
    world
        .call(&[Vector3::new(at.x, at.y, at.z).to_variant()])
        .try_to::<Vector3>()
        .map_or(NOWHERE, v3)
}

pub(crate) fn rows(a: &PackedVector3Array) -> Vec<Vec3> {
    a.as_slice().iter().map(|&v| v3(v)).collect()
}

#[godot_api(secondary)]
impl GSSimBotMind {
    /// `GSBotGoal.plan` with an active objective, whose rows by team are `known` to `carrier`.
    /// `role`: 0 roam, 1 defend, 2 attack, 3 support. `io`: now, free_until, hold_until,
    /// threat_at, kind (0 none, 1 return, 2 capture, 3 grab, 4 intercept, 5 escort, 6 hold,
    /// 7 defend), dest (3), anchor (3), leash, face (3), the brain stream's counter,
    /// defend_radius, objective_focus, the hill (3, INF for none), its radius and owner, whether
    /// the team musters, urgent. `points` is `() -> PackedVector3Array`, `walkable` is
    /// `(at) -> Vector3`; either may be empty. Returns kind, urgent, dest (3), anchor (3), leash,
    /// face (3), free_until, hold_until, the counter. Empty for rows that do not fit, with
    /// nothing drawn.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn goal_plan(
        &mut self,
        id: i64,
        team: i64,
        role: i64,
        position: Vector3,
        known: PackedByteArray,
        home: PackedVector3Array,
        flag: PackedVector3Array,
        capture: PackedVector3Array,
        state: PackedInt32Array,
        carrier: PackedInt64Array,
        io: PackedFloat64Array,
        points: Callable,
        walkable: Callable,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotMind.goal_plan");
        let a = io.as_slice();
        let (home, flag, capture) = (rows(&home), rows(&flag), rows(&capture));
        let flags = Flags {
            known: known.as_slice(),
            home: &home,
            flag: &flag,
            capture: &capture,
            state: state.as_slice(),
            carrier: carrier.as_slice(),
        };
        if a.len() != IO_LEN || !flags.whole() {
            godot_error!(
                "GSSimBotMind.goal_plan: {} of {IO_LEN}, or uneven rows",
                a.len()
            );
            return PackedFloat64Array::new();
        }
        let at = |i: usize| Vec3::new(a[i] as f32, a[i + 1] as f32, a[i + 2] as f32);
        let mut goal = Goal {
            kind: Kind::of(a[4] as i64),
            dest: at(5),
            urgent: a[24] != 0.0,
            anchor: at(8),
            leash: a[11],
            face: at(12),
            free_until: a[1],
            hold_until: a[2],
        };
        let point = at(18);
        let me = In {
            id,
            team,
            role: Role::of(role),
            pos: v3(position),
            now: a[0],
            threat_at: a[3],
            defend_radius: a[16],
            focus: a[17],
            musters: a[23] != 0.0,
            hill: (point != NOWHERE).then_some(Hill {
                at: point,
                radius: a[21],
                owner: a[22] as i64,
            }),
        };
        let mut world = World::new(points, walkable);
        let mut rng = Stream::new(self.brain_key, a[15] as i64);
        goal.plan(&me, &flags, &mut world, &mut rng);
        let (d, n, f) = (goal.dest, goal.anchor, goal.face);
        PackedFloat64Array::from([
            goal.kind as i64 as f64,
            f64::from(u8::from(goal.urgent)),
            d.x as f64,
            d.y as f64,
            d.z as f64,
            n.x as f64,
            n.y as f64,
            n.z as f64,
            goal.leash,
            f.x as f64,
            f.y as f64,
            f.z as f64,
            goal.free_until,
            goal.hold_until,
            rng.counter as f64,
        ])
    }

    /// `GSBotClimb.begin`: the ride [`Self::climb_step`] steps from here on.
    #[func]
    fn climb_begin(&mut self, ladder: Aabb, to: Vector3, now: f64) {
        crate::calls::hit("GSSimBotMind.climb_begin");
        self.climb = Climb::new(v3(ladder.position), v3(ladder.size), v3(to), now);
    }

    /// `GSBotClimb.step`: the yaw to face (degrees, NaN to keep it), the push forward and
    /// whether to jump. Empty when the ride is over.
    #[func]
    pub(crate) fn climb_step(&mut self, position: Vector3, now: f64) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotMind.climb_step");
        match self.climb.step(v3(position), now) {
            Some(s) => PackedFloat64Array::from([s.yaw, s.forward, f64::from(u8::from(s.jump))]),
            None => PackedFloat64Array::new(),
        }
    }
}
