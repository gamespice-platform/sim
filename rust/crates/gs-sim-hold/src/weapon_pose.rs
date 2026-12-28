//! The view model's weapon pose: `AwWeaponPose.advance`, `offset`, `kick_carry`
//! and `scope_offset` of fc-weapons, to the bit. The script keeps the state and
//! stays the fallback; it hands over one row a frame (`State` then `Posture`).

use gs_sim_audio::{StepTun, stride_length};
use std::f64::consts::{PI, TAU};

use gs_sim_math::{Vec3, Xform, clampf, lerp_f32, maxf, minf};

use crate::weapon_pose_row::{Posture, State, Tunables};
use crate::{Basis, IDENTITY, Key, basis_mul, deg_to_rad, euler_yxz, fposmod, sample_field};

/// The aimed sight's distance from the eye under which positional motion shrinks with it.
const SIGHT_REACH: f64 = 0.5;
/// `AwReadyHold.EASE_RATE`.
const READY_RATE: f64 = 3.0;
const BREATH_HZ: f64 = 0.23;
const BREATH_HIP_DEGREES: f64 = 0.7;
const BREATH_HIP_REACH: f64 = 0.004;

pub(crate) fn lerpf(a: f64, b: f64, w: f64) -> f64 {
    a + (b - a) * w
}

pub(crate) fn move_toward(from: f64, to: f64, by: f64) -> f64 {
    if (to - from).abs() <= by {
        to
    } else {
        from + (if to - from < 0.0 { -1.0 } else { 1.0 }) * by
    }
}

pub(crate) fn smoothing(step: f64, rate: f64) -> f64 {
    1.0 - (-maxf(0.0, rate) * step).exp()
}

pub(crate) fn ease(w: f64) -> f64 {
    let w = clampf(w, 0.0, 1.0);
    w * w * (3.0 - 2.0 * w)
}

/// A critically damped spring over `t`; the script returns it in a `Vector2`,
/// so both halves are rounded to f32.
pub(crate) fn critical(x: f64, v: f64, omega: f64, t: f64) -> (f64, f64) {
    let decay = (-omega * t).exp();
    let c = v + omega * x;
    (
        f64::from(((x + c * t) * decay) as f32),
        f64::from(((v - omega * c * t) * decay) as f32),
    )
}

/// `x += by` on a vector component: added in f64, stored as f32.
fn bump(x: &mut f32, by: f64) {
    *x = (f64::from(*x) + by) as f32;
}

fn turn(basis: Basis) -> Xform {
    Xform {
        rows: basis,
        origin: Vec3::default(),
    }
}

/// How the holder moved this frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Motion {
    pub look_x: f32,
    pub look_y: f32,
    pub speed: f64,
    pub on_floor: bool,
    pub crouched: bool,
    pub strafe: f64,
    /// Where the holder's own footsteps are, when something is sounding them.
    pub feet: Option<Feet>,
}

/// The holder's footsteps this physics frame: how far into the stride, and the tuning they sound by.
#[derive(Clone, Copy, Debug, Default)]
pub struct Feet {
    pub fraction: f64,
    pub tun: StepTun,
}

/// The tuning and the authored key tables of one weapon's pose.
#[derive(Clone, Debug, Default)]
pub struct WeaponPose {
    /// Where the eye is along the view's z, in the pose's space; 0 leaves every move as it is.
    pub sight_eye: f64,
    pub tunables: Tunables,
    pub draw: Vec<Key>,
    pub holster: Vec<Key>,
    pub inspect: Vec<Key>,
    pub reload: Vec<Key>,
    pub windup: Vec<Key>,
    pub action: Vec<Key>,
}

/// The most the drawn kick moves a gun held at the sight, degrees and metres: the camera's recoil moves the aim, so the
/// sight picture only nudges and never leaves the screen (a scope's eyepiece sits centimetres from the eye).
const ADS_KICK_PITCH: f64 = 1.2;
const ADS_KICK_YAW: f64 = 0.6;
const ADS_KICK_ROLL: f64 = 1.5;
const ADS_KICK_BACK: f64 = 0.008;
/// How fast the bob is drawn onto the footsteps, per second.
const FEET_PULL: f64 = 8.0;

/// `value` at the hip; aimed, eased towards `most` without a hard stop.
fn aimed_ease(value: f64, most: f64, aim: f64) -> f64 {
    lerpf(value, value / (1.0 + value.abs() / most), aim)
}

