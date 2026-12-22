//! A person's secondary motion, as gs-player-char's `GSHumanoidSecondary` (`step`, `apply`, `hit`,
//! `forget`) does it, state included: springs and filters over the motion, then a turn of the
//! waist, chest, neck, head and shoulders under the aim and the carry. Vectors in `f32` as the
//! engine's, script scalars in `f64`, rounded to `f32` wherever the script stores one in a vector.

use std::f64::consts::{PI, TAU};

use gs_sim_math::{Quat, Vec3, Xform, clampf, determinant, quat_mul, quat_normalized};

use crate::{Pose, basis_rotation, chain_rotation, quat_inverse, quat_xform};

/// How many tuned values [`Secondary::tune`] takes.
pub const PARAMS: usize = 21;

const KICK: f64 = 1.0 / 0.441;
const SUBSTEP: f64 = 1.0 / 120.0;
const MAX_STEP: f64 = 0.1;

/// The script's tuned members, in the order it packs them.
#[derive(Clone, Copy, Default)]
struct Tune {
    amount: f64,
    breath_seconds: f64,
    breath_deg: f64,
    shift_seconds: f64,
    shift_deg: f64,
    lean_per_accel: f64,
    lean_per_speed: f64,
    lean_max_deg: f64,
    side_per_accel: f64,
    turn_lag_deg: f64,
    turn_lag_max_deg: f64,
    head_lead: f64,
    land_per_mps: f64,
    land_max_deg: f64,
    crouch_fold_deg: f64,
    aim_twist_deg: f64,
    head_aim_share: f64,
    head_level: f64,
    stride_counter_deg: f64,
    stride_full_speed: f64,
    hit_shrug_deg: f64,
}

/// What one [`Secondary::step`] is told about the body.
#[derive(Clone, Copy)]
pub struct Motion {
    /// World velocity, y the vertical speed.
    pub velocity: Vec3,
    /// The figure's world basis (forward -Z); the origin is not read.
    pub facing: Xform,
    pub on_floor: bool,
    /// The drawn crouch, 0 to 1.
    pub crouch: f64,
    /// Aim pitch, up positive.
    pub pitch: f64,
    pub gun: bool,
    /// The sprint carry, 0 to 1.
    pub sprint: f64,
    /// Whether the layer may draw at all.
    pub active: bool,
}

/// One figure's springs, filters and clock.
#[derive(Clone, Copy, Default)]
pub struct Secondary {
    tune: Tune,
    lean: [f64; 2],
    side: [f64; 2],
    lag: [f64; 2],
    fold: [f64; 2],
    shrug: [f64; 2],
    twist: f64,
    weight: f64,
    clock: f64,
    seeded: bool,
    velocity: Vec3,
    accel: Vec3,
    yaw: f64,
    yaw_rate: f64,
    crouch: f64,
    on_floor: bool,
    fall: f64,
    pitch: f64,
    stride: f64,
}

pub(crate) fn scaled(v: Vec3, s: f32) -> Vec3 {
    Vec3::new(v.x * s, v.y * s, v.z * s)
}

pub(crate) fn move_toward(from: f64, to: f64, delta: f64) -> f64 {
    if (to - from).abs() <= delta {
        to
    } else {
        from + (to - from).signum() * delta
    }
}

pub(crate) fn lerpf(from: f64, to: f64, weight: f64) -> f64 {
    from + (to - from) * weight
}

/// The script's `wrapf(v, -PI, PI)`.
pub(crate) fn wrap_pi(v: f64) -> f64 {
    let out = v - TAU * ((v + PI) / TAU).floor();
    let tolerance = (1e-5 * out.abs()).max(1e-5);
    if out == PI || (out - PI).abs() < tolerance {
        -PI
    } else {
        out
    }
}

/// One step `h` of a damped spring `[x, v]` toward `to`, rounded to `f32` as the script's `Vector2`.
fn spring(s: &mut [f64; 2], to: f64, w: f64, zeta: f64, h: f64) {
    let v = s[1] + (w * w * (to - s[0]) - 2.0 * zeta * w * s[1]) * h;
    *s = [f64::from((s[0] + v * h) as f32), f64::from(v as f32)];
}

