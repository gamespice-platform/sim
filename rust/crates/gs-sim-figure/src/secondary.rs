//! A person's secondary motion, as gs-player-char's `GSHumanoidSecondary` (`step`, `apply`, `hit`,
//! `forget`) does it, state included: springs and filters over the motion, then a turn of the
//! waist, chest, neck, head and shoulders under the aim and the carry. Vectors in `f32` as the
//! engine's, script scalars in `f64`, rounded to `f32` wherever the script stores one in a vector.

use std::f64::consts::{PI, TAU};

use gs_sim_math::{Quat, Vec3, Xform, clampf, determinant, quat_mul, quat_normalized};

use crate::{Pose, basis_rotation, chain_rotation, quat_inverse, quat_xform};

/// How many tuned values [`Secondary::tune`] takes.
pub const PARAMS: usize = 21;

/// How many values [`Secondary::shape`] takes.
pub const SHAPE_PARAMS: usize = 10;

/// The whole-upper-body shaping laid over the springs; all zero (the default) draws none of it.
#[derive(Clone, Copy, Default)]
struct Shape {
    /// 0 to 1: how far this figure's own seed bends its timing, amplitudes and posture.
    variation: f64,
    seed: u64,
    /// The pelvis's turn with the stride, degrees, against the chest's counter.
    hip_twist_deg: f64,
    /// The pelvis's side shift over the standing leg, metres.
    hip_sway_m: f64,
    hip_roll_deg: f64,
    /// The pelvis's turn into a strafe, degrees, the chest staying on aim.
    strafe_hip_deg: f64,
    strafe_lean_deg: f64,
    /// 0 to 1: how much of the head's turn off the facing is taken back.
    head_aim: f64,
    /// 0 to 1: how much of the clip's chest swing a held gun takes back.
    chest_steady: f64,
    /// 0 to 1: the chest's and head's own slower springs (they overshoot and settle after the hips).
    overlap: f64,
}

/// What [`Secondary::set_rig`] reads off a skeleton.
#[derive(Clone, Copy)]
pub struct Rig {
    /// The pelvis bone when the legs do not hang from it, else -1.
    pub hips: i32,
    /// The head's and chest's rest rotations in skeleton space.
    pub head_rest: Quat,
    pub chest_rest: Quat,
    /// The upper arms and the forearms, left and right, -1 for none.
    pub arms: [i32; 2],
    pub elbows: [i32; 2],
}

impl Default for Rig {
    fn default() -> Self {
        Self {
            hips: -1,
            head_rest: [0.0, 0.0, 0.0, 1.0],
            chest_rest: [0.0, 0.0, 0.0, 1.0],
            arms: [-1; 2],
            elbows: [-1; 2],
        }
    }
}

/// The pelvis as last written, so that a clip which does not key it cannot pile turns up.
#[derive(Clone, Copy, Default)]
struct Pelvis {
    wrote: Option<(Quat, Vec3)>,
    base: (Quat, Vec3),
}

/// A value in -1..1 fixed by `seed` and `k` (splitmix64).
fn roll_of(seed: u64, k: u64) -> f64 {
    let mut z = seed
        .wrapping_add(k.wrapping_add(1).wrapping_mul(0x9E37_79B9_7F4A_7C15))
        .wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
}

const KICK: f64 = 1.0 / 0.441;
/// The head snap's spring, and the start speed per degree and rad/s that reaches its peak (zeta 0.5).
const SNAP_W: f64 = 9.0;
const SNAP_KICK: f64 = 1.0 / 0.546;
/// The shoulders' spring after the stride: soft enough that a foot strike is no jerk in the elbows.
const ARM_W: f64 = 16.0;
const SUBSTEP: f64 = 1.0 / 120.0;
const MAX_STEP: f64 = 0.1;
/// Seconds the eyes take to follow a change in the head's pitch; a stride's nod is quicker and is taken out.
const EYES_SECONDS: f64 = 0.3;
/// The most the eyes hold the head off the clip, so a new pitch (a sprint, a crouch) is never far behind.
const EYES_SLACK_DEG: f64 = 3.0;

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

/// How long the breath's lift takes to come and go as a figure stops and starts.
const STILL_SECONDS: f64 = 0.25;

/// The shrug a hit has started: seconds until it rises, seconds it is still held, and its degrees.
#[derive(Clone, Copy, Default)]
struct Brace {
    wait: f64,
    left: f64,
    deg: f64,
}

impl Brace {
    /// Where the shoulders are pulled to over the next `h` seconds.
    fn step(&mut self, h: f64) -> f64 {
        if self.left <= 0.0 {
            return 0.0;
        }
        if self.wait > 0.0 {
            self.wait -= h;
            return 0.0;
        }
        self.left -= h;
        self.deg
    }
}

/// Seconds the shoulders rise behind the chest, as a share of a breath.
const LIFT_LATE: f64 = 0.06;
/// How much of a breath's lift empty arms show: they hang from the shoulders, and all of it opened them like wings.
const BARE_LIFT: f64 = 0.4;
/// Degrees off straight down an empty arm hangs, clear of the hips and thighs.
const ARM_HANG_DEG: f64 = 15.0;
/// The share of a hit's shrug that empty hands show: no gun holds the arms, so all of it raised them like wings.
const BARE_SHRUG: f64 = 0.2;
/// Seconds a hit is remembered, so that the next one in a burst adds to it and does not replay it.
const SORE_SECONDS: f64 = 0.8;
/// The jolt's spring, and the start speed per degree and rad/s that reaches its peak (zeta 0.55).
const JOLT_W: f64 = 13.0;
const JOLT_KICK: f64 = 1.0 / 0.525;
/// How slowly the shoulders come down after a brace, against how they went up.
const RELEASE_W: f64 = 6.0;

/// A body that lives instead of repeating: it settles on one leg and then the other for as long as it likes, no two
/// breaths are the same, and now and then it looks aside. Everything is drawn from the seed and a count, so a
/// figure is the same in every run.
#[derive(Clone, Copy, Default)]
struct Life {
    /// How much of it, 0 (off: a sine for the weight, equal breaths) to 1, and the most it looks aside in degrees.
    amount: f64,
    glance_deg: f64,
    /// The breath: where in it, how many there were, how deep this one is and how long.
    breath: f64,
    breaths: u64,
    deep: f64,
    pace: f64,
    /// The weight, -1 on the left leg to 1 on the right: where it goes, the pelvis there, then the chest after it.
    stance: f64,
    stance_left: f64,
    stances: u64,
    hips: [f64; 2],
    chest: [f64; 2],
    /// The look aside, degrees left and up, and what is left of it (or of the wait for the next).
    look: [f64; 2],
    look_left: f64,
    looks: u64,
    yaw: [f64; 2],
    pitch: [f64; 2],
}

impl Life {
    /// `(roll + 1) / 2` between `least` and `most`.
    fn pick(seed: u64, k: u64, least: f64, most: f64) -> f64 {
        lerpf(least, most, 0.5 * (roll_of(seed, k) + 1.0))
    }

    fn start(&mut self, seed: u64) {
        let (amount, glance_deg) = (self.amount, self.glance_deg);
        let side = if roll_of(seed, 200) < 0.0 { -1.0 } else { 1.0 };
        *self = Life {
            amount,
            glance_deg,
            breath: Self::pick(seed, 201, 0.0, 1.0),
            deep: 1.0,
            pace: 1.0,
            stance: side * Self::pick(seed, 202, 0.5, 1.0),
            stance_left: Self::pick(seed, 203, 0.5, 4.0),
            look_left: Self::pick(seed, 204, 1.0, 5.0),
            ..Life::default()
        };
        self.hips[0] = self.stance;
        self.chest[0] = self.stance;
    }