impl WeaponPose {
    /// `AwWeaponPose.advance`.
    pub fn advance(&self, s: &mut State, p: &Posture, delta: f64, m: &Motion) {
        if !delta.is_finite() || delta <= 0.0 {
            return;
        }
        let t = &self.tunables;
        let step = minf(delta, 0.1);
        s.breath_time = fposmod(s.breath_time + step, 1000.0);
        self.advance_sway(s, p, step, m);
        let lateral = if m.on_floor { m.strafe } else { 0.0 };
        let side = clampf(
            if lateral.is_finite() { lateral } else { 0.0 },
            -1.0e3,
            1.0e3,
        );
        let target = clampf(side / maxf(0.1, t.strafe_reference), -1.0, 1.0);
        let rate = t.strafe_response * maxf(0.1, p.response);
        s.strafe = lerpf(s.strafe, target, smoothing(step, rate));
        self.advance_bob(s, p, step, m);
        self.advance_kick(s, p, step);
        s.landing = move_toward(
            s.landing,
            0.0,
            s.landing * t.landing_response * step + 0.0005,
        );
        if s.action < 1.0 {
            s.action = minf(1.0, s.action + step / maxf(0.05, p.action_seconds));
        }
        self.advance_inspect(s, p, step);
        self.advance_windup(s, p, step);
        s.charge = if s.charge > p.charge_target {
            lerpf(s.charge, p.charge_target, smoothing(step, t.charge_release))
        } else {
            p.charge_target
        };
        s.ready_w += (p.deploy - s.ready_w) * smoothing(step, READY_RATE);
        if p.strain > 0.0 {
            s.strain_time = fposmod(s.strain_time + step * (1.0 + p.strain), TAU * 100.0);
        }
    }

    fn advance_sway(&self, s: &mut State, p: &Posture, step: f64, m: &Motion) {
        let t = &self.tunables;
        let reference = maxf(1.0, t.sway_reference);
        let rate = |look: f32| {
            let r = (f64::from(look) / step / reference) as f32;
            f64::from(clampf(f64::from(r), -1.0, 1.0) as f32)
        };
        let (x, y) = (rate(m.look_x), rate(m.look_y));
        let scale = t.sway_amount * maxf(0.1, p.weight) * maxf(0.0, p.feel);
        let follow = smoothing(step, t.sway_response);
        let to =
            |from: f64, target: f64| f64::from(lerp_f32(from as f32, target as f32, follow as f32));
        s.sway_x = to(s.sway_x, x * scale);
        s.sway_y = to(s.sway_y, -y * scale);
        let roll = x * t.sway_roll * maxf(0.1, p.weight) * maxf(0.0, p.feel);
        s.roll = lerpf(s.roll, roll, follow);
    }

    fn advance_bob(&self, s: &mut State, p: &Posture, step: f64, m: &Motion) {
        let t = &self.tunables;
        let ground = if m.speed.is_finite() {
            maxf(0.0, m.speed)
        } else {
            0.0
        };
        let mut target = 0.0;
        if m.on_floor {
            let share = clampf(ground / maxf(0.1, t.bob_reference), 0.0, 1.0);
            target = share.powf(maxf(0.05, t.bob_walk_curve));
            if m.crouched {
                target *= 0.45;
            }
        }
        s.bob_amount = lerpf(s.bob_amount, target, smoothing(step, t.bob_response));
        let run = clampf(p.sprint * s.bob_amount, 0.0, 1.0);
        s.run_shown = maxf(run, s.run_shown - step * 3.5);
        // `bob_distance` counts footfalls: a whole number is a foot landing, and two are one side to side.
        if m.on_floor && ground > 0.0 {
            let tun = m.feet.map_or_else(StepTun::default, |f| f.tun);
            s.bob_distance += ground * step / stride_length(&tun, ground);
            if let Some(feet) = m.feet {
                let off = fposmod(feet.fraction - s.bob_distance + 0.5, 1.0) - 0.5;
                s.bob_distance += off * smoothing(step, FEET_PULL);
            }
        } else if s.bob_amount < 0.001 {
            // Standing still: the next step starts a whole stride away, as the footsteps do.
            s.bob_distance = s.bob_distance.floor();
        }
        s.bob_distance = fposmod(s.bob_distance, 1000.0);
    }

