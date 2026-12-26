//! What gs-vehicle's `GSVehicleAnimator` reads off a vehicle's motion each drawn frame: wheel travel, steering,
//! control surfaces, afterburner, recoil, rotor angle, and whether the gear, canopy and stand should be out. Client only; the
//! script twin is `gs_vehicle_anim_script.gd`, in the same order.

use gs_sim_math::clampf;

pub const DIST_L: usize = 0;
pub const DIST_R: usize = 1;
pub const STEER: usize = 2;
pub const PITCH: usize = 3;
pub const ROLL: usize = 4;
pub const YAW: usize = 5;
pub const BURN: usize = 6;
/// The wheel sources a frozen body drives; a simulating `VehicleBody3D` turns its own wheels.
pub const FREE_L: usize = 7;
pub const FREE_R: usize = 8;
pub const FREE_STEER: usize = 9;
pub const RECOIL: usize = 10;
pub const RECOILS: usize = 4;
/// A rotor's turned angle, radians; a tail rotor takes it with a larger gain.
pub const ROTOR: usize = 14;
pub const SUSPENSION: usize = 15;
/// Flat out, radians a second.
pub const ROTOR_RATE: f64 = 28.0;
/// Parts of full speed gained and lost a second, with and without someone aboard.
pub const ROTOR_UP: f64 = 0.25;
pub const ROTOR_DOWN: f64 = 0.12;

pub const GEAR_DOWN: i64 = 1;
pub const CANOPY_OPEN: i64 = 2;
pub const STAND_DOWN: i64 = 4;

#[derive(Clone, Copy, Debug, Default)]
pub struct Params {
    pub wheelbase: f64,
    pub half_track: f64,
    pub max_steer: f64,
    pub top_speed: f64,
    pub gear_height: f64,
    pub gear_speed: f64,
}