/// `Quaternion.from_euler` (the engine's YXZ order).
fn from_euler(e: Vec3) -> Quat {
    let (s1, c1) = (e.y * 0.5).sin_cos();
    let (s2, c2) = (e.x * 0.5).sin_cos();
    let (s3, c3) = (e.z * 0.5).sin_cos();
    [
        s1 * c2 * s3 + c1 * s2 * c3,
        s1 * c2 * c3 - c1 * s2 * s3,
        -s1 * s2 * c3 + c1 * c2 * s3,
        s1 * s2 * s3 + c1 * c2 * c3,
    ]
}

impl Secondary {
    /// Takes the script's tuned members, in [`Tune`]'s order; a short list changes nothing.
    pub fn tune(&mut self, p: &[f64]) {
        let Ok(p) = <[f64; PARAMS]>::try_from(p) else {
            return;
        };
        self.tune = Tune {
            amount: p[0],
            breath_seconds: p[1],
            breath_deg: p[2],
            shift_seconds: p[3],
            shift_deg: p[4],
            lean_per_accel: p[5],
            lean_per_speed: p[6],
            lean_max_deg: p[7],
            side_per_accel: p[8],
            turn_lag_deg: p[9],
            turn_lag_max_deg: p[10],
            head_lead: p[11],
            land_per_mps: p[12],
            land_max_deg: p[13],
            crouch_fold_deg: p[14],
            aim_twist_deg: p[15],
            head_aim_share: p[16],
            head_level: p[17],
            stride_counter_deg: p[18],
            stride_full_speed: p[19],
            hit_shrug_deg: p[20],
        };
    }

    /// Lean, side, lag, fold, shrug, twist, weight, clock and stride, as the script names them.
    pub fn state(&self) -> [f64; 9] {
        [
            self.lean[0],
            self.side[0],
            self.lag[0],
            self.fold[0],
            self.shrug[0],
            self.twist,
            self.weight,
            self.clock,
            self.stride,
        ]
    }

    /// `GSHumanoidSecondary.step`.
    pub fn step(&mut self, delta: f64, m: &Motion) {
        let t = self.tune;
        let dt = if delta < MAX_STEP { delta } else { MAX_STEP };
        if dt <= 0.0 {
            return;
        }
        let v = m.velocity;
        let velocity = if v.x.is_finite() && v.y.is_finite() && v.z.is_finite() {
            v
        } else {
            Vec3::default()
        };
        let [r0, r1, r2] = m.facing.rows;
        let forward = Vec3::new(-r0.z, -r1.z, -r2.z);
        let finite = forward.x.is_finite() && forward.y.is_finite() && forward.z.is_finite();
        let yaw = if finite && forward.x * forward.x + forward.z * forward.z > 1e-6 {
            (-f64::from(forward.x)).atan2(-f64::from(forward.z))
        } else {
            self.yaw
        };
        if !self.seeded {
            self.seeded = true;
            self.velocity = velocity;
            self.yaw = yaw;
            self.crouch = m.crouch;
            self.on_floor = m.on_floor;
            self.weight = if m.active { 1.0 } else { 0.0 };
        }
        self.clock = (self.clock + dt) % (t.breath_seconds * t.shift_seconds * 4.0);
        self.pitch = if m.pitch.is_finite() { m.pitch } else { 0.0 };
        let span = dt.max(1.0 / 240.0) as f32;
        let d = velocity - self.velocity;
        let mut raw = Vec3::new(d.x / span, d.y / span, d.z / span);
        self.velocity = velocity;
        let length = raw.length();
        if length > 25.0 {
            raw = scaled(
                Vec3::new(raw.x / length, raw.y / length, raw.z / length),
                25.0,
            );
        }
        let ease = (1.0 - (-dt / 0.12).exp()) as f32;
        self.accel = self.accel + scaled(raw - self.accel, ease);
        let local = if f64::from(determinant(&m.facing.rows)).abs() > 1e-6 {
            m.facing.affine_inverse().basis_xform(self.accel)
        } else {
            Vec3::default()
        };
        let flat_speed = f64::from((velocity.x * velocity.x + velocity.z * velocity.z).sqrt());
        let lean_to = clampf(
            f64::from(-local.z) * t.lean_per_accel + flat_speed.min(8.0) * t.lean_per_speed,
            -t.lean_max_deg,
            t.lean_max_deg,
        );
        let side_to = clampf(
            f64::from(local.x) * t.side_per_accel,
            -t.lean_max_deg * 0.6,
            t.lean_max_deg * 0.6,
        );
        let rate = clampf(wrap_pi(yaw - self.yaw) / dt, -4.0 * PI, 4.0 * PI);
        self.yaw = yaw;
        self.yaw_rate = lerpf(self.yaw_rate, rate, 1.0 - (-dt / 0.1).exp());
        let lag_to = clampf(
            -(self.yaw_rate * (180.0 / PI)) * t.turn_lag_deg / 100.0,
            -t.turn_lag_max_deg,
            t.turn_lag_max_deg,
        );
        if !m.on_floor {
            self.fall = self.fall.max(f64::from(-velocity.y));
        } else if !self.on_floor && self.fall > 1.0 {
            self.fold[1] += (self.fall * t.land_per_mps).min(t.land_max_deg) * 14.0 * KICK;
        }
        if m.on_floor {
            self.fall = 0.0;
        }
        self.on_floor = m.on_floor;
        let crouch_rate = (m.crouch - self.crouch) / dt;
        self.crouch = m.crouch;
        let back = if crouch_rate > 0.0 { 1.0 } else { 0.4 };
        let fold_to = clampf(crouch_rate * t.crouch_fold_deg * back, -4.0, 8.0);
        let twist_to = if m.gun {
            t.aim_twist_deg * (1.0 - clampf(m.sprint, 0.0, 1.0))
        } else {
            0.0
        };
        self.twist = move_toward(self.twist, twist_to, dt * t.aim_twist_deg * 3.0);
        self.weight = move_toward(self.weight, if m.active { 1.0 } else { 0.0 }, dt / 0.25);
        let mut left = dt;
        while left > 0.0 {
            let h = left.min(SUBSTEP);
            left -= h;
            spring(&mut self.lean, lean_to, 8.0, 1.0, h);
            spring(&mut self.side, side_to, 8.0, 1.0, h);
            spring(&mut self.lag, lag_to, 10.0, 1.0, h);
            spring(&mut self.fold, fold_to, 14.0, 0.75, h);
            spring(&mut self.shrug, 0.0, 12.0, 0.75, h);
        }
    }