    fn omega(&self, p: &Posture) -> f64 {
        let t = &self.tunables;
        let mut rate = 1.0;
        if p.fire_interval > 0.0 {
            rate = clampf(
                t.kick_rate_ref / p.fire_interval,
                1.0,
                maxf(1.0, t.kick_rate_max),
            );
        }
        maxf(1.0, t.kick_response) * rate / clampf(p.weight, 0.5, 4.0).sqrt()
    }

    fn advance_kick(&self, s: &mut State, p: &Posture, step: f64) {
        let omega = self.omega(p);
        (s.kick, s.kick_v) = critical(s.kick, s.kick_v, omega * 1.3, step);
        let axis = |x: &mut f32, v: &mut f32| {
            let (nx, nv) = critical(f64::from(*x), f64::from(*v), omega, step);
            *x = clampf(nx, -45.0, 45.0) as f32;
            *v = nv as f32;
        };
        axis(&mut s.kick_rot.x, &mut s.kick_rot_v.x);
        axis(&mut s.kick_rot.y, &mut s.kick_rot_v.y);
        axis(&mut s.kick_rot.z, &mut s.kick_rot_v.z);
        (s.extra_back, s.extra_back_v) = critical(s.extra_back, s.extra_back_v, omega * 1.3, step);
        (s.extra_pitch, s.extra_pitch_v) = critical(s.extra_pitch, s.extra_pitch_v, omega, step);
        s.extra_pitch = clampf(s.extra_pitch, -20.0, 20.0);
        s.extra_back = clampf(s.extra_back, -0.2, 0.2);
        s.kick = clampf(s.kick, -0.5, 0.5);
        let most = self.tunables.kick_max;
        if most > 0.0 {
            if f64::from(s.kick_rot.x) > most {
                s.kick_rot.x = most as f32;
                s.kick_rot_v.x = minf(f64::from(s.kick_rot_v.x), 0.0) as f32;
            }
            let room = maxf(0.0, most - maxf(0.0, f64::from(s.kick_rot.x)));
            if s.extra_pitch > room {
                s.extra_pitch = room;
                s.extra_pitch_v = minf(s.extra_pitch_v, 0.0);
            }
        }
    }

    fn advance_inspect(&self, s: &mut State, p: &Posture, step: f64) {
        if s.inspect >= 1.0 {
            return;
        }
        let t = &self.tunables;
        let at_rest = p.deploy >= 1.0
            && p.reload <= 0.0
            && p.aim <= 0.0
            && p.sprint <= 0.05
            && s.action >= 1.0;
        if s.inspect_weight >= 1.0 && !at_rest {
            s.inspect = maxf(s.inspect, 0.0);
            s.inspect_weight = minf(s.inspect_weight, 0.999);
        }
        if s.inspect_weight >= 1.0 {
            s.inspect = minf(1.0, s.inspect + step / maxf(0.1, t.inspect_seconds));
        } else {
            let by = step / maxf(0.01, t.inspect_cancel_seconds);
            s.inspect_weight = maxf(0.0, s.inspect_weight - by);
            if s.inspect_weight <= 0.0 {
                s.inspect = 1.0;
            }
        }
        if s.inspect >= 1.0 {
            s.inspect_weight = 0.0;
        }
    }

    fn advance_windup(&self, s: &mut State, p: &Posture, step: f64) {
        let t = &self.tunables;
        if p.windup_target >= 0.0 {
            s.windup_w = move_toward(s.windup_w, 1.0, step / maxf(0.01, t.windup_in_seconds));
            s.windup_f = lerpf(s.windup_f, p.windup_target, smoothing(step, 20.0));
            s.windup_hold = t.windup_hold_seconds;
        } else if s.windup_hold > 0.0 {
            s.windup_hold -= step;
        } else {
            s.windup_w = move_toward(s.windup_w, 0.0, step / maxf(0.01, t.windup_out_seconds));
            if s.windup_w <= 0.0 {
                s.windup_f = 0.0;
            }
        }
    }

    fn bob_offset(&self, s: &State, p: &Posture) -> Vec3 {
        if s.bob_amount <= 0.0001 {
            return Vec3::default();
        }
        let t = &self.tunables;
        let phase = s.bob_distance * PI;
        let mut scale = t.bob_amount * s.bob_amount * maxf(0.1, p.weight) * maxf(0.0, p.feel);
        scale *= lerpf(1.0, t.sprint_bob, p.sprint * (1.0 - p.aim));
        let q = phase.sin();
        Vec3::new(
            (phase.sin() * scale * t.bob_lateral) as f32,
            (q * q * scale - scale * 0.5) as f32,
            0.0,
        )
    }