#[derive(Clone, Debug)]
pub struct Anim {
    params: Params,
    previous: Option<([f64; 3], [[f64; 3]; 3])>,
    velocity: [f64; 3],
    turn: [f64; 3],
    accel: f64,
    last_forward: f64,
    steer: f64,
    burn: f64,
    dist: [f64; 2],
    recoil: [f64; RECOILS],
    gear_down: bool,
    spool: f64,
    rotor: f64,
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl Anim {
    pub fn new(params: Params) -> Self {
        Self {
            params,
            previous: None,
            velocity: [0.0; 3],
            turn: [0.0; 3],
            accel: 0.0,
            last_forward: 0.0,
            steer: 0.0,
            burn: 0.0,
            dist: [0.0; 2],
            recoil: [0.0; RECOILS],
            gear_down: true,
            spool: 0.0,
            rotor: 0.0,
        }
    }

    pub fn fire(&mut self, index: usize) {
        if let Some(r) = self.recoil.get_mut(index) {
            *r = 1.0;
        }
    }

    /// One frame. `basis` is the body's x, y and z axes. `inputs` is `[occupied, height, frozen, suspension..]`;
    /// `sources` is resized to hold them all. Returns the `GEAR_DOWN`, `CANOPY_OPEN` and `STAND_DOWN` bits.
    pub fn step(
        &mut self,
        dt: f64,
        origin: [f64; 3],
        basis: [[f64; 3]; 3],
        inputs: &[f64],
        sources: &mut Vec<f64>,
    ) -> i64 {
        let occupied = inputs.first().copied().unwrap_or(0.0) > 0.5;
        let height = inputs.get(1).copied().unwrap_or(0.0);
        let frozen = inputs.get(2).copied().unwrap_or(0.0) > 0.5;
        let p = self.params;
        if dt > 0.0 {
            let mut velocity = [0.0; 3];
            let mut turn = [0.0; 3];
            if let Some((at, was)) = self.previous {
                let moved = [origin[0] - at[0], origin[1] - at[1], origin[2] - at[2]];
                // A respawn or a snap is not motion.
                if dot(moved, moved) < 900.0 {
                    for i in 0..3 {
                        velocity[i] = dot(moved, basis[i]) / dt;
                    }
                    turn[0] = (dot(was[2], basis[1]) - dot(was[1], basis[2])) * 0.5 / dt;
                    turn[1] = (dot(was[0], basis[2]) - dot(was[2], basis[0])) * 0.5 / dt;
                    turn[2] = (dot(was[1], basis[0]) - dot(was[0], basis[1])) * 0.5 / dt;
                }
            }
            self.previous = Some((origin, basis));
            let ease = 1.0 - (-dt * 10.0).exp();
            for i in 0..3 {
                self.velocity[i] += (velocity[i] - self.velocity[i]) * ease;
                self.turn[i] += (turn[i] - self.turn[i]) * ease;
            }
        }
        let forward = -self.velocity[2];
        if dt > 0.0 {
            let accel = (forward - self.last_forward) / dt;
            self.accel += (accel - self.accel) * (1.0 - (-dt * 4.0).exp());
            self.last_forward = forward;
        }
        let target = if forward.abs() > 1.0 {
            clampf(
                (p.wheelbase * self.turn[1] / forward).atan(),
                -p.max_steer,
                p.max_steer,
            )
        } else {
            0.0
        };
        self.steer += (target - self.steer) * (1.0 - (-dt * 8.0).exp());
        let hot = occupied && forward > 5.0 && (self.accel > 3.0 || forward > 0.7 * p.top_speed);
        self.burn += (f64::from(u8::from(hot)) - self.burn) * (1.0 - (-dt * 3.0).exp());
        self.dist[0] += (forward - self.turn[1] * p.half_track) * dt;
        self.dist[1] += (forward + self.turn[1] * p.half_track) * dt;
        let fade = (-dt * 9.0).exp();
        for r in &mut self.recoil {
            *r *= fade;
        }

        self.spool = if occupied {
            (self.spool + ROTOR_UP * dt).min(1.0)
        } else {
            (self.spool - ROTOR_DOWN * dt).max(0.0)
        };
        self.rotor += ROTOR_RATE * self.spool * dt;

        let extra = inputs.len().saturating_sub(3);
        sources.clear();
        sources.resize(SUSPENSION + extra, 0.0);
        sources[DIST_L] = self.dist[0];
        sources[DIST_R] = self.dist[1];
        sources[STEER] = self.steer;
        sources[PITCH] = clampf(self.turn[0], -1.0, 1.0);
        sources[ROLL] = clampf(self.turn[2] / 2.0, -1.0, 1.0);
        sources[YAW] = clampf(self.turn[1] / 0.6, -1.0, 1.0);
        sources[BURN] = self.burn;
        if frozen {
            sources[FREE_L] = self.dist[0];
            sources[FREE_R] = self.dist[1];
            sources[FREE_STEER] = self.steer;
        }
        sources[RECOIL..RECOIL + RECOILS].copy_from_slice(&self.recoil);
        sources[ROTOR] = self.rotor;
        if extra > 0 {
            sources[SUSPENSION..].copy_from_slice(&inputs[3..]);
        }

        if height > p.gear_height && forward > p.gear_speed {
            self.gear_down = false;
        } else if height < p.gear_height * 0.6 || forward < p.gear_speed * 0.7 {
            self.gear_down = true;
        }
        let parked = !occupied && dot(self.velocity, self.velocity) < 2.25;
        let mut flags = 0;
        if self.gear_down {
            flags |= GEAR_DOWN;
        }
        if parked {
            flags |= CANOPY_OPEN | STAND_DOWN;
        }
        flags
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEVEL: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

    fn params() -> Params {
        Params {
            wheelbase: 3.0,
            half_track: 1.0,
            max_steer: 0.6,
            top_speed: 50.0,
            gear_height: 8.0,
            gear_speed: 30.0,
        }
    }

    #[test]
    fn rolling_forward_turns_wheels_and_lifts_the_gear_off_the_ground() {
        let mut anim = Anim::new(params());
        let mut out = Vec::new();
        let mut flags = 0;
        for i in 0..200 {
            let at = [0.0, 20.0, -0.8 * f64::from(i)];
            flags = anim.step(0.02, at, LEVEL, &[1.0, 20.0, 1.0], &mut out);
        }
        assert!(out[DIST_L] > 100.0 && out[DIST_L] == out[FREE_R]);
        assert!(out[BURN] > 0.9, "{}", out[BURN]);
        assert_eq!(flags, 0);
    }

    #[test]
    fn a_rotor_spools_up_with_crew_and_runs_down_without() {
        let mut anim = Anim::new(params());
        let mut out = Vec::new();
        for _ in 0..100 {
            anim.step(0.05, [0.0; 3], LEVEL, &[1.0, 0.0, 1.0], &mut out);
        }
        let before = out[ROTOR];
        anim.step(0.05, [0.0; 3], LEVEL, &[1.0, 0.0, 1.0], &mut out);
        assert!((out[ROTOR] - before - ROTOR_RATE * 0.05).abs() < 1e-9);
        for _ in 0..200 {
            anim.step(0.05, [0.0; 3], LEVEL, &[0.0, 0.0, 1.0], &mut out);
        }
        let still = out[ROTOR];
        anim.step(0.05, [0.0; 3], LEVEL, &[0.0, 0.0, 1.0], &mut out);
        assert_eq!(out[ROTOR], still);
    }

    #[test]
    fn a_parked_empty_vehicle_is_on_its_stand_and_recoil_fades() {
        let mut anim = Anim::new(params());
        let mut out = Vec::new();
        anim.fire(1);
        let flags = anim.step(0.1, [0.0; 3], LEVEL, &[0.0, 0.5, 0.0, 0.07], &mut out);
        assert_eq!(flags, GEAR_DOWN | CANOPY_OPEN | STAND_DOWN);
        assert!(out[RECOIL + 1] > 0.3 && out[RECOIL + 1] < 0.5);
        assert_eq!(out[SUSPENSION], 0.07);
        assert_eq!(out[FREE_L], 0.0);
    }
}
