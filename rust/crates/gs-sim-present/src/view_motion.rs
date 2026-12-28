//! The first-person camera's lean, dip and widening, eased from the motor's state.
//!
//! Angles are degrees and distances metres, as the script's tuning fields have them.

/// Up to this far from rest, and this slow, a landing dip counts as over.
const DIP_REST: f32 = 0.0001;
const DIP_REST_SPEED: f32 = 0.001;

/// The tuning a game sets on its view motion.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tuning {
    pub strafe_roll: f32,
    pub strafe_roll_reference: f32,
    pub strafe_roll_response: f32,
    pub slide_roll: f32,
    pub wall_run_roll: f32,
    pub wall_run_roll_response: f32,
    pub wall_run_eye_shift: f32,
    pub wall_run_body_roll: f32,
    pub wall_run_body_yaw: f32,
    pub wall_run_body_response: f32,
    pub roll_limit: f32,
    pub landing_dip: f32,
    pub landing_reference_speed: f32,
    pub landing_min_speed: f32,
    pub landing_recovery: f32,
    pub landing_pitch: f32,
    pub landing_strength: f32,
    pub fov_speed_gain: f32,
    pub fov_speed_floor: f32,
    pub fov_speed_reference: f32,
    pub fov_response: f32,
    pub slide_fov_gain: f32,
    pub wall_run_fov_gain: f32,
}

/// What the motor's state says this frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Moving {
    pub velocity: [f32; 3],
    pub wall_normal: [f32; 3],
    pub yaw_deg: f32,
    pub sliding: bool,
    pub wall_running: bool,
}

/// The eased motion itself.
#[derive(Clone, Copy, Debug, Default)]
pub struct Motion {
    roll_a: f32,
    pub strafe: f32,
    pub wall_roll: f32,
    pub eye_shift: [f32; 3],
    pub body_roll: f32,
    pub body_yaw: f32,
    pub dip: f32,
    dip_velocity: f32,
    fov_a: f32,
    pub fov: f32,
}

