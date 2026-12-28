//! The liquid in a tank, as a mass on a spring in the truck's horizontal plane: it pushes back a moment after the
//! truck has already turned.

use godot::classes::RigidBody3D;
use godot::prelude::*;

const HZ: f64 = 0.55;
const DAMPING: f64 = 0.14;
/// How far the liquid can lean, in metres.
const REACH: f64 = 0.9;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimTankSlosh {
    /// Kilograms that move about; 0 for a truck without a tank.
    #[var]
    mass: f64,
    at: [f64; 2],
    speed: [f64; 2],
    last: Vector3,
}

#[godot_api]
impl GSSimTankSlosh {
    /// One tick for the truck the liquid is in.
    #[func]
    pub(crate) fn step(&mut self, mut truck: Gd<RigidBody3D>, delta: f64) {
        crate::calls::hit("GSSimTankSlosh.step");
        if self.mass <= 0.0 || delta <= 0.0 {
            return;
        }
        let v = truck.get_linear_velocity();
        let accel = (v - self.last) / delta as f32;
        self.last = v;
        let basis = truck.get_global_basis();
        let (right, forward) = (basis.col_a(), -basis.col_c());
        let a = [f64::from(accel.dot(right)), f64::from(accel.dot(forward))];
        let w = std::f64::consts::TAU * HZ;
        for ((at, speed), a) in self.at.iter_mut().zip(&mut self.speed).zip(a) {
            let rel = -a - *at * w * w - *speed * 2.0 * DAMPING * w;
            *speed += rel * delta;
            *at += *speed * delta;
        }
        let reach = self.at[0].hypot(self.at[1]);
        if reach > REACH {
            for i in 0..2 {
                self.at[i] *= REACH / reach;
                self.speed[i] *= 0.5;
            }
        }
        let pull =
            |i: usize| (self.at[i] * w * w + self.speed[i] * 2.0 * DAMPING * w + a[i]) * self.mass;
        let force = right * pull(0) as f32 + forward * pull(1) as f32;
        truck
            .apply_force_ex(force)
            .position(Vector3::UP * 1.2)
            .done();
    }

    /// Where the liquid leans: right and forward, in metres.
    #[func]
    fn offset(&self) -> Vector2 {
        Vector2::new(self.at[0] as f32, self.at[1] as f32)
    }
}