    /// `h` more seconds: `breath_seconds` and `shift_seconds` are the middle of what a breath and a stance last.
    fn step(&mut self, h: f64, seed: u64, breath_seconds: f64, shift_seconds: f64) {
        self.breath += h / (breath_seconds * self.pace).max(0.2);
        if self.breath >= 1.0 {
            self.breath = self.breath.fract();
            self.breaths += 1;
            // Every seventh or so is a sigh.
            let sigh = roll_of(seed, 3000 + self.breaths) > 0.72;
            self.deep = if sigh {
                1.4
            } else {
                Self::pick(seed, 1000 + self.breaths, 0.65, 1.1)
            };
            self.pace = if sigh {
                1.3
            } else {
                Self::pick(seed, 2000 + self.breaths, 0.82, 1.2)
            };
        }
        self.stance_left -= h;
        if self.stance_left <= 0.0 {
            self.stances += 1;
            let k = self.stances;
            // Mostly onto the other leg; sometimes only a smaller settling on the same one.
            let side = if roll_of(seed, 4000 + k) < 0.5 {
                -self.stance.signum()
            } else {
                self.stance.signum()
            };
            self.stance = side * Self::pick(seed, 5000 + k, 0.25, 1.0);
            self.stance_left = shift_seconds * Self::pick(seed, 6000 + k, 0.35, 1.3);
        }
        spring(&mut self.hips, self.stance, 3.2, 0.9, h);
        spring(&mut self.chest, self.hips[0], 4.0, 0.8, h);
        self.look_left -= h;
        if self.look_left <= 0.0 {
            self.looks += 1;
            let k = self.looks;
            if k % 2 == 1 {
                let side = roll_of(seed, 7000 + k);
                self.look = [
                    side.signum() * lerpf(0.35, 1.0, side.abs()),
                    0.3 * roll_of(seed, 8000 + k),
                ];
                self.look_left = Self::pick(seed, 9000 + k, 0.7, 2.6);
            } else {
                self.look = [0.0; 2];
                self.look_left = Self::pick(seed, 9000 + k, 1.5, 6.0);
            }
        }
        spring(&mut self.yaw, self.look[0], 7.0, 0.85, h);
        spring(&mut self.pitch, self.look[1], 6.0, 0.9, h);
    }
}

/// How each hit throws the body: aside, round and back, a little differently every time.
#[derive(Clone, Copy, Default)]
struct Jolt {
    /// Degrees an ordinary hit throws the chest; 0 is off.
    deg: f64,
    hits: u64,
    /// The hits still felt, counted down over [`SORE_SECONDS`].
    sore: f64,
    back: [f64; 2],
    roll: [f64; 2],
    yaw: [f64; 2],
    /// Which shoulder comes up more, -1 to 1.
    uneven: f64,
}

/// One figure's springs, filters and clock.
#[derive(Clone, Copy, Default)]
pub struct Secondary {
    life: Life,
    jolt: Jolt,
    tune: Tune,
    lean: [f64; 2],
    side: [f64; 2],
    lag: [f64; 2],
    fold: [f64; 2],
    shrug: [f64; 2],
    /// The head snapped back by a hit, degrees.
    snap: [f64; 2],
    snap_deg: f64,
    /// Degrees a breath in lifts the shoulders.
    lift_deg: f64,
    /// How still the figure stands, 0 to 1, eased: a walk that starts lets the breath's lift down, not in one frame.
    still: f64,
    /// Degrees of a hit's brace, and seconds it waits and then holds; no degrees is the old single jolt.
    brace_deg: f64,
    brace_wait: f64,
    brace_hold: f64,
    brace: Brace,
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
    shape: Shape,
    rig: Rig,
    pelvis: Pelvis,
    /// How much of a gun is held, eased.
    held: f64,
    arm_rest: f64,
    speed: f64,
    strafe: [f64; 2],
    follow_lean: [f64; 2],
    follow_side: [f64; 2],
    nod: [f64; 2],
    chest_stride: [f64; 2],
    /// Degrees a full stride swings the shoulders by, and the stride as they follow it.
    arm_deg: f64,
    arm_stride: [f64; 2],
    /// How far a full stride swings the elbows' pull, and what the last draw gave.
    elbow: f64,
    elbows: f64,
    sway: [f64; 2],
    /// The clock and the followed pitch of the head (degrees, forward) at the last draw.
    eyes: Option<(f64, f64)>,
    last_stride: f64,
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

/// How full the lungs are at `phase` breaths, 0 to 1: in over 40%, out over 45%, then a rest.
fn lungs(phase: f64) -> f64 {
    let at = phase.rem_euclid(1.0);
    let part = if at < 0.4 {
        at / 0.4
    } else {
        1.0 - ((at - 0.4) / 0.45).min(1.0)
    };
    0.5 - 0.5 * (PI * part).cos()
}

fn close_q(a: Quat, b: Quat) -> bool {
    a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-5)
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

    /// Takes the shaping values in [`Shape`]'s order (the seed as a whole number); a short list
    /// changes nothing.
    pub fn shape(&mut self, p: &[f64]) {
        let Ok(p) = <[f64; SHAPE_PARAMS]>::try_from(p) else {
            return;
        };
        self.shape = Shape {
            variation: clampf(p[0], 0.0, 1.0),
            seed: p[1].max(0.0) as u64,
            hip_twist_deg: p[2],
            hip_sway_m: p[3],
            hip_roll_deg: p[4],
            strafe_hip_deg: p[5],
            strafe_lean_deg: p[6],
            head_aim: clampf(p[7], 0.0, 1.0),
            chest_steady: clampf(p[8], 0.0, 1.0),
            overlap: clampf(p[9], 0.0, 1.0),
        };
    }

    /// The skeleton's pelvis and rest rotations; a new skeleton forgets the pelvis written.
    pub fn set_rig(&mut self, rig: Rig) {
        self.rig = rig;
        self.pelvis = Pelvis::default();
    }

    /// This figure's own -1..1 number `k`, scaled by the variation (0 when off).
    fn own(&self, k: u64) -> f64 {
        roll_of(self.shape.seed, k) * self.shape.variation
    }