    fn sum_keys(&self, s: &State, p: &Posture) -> (Vec3, Vec3) {
        let deploy = if p.holstering && self.holster.len() >= 2 {
            &self.holster
        } else {
            &self.draw
        };
        let shown = ease(s.windup_w);
        let wound = lerpf(
            self.tunables.windup_start,
            1.0,
            clampf(s.windup_f, 0.0, 1.0),
        );
        let sum = |rot: bool| {
            let mut v = Vec3::default();
            if 1.0 - p.deploy > 0.0 {
                v = v + sample_field(deploy, p.deploy, rot);
            }
            if p.reload > 0.0 {
                v = v + sample_field(&self.reload, p.reload, rot);
            }
            if s.action < 1.0 {
                v = v + sample_field(&self.action, s.action, rot);
            }
            if s.inspect < 1.0 {
                v = v + sample_field(&self.inspect, s.inspect, rot).scale(ease(s.inspect_weight));
            }
            if shown > 0.0 {
                v = v + sample_field(&self.windup, wound, rot).scale(shown);
            }
            v
        };
        (sum(false), sum(true))
    }

    /// `AwWeaponPose.offset`: where the gun sits this frame, `kicked` or not.
    pub fn offset(&self, s: &State, p: &Posture, kicked: bool) -> Xform {
        let t = &self.tunables;
        let kf = if kicked { 1.0 } else { 0.0 };
        let hip = 1.0 - p.aim;
        let gun_aim = lerpf(1.0, clampf(p.aim_sway_scale, 0.0, 1.0), p.aim);
        let steady = (1.0 - p.aim * clampf(p.aim_steadiness, 0.0, 1.0)) * gun_aim;
        let carried = maxf(0.1, p.weight) * maxf(0.0, p.feel);
        let steady_x = steady * (1.0 - p.aim * 0.8);
        let bob_kept = lerpf(1.0, clampf(p.ads_bob, 0.0, 1.0), p.aim) * gun_aim;
        let bob = self.bob_offset(s, p).scale(p.bob);
        let strafe_hold = lerpf(1.0, clampf(p.aimed, 0.0, 1.0), p.aim);
        let roll =
            s.roll * p.sway * steady_x + s.strafe * t.strafe_roll * carried * p.tilt * strafe_hold;
        let basis = euler_yxz(Vec3::new(0.0, 0.0, deg_to_rad(roll) as f32));

        let (keyed_pos, keyed_rot) = self.sum_keys(s, p);
        let stance = clampf(s.ready_w, 0.0, 1.0) * (1.0 - p.sprint) * hip;
        let carry = p.sprint * hip;
        let drift = breath(s, p)
            .scale(lerpf(1.0, t.ready_breath, stance))
            .scale(hip)
            .scale(clampf(p.sway, 0.0, 2.0))
            .scale(maxf(0.0, p.feel));

        let mut acted = keyed_rot
            + t.ready_rotation.scale(stance)
            + t.sprint_rotation.scale(carry)
            + Vec3::new(drift.y, drift.x, 0.0).scale(BREATH_HIP_DEGREES);
        bump(
            &mut acted.y,
            s.strafe * t.strafe_yaw * carried * p.tilt * p.yaw * strafe_hold,
        );
        let swing = (s.bob_distance * PI).sin();
        bump(
            &mut acted.z,
            swing * t.sprint_bob_roll * carry * s.bob_amount,
        );
        if t.bob_amount > 0.0 {
            let stepped = bob.div_scalar(t.bob_amount);
            bump(
                &mut acted.x,
                -(f64::from(stepped.y) * 2.0 * t.bob_pitch * bob_kept),
            );
            let rolled = f64::from(stepped.x) / maxf(0.1, t.bob_lateral) * t.bob_roll * steady_x;
            bump(&mut acted.z, rolled);
        }

        let mut position = (self.carried_position(s, p, kf, steady, steady_x, gun_aim)
            + Vec3::new(
                (f64::from(bob.x) * steady_x) as f32,
                (f64::from(bob.y) * bob_kept) as f32,
                (f64::from(bob.z) * bob_kept) as f32,
            ))
        .scale(self.near_sight(p));
        position = position + p.aim_shift.scale(p.aim);
        position = position
            + (keyed_pos
                + t.ready_offset.scale(stance)
                + t.sprint_offset.scale(carry)
                + Vec3::new(drift.x, drift.y, 0.0).scale(BREATH_HIP_REACH));
        if p.strain > 0.0 {
            let (shake, twist) = self.strain(s, p);
            position = position + shake;
            acted = acted + twist;
        }
        position = position + self.run_pump(s).scale(s.run_shown * hip);

        let kick_turn = self.kick_turn(s, p, kf);
        let hand = euler_yxz(Vec3::new(
            lens_turn(deg_to_rad(f64::from(acted.x)), p.lens_share) as f32,
            lens_turn(deg_to_rad(f64::from(acted.y)), p.lens_share) as f32,
            deg_to_rad(f64::from(acted.z)) as f32,
        ));
        let about = Xform {
            rows: IDENTITY,
            origin: p.pivot,
        }
        .mul(&turn(basis_mul(&hand, &kick_turn)))
        .mul(&Xform {
            rows: IDENTITY,
            origin: -p.pivot,
        });
        Xform {
            rows: basis,
            origin: position.scale(p.lens_share),
        }
        .mul(&about)
    }