    /// `GSHumanoidSecondary.hit`.
    pub fn hit(&mut self, strength: f64) {
        if strength.is_finite() {
            self.shrug[1] += self.tune.hit_shrug_deg * clampf(strength, 0.0, 2.0) * 12.0 * KICK;
        }
    }

    /// `GSHumanoidSecondary.forget`: the next step starts at rest.
    pub fn forget(&mut self) {
        self.seeded = false;
        self.lean = [0.0; 2];
        self.side = [0.0; 2];
        self.lag = [0.0; 2];
        self.fold = [0.0; 2];
        self.shrug = [0.0; 2];
        self.accel = Vec3::default();
        self.yaw_rate = 0.0;
        self.fall = 0.0;
    }

    /// `GSHumanoidSecondary.apply`: `bones` as its `BONES` (-1 unkeyed), `thighs` left and right
    /// (-1 absent). False when it drew nothing.
    #[allow(clippy::too_many_arguments)]
    pub fn apply<P: Pose>(
        &mut self,
        pose: &mut P,
        bones: &[i32; 6],
        thighs: [i32; 2],
        to_figure: &Xform,
        speed: f64,
        fade: f64,
    ) -> bool {
        let t = self.tune;
        let w = t.amount * self.weight * clampf(fade, 0.0, 1.0);
        if w <= 0.001 || f64::from(determinant(&to_figure.rows)).abs() < 1e-9 {
            return false;
        }
        let into = basis_rotation(to_figure);
        let rest = 1.0 - clampf(speed / 1.5, 0.0, 1.0);
        let b = (TAU * self.clock / t.breath_seconds).sin() * t.breath_deg * lerpf(0.35, 1.0, rest);
        let s = (TAU * self.clock / t.shift_seconds).sin() * t.shift_deg * rest;
        let [lean, side, lag, fold, shrug] = [
            self.lean[0],
            self.side[0],
            self.lag[0],
            self.fold[0],
            self.shrug[0],
        ];
        let fwd_a = 0.45 * lean + 0.5 * fold + 0.4 * b;
        let fwd_t = 0.35 * lean + 0.4 * fold - b - 0.5 * shrug;
        let roll_a = 0.5 * side + s;
        let roll_t = 0.3 * side - 1.4 * s;
        self.stride = Self::stride_of(pose, thighs, into);
        let counter = self.stride
            * t.stride_counter_deg
            * clampf(speed / t.stride_full_speed.max(0.1), 0.0, 1.0);
        let yaw_a = -0.6 * self.twist + 0.5 * lag + counter / 3.0;
        let yaw_t = -0.4 * self.twist + 0.5 * lag + counter * 2.0 / 3.0;
        let body_fwd = fwd_a + fwd_t;
        let body_roll = roll_a + roll_t;
        let body_yaw = yaw_a + yaw_t;
        let lead = -lag * t.head_lead;
        let gaze_yaw = -body_yaw * t.head_level * 0.5 + lead * 0.5;
        let gaze_roll = body_roll * t.head_level * 0.5;
        let turn = |x: f64, y: f64, z: f64| Vec3::new(x as f32, y as f32, z as f32);
        let turns = [
            turn(-fwd_a, yaw_a, -roll_a),
            turn(-fwd_t, yaw_t, -roll_t),
            turn(body_fwd * t.head_level * 0.55, gaze_yaw, gaze_roll),
            turn(
                body_fwd * t.head_level * 0.45 + 0.3 * shrug,
                gaze_yaw,
                gaze_roll,
            ),
            turn(0.0, 0.0, -shrug),
            turn(0.0, 0.0, shrug),
        ];
        let out = quat_inverse(into);
        let scale = (w * PI / 180.0) as f32;
        let mut drew = false;
        for (k, (&bone, &by)) in bones.iter().zip(&turns).enumerate() {
            if bone < 0 {
                continue;
            }
            let mut e = scaled(by, scale);
            if k == 3 {
                e.x = (f64::from(e.x) + self.pitch * t.head_aim_share * w) as f32;
            }
            if e.x.abs() < 1e-5 && e.y.abs() < 1e-5 && e.z.abs() < 1e-5 {
                continue;
            }
            let turned = quat_mul(quat_mul(out, from_euler(e)), into);
            let p = chain_rotation(pose, pose.parent(bone));
            let q = quat_mul(
                quat_mul(quat_mul(quat_inverse(p), turned), p),
                pose.rot(bone),
            );
            pose.set_rot(bone, quat_normalized(q));
            drew = true;
        }
        drew
    }