    /// Lean, side, lag, fold, shrug, twist, weight, clock, stride and strafe, as the script names them.
    pub fn state(&self) -> [f64; 10] {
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
            self.strafe[0],
        ]
    }

    /// `GSHumanoidSecondary.step`.
    pub fn step(&mut self, delta: f64, m: &Motion) {
        let t = self.tune;
        let dt = if delta < MAX_STEP { delta } else { MAX_STEP };
        self.elbows = 0.0;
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
            self.still = Self::rest_at(f64::from(velocity.x.hypot(velocity.z)));
            self.life.start(self.shape.seed);
        }
        // A varied figure's periods do not divide the script's wrap, so it wraps where no one looks.
        let wrap = if self.shape.variation > 0.0 {
            86_400.0
        } else {
            t.breath_seconds * t.shift_seconds * 4.0
        };
        self.clock = (self.clock + dt) % wrap;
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
        self.still = lerpf(
            self.still,
            Self::rest_at(flat_speed),
            1.0 - (-dt / STILL_SECONDS).exp(),
        );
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
        let shape = self.shape;
        self.speed = flat_speed;
        self.held = move_toward(self.held, if m.gun { 1.0 } else { 0.0 }, dt * 3.0);
        let moving = clampf(flat_speed / t.stride_full_speed.max(0.1), 0.0, 1.0);
        // How far sideways the body travels, right positive; a backpedal's pelvis turns the other way.
        let travel = if flat_speed > 0.3 && f64::from(determinant(&m.facing.rows)).abs() > 1e-6 {
            let own = m.facing.affine_inverse().basis_xform(velocity);
            let along = f64::from(own.x) / flat_speed;
            let back = f64::from(own.z) > 0.3 * flat_speed;
            clampf(along, -1.0, 1.0) * if back { -1.0 } else { 1.0 } * moving
        } else {
            0.0
        };
        // Weight goes over the leg that is not swinging forward, a quarter step behind the stride.
        let swing = clampf(
            (self.stride - self.last_stride) / span as f64 / 6.0,
            -1.0,
            1.0,
        );
        self.last_stride = self.stride;
        let sway_to = swing * moving;
        let stride_to = self.stride * moving;
        let quick = 1.0 + 0.2 * self.own(4);
        let (breath_seconds, shift_seconds) = self.periods();
        self.jolt.sore *= (-dt / SORE_SECONDS).exp();
        let mut left = dt;
        while left > 0.0 {
            let h = left.min(SUBSTEP);
            left -= h;
            spring(&mut self.lean, lean_to, 8.0, 1.0, h);
            spring(&mut self.side, side_to, 8.0, 1.0, h);
            spring(&mut self.lag, lag_to, 10.0, 1.0, h);
            spring(&mut self.fold, fold_to, 14.0, 0.75, h);
            let shrug_to = self.brace.step(h);
            // Shoulders jerk up and sink back; on one spring they dropped as fast as they rose.
            let shrug_w = if self.jolt.deg > 0.0 && shrug_to < self.shrug[0] {
                RELEASE_W
            } else {
                12.0
            };
            spring(&mut self.shrug, shrug_to, shrug_w, 0.75, h);
            if self.life.amount > 0.0 {
                self.life.step(h, shape.seed, breath_seconds, shift_seconds);
            }
            if self.jolt.deg > 0.0 {
                spring(&mut self.jolt.back, 0.0, JOLT_W, 0.55, h);
                spring(&mut self.jolt.roll, 0.0, JOLT_W * 0.8, 0.55, h);
                spring(&mut self.jolt.yaw, 0.0, JOLT_W * 0.9, 0.55, h);
            }
            spring(&mut self.snap, 0.0, SNAP_W, 0.5, h);
            if self.arm_deg > 0.0 || self.elbow > 0.0 {
                spring(&mut self.arm_stride, stride_to, ARM_W, 0.8, h);
            }
            if shape.overlap > 0.0 || shape.strafe_hip_deg != 0.0 || shape.hip_sway_m != 0.0 {
                spring(&mut self.strafe, travel, 9.0 * quick, 0.8, h);
                spring(&mut self.follow_lean, lean_to, 6.5 * quick, 1.0, h);
                spring(&mut self.follow_side, side_to, 7.5 * quick, 0.45, h);
                spring(&mut self.nod, self.follow_lean[0], 8.0 * quick, 0.5, h);
                spring(&mut self.chest_stride, stride_to, 16.0 * quick, 0.7, h);
                spring(&mut self.sway, sway_to, 11.0 * quick, 0.8, h);
            }
        }
    }

    /// `GSHumanoidSecondary.hit`.
    pub fn hit(&mut self, strength: f64) {
        if strength.is_finite() {
            let s = clampf(strength, 0.0, 2.0) * self.throw(clampf(strength, 0.0, 2.0));
            if self.brace_deg > 0.0 {
                let deg = self.brace_deg * s;
                // A second hit while braced keeps the shoulders up; it does not drop them to wait again.
                let braced = self.brace.left > 0.0;
                self.brace = Brace {
                    wait: if braced {
                        self.brace.wait
                    } else {
                        self.brace_wait
                    },
                    left: self.brace_hold,
                    deg: if braced { deg.max(self.brace.deg) } else { deg },
                };
            } else {
                self.shrug[1] += self.tune.hit_shrug_deg * s * 12.0 * KICK;
            }
            self.snap[1] += self.snap_deg * s * SNAP_W * SNAP_KICK;
        }
    }

    /// Throws the chest for a hit of `strength`, and gives the share of the head's snap and the brace that goes with it.
    fn throw(&mut self, strength: f64) -> f64 {
        if self.jolt.deg <= 0.0 {
            return 1.0;
        }
        let (seed, j) = (self.shape.seed, &mut self.jolt);
        j.hits += 1;
        let k = 10_000 + 8 * j.hits;
        // A body already thrown gives less to the next round, or a burst reads as one hit played three times.
        let share = Life::pick(seed, k, 0.75, 1.15) / (1.0 + 0.8 * j.sore);
        j.sore += strength;
        let side = roll_of(seed, k + 1);
        let side = side.signum() * lerpf(0.4, 1.0, side.abs());
        let kick = j.deg * strength * share * JOLT_KICK * JOLT_W;
        j.back[1] += kick * Life::pick(seed, k + 2, 0.7, 1.1);
        j.roll[1] += kick * side * 0.8 * 0.55;
        j.yaw[1] += kick * side * Life::pick(seed, k + 3, 0.5, 1.1) * 0.9;
        j.uneven = side;
        share
    }

    /// Lets a standing body live: weight that settles on one leg for a while and then the other, breaths of their own
    /// depth and length, and looks aside of up to `glance_deg`. `amount` 0 (the start) is off: a sine and equal breaths.
    pub fn idle_life(&mut self, amount: f64, glance_deg: f64) {
        if amount.is_finite() && glance_deg.is_finite() {
            self.life.amount = clampf(amount, 0.0, 1.0);
            self.life.glance_deg = clampf(glance_deg, 0.0, 45.0);
        }
    }

    /// Degrees the arms of a standing figure without a gun come down from where the clip holds them out, never nearer
    /// the body than they hang; 0 (the start) is off.
    pub fn arm_rest(&mut self, deg: f64) {
        if deg.is_finite() {
            self.arm_rest = clampf(deg, 0.0, 60.0);
        }
    }

    /// Degrees a [`Self::hit`] throws the chest back and to a side of its own; 0 (the start) is off. The rounds of a
    /// burst add up, each less than the one before, and the shoulders come down slower than they went up.
    pub fn hit_jolt(&mut self, deg: f64) {
        if deg.is_finite() {
            self.jolt.deg = clampf(deg, 0.0, 40.0);
        }
    }

    /// Seconds a breath and a weight shift of this figure take.
    fn periods(&self) -> (f64, f64) {
        (
            self.tune.breath_seconds * (1.0 + 0.2 * self.own(0)),
            self.tune.shift_seconds * (1.0 + 0.25 * self.own(1)),
        )
    }

    /// Degrees a [`Self::hit`] also snaps the head and neck back; 0 (the start) is off.
    /// Nothing below the neck moves, so a held gun stays where it is.
    pub fn head_snap(&mut self, deg: f64) {
        if deg.is_finite() {
            self.snap_deg = clampf(deg, 0.0, 60.0);
        }
    }

    /// Degrees a breath in lifts both shoulders of a figure that stands still, none on the move; 0 (the
    /// start) is off and keeps the plain sine breath. A gun carried on the chest does not follow the shoulders.
    pub fn breath_lift(&mut self, deg: f64) {
        if deg.is_finite() {
            self.lift_deg = clampf(deg, 0.0, 30.0);
        }
    }

    /// A held gun's arms against the legs, on their own spring: degrees a full stride swings the shoulders, and
    /// how far it swings the elbows' pull over their pull down. 0 and 0 (the start) is off. The gun is placed from
    /// the chest, so the elbows move and the gun does not.
    pub fn arm_swing(&mut self, deg: f64, elbow: f64) {
        if deg.is_finite() && elbow.is_finite() {
            self.arm_deg = clampf(deg, 0.0, 45.0);
            self.elbow = clampf(elbow, 0.0, 2.0);
        }
    }

    /// What the last draw swings the elbows' pull by: the support arm's back, the gun arm's forward. 0 when it drew nothing.
    pub fn elbow_swing(&self) -> f64 {
        self.elbows
    }

    /// Makes a hit's shrug a brace of its own: the shoulders rise `deg` degrees `wait` seconds after the hit
    /// and stay up for `hold`. No degrees (the start) is the single jolt at the moment of the hit.
    pub fn shrug_brace(&mut self, deg: f64, wait: f64, hold: f64) {
        if deg.is_finite() && wait.is_finite() && hold.is_finite() {
            self.brace_deg = clampf(deg, 0.0, 40.0);
            self.brace_wait = clampf(wait, 0.0, 1.0);
            self.brace_hold = clampf(hold, 0.0, 3.0);
        }
    }

    /// How much of the idle motion shows at `speed`: all of it standing, none from 1.5 m/s.
    fn rest_at(speed: f64) -> f64 {
        1.0 - clampf(speed / 1.5, 0.0, 1.0)
    }

    /// `GSHumanoidSecondary.forget`: the next step starts at rest.
    pub fn forget(&mut self) {
        self.seeded = false;
        self.lean = [0.0; 2];
        self.side = [0.0; 2];
        self.lag = [0.0; 2];
        self.fold = [0.0; 2];
        self.shrug = [0.0; 2];
        self.snap = [0.0; 2];
        self.brace = Brace::default();
        self.jolt = Jolt {
            deg: self.jolt.deg,
            hits: self.jolt.hits,
            ..Jolt::default()
        };
        self.accel = Vec3::default();
        self.yaw_rate = 0.0;
        self.fall = 0.0;
        self.strafe = [0.0; 2];
        self.follow_lean = [0.0; 2];
        self.follow_side = [0.0; 2];
        self.nod = [0.0; 2];
        self.chest_stride = [0.0; 2];
        self.arm_stride = [0.0; 2];
        self.sway = [0.0; 2];
        self.eyes = None;
        self.stride = 0.0;
        self.last_stride = 0.0;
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
        let c = self.shape;
        let w = t.amount * self.weight * clampf(fade, 0.0, 1.0);
        self.elbows = 0.0;
        if w <= 0.001 || f64::from(determinant(&to_figure.rows)).abs() < 1e-9 {
            self.rest_pelvis(pose);
            return false;
        }
        let into = basis_rotation(to_figure);
        let out = quat_inverse(into);
        let rest = Self::rest_at(speed);
        let (breath_seconds, shift_seconds) = self.periods();
        let (life, jolt) = (self.life, self.jolt);
        let alive = life.amount > 0.0;
        let size = 1.0 + 0.3 * self.own(3);
        let breaths = self.clock / breath_seconds + 0.5 * self.own(2);
        let (wave, lift) = if alive {
            let full = lungs(life.breath) * life.deep;
            let late = lungs((life.breath - LIFT_LATE).max(0.0)) * life.deep;
            let shown = lerpf(BARE_LIFT, 1.0, self.held);
            (
                2.0 * full - 1.0,
                late * self.lift_deg * size * self.still * shown,
            )
        } else if self.lift_deg > 0.0 {
            let full = lungs(breaths);
            (2.0 * full - 1.0, full * self.lift_deg * size * self.still)
        } else {
            ((TAU * breaths).sin(), 0.0)
        };
        let b = wave * t.breath_deg * size * lerpf(0.35, 1.0, rest);
        // The pelvis goes over a leg first and the chest leans after it; the sine moved both at once.
        let (shift, chest_shift) = if alive {
            (life.hips[0], life.chest[0])
        } else {
            let pendulum = (TAU * (self.clock / shift_seconds + 0.5 * self.own(7))).sin();
            (pendulum, pendulum)
        };
        let s = chest_shift * t.shift_deg * size * rest;
        let glance = life.amount * life.glance_deg * self.still;
        // Eyes on a gun's sights leave them less.
        let glance = glance * lerpf(1.0, 0.45, self.held);
        let [lean, side, lag, fold, shrug] = [
            self.lean[0],
            self.side[0],
            self.lag[0],
            self.fold[0],
            self.shrug[0],
        ];
        let snap = self.snap[0];
        // A jolt throws the chest and head back; a brace curls them in under the shoulders.
        let (chest_shrug, head_shrug) = if jolt.deg > 0.0 {
            // The jolt has thrown the chest already, and a full curl after it read as a second hit.
            (0.3, -0.25)
        } else if self.brace_deg > 0.0 {
            (0.3, -0.5)
        } else {
            (-0.5, 0.3)
        };
        // The chest and head come to the pelvis's lean after it has.
        let chest_lean = lerpf(lean, self.follow_lean[0], c.overlap);
        let chest_side = lerpf(side, self.follow_side[0], c.overlap);
        // Eyes held on the aim nod past a stop only a little.
        let nod = (self.nod[0] - lean) * c.overlap * (1.0 - 0.7 * c.head_aim);
        let moving = clampf(speed / t.stride_full_speed.max(0.1), 0.0, 1.0);
        let strafe = self.strafe[0];
        let into_strafe = strafe * c.strafe_lean_deg;
        let fwd_a =
            0.45 * chest_lean + 0.5 * fold + 0.4 * b + 1.2 * self.own(8) - 0.4 * jolt.back[0];
        let fwd_t = 0.35 * chest_lean + 0.4 * fold - b + chest_shrug * shrug - 0.6 * jolt.back[0];
        let roll_a =
            0.5 * chest_side + s + 0.45 * into_strafe + 1.5 * self.own(9) + 0.4 * jolt.roll[0];
        let roll_t = 0.3 * chest_side - 1.4 * s + 0.55 * into_strafe - 1.5 * self.own(9)
            + 0.6 * jolt.roll[0];
        self.stride = Self::stride_of(pose, thighs, into);
        let counter_stride = lerpf(self.stride * moving, self.chest_stride[0], c.overlap);
        // A held gun keeps the chest on the aim, so it takes back that share of the counter-turn too.
        let steady = c.chest_steady * self.held;
        let counter = counter_stride * t.stride_counter_deg * (1.0 - steady);
        // The pelvis: with the leading leg, into a strafe, over the standing leg. A standing figure shifts its weight.
        let size_hips = 1.0 + 0.3 * self.own(10);
        let hips_yaw =
            (-self.stride * moving * c.hip_twist_deg - strafe * c.strafe_hip_deg) * size_hips;
        let sway = (self.sway[0] + 0.8 * shift * rest) * size_hips;
        let hips_roll =
            self.sway[0] * c.hip_roll_deg * size_hips + 0.5 * shift * rest * c.hip_roll_deg;
        let pelvis = self.rig.hips >= 0 && (hips_yaw != 0.0 || hips_roll != 0.0 || sway != 0.0);
        let hips_yaw = if self.rig.hips >= 0 { hips_yaw } else { 0.0 };
        let hips_roll = if self.rig.hips >= 0 { hips_roll } else { 0.0 };
        // What the clip itself swings the chest by, which a held gun takes back.
        let clip_yaw = if steady > 0.0 && bones[1] >= 0 {
            Self::yaw_off(pose, bones[1], self.rig.chest_rest, into).clamp(-45.0, 45.0) * steady
        } else {
            0.0
        };
        let back_yaw = -0.5 * (hips_yaw + clip_yaw);
        let yaw_a = -0.6 * self.twist
            + 0.5 * lag
            + counter / 3.0
            + back_yaw
            + 1.2 * self.own(5)
            + 0.35 * jolt.yaw[0];
        let yaw_t = -0.4 * self.twist
            + 0.5 * lag
            + counter * 2.0 / 3.0
            + back_yaw
            + 1.8 * self.own(5)
            + 0.65 * jolt.yaw[0];
        let body_fwd = fwd_a + fwd_t;
        let body_roll = roll_a + roll_t - hips_roll;
        let body_yaw = yaw_a + yaw_t;
        let lead = -lag * t.head_lead;
        let gaze_yaw = -body_yaw * t.head_level * 0.5 + lead * 0.5;
        let gaze_roll = body_roll * t.head_level * 0.5;
        // The swing a steadied chest no longer gives the arms goes on at the shoulders.
        let arms = self.arm_stride[0] * self.arm_deg * self.held;
        self.elbows = self.arm_stride[0] * self.elbow * self.held * w;
        // The struck side's shoulder comes up more, and no breath fills both alike.
        let uneven = jolt.uneven * 0.3;
        let (left, right) = if alive {
            (1.0 + 0.2 * self.own(14), 1.0 - 0.2 * self.own(14))
        } else {
            (1.0, 1.0)
        };
        let shown = if self.arm_rest > 0.0 {
            shrug * lerpf(BARE_SHRUG, 1.0, self.held)
        } else {
            shrug
        };
        let up_left = shown * (1.0 + uneven) + lift * left;
        let up_right = shown * (1.0 - uneven) + lift * right;
        let turn = |x: f64, y: f64, z: f64| Vec3::new(x as f32, y as f32, z as f32);
        let turns = [
            turn(-fwd_a, yaw_a, -roll_a + hips_roll),
            turn(-fwd_t, yaw_t, -roll_t),
            turn(
                body_fwd * t.head_level * 0.55 - 0.6 * nod + 0.5 * snap,
                gaze_yaw,
                gaze_roll + 1.5 * self.own(6) + 0.15 * snap,
            ),
            turn(
                body_fwd * t.head_level * 0.45 + head_shrug * shrug - 0.4 * nod
                    + snap
                    + 1.5 * self.own(11),
                gaze_yaw,
                gaze_roll + 1.5 * self.own(6) + 0.35 * snap,
            ),
            turn(0.0, arms, -up_left - 1.5 * self.own(12)),
            turn(0.0, arms, up_right + 1.5 * self.own(13)),
        ];
        let scale = (w * PI / 180.0) as f32;
        let mut drew = false;
        // What the spine takes back, so the pelvis sways under shoulders that stay where they were.
        let mut upright = 0.0;
        if pelvis {
            let side = sway * c.hip_sway_m * w;
            let waist = |pose: &P| match bones[0] {
                b if b >= 0 => f64::from(Self::carried(pose, b, into).x),
                _ => 0.0,
            };
            // Put back to the clip's own first, so the difference is this frame's sway and roll.
            self.rest_pelvis(pose);
            let before = waist(pose);
            self.turn_pelvis(pose, turn(0.0, hips_yaw, -hips_roll), scale, side, into);
            let moved = waist(pose) - before;
            upright = Self::roll_back(pose, bones[0], bones[1], moved, into);
            drew = true;
        } else {
            self.rest_pelvis(pose);
        }
        for (k, (&bone, &by)) in bones.iter().zip(&turns).enumerate() {
            if bone < 0 {
                continue;
            }
            let mut e = scaled(by, scale);
            match k {
                0 => e.z += upright,
                1 => e.z -= upright,
                _ => {}
            }
            if k == 3 {
                e.x = (f64::from(e.x) + self.pitch * t.head_aim_share * w) as f32;
            }
            drew |= Self::turn_bone(pose, bone, e, into, out);
        }
        let hang = self.still * (1.0 - self.held) * w;
        if self.arm_rest > 0.0 && hang > 0.001 {
            drew |= self.hang_arms(pose, hang, into, out);
        }
        // Then the eyes: whatever the clip and the layer left the head turned off the facing comes back.
        if c.head_aim > 0.0 && bones[3] >= 0 {
            let off = Self::yaw_off(pose, bones[3], self.rig.head_rest, into).clamp(-60.0, 60.0);
            // A thrown chest takes the head a little way with it before the eyes come back.
            let lagging = -lag * t.head_lead * 0.5 + life.yaw[0] * glance + 0.35 * jolt.yaw[0];
            let back = (lagging - off) * c.head_aim * w;
            let neck = if bones[2] >= 0 { 0.5 } else { 0.0 };
            for (bone, part) in [(bones[2], neck), (bones[3], 1.0 - neck)] {
                if bone >= 0 {
                    let e = turn(0.0, back * part * PI / 180.0, 0.0);
                    drew |= Self::turn_bone(pose, bone, e, into, out);
                }
            }
        }
        // They hold their pitch through the stride's nod too, and come round to a new one.
        if c.head_aim > 0.0 && bones[3] >= 0 {
            // The aim's own pitch is left out, so the eyes do not trail the mouse.
            let aim = self.pitch * t.head_aim_share * w * 180.0 / PI;
            let seen = Self::lean_of(pose, bones[3], self.rig.head_rest, into) + aim;
            let held = match self.eyes {
                Some((at, mean)) if (0.0..0.5).contains(&(self.clock - at)) => {
                    lerpf(mean, seen, 1.0 - (-(self.clock - at) / EYES_SECONDS).exp())
                }
                _ => seen,
            };
            self.eyes = Some((self.clock, held));
            let back = clampf(held - seen, -EYES_SLACK_DEG, EYES_SLACK_DEG) * c.head_aim * w;
            let e = turn((life.pitch[0] * glance * w - back) * PI / 180.0, 0.0, 0.0);
            drew |= Self::turn_bone(pose, bones[3], e, into, out);
        }
        drew
    }

    /// Brings each arm the clip holds out to the side down by up to `arm_rest` degrees times `share`. It is measured on
    /// the pose as it stands, so a clip that does not key the arm cannot pile it up and an arm that hangs is left alone.
    fn hang_arms<P: Pose>(&self, pose: &mut P, share: f64, into: Quat, out: Quat) -> bool {
        let mut drew = false;
        for (k, sign) in [(0, 1.0), (1, -1.0)] {
            let (arm, elbow) = (self.rig.arms[k], self.rig.elbows[k]);
            if arm < 0 || elbow < 0 {
                continue;
            }
            let along = Self::carried(pose, elbow, into) - Self::carried(pose, arm, into);
            let (x, y, z) = (f64::from(along.x), f64::from(along.y), f64::from(along.z));
            let long = (x * x + y * y + z * z).sqrt();
            if long < 1e-4 {
                continue;
            }
            // An arm raised past the level (a wave, a reach) is meant to be there.
            let lowered = clampf(-y / long / 0.5, 0.0, 1.0);
            let aside = x.abs().atan2(-y) * 180.0 / PI - ARM_HANG_DEG;
            let down = clampf(aside, 0.0, self.arm_rest) * lowered * share;
            // Down is toward the body: about the forward axis, by the side the arm is on.
            let side = if x == 0.0 { sign } else { x.signum() };
            let e = Vec3::new(0.0, 0.0, (-side * down * PI / 180.0) as f32);
            drew |= Self::turn_bone(pose, arm, e, into, out);
        }
        drew
    }

    /// The figure-space position of `bone`'s origin as the pose stands.
    fn carried<P: Pose>(pose: &P, bone: i32, into: Quat) -> Vec3 {
        let mut at = pose.pose(bone).origin;
        let mut b = pose.parent(bone);
        while b >= 0 {
            at = pose.pose(b).origin + quat_xform(pose.rot(b), at);
            b = pose.parent(b);
        }
        quat_xform(into, at)
    }

    /// The roll (radians) that, put on the waist and taken off again at the chest, moves everything above
    /// the chest back by `shift` without tipping it: an S-bend of the spine.
    fn roll_back<P: Pose>(pose: &P, waist: i32, chest: i32, shift: f64, into: Quat) -> f32 {
        if waist < 0 || chest < 0 || shift == 0.0 {
            return 0.0;
        }
        let lever =
            f64::from(Self::carried(pose, chest, into).y - Self::carried(pose, waist, into).y);
        if lever < 0.05 {
            return 0.0;
        }
        clampf(shift / lever, -0.3, 0.3).asin() as f32
    }

    /// Turns `bone` by the figure-space euler `e` (radians); false when too small to draw.
    fn turn_bone<P: Pose>(pose: &mut P, bone: i32, e: Vec3, into: Quat, out: Quat) -> bool {
        if e.x.abs() < 1e-5 && e.y.abs() < 1e-5 && e.z.abs() < 1e-5 {
            return false;
        }
        let turned = quat_mul(quat_mul(out, from_euler(e)), into);
        let p = chain_rotation(pose, pose.parent(bone));
        let q = quat_mul(
            quat_mul(quat_mul(quat_inverse(p), turned), p),
            pose.rot(bone),
        );
        pose.set_rot(bone, quat_normalized(q));
        true
    }

    /// Degrees `bone` faces off the figure's forward, left positive, from its turn since `rest`.
    fn yaw_off<P: Pose>(pose: &P, bone: i32, rest: Quat, into: Quat) -> f64 {
        let since = quat_mul(chain_rotation(pose, bone), quat_inverse(rest));
        let turned = quat_mul(quat_mul(into, since), quat_inverse(into));
        let f = quat_xform(turned, Vec3::new(0.0, 0.0, -1.0));
        let yaw = f64::from(-f.x).atan2(f64::from(-f.z));
        if yaw.is_finite() {
            yaw * 180.0 / PI
        } else {
            0.0
        }
    }

    /// Degrees `bone` has tipped forward from upright, from its turn since `rest`.
    fn lean_of<P: Pose>(pose: &P, bone: i32, rest: Quat, into: Quat) -> f64 {
        let since = quat_mul(chain_rotation(pose, bone), quat_inverse(rest));
        let turned = quat_mul(quat_mul(into, since), quat_inverse(into));
        let up = quat_xform(turned, Vec3::new(0.0, 1.0, 0.0));
        let lean = f64::from(-up.z).atan2(f64::from(up.y));
        if lean.is_finite() {
            lean * 180.0 / PI
        } else {
            0.0
        }
    }

    /// The pelvis's own pose this step: what the clip left, or what was under the last write.
    fn pelvis_base<P: Pose>(&self, pose: &P) -> (Quat, Vec3) {
        let now = (pose.rot(self.rig.hips), pose.pose(self.rig.hips).origin);
        match self.pelvis.wrote {
            Some((q, p)) => (
                if close_q(q, now.0) {
                    self.pelvis.base.0
                } else {
                    now.0
                },
                if (p - now.1).length() < 1e-5 {
                    self.pelvis.base.1
                } else {
                    now.1
                },
            ),
            None => now,
        }
    }

    /// Turns the pelvis by `e` (degrees before `scale`) and shifts it `side` metres to the right.
    fn turn_pelvis<P: Pose>(&mut self, pose: &mut P, e: Vec3, scale: f32, side: f64, into: Quat) {
        let hips = self.rig.hips;
        let (rot, pos) = self.pelvis_base(pose);
        pose.set_rot(hips, rot);
        pose.set_pos(hips, pos);
        let out = quat_inverse(into);
        Self::turn_bone(pose, hips, scaled(e, scale), into, out);
        let p = chain_rotation(pose, pose.parent(hips));
        let shift = quat_xform(
            quat_inverse(p),
            quat_xform(out, Vec3::new(side as f32, 0.0, 0.0)),
        );
        let moved = pos + shift;
        pose.set_pos(hips, moved);
        self.pelvis = Pelvis {
            wrote: Some((pose.rot(hips), moved)),
            base: (rot, pos),
        };
    }

    /// Puts an unkeyed pelvis back where the layer found it.
    fn rest_pelvis<P: Pose>(&mut self, pose: &mut P) {
        if self.rig.hips < 0 || self.pelvis.wrote.is_none() {
            return;
        }
        let (rot, pos) = self.pelvis_base(pose);
        pose.set_rot(self.rig.hips, rot);
        pose.set_pos(self.rig.hips, pos);
        self.pelvis = Pelvis::default();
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

    #[test]
    fn a_head_hit_snaps_near_its_degrees_and_settles() {
        let mut s = tuned();
        s.step(1.0 / 60.0, &standing(Vec3::default()));
        s.head_snap(20.0);
        s.hit(1.0);
        let mut peak = 0.0_f64;
        for _ in 0..90 {
            s.step(1.0 / 60.0, &standing(Vec3::default()));
            peak = peak.max(s.snap[0]);
        }
        assert!(peak > 14.0 && peak < 22.0, "peak {peak}");
        assert!(s.snap[0].abs() < 0.5, "left {}", s.snap[0]);
    }

    /// The shrug, degrees, at every 60th of a second after hits at the frames in `hits`.
    fn braced(hits: &[usize]) -> Vec<f64> {
        let mut s = tuned();
        s.shrug_brace(7.0, 0.15, 0.3);
        s.step(1.0 / 60.0, &standing(Vec3::default()));
        (0..120)
            .map(|k| {
                if hits.contains(&k) {
                    s.hit(1.0);
                }
                s.step(1.0 / 60.0, &standing(Vec3::default()));
                s.shrug[0]
            })
            .collect()
    }

    /// A figure that lives, seed `seed`, standing.
    fn alive(seed: f64) -> Secondary {
        let mut s = tuned();
        let mut shape = [0.0; SHAPE_PARAMS];
        shape[0] = 1.0;
        shape[1] = seed;
        s.shape(&shape);
        s.idle_life(1.0, 10.0);
        s
    }

    #[test]
    fn a_living_stand_repeats_no_stance_and_no_breath() {
        let mut s = alive(3.0);
        let (mut stances, mut deeps) = (Vec::new(), Vec::new());
        let mut jump = 0.0_f64;
        let mut last: Option<f64> = None;
        for _ in 0..60 * 60 {
            s.step(1.0 / 60.0, &standing(Vec3::default()));
            if stances.last() != Some(&s.life.stance) {
                stances.push(s.life.stance);
            }
            if deeps.last() != Some(&s.life.deep) {
                deeps.push(s.life.deep);
            }
            let full = lungs(s.life.breath) * s.life.deep + s.life.hips[0];
            jump = jump.max(last.map_or(0.0, |l: f64| (full - l).abs()));
            last = Some(full);
        }
        assert!(stances.len() > 5, "{stances:?}");
        assert!(stances.iter().any(|x| *x > 0.0) && stances.iter().any(|x| *x < 0.0));
        assert!(deeps.len() > 6, "{deeps:?}");
        assert!(jump < 0.1, "a jump of {jump}");
        let mut again = alive(3.0);
        for _ in 0..60 * 60 {
            again.step(1.0 / 60.0, &standing(Vec3::default()));
        }
        assert_eq!(again.life.hips, s.life.hips);
    }

    #[test]
    fn a_burst_throws_less_each_time_and_never_the_same_way() {
        let mut s = alive(5.0);
        s.hit_jolt(9.0);
        s.step(1.0 / 60.0, &standing(Vec3::default()));
        let mut kicks = Vec::new();
        for k in 0..120 {
            if k % 15 == 0 && k < 60 {
                let before = s.jolt.yaw[1];
                s.hit(1.0);
                kicks.push(s.jolt.yaw[1] - before);
            }
            let was = s.jolt.back[0];
            s.step(1.0 / 60.0, &standing(Vec3::default()));
            assert!((s.jolt.back[0] - was).abs() < 5.0, "thrown in one frame");
        }
        for (k, a) in kicks.iter().enumerate() {
            assert!(kicks[k + 1..].iter().all(|b| (a - b).abs() > 0.1));
        }
        assert!(kicks[3].abs() < kicks[0].abs(), "{kicks:?}");
        for _ in 0..90 {
            s.step(1.0 / 60.0, &standing(Vec3::default()));
        }
        assert!(s.jolt.back[0].abs() < 0.3 && s.jolt.yaw[0].abs() < 0.3);
    }

    #[test]
    fn a_braced_shrug_comes_after_the_jolt_holds_and_settles() {
        let up = braced(&[0]);
        let peak = up.iter().copied().fold(0.0, f64::max);
        assert!(up[7].abs() < 0.01, "early {}", up[7]);
        assert!(peak > 0.85 * 7.0 && peak < 1.1 * 7.0, "peak {peak}");
        let held = up.iter().filter(|&&d| d > 0.5 * peak).count();
        assert!(held >= 15, "held {held} frames");
        assert!(up[70].abs() < 0.5, "left {}", up[70]);
    }

    #[test]
    fn hits_in_a_row_keep_the_shoulders_up() {
        let up = braced(&[0, 12, 24, 36]);
        let least = up[24..50].iter().copied().fold(f64::MAX, f64::min);
        assert!(least > 0.6 * 7.0, "dropped to {least}");
    }

    #[test]
    fn lungs_fill_faster_than_they_empty_and_rest() {
        assert!(lungs(0.0) < 1e-9 && lungs(0.9) < 1e-9 && lungs(-0.05) < 1e-9);
        assert!((lungs(0.4) - 1.0).abs() < 1e-9);
        assert!(lungs(0.2) > 0.49 && lungs(0.7) < 0.35);
    }
}

