//! One spent case's flight (the FC weapons addon's `aw_shot_fx.gd` `_advance_shells`): wait, age, fall, spin, and
//! shrink from the drawn size to life size. `f64` for the script's floats, `f32` for its `Vector3`s and `Basis`.

use gs_sim_math::{Vec3, Xform, orthonormalized};

/// A case in the air, as the script's dictionary holds it.
#[derive(Clone, Copy, Debug)]
pub struct Shell {
    pub pos: Vec3,
    pub vel: Vec3,
    pub spin: Vec3,
    /// The basis as three rows.
    pub basis: [Vec3; 3],
    pub gravity: f64,
    pub age: f64,
    pub delay: f64,
    /// Times life size the case leaves the gun at.
    pub drawn: f64,
    pub life_size: Vec3,
}

/// The script's `shell_life`, `SHELL_SHRINK_FROM` and `SHELL_SHRINK_TO`.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    pub life: f64,
    pub shrink_from: f64,
    pub shrink_to: f64,
}

/// What a step did to a case.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    /// Not out of the port yet.
    Waiting,
    /// Its life is over.
    Expired,
    /// In the air: draw it with this basis (scaled) at `pos`.
    Drawn([Vec3; 3]),
}

/// The engine's `Basis.from_euler` in its default YXZ order, as rows.
fn from_euler(e: Vec3) -> Xform {
    let at = |rows: [Vec3; 3]| Xform {
        rows,
        origin: Vec3::new(0.0, 0.0, 0.0),
    };
    let (s, c) = (e.x.sin(), e.x.cos());
    let x = at([
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, c, -s),
        Vec3::new(0.0, s, c),
    ]);
    let (s, c) = (e.y.sin(), e.y.cos());
    let y = at([
        Vec3::new(c, 0.0, s),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(-s, 0.0, c),
    ]);
    let (s, c) = (e.z.sin(), e.z.cos());
    let z = at([
        Vec3::new(c, -s, 0.0),
        Vec3::new(s, c, 0.0),
        Vec3::new(0.0, 0.0, 1.0),
    ]);
    y.mul(&x).mul(&z)
}

fn smoothstep(from: f64, to: f64, at: f64) -> f64 {
    let t = ((at - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Shell {
    pub fn step(&mut self, t: &Timing, delta: f64) -> Step {
        if self.delay > 0.0 {
            self.delay -= delta;
            return Step::Waiting;
        }
        self.age += delta;
        if self.age >= t.life {
            return Step::Expired;
        }
        let dt = delta as f32;
        self.vel.y = (f64::from(self.vel.y) - self.gravity * delta) as f32;
        self.pos = self.pos + Vec3::new(self.vel.x * dt, self.vel.y * dt, self.vel.z * dt);
        let now = Xform {
            rows: self.basis,
            origin: Vec3::new(0.0, 0.0, 0.0),
        };
        let turn = Vec3::new(self.spin.x * dt, self.spin.y * dt, self.spin.z * dt);
        self.basis = orthonormalized(&now.mul(&from_euler(turn)).rows);
        // Only ever shrinks: a case drawn under life size keeps its size.
        let end = self.drawn.min(1.0);
        let w = smoothstep(t.shrink_from, t.shrink_to, self.age);
        let shrink = (self.drawn + (end - self.drawn) * w) as f32;
        let s = Vec3::new(
            self.life_size.x * shrink,
            self.life_size.y * shrink,
            self.life_size.z * shrink,
        );
        let scaled = |r: Vec3| Vec3::new(r.x * s.x, r.y * s.y, r.z * s.z);
        Step::Drawn([
            scaled(self.basis[0]),
            scaled(self.basis[1]),
            scaled(self.basis[2]),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: Timing = Timing {
        life: 0.7,
        shrink_from: 0.12,
        shrink_to: 0.4,
    };

    fn shell() -> Shell {
        Shell {
            pos: Vec3::new(0.0, 1.0, 0.0),
            vel: Vec3::new(1.0, 0.0, 0.0),
            spin: Vec3::new(0.0, 0.0, 0.0),
            basis: Xform::IDENTITY.rows,
            gravity: 10.0,
            age: 0.0,
            delay: 0.05,
            drawn: 2.0,
            life_size: Vec3::new(1.0, 1.0, 1.0),
        }
    }

    #[test]
    fn waits_falls_shrinks_to_life_size_and_expires() {
        let mut s = shell();
        assert_eq!(s.step(&T, 0.1), Step::Waiting);
        let Step::Drawn(rows) = s.step(&T, 0.5) else {
            panic!("not drawn");
        };
        assert_eq!(rows, Xform::IDENTITY.rows);
        assert_eq!(s.pos, Vec3::new(0.5, -1.5, 0.0));
        assert_eq!(s.step(&T, 0.5), Step::Expired);
    }

    #[test]
    fn leaves_the_gun_at_the_drawn_size() {
        let mut s = shell();
        s.delay = 0.0;
        let Step::Drawn(rows) = s.step(&T, 0.01) else {
            panic!("not drawn");
        };
        assert_eq!(rows[0].x, 2.0);
    }

    #[test]
    fn euler_about_y_turns_x_towards_minus_z() {
        let m = from_euler(Vec3::new(0.0, std::f32::consts::FRAC_PI_2, 0.0));
        let v = m.basis_xform(Vec3::new(1.0, 0.0, 0.0));
        assert!(v.x.abs() < 1e-6 && (v.z + 1.0).abs() < 1e-6);
    }
}