    fn stride_of<P: Pose>(pose: &P, thighs: [i32; 2], into: Quat) -> f64 {
        if thighs[0] < 0 || thighs[1] < 0 {
            return 0.0;
        }
        let up = Vec3::new(0.0, 1.0, 0.0);
        let reach = |bone| quat_xform(into, quat_xform(chain_rotation(pose, bone), up)).z;
        let v = f64::from(reach(thighs[1])) - f64::from(reach(thighs[0]));
        if v.is_finite() {
            clampf(v, -1.0, 1.0)
        } else {
            0.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tuned() -> Secondary {
        let mut s = Secondary::default();
        s.tune(&[
            1.0, 3.8, 2.0, 7.5, 2.0, 0.9, 0.5, 9.0, 0.6, 4.0, 9.0, 0.5, 1.3, 10.0, 1.6, 4.0, 0.12,
            0.8, 12.0, 4.0, 7.0,
        ]);
        s
    }

    fn standing(velocity: Vec3) -> Motion {
        Motion {
            velocity,
            facing: Xform::IDENTITY,
            on_floor: true,
            crouch: 0.0,
            pitch: 0.0,
            gun: true,
            sprint: 0.0,
            active: true,
        }
    }

    #[test]
    fn leans_into_a_run_and_settles() {
        let mut s = tuned();
        for _ in 0..240 {
            s.step(1.0 / 60.0, &standing(Vec3::new(0.0, 0.0, -5.0)));
        }
        let [lean, side, ..] = s.state();
        assert!((lean - 2.5).abs() < 0.01, "lean {lean}");
        assert!(side.abs() < 0.01);
        assert!((s.state()[5] - 4.0).abs() < 1e-9);
    }

    #[test]
    fn a_hit_shrugs_to_its_peak() {
        let mut s = tuned();
        s.step(1.0 / 60.0, &standing(Vec3::default()));
        s.hit(1.0);
        let mut peak = 0.0_f64;
        for _ in 0..120 {
            s.step(1.0 / 60.0, &standing(Vec3::default()));
            peak = peak.max(s.state()[4]);
        }
        // Short of 7: the semi-implicit steps damp first, as the script's do.
        assert!((peak - 6.048).abs() < 0.01, "peak {peak}");
    }
}