#[cfg(test)]
mod shape_tests {
    use super::*;

    const HIPS: i32 = 1;
    const HEAD: i32 = 5;
    const BONES: [i32; 6] = [2, 3, 4, 5, -1, -1];
    const THIGHS: [i32; 2] = [6, 7];

    /// Body, Hips, Abdomen, Torso, Neck, Head, then two thighs off Body; all rest at identity but
    /// the thighs, which point down.
    #[derive(Clone)]
    struct Rig8 {
        rot: [Quat; 8],
        pos: [Vec3; 8],
    }

    impl Rig8 {
        fn new() -> Self {
            Self {
                rot: [[0.0, 0.0, 0.0, 1.0]; 8],
                pos: [Vec3::default(); 8],
            }
        }
    }

    impl Pose for Rig8 {
        fn parent(&self, bone: i32) -> i32 {
            [-1, 0, 1, 2, 3, 4, 0, 0][bone as usize]
        }
        fn pose(&self, bone: i32) -> Xform {
            let mut x = Xform::IDENTITY;
            x.origin = self.pos[bone as usize];
            x
        }
        fn rot(&self, bone: i32) -> Quat {
            self.rot[bone as usize]
        }
        fn set_rot(&mut self, bone: i32, q: Quat) {
            self.rot[bone as usize] = q;
        }
        fn set_pos(&mut self, bone: i32, v: Vec3) {
            self.pos[bone as usize] = v;
        }
    }