fn lerp(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// How fast the landing spring settles, in radians a second.
fn omega(tuning: &Tuning) -> f32 {
    5.0 / tuning.landing_recovery.max(0.01)
}

impl Motion {
    /// Eases everything `delta` seconds toward what `moving` asks for.
    pub fn advance(&mut self, tuning: &Tuning, moving: &Moving, delta: f32) {
        if delta.is_nan() || delta <= 0.0 {
            return;
        }
        let yaw = moving.yaw_deg.to_radians();
        let right = [yaw.cos(), 0.0, -yaw.sin()];
        let on_wall = moving.wall_running && moving.wall_normal != [0.0; 3];
        let toward = if on_wall {
            -dot(moving.wall_normal, right)
        } else {
            0.0
        };

        let mut target = 0.0;
        if tuning.strafe_roll > 0.0 && tuning.strafe_roll_reference > 0.0 {
            let share = dot(moving.velocity, right) / tuning.strafe_roll_reference;
            target = -share.clamp(-1.0, 1.0) * tuning.strafe_roll;
        }
        if moving.sliding {
            target += tuning.slide_roll;
        }
        let t = 1.0 - (-2.0 * tuning.strafe_roll_response * delta).exp();
        self.roll_a = lerp(self.roll_a, target, t);
        self.strafe = lerp(self.strafe, self.roll_a, t);

        let t = 1.0 - (-tuning.wall_run_roll_response * delta).exp();
        self.wall_roll = lerp(self.wall_roll, toward * tuning.wall_run_roll, t);
        let mut shift = [0.0; 3];
        if tuning.wall_run_eye_shift > 0.0 && moving.wall_running {
            let [x, _, z] = moving.wall_normal;
            let flat = x * x + z * z;
            if flat > 1e-8 {
                let reach = tuning.wall_run_eye_shift / flat.sqrt();
                shift = [x * reach, 0.0, z * reach];
            }
        }
        for (held, wanted) in self.eye_shift.iter_mut().zip(shift) {
            *held = lerp(*held, wanted, t);
        }

        let t = 1.0 - (-tuning.wall_run_body_response * delta).exp();
        self.body_roll = lerp(self.body_roll, toward * tuning.wall_run_body_roll, t);
        self.body_yaw = lerp(self.body_yaw, -toward * tuning.wall_run_body_yaw, t);

        self.advance_dip(tuning, delta);

        let mut widen = 0.0;
        if tuning.fov_speed_gain > 0.0 && tuning.fov_speed_reference > tuning.fov_speed_floor {
            let speed = moving.velocity[0].hypot(moving.velocity[2]);
            let span = tuning.fov_speed_reference - tuning.fov_speed_floor;
            let share = (speed - tuning.fov_speed_floor) / span;
            widen = tuning.fov_speed_gain * share.clamp(0.0, 1.0);
        }
        if moving.sliding {
            widen += tuning.slide_fov_gain;
        }
        if moving.wall_running {
            widen += tuning.wall_run_fov_gain;
        }
        let t = 1.0 - (-2.0 * tuning.fov_response * delta).exp();
        self.fov_a = lerp(self.fov_a, widen, t);
        self.fov = lerp(self.fov, self.fov_a, t);
    }

    /// A critically damped spring back to level, solved exactly for any `delta`.
    fn advance_dip(&mut self, tuning: &Tuning, delta: f32) {
        if tuning.landing_dip <= 0.0 || tuning.landing_recovery <= 0.0 {
            self.dip = 0.0;
            self.dip_velocity = 0.0;
            return;
        }
        if self.dip == 0.0 && self.dip_velocity == 0.0 {
            return;
        }
        let w = omega(tuning);
        let decay = (-w * delta).exp();
        let c = self.dip_velocity + w * self.dip;
        self.dip = (self.dip + c * delta) * decay;
        self.dip_velocity = (self.dip_velocity - w * c * delta) * decay;
        if self.dip.abs() < DIP_REST && self.dip_velocity.abs() < DIP_REST_SPEED {
            self.dip = 0.0;
            self.dip_velocity = 0.0;
        }
    }

    /// Kicks the dip for a landing at `impact` metres a second.
    pub fn note_landing(&mut self, tuning: &Tuning, impact: f32) {
        let span = tuning.landing_reference_speed - tuning.landing_min_speed;
        if tuning.landing_dip <= 0.0
            || tuning.landing_recovery <= 0.0
            || tuning.landing_strength <= 0.0
            || span <= 0.0
        {
            return;
        }
        let weight = ((impact.abs() - tuning.landing_min_speed) / span).clamp(0.0, 1.0);
        if weight <= 0.0 {
            return;
        }
        let depth = tuning.landing_dip * weight * tuning.landing_strength;
        let kick = -depth * omega(tuning) * std::f32::consts::E;
        self.dip_velocity = self.dip_velocity.min(kick);
    }

    /// The whole camera lean, held inside `limit` either way when that is above 0.
    #[must_use]
    pub fn roll(&self, limit: f32) -> f32 {
        let all = self.strafe + self.wall_roll;
        if limit > 0.0 {
            all.clamp(-limit, limit)
        } else {
            all
        }
    }

    /// The nod a landing gives.
    #[must_use]
    pub fn pitch(&self, tuning: &Tuning) -> f32 {
        if tuning.landing_dip <= 0.0 {
            0.0
        } else {
            tuning.landing_pitch * self.dip / tuning.landing_dip
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tuning() -> Tuning {
        Tuning {
            strafe_roll: 1.6,
            strafe_roll_reference: 8.0,
            strafe_roll_response: 7.0,
            wall_run_roll: 6.0,
            wall_run_roll_response: 6.0,
            landing_dip: 0.09,
            landing_reference_speed: 16.0,
            landing_recovery: 0.28,
            landing_pitch: 1.5,
            landing_strength: 1.0,
            ..Tuning::default()
        }
    }

    #[test]
    fn strafing_right_leans_right() {
        let mut motion = Motion::default();
        let moving = Moving {
            velocity: [8.0, 0.0, 0.0],
            ..Moving::default()
        };
        for _ in 0..200 {
            motion.advance(&tuning(), &moving, 0.016);
        }
        assert!((motion.roll(0.0) + 1.6).abs() < 1e-3);
        assert!((motion.roll(1.0) + 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_full_landing_dips_by_the_tuned_depth_and_recovers() {
        let mut motion = Motion::default();
        motion.note_landing(&tuning(), 16.0);
        let mut deepest = 0.0_f32;
        for _ in 0..400 {
            motion.advance(&tuning(), &Moving::default(), 0.004);
            deepest = deepest.min(motion.dip);
        }
        assert!((deepest + 0.09).abs() < 1e-3);
        assert!(motion.dip.abs() < 1e-3);
    }
}