    /// The share of a move kept when the aimed sight is nearer the eye than [`SIGHT_REACH`], so it crosses the same
    /// share of the screen as a sight held out there: the same centimetre behind an eyepiece threw it off the screen.
    fn near_sight(&self, p: &Posture) -> f64 {
        let away = self.sight_eye - f64::from(p.pivot.z);
        if self.sight_eye <= 0.0 || away <= 0.0 {
            return 1.0;
        }
        lerpf(1.0, clampf(away / SIGHT_REACH, 0.1, 1.0), p.aim)
    }

    /// Sway, strafe trail, landing dip, kick and charge, before the bob.
    fn carried_position(
        &self,
        s: &State,
        p: &Posture,
        kf: f64,
        steady: f64,
        steady_x: f64,
        gun_aim: f64,
    ) -> Vec3 {
        let t = &self.tunables;
        let carried = maxf(0.1, p.weight) * maxf(0.0, p.feel);
        let trail = -s.strafe * t.strafe_slide * carried * p.tilt;
        let trail_kept = lerpf(1.0, clampf(p.ads_strafe, 0.0, 1.0), p.aim) * gun_aim;
        let shove = (s.kick + s.extra_back) * maxf(0.0, p.kick) * kf;
        Vec3::new(
            (s.sway_x * p.sway * steady_x + trail * trail_kept) as f32,
            (s.sway_y * p.sway * steady - s.landing * p.landing) as f32,
            (aimed_ease(shove, ADS_KICK_BACK, p.aim) + s.charge * t.charge_pull * (1.0 - p.aim))
                as f32,
        )
    }

    /// The full pull's tremble: metres, then degrees.
    fn strain(&self, s: &State, p: &Posture) -> (Vec3, Vec3) {
        let t = &self.tunables;
        let u = s.strain_time;
        let a = p.strain.powf(1.7) * lerpf(1.0, 0.4, p.aim) * clampf(p.feel, 0.0, 1.0);
        let shake = Vec3::new(
            ((u * 47.0).sin() + 0.5 * (u * 83.0).sin()) as f32,
            ((u * 59.0).sin() + 0.5 * (u * 97.0).sin()) as f32,
            0.0,
        );
        let twist = Vec3::new(
            (u * 53.0).sin() as f32,
            (u * 71.0 + 1.0).sin() as f32,
            (u * 43.0 + 2.0).sin() as f32,
        );
        (
            shake.scale(t.strain_shake * a / 1.5),
            twist.scale(t.strain_shake_degrees * a),
        )
    }

    fn run_pump(&self, s: &State) -> Vec3 {
        let t = &self.tunables;
        let stride = TAU * fposmod(s.bob_distance * 0.5, 1.0);
        let (up, back) = (stride.sin() as f32, (-stride.sin()) as f32);
        Vec3::new(
            0.0 * t.sprint_pump.x,
            up * t.sprint_pump.y,
            back * t.sprint_pump.z,
        )
    }