    #[test]
    fn an_empty_arm_comes_down_to_a_hang_and_no_further() {
        let mut s = Secondary::default();
        s.set_rig(Rig {
            arms: [4, -1],
            elbows: [5, -1],
            ..Rig::default()
        });
        let aside = |rig: &Rig8| {
            let v = Secondary::carried(rig, 5, [0.0, 0.0, 0.0, 1.0])
                - Secondary::carried(rig, 4, [0.0, 0.0, 0.0, 1.0]);
            f64::from(v.x).atan2(f64::from(-v.y)) * 180.0 / PI
        };
        let level = [0.0, 0.0, 0.0, 1.0];
        for (out_deg, share, want) in [
            (45.0_f64, 1.0, 25.0),
            (-45.0, 1.0, -25.0),
            (25.0, 1.0, ARM_HANG_DEG),
            (8.0, 1.0, 8.0),
            (45.0, 0.0, 45.0),
            (150.0, 1.0, 150.0),
        ] {
            let mut rig = Rig8::new();
            rig.rot = [level; 8];
            let a = out_deg * PI / 180.0;
            rig.pos[5] = Vec3::new(0.3 * a.sin() as f32, -0.3 * a.cos() as f32, 0.0);
            s.arm_rest(20.0);
            s.hang_arms(&mut rig, share, level, level);
            let got = aside(&rig);
            assert!((got - want).abs() < 0.1, "{out_deg} at {share}: {got}");
        }
    }

