//! `GSSimDropClock`'s motion tests: which resting weapons lost what they lie on, and where one goes when it is put on
//! the surface. The clock holds the bodies, so nothing is pushed for a pass; the script moves the body it is told to.

use crate::drop_clock::GSSimDropClock;
use godot::builtin::math::ApproxEq;
use godot::classes::{
    PhysicsServer3D, PhysicsTestMotionParameters3D, PhysicsTestMotionResult3D, RigidBody3D,
};
use godot::prelude::*;
use gs_sim_weapon::drop_ground::{self, V3};

/// As the script's two queries.
const MARGIN: f32 = 0.001;

/// The two motion queries, reused; both pass every weapon in the clock.
pub(crate) struct Tests {
    sweep: Gd<PhysicsTestMotionParameters3D>,
    overlap: Gd<PhysicsTestMotionParameters3D>,
    result: Gd<PhysicsTestMotionResult3D>,
}

impl Tests {
    pub(crate) fn new(skip: &Array<Rid>) -> Self {
        let mut sweep = PhysicsTestMotionParameters3D::new_gd();
        sweep.set_margin(MARGIN);
        sweep.set_exclude_bodies(skip);
        let mut overlap = PhysicsTestMotionParameters3D::new_gd();
        overlap.set_margin(MARGIN);
        overlap.set_motion(Vector3::ZERO);
        overlap.set_recovery_as_collision_enabled(true);
        overlap.set_exclude_bodies(skip);
        Self {
            sweep,
            overlap,
            result: PhysicsTestMotionResult3D::new_gd(),
        }
    }

    fn overlaps(&mut self, body: Rid, at: Transform3D) -> bool {
        self.overlap.set_from(at);
        PhysicsServer3D::singleton()
            .body_test_motion_ex(body, &self.overlap)
            .result(&self.result)
            .done()
    }

    fn sweep(&mut self, body: Rid, from: Transform3D, motion: Vector3) -> Vector3 {
        self.sweep.set_from(from);
        self.sweep.set_motion(motion);
        let hit = PhysicsServer3D::singleton()
            .body_test_motion_ex(body, &self.sweep)
            .result(&self.result)
            .done();
        if hit {
            self.result.get_travel()
        } else {
            motion
        }
    }
}

/// One weapon in one attitude.
struct Posed<'a> {
    tests: &'a mut Tests,
    body: Rid,
    basis: Basis,
}

fn v(a: V3) -> Vector3 {
    Vector3::new(a[0], a[1], a[2])
}

fn a(v: Vector3) -> V3 {
    [v.x, v.y, v.z]
}

impl drop_ground::World for Posed<'_> {
    fn overlaps(&mut self, at: V3) -> bool {
        self.tests
            .overlaps(self.body, Transform3D::new(self.basis, v(at)))
    }

    fn sweep(&mut self, at: V3, motion: V3) -> V3 {
        let from = Transform3D::new(self.basis, v(at));
        a(self.tests.sweep(self.body, from, v(motion)))
    }
}

#[godot_api(secondary)]
impl GSSimDropClock {
    /// The resting drops with nothing within [param gap] under them, in the order added; one waiting to be grounded or
    /// marked [method floorless] is not asked.
    #[func]
    pub(crate) fn unsupported(&mut self, gap: f64) -> PackedInt64Array {
        crate::calls::hit("GSSimDropClock.unsupported");
        let (drops, tests) = self.resting();
        let under = Vector3::new(0.0, -(gap as f32), 0.0);
        let mut out = PackedInt64Array::new();
        for (id, body) in drops {
            if !body.is_inside_tree() {
                continue;
            }
            let at = body.get_global_transform();
            let rid = body.get_rid();
            let held = f64::from(tests.sweep(rid, at, under).length()) < gap - 0.0001
                || tests.overlaps(rid, Transform3D::new(at.basis, at.origin + under));
            if !held {
                out.push(id);
            }
        }
        out
    }

    /// Where [param body] goes to lie on the surface: from [param flat] (from where it is when that is inside the
    /// world), up until clear, then down at most [param depth]. Returns [what, pose, metres down]: 0 it lies well,
    /// 1 no floor within the depth, 2 move it to the pose.
    #[func]
    pub(crate) fn ground(
        &mut self,
        body: Gd<RigidBody3D>,
        flat: Transform3D,
        depth: f64,
        gap: f64,
    ) -> VarArray {
        crate::calls::hit("GSSimDropClock.ground");
        let start = body.get_global_transform();
        let rid = body.get_rid();
        let tests = self.tests();
        let from = if tests.overlaps(rid, flat) {
            start
        } else {
            flat
        };
        let mut posed = Posed {
            tests,
            body: rid,
            basis: from.basis,
        };
        let at = drop_ground::lift_clear(&mut posed, a(from.origin));
        let down = drop_ground::sweep_down(&mut posed, at, depth);
        let fell = drop_ground::length(down);
        if fell >= depth - 0.01 {
            return varray![1, start, fell];
        }
        let landed = Transform3D::new(from.basis, v(at) + v(down));
        let on_it = f64::from(from.origin.distance_to(v(at))) < 0.001 && fell <= gap * 0.5;
        let there = f64::from(landed.origin.distance_to(start.origin)) < 0.002
            && same_basis(&landed.basis, &start.basis);
        if on_it || there {
            return varray![0, start, fell];
        }
        varray![2, landed, fell]
    }

    /// How far [param body] would fall from where it is, at most [param depth], past every other weapon.
    #[func]
    fn fall_of(&mut self, body: Gd<RigidBody3D>, depth: f64) -> f64 {
        crate::calls::hit("GSSimDropClock.fall_of");
        let at = body.get_global_transform();
        let mut posed = Posed {
            tests: self.tests(),
            body: body.get_rid(),
            basis: at.basis,
        };
        drop_ground::length(drop_ground::sweep_down(&mut posed, a(at.origin), depth))
    }

    /// No floor was found under drop [param id]: [method unsupported] leaves it be until it is woken.
    #[func]
    fn floorless(&mut self, id: i64) {
        crate::calls::hit("GSSimDropClock.floorless");
        self.mark_floorless(id);
    }
}

/// Godot's own `Basis.is_equal_approx`: every row, by the vector rule.
fn same_basis(a: &Basis, b: &Basis) -> bool {
    a.rows
        .iter()
        .zip(b.rows.iter())
        .all(|(left, right)| left.approx_eq(right))
}