    fn kick_turn(&self, s: &State, p: &Posture, kf: f64) -> Basis {
        let held = lerpf(1.0, clampf(p.ads_kick, 0.0, 1.0), p.aim) * maxf(0.0, p.kick) * kf;
        let mut degrees = s.kick_rot;
        bump(&mut degrees.x, s.extra_pitch);
        let turn = degrees.scale(deg_to_rad(held));
        euler_yxz(Vec3::new(
            aimed_ease(f64::from(turn.x), deg_to_rad(ADS_KICK_PITCH), p.aim) as f32,
            aimed_ease(f64::from(turn.y), deg_to_rad(ADS_KICK_YAW), p.aim) as f32,
            aimed_ease(f64::from(turn.z), deg_to_rad(ADS_KICK_ROLL), p.aim) as f32,
        ))
    }

    /// `AwWeaponPose.kick_carry`: what the kick alone adds, for the hands.
    pub fn kick_carry(&self, s: &State, p: &Posture) -> Xform {
        let small = |v: f64| v.abs() < 0.00001;
        let k = s.kick_rot;
        if small(s.kick)
            && small(s.extra_back)
            && small(s.extra_pitch)
            && [k.x, k.y, k.z].iter().all(|v| v.abs() < 0.00001_f32)
        {
            return Xform::IDENTITY;
        }
        self.offset(s, p, false)
            .affine_inverse()
            .mul(&self.offset(s, p, true))
    }

    /// `AwWeaponPose.scope_offset`: the scope glass's drift, in screen shares.
    pub fn scope_offset(&self, s: &State, p: &Posture) -> (f32, f32) {
        let t = &self.tunables;
        let carried = maxf(0.1, p.weight) * maxf(0.0, p.feel);
        let mut x = -s.strafe * 0.06 * carried * maxf(0.0, p.scope_sway);
        let mut y = 0.0;
        let shake = maxf(0.0, p.scope_shake);
        let full = t.sway_amount * maxf(0.1, p.weight) * maxf(0.0, p.feel);
        if full > 0.0 {
            let lag = |v: f64| {
                let v = v as f32 / full as f32 * 0.08_f32;
                f64::from(v * maxf(0.0, p.scope_sway) as f32 * maxf(0.0, p.sway) as f32)
            };
            x += lag(s.sway_x);
            y -= lag(s.sway_y);
        }
        if t.bob_amount > 0.0 {
            let b = self.bob_offset(s, p).div_scalar(t.bob_amount);
            x += f64::from(b.x) * 0.05 * 0.5 * shake * maxf(0.0, p.bob);
            y += f64::from(b.y) * 0.05 * shake * maxf(0.0, p.bob);
        }
        let pitch = f64::from(s.kick_rot.x) + s.extra_pitch;
        y -= clampf(pitch * 0.025, -0.3, 0.3) * shake * maxf(0.0, p.kick);
        if !x.is_finite() || !y.is_finite() {
            return (0.0, 0.0);
        }
        (clampf(x, -0.3, 0.3) as f32, clampf(y, -0.3, 0.3) as f32)
    }
}

/// `AwPoseBreath.wave`, side and height, in a vector whose z stays zero.
fn breath(s: &State, p: &Posture) -> Vec3 {
    if !p.breathing {
        return Vec3::default();
    }
    let u = s.breath_time * TAU * BREATH_HZ;
    let x = ((u * 0.83 + 1.3).sin() * 0.7 + (u * 1.9).sin() * 0.3) as f32;
    let y = (u.sin() * 0.75 + (u * 2.3 + 0.6).sin() * 0.25) as f32;
    if x.is_finite() && y.is_finite() {
        Vec3::new(x, y, 0.0)
    } else {
        Vec3::default()
    }
}