    fn yaw_about(deg: f64) -> Quat {
        let half = deg * PI / 360.0;
        [0.0, half.sin() as f32, 0.0, half.cos() as f32]
    }

    fn figure(shape: [f64; SHAPE_PARAMS], gun: bool) -> Secondary {
        let mut s = Secondary::default();
        s.tune(&[
            1.0, 3.8, 0.0, 7.5, 0.0, 0.0, 0.0, 9.0, 0.0, 0.0, 9.0, 0.5, 0.0, 10.0, 0.0, 0.0, 0.0,
            0.8, 0.0, 4.0, 0.0,
        ]);
        s.shape(&shape);
        s.set_rig(Rig {
            hips: HIPS,
            ..Rig::default()
        });
        for _ in 0..120 {
            s.step(1.0 / 60.0, &motion(Vec3::default(), gun));
        }
        s
    }

    fn motion(velocity: Vec3, gun: bool) -> Motion {
        Motion {
            velocity,
            facing: Xform::IDENTITY,
            on_floor: true,
            crouch: 0.0,
            pitch: 0.0,
            gun,
            sprint: 0.0,
            active: true,
        }
    }

    fn draw(s: &mut Secondary, pose: &mut Rig8, speed: f64) -> bool {
        s.apply(pose, &BONES, THIGHS, &Xform::IDENTITY, speed, 1.0)
    }

