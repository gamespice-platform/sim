//! `GSSimBotMind`'s aim solver (`GSBotAim.aim_solver`): the game's callable, asked for the lead at
//! the place the plain one is worked out; and `GSBotAimSolver.solve` itself. The callable must not
//! call back into this object.

use crate::brain::{GSSimBotMind, gv, v3};
use godot::prelude::*;
use gs_sim_brain::ballistic::{Bullet, solve};
use gs_sim_brain::num::Vec3;

/// The game's solver as [`gs_sim_brain::aim::Aim::track`] asks it; none when there is none.
pub(crate) fn asked(solver: &Callable) -> Option<impl Fn(Vec3, Vec3, Vec3) -> Vec3 + '_> {
    solver.is_valid().then_some(|eye, aim, velocity| {
        solver
            .call(&[
                gv(eye).to_variant(),
                gv(aim).to_variant(),
                gv(velocity).to_variant(),
            ])
            .try_to()
            .map_or(aim, v3)
    })
}

#[godot_api(secondary)]
impl GSSimBotMind {
    /// `GSBotAim.aim_solver`, `func(eye, point, velocity) -> Vector3`, used in place of the lead
    /// from the projectile's speed; an empty one takes it away.
    #[func]
    pub(crate) fn set_aim_solver(&mut self, solver: Callable) {
        crate::calls::hit("GSSimBotMind.set_aim_solver");
        self.solver = solver;
    }

    /// `GSBotAimSolver.solve` with the bullet's values read: its muzzle speed, the gravity on it
    /// and its drag.
    #[func]
    fn solve_lead(
        muzzle: Vector3,
        target: Vector3,
        velocity: Vector3,
        speed: f64,
        gravity: f64,
        drag: f64,
    ) -> Vector3 {
        crate::calls::hit("GSSimBotMind.solve_lead");
        let bullet = Bullet {
            speed,
            gravity,
            drag,
        };
        gv(solve(v3(muzzle), v3(target), v3(velocity), &bullet))
    }
}