/// `AwWeaponPose.lens_turn`: a turn drawn by a narrower lens.
fn lens_turn(angle: f64, share: f64) -> f64 {
    if share >= 1.0 {
        angle
    } else {
        clampf(angle.sin() * share, -1.0, 1.0).asin()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::weapon_pose_row::TUNABLES;
    use gs_sim_audio::{StepState, step_advance};

    fn pose() -> WeaponPose {
        let mut row = vec![0.5; TUNABLES];
        row[9] = 0.01;
        WeaponPose {
            tunables: Tunables::from_row(&row).unwrap(),
            ..Default::default()
        }
    }

    fn rest() -> (State, Posture) {
        let s = State {
            inspect: 1.0,
            action: 1.0,
            ..Default::default()
        };
        let p = Posture {
            deploy: 1.0,
            windup_target: -1.0,
            weight: 1.0,
            feel: 1.0,
            lens_share: 1.0,
            aim_sway_scale: 1.0,
            kick: 1.0,
            ..Default::default()
        };
        (s, p)
    }

    #[test]
    fn a_sight_close_to_the_eye_moves_less() {
        let mut pose = pose();
        let (mut s, mut p) = rest();
        s.strafe = 1.0;
        p.tilt = 1.0;
        p.aim = 1.0;
        p.ads_strafe = 1.0;
        p.pivot = Vec3::new(0.0, 0.0, 0.5);
        let far = pose.offset(&s, &p, false).origin.x;
        pose.sight_eye = 0.6;
        let near = pose.offset(&s, &p, false).origin.x;
        assert!(
            far != 0.0 && (f64::from(near / far) - 0.1 / SIGHT_REACH).abs() < 0.01,
            "{near} {far}"
        );
    }

    #[test]
    fn a_kick_settles_and_never_passes_its_cap() {
        let (pose, (mut s, p)) = (pose(), rest());
        s.kick_rot_v = Vec3::new(500.0, 0.0, 0.0);
        s.kick = 0.1;
        for _ in 0..2000 {
            pose.advance(&mut s, &p, 0.016, &Motion::default());
            assert!(f64::from(s.kick_rot.x) <= pose.tunables.kick_max);
        }
        assert!(s.kick.abs() < 1.0e-4 && s.kick_rot.x.abs() < 1.0e-3);
    }

    #[test]
    fn an_unusable_step_moves_nothing() {
        let (pose, (mut s, p)) = (pose(), rest());
        s.kick = 0.1;
        let before = s.row();
        for delta in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            pose.advance(&mut s, &p, delta, &Motion::default());
        }
        assert_eq!(before, s.row());
    }

    #[test]
    fn an_aimed_kick_is_small_however_hard_the_shot() {
        let (pose, (mut s, mut p)) = (pose(), rest());
        s.kick = 0.5;
        s.kick_rot = Vec3::new(20.0, 8.0, 8.0);
        let hip = pose.kick_carry(&s, &p).origin.length();
        p.aim = 1.0;
        p.ads_kick = 0.8;
        let moved = pose.offset(&s, &p, true).origin - pose.offset(&s, &p, false).origin;
        assert!(f64::from(moved.z) <= ADS_KICK_BACK && moved.length() < 0.02);
        assert!(hip > 0.3);
    }

    #[test]
    fn the_hands_carry_nothing_without_a_kick() {
        let (pose, (mut s, p)) = (pose(), rest());
        assert_eq!(pose.kick_carry(&s, &p).origin, Vec3::default());
        s.kick = 0.1;
        assert!(pose.kick_carry(&s, &p).origin.length() > 0.01);
    }

    /// Walks `metres` at `speed`: footsteps at 66 Hz as they sound, the view at 144 fps. Footfalls, the
    /// bob's vertical dips, and its side-to-side cycles.
    fn walk(speed: f64, crouched: bool, aim: f64) -> (i32, i32, i32) {
        let (pose, (mut s, mut p)) = (pose(), rest());
        p.aim = aim;
        let tun = StepTun::default();
        let mut feet = StepState::default();
        let (physics, frame) = (1.0 / 66.0, 1.0 / 144.0);
        let (mut at, mut ticks, mut time, mut heard) = (0.0_f32, 0, 0.0, 0);
        let (mut dips, mut sides) = (0, 0);
        let mut ys = [0.0_f32; 2];
        let mut side = 0.0_f32;
        let mut fraction = None;
        while f64::from(at) < 90.0 {
            time += frame;
            while f64::from(ticks) * physics <= time {
                ticks += 1;
                at += (speed * physics) as f32;
                let pos = gs_sim_audio::Vec3::new(at, 0.0, 0.0);
                let out = step_advance(&mut feet, &tun, pos, physics, || false, || false, || true);
                heard += i32::from(out.stride.is_some());
                fraction = feet.phase;
            }
            let motion = Motion {
                speed,
                on_floor: true,
                crouched,
                feet: fraction.map(|fraction| Feet { fraction, tun }),
                ..Default::default()
            };
            pose.advance(&mut s, &p, frame, &motion);
            let bob = pose.bob_offset(&s, &p);
            if time > 1.0 {
                dips += i32::from(ys[1] < ys[0] && ys[1] <= bob.y);
                sides += i32::from(side < 0.0 && bob.x >= 0.0);
            } else {
                heard = 0;
            }
            ys = [ys[1], bob.y];
            side = bob.x;
        }
        (heard, dips, sides)
    }

    #[test]
    fn the_bob_dips_once_a_footfall_and_sways_once_a_stride() {
        for (speed, crouched, aim) in [
            (1.9, true, 0.0),
            (3.2, false, 0.0),
            (4.5, false, 0.0),
            (5.74, false, 0.0),
            (8.0, false, 0.0),
            (4.5, false, 1.0),
        ] {
            let (heard, dips, sides) = walk(speed, crouched, aim);
            assert!(heard > 20, "{speed}: {heard}");
            assert!(
                (dips - heard).abs() <= 1,
                "{speed}: {dips} dips, {heard} steps"
            );
            assert!(
                (sides * 2 - heard).abs() <= 2,
                "{speed}: {sides} sways, {heard} steps"
            );
        }
    }

    #[test]
    fn nothing_bobs_standing_or_in_the_air() {
        let (pose, (mut s, p)) = (pose(), rest());
        for on_floor in [true, false] {
            let motion = Motion {
                speed: if on_floor { 0.0 } else { 6.0 },
                on_floor,
                ..Default::default()
            };
            for _ in 0..300 {
                pose.advance(&mut s, &p, 0.016, &motion);
            }
            assert!(pose.bob_offset(&s, &p).length() < 1.0e-5);
        }
    }
}