    #[test]
    fn a_breath_lifts_the_shoulder_only_when_asked() {
        let travel = |deg: f64| {
            let mut s = figure([0.0; SHAPE_PARAMS], true);
            s.breath_lift(deg);
            let (mut low, mut high) = (f64::MAX, f64::MIN);
            for _ in 0..300 {
                s.step(1.0 / 60.0, &motion(Vec3::default(), true));
                let mut pose = Rig8::new();
                s.apply(
                    &mut pose,
                    &[-1, -1, -1, -1, -1, HEAD],
                    THIGHS,
                    &Xform::IDENTITY,
                    0.0,
                    1.0,
                );
                let roll = 2.0 * f64::from(pose.rot[HEAD as usize][2]).asin() * 180.0 / PI;
                low = low.min(roll);
                high = high.max(roll);
            }
            high - low
        };
        assert!(travel(0.0) < 0.01, "{}", travel(0.0));
        assert!((travel(8.0) - 8.0).abs() < 0.1, "{}", travel(8.0));
    }

    #[test]
    fn a_held_gun_runner_swings_the_shoulders_only_when_asked() {
        // The shoulder bone's yaw over a run with the left thigh forward, then back.
        let swing = |deg: f64, gun: bool, forward: f64| {
            let mut s = figure([0.0; SHAPE_PARAMS], gun);
            s.arm_swing(deg, deg / 40.0);
            let mut pose = Rig8::new();
            for _ in 0..120 {
                s.stride = forward;
                s.step(1.0 / 60.0, &motion(Vec3::new(0.0, 0.0, -6.0), gun));
                pose = Rig8::new();
                s.apply(
                    &mut pose,
                    &[-1, -1, -1, -1, HEAD, -1],
                    THIGHS,
                    &Xform::IDENTITY,
                    6.0,
                    1.0,
                );
            }
            (s.elbow_swing(), pose)
        };
        let yaw_of = |r: (f64, Rig8)| yaw(&r.1, HEAD);
        let off = yaw_of(swing(0.0, true, 1.0));
        let on = yaw_of(swing(20.0, true, 1.0));
        assert!((on - off).abs() > 5.0, "{off} {on}");
        let free = yaw_of(swing(20.0, false, 1.0)) - yaw_of(swing(0.0, false, 1.0));
        assert!(free.abs() < 0.01, "no gun held: {free}");
        assert_eq!(swing(0.0, true, 1.0).0, 0.0);
        let (ahead, behind) = (swing(20.0, true, 1.0).0, swing(20.0, true, -1.0).0);
        assert!(ahead * behind < 0.0, "{ahead} {behind}");
        assert_eq!(swing(20.0, false, 1.0).0, 0.0);
    }