/// The most a scoped or optic reticle may turn a shot off the command's aim, degrees per axis.
pub const RETICLE_MAX: f64 = 3.0;

/// How far off the command's aim the drawn reticle points, as (pitch, yaw) degrees to add to it: exact under the
/// recoil the camera also takes, since both add to the same two angles. [`d`] is the reticle's direction in camera
/// space, [`extra`] what the camera alone is turned by ((pitch, yaw): breath and landing nod) and [`camera_pitch`]
/// the drawn camera's pitch, all degrees. Each axis is held within [`RETICLE_MAX`]; nothing for no direction.
pub fn reticle_offset(d: [f64; 3], extra: [f64; 2], camera_pitch: f64) -> [f64; 2] {
    let (sp, cp) = camera_pitch.to_radians().sin_cos();
    let (sy, cy) = extra[1].to_radians().sin_cos();
    let y = d[1] * cp - d[2] * sp;
    let z = d[1] * sp + d[2] * cp;
    let (x, z) = (d[0] * cy + z * sy, z * cy - d[0] * sy);
    if x == 0.0 && y == 0.0 && z == 0.0 {
        return [0.0, 0.0];
    }
    let pitch = y.atan2(x.hypot(z)).to_degrees() - (camera_pitch - extra[0]);
    let yaw = (-x).atan2(-z).to_degrees();
    [pitch, yaw].map(|a| {
        if a.is_finite() {
            a.clamp(-RETICLE_MAX, RETICLE_MAX)
        } else {
            0.0
        }
    })
}

#[cfg(test)]
mod reticle_tests {
    use super::reticle_offset;

    fn ahead(pitch: f64, yaw: f64) -> [f64; 3] {
        let (p, y) = (pitch.to_radians(), yaw.to_radians());
        [-y.sin() * p.cos(), p.sin(), -y.cos() * p.cos()]
    }

    fn near(a: [f64; 2], b: [f64; 2]) {
        assert!(
            (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9,
            "{a:?} != {b:?}"
        );
    }

    #[test]
    fn follows_the_reticle() {
        near(
            reticle_offset([0.0, 0.0, -1.0], [0.0, 0.0], 25.0),
            [0.0, 0.0],
        );
        near(
            reticle_offset(ahead(1.5, -2.0), [0.0, 0.0], 0.0),
            [1.5, -2.0],
        );
        near(
            reticle_offset([0.0, 0.0, -1.0], [0.4, -0.3], 0.0),
            [0.4, -0.3],
        );
        near(
            reticle_offset(ahead(9.0, -9.0), [0.0, 0.0], 0.0),
            [3.0, -3.0],
        );
        near(reticle_offset([0.0; 3], [1.0, 1.0], 0.0), [0.0, 0.0]);
        // Looking up, a sideways reticle is a wider turn of yaw.
        let o = reticle_offset(ahead(0.0, 1.0), [0.0, 0.0], 60.0);
        assert!(o[1] > 1.9 && o[1] < 2.1, "{o:?}");
    }
}