    #[test]
    fn a_nonsense_arm_swing_is_ignored() {
        let mut s = figure([0.0; SHAPE_PARAMS], true);
        s.arm_swing(12.0, 0.5);
        s.arm_swing(f64::NAN, 1.0);
        s.arm_swing(1.0, f64::INFINITY);
        assert_eq!((s.arm_deg, s.elbow), (12.0, 0.5));
        s.arm_swing(400.0, 40.0);
        assert_eq!((s.arm_deg, s.elbow), (45.0, 2.0));
    }

    #[test]
    fn a_walk_lets_the_breath_down_without_a_pop() {
        let mut s = figure([0.0; SHAPE_PARAMS], true);
        s.breath_lift(14.0);
        let roll = |s: &mut Secondary, speed: f32| {
            s.step(1.0 / 60.0, &motion(Vec3::new(0.0, 0.0, -speed), true));
            let mut pose = Rig8::new();
            s.apply(
                &mut pose,
                &[-1, -1, -1, -1, -1, HEAD],
                THIGHS,
                &Xform::IDENTITY,
                f64::from(speed),
                1.0,
            );
            2.0 * f64::from(pose.rot[HEAD as usize][2]).asin() * 180.0 / PI
        };
        let mut up = 0.0;
        for _ in 0..600 {
            up = roll(&mut s, 0.0);
            if up > 13.5 {
                break;
            }
        }
        assert!(up > 13.5, "{up}");
        for _ in 0..120 {
            let now = roll(&mut s, 2.0);
            assert!((now - up).abs() < 1.5, "{up} to {now} in a frame");
            up = now;
        }
        assert!(up.abs() < 0.1, "still {up} on the move");
    }

    fn yaw(pose: &Rig8, bone: i32) -> f64 {
        Secondary::yaw_off(pose, bone, [0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 0.0, 1.0])
    }

    #[test]
    fn the_head_comes_back_to_the_facing_and_a_held_gun_steadies_the_chest() {
        let mut shape = [0.0; SHAPE_PARAMS];
        shape[7] = 1.0;
        shape[8] = 0.5;
        let mut s = figure(shape, true);
        let mut pose = Rig8::new();
        pose.rot[3] = yaw_about(20.0);
        assert!(draw(&mut s, &mut pose, 0.0));
        assert!((yaw(&pose, 3) - 10.0).abs() < 0.1, "{}", yaw(&pose, 3));
        assert!(yaw(&pose, HEAD).abs() < 0.1, "{}", yaw(&pose, HEAD));
        let mut s = figure(shape, false);
        let mut pose = Rig8::new();
        pose.rot[3] = yaw_about(20.0);
        draw(&mut s, &mut pose, 0.0);
        assert!(
            (yaw(&pose, 3) - 20.0).abs() < 0.1,
            "unarmed keeps its swing"
        );
    }

    #[test]
    fn a_strafe_turns_the_pelvis_under_a_chest_on_aim_and_never_piles_up() {
        let mut shape = [0.0; SHAPE_PARAMS];
        shape[5] = 10.0;
        let mut s = figure(shape, true);
        let right = Vec3::new(5.0, 0.0, 0.0);
        for _ in 0..240 {
            s.step(1.0 / 60.0, &motion(right, true));
        }
        // An unkeyed pelvis keeps what was written: the same pose drawn again must not turn it further.
        let mut pose = Rig8::new();
        draw(&mut s, &mut pose, 5.0);
        let (hips, chest) = (yaw(&pose, HIPS), yaw(&pose, 3));
        assert!(
            (hips + 10.0).abs() < 0.2,
            "moving right turns it right: {hips}"
        );
        assert!(chest.abs() < 0.2, "chest {chest}");
        for bone in BONES.iter().filter(|b| **b >= 0) {
            pose.rot[*bone as usize] = [0.0, 0.0, 0.0, 1.0];
        }
        draw(&mut s, &mut pose, 5.0);
        assert!((yaw(&pose, HIPS) - hips).abs() < 0.01, "piled up");
        s.tune(&[0.0; 21]);
        draw(&mut s, &mut pose, 5.0);
        assert!(yaw(&pose, HIPS).abs() < 0.01, "off puts the pelvis back");
    }

    #[test]
    fn the_head_holds_its_pitch_through_a_nod_and_follows_a_new_one() {
        let mut shape = [0.0; SHAPE_PARAMS];
        shape[7] = 1.0;
        let mut s = figure(shape, true);
        let tipped = |deg: f64| {
            let half = -deg * PI / 360.0;
            [half.sin() as f32, 0.0, 0.0, half.cos() as f32]
        };
        let lean = |pose: &Rig8| {
            let none = [0.0, 0.0, 0.0, 1.0];
            Secondary::lean_of(pose, HEAD, none, none)
        };
        let frame = |s: &mut Secondary, deg: f64| {
            s.step(1.0 / 60.0, &motion(Vec3::default(), true));
            let mut pose = Rig8::new();
            pose.rot[HEAD as usize] = tipped(deg);
            draw(s, &mut pose, 0.0);
            lean(&pose)
        };
        let (mut low, mut high) = (f64::MAX, f64::MIN);
        for i in 0..180 {
            let drawn = frame(&mut s, 3.0 * (TAU * 3.0 * f64::from(i) / 60.0).sin());
            if i >= 120 {
                (low, high) = (low.min(drawn), high.max(drawn));
            }
        }
        assert!(high - low < 1.5, "6 degrees of nod drawn as {}", high - low);
        let mut drawn = 0.0;
        for _ in 0..180 {
            drawn = frame(&mut s, 7.0);
        }
        assert!((drawn - 7.0).abs() < 0.1, "a held pitch is kept: {drawn}");
    }

    #[test]
    fn the_pelvis_sways_under_shoulders_that_stay_put() {
        let mut shape = [0.0; SHAPE_PARAMS];
        shape[3] = 0.05;
        let mut s = figure(shape, true);
        let mut pose = Rig8::new();
        for b in [3, 4, 5] {
            pose.pos[b] = Vec3::new(0.0, 0.25, 0.0);
        }
        for _ in 0..60 {
            s.step(1.0 / 60.0, &motion(Vec3::new(1.0, 0.0, 0.0), true));
        }
        let mut before = pose.clone();
        draw(&mut s, &mut pose, 1.0);
        let neck = |p: &Rig8| {
            let mut at = Vec3::default();
            let mut b = 4;
            while b >= 0 {
                at = p.pose(b).origin + quat_xform(p.rot(b), at);
                b = p.parent(b);
            }
            at
        };
        let moved = pose.pos[HIPS as usize].x.abs();
        assert!(moved > 0.005, "no sway: {moved}");
        before.pos[HIPS as usize].y = pose.pos[HIPS as usize].y;
        let drift = (neck(&pose) - neck(&before)).x.abs();
        assert!(drift < moved * 0.1, "neck drifted {drift} of {moved}");
    }

    #[test]
    fn two_seeds_stand_apart_and_none_is_the_old_figure() {
        let mut shape = [0.0; SHAPE_PARAMS];
        let pose_of = |shape| {
            let mut s = figure(shape, true);
            let mut pose = Rig8::new();
            draw(&mut s, &mut pose, 0.0);
            chain_rotation(&pose, HEAD)
        };
        let plain = pose_of(shape);
        assert!(plain[3].abs() > 0.99999, "{plain:?}");
        shape[0] = 1.0;
        shape[1] = 3.0;
        let a = pose_of(shape);
        shape[1] = 4.0;
        let b = pose_of(shape);
        assert!(!close_q(a, b), "{a:?} {b:?}");
    }
}
