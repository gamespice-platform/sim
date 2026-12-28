//! The sway, bob, kick and authored moves of a Zee weapon pack's first-person gun.

use std::f64::consts::{E, PI, TAU};

use gs_sim_math::{Vec3, Xform, clampf, maxf, minf};

use crate::weapon_pose::{critical, ease, lerpf, move_toward, smoothing};
use crate::{Key, basis_mul, deg_to_rad, euler_yxz, fposmod, sample_field};

/// How the springs behave: the script's `ZeeWeaponPoseTunables`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tuning {
    pub sway_amount: f64,
    pub sway_reference: f64,
    pub sway_response: f64,
    pub sway_roll: f64,
    pub strafe_reference: f64,
    pub strafe_response: f64,
    pub strafe_roll: f64,
    pub strafe_yaw: f64,
    pub strafe_slide: f64,
    pub bob_amount: f64,
    pub bob_lateral: f64,
    pub bob_reference: f64,
    pub bob_per_metre: f64,
    pub bob_max_rate: f64,
    pub bob_response: f64,
    pub kick_pitch: f64,
    pub kick_knee: f64,
    pub kick_yaw: f64,
    pub kick_roll: f64,
    pub kick_back: f64,
    pub kick_back_max: f64,
    pub kick_min: f64,
    pub kick_min_back: f64,
    pub kick_response: f64,
    pub kick_rate_ref: f64,
    pub kick_rate_max: f64,
    pub sprint_offset: Vec3,
    pub sprint_rotation: Vec3,
    pub sprint_bob: f64,
    pub sprint_bob_roll: f64,
    pub charge_pull: f64,
    pub landing_dip: f64,
    pub landing_response: f64,
    pub inspect_seconds: f64,
    pub inspect_cancel_seconds: f64,
}

/// What the gun is doing this frame, and what the server lets it show.
#[derive(Clone, Copy, Debug, Default)]
pub struct Posture {
    pub deploy: f64,
    pub reload: f64,
    pub release_at: f64,
    pub release: f64,
    pub charge: f64,
    pub aim: f64,
    pub sprint: f64,
    pub weight: f64,
    pub feel: f64,
    pub fire_interval: f64,
    pub aim_kick_steadiness: f64,
    pub aim_sway_scale: f64,
    pub idle_breath: f64,
    pub aim_shift: Vec3,
    pub pivot: Vec3,
    pub sway: f64,
    pub bob: f64,
    pub landing: f64,
    pub kick: f64,
    pub aim_steadiness: f64,
    pub strafe_tilt: f64,
    pub strafe_yaw: f64,
    pub strafe_aimed: f64,
    pub strafe_response: f64,
}

impl Posture {
    fn carried(&self) -> f64 {
        maxf(0.1, self.weight) * maxf(0.0, self.feel)
    }
}

/// How the holder moved this frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Moved {
    pub look_x: f64,
    pub look_y: f64,
    pub speed: f64,
    pub on_floor: bool,
    pub crouched: bool,
    pub strafe: f64,
}

/// The authored keys, for the moves that play this frame; a move that does not play has none.
#[derive(Clone, Copy, Debug, Default)]
pub struct Moves<'a> {
    pub draw: &'a [Key],
    pub reload: &'a [Key],
    pub action: &'a [Key],
    pub inspect: &'a [Key],
}

#[derive(Clone, Debug)]
pub struct ZeePose {
    pub sway_x: f64,
    pub sway_y: f64,
    pub roll: f64,
    pub strafe: f64,
    pub bob: f64,
    bob_distance: f64,
    breath: f64,
    pub kick: f64,
    kick_velocity: f64,
    /// Degrees: climb, side, roll.
    pub turned: [f64; 3],
    turned_velocity: [f64; 3],
    extra_pitch: f64,
    extra_pitch_velocity: f64,
    extra_back: f64,
    extra_back_velocity: f64,
    pub landing: f64,
    pub action: f64,
    action_seconds: f64,
    pub inspect: f64,
    inspect_weight: f64,
}

impl Default for ZeePose {
    fn default() -> Self {
        Self {
            sway_x: 0.0,
            sway_y: 0.0,
            roll: 0.0,
            strafe: 0.0,
            bob: 0.0,
            bob_distance: 0.0,
            breath: 0.0,
            kick: 0.0,
            kick_velocity: 0.0,
            turned: [0.0; 3],
            turned_velocity: [0.0; 3],
            extra_pitch: 0.0,
            extra_pitch_velocity: 0.0,
            extra_back: 0.0,
            extra_back_velocity: 0.0,
            landing: 0.0,
            action: 1.0,
            action_seconds: 0.36,
            inspect: 1.0,
            inspect_weight: 0.0,
        }
    }
}

fn omega(t: &Tuning, p: &Posture) -> f64 {
    let rate = if p.fire_interval > 0.0 {
        clampf(t.kick_rate_ref / p.fire_interval, 1.0, maxf(1.0, t.kick_rate_max))
    } else {
        1.0
    };
    maxf(1.0, t.kick_response) * rate / clampf(p.weight, 0.5, 4.0).sqrt()
}

fn compress(recoil: f64, knee: f64) -> f64 {
    recoil / (1.0 + recoil * maxf(0.0, knee))
}

fn vec(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x as f32, y as f32, z as f32)
}

impl ZeePose {
    /// Everything at rest; the walk and the breath keep their place, so nothing jumps.
    pub fn reset(&mut self) {
        *self = Self {
            bob_distance: self.bob_distance,
            breath: self.breath,
            action_seconds: self.action_seconds,
            ..Self::default()
        };
    }

    pub fn advance(&mut self, delta: f64, moved: &Moved, t: &Tuning, p: &Posture) {
        if !delta.is_finite() || delta <= 0.0 {
            return;
        }
        let step = minf(delta, 0.1);
        self.breath = fposmod(self.breath + step, 1000.0);
        self.advance_sway(step, moved, t, p);
        self.advance_bob(step, moved, t, p);
        self.advance_kick(step, omega(t, p));
        self.landing = move_toward(
            self.landing,
            0.0,
            self.landing * t.landing_response * step + 0.0005,
        );
        if self.action < 1.0 {
            self.action = minf(1.0, self.action + step / maxf(0.05, self.action_seconds));
        }
        self.advance_inspect(step, t, p);
    }

    fn advance_sway(&mut self, step: f64, moved: &Moved, t: &Tuning, p: &Posture) {
        let reference = maxf(1.0, t.sway_reference);
        let rate_x = clampf(moved.look_x / step / reference, -1.0, 1.0);
        let rate_y = clampf(moved.look_y / step / reference, -1.0, 1.0);
        let scale = t.sway_amount * p.carried();
        let follow = smoothing(step, t.sway_response);
        self.sway_x = lerpf(self.sway_x, rate_x * scale, follow);
        self.sway_y = lerpf(self.sway_y, -rate_y * scale, follow);
        self.roll = lerpf(self.roll, rate_x * t.sway_roll * p.carried(), follow);
        let lateral = if moved.on_floor && moved.strafe.is_finite() {
            clampf(moved.strafe, -1.0e3, 1.0e3)
        } else {
            0.0
        };
        self.strafe = lerpf(
            self.strafe,
            clampf(lateral / maxf(0.1, t.strafe_reference), -1.0, 1.0),
            smoothing(step, t.strafe_response * maxf(0.1, p.strafe_response)),
        );
    }

    fn advance_bob(&mut self, step: f64, moved: &Moved, t: &Tuning, p: &Posture) {
        let ground = if moved.speed.is_finite() {
            maxf(0.0, moved.speed)
        } else {
            0.0
        };
        let mut target = if moved.on_floor {
            clampf(ground / maxf(0.1, t.bob_reference), 0.0, 1.0)
        } else {
            0.0
        };
        if moved.crouched {
            target *= 0.45;
        }
        self.bob = lerpf(self.bob, target, smoothing(step, t.bob_response));
        if moved.on_floor {
            let cadence = if t.bob_max_rate > 0.0 && t.bob_per_metre > 0.0 {
                minf(
                    ground,
                    t.bob_max_rate * lerpf(1.0, 1.35, p.sprint) / t.bob_per_metre,
                )
            } else {
                ground
            };
            self.bob_distance += cadence * step;
        }
        self.bob_distance = fposmod(self.bob_distance, 1000.0);
    }

    fn advance_kick(&mut self, step: f64, omega: f64) {
        let spring = |x: &mut f64, v: &mut f64, omega: f64, limit: f64| {
            let (at, speed) = critical(*x, *v, omega, step);
            *x = clampf(at, -limit, limit);
            *v = speed;
        };
        spring(&mut self.kick, &mut self.kick_velocity, omega * 1.3, 0.5);
        for (at, speed) in self.turned.iter_mut().zip(&mut self.turned_velocity) {
            spring(at, speed, omega, 45.0);
        }
        spring(
            &mut self.extra_back,
            &mut self.extra_back_velocity,
            omega * 1.3,
            0.2,
        );
        spring(
            &mut self.extra_pitch,
            &mut self.extra_pitch_velocity,
            omega,
            20.0,
        );
    }

    /// A shot's kick: `side` is -1 or 1, the way this one turns.
    pub fn punch(&mut self, up: f64, across: f64, side: f64, t: &Tuning, p: &Posture) {
        if !up.is_finite() || !across.is_finite() {
            return;
        }
        self.cancel_inspect();
        let scale = maxf(0.0, p.feel);
        let climb = compress(maxf(0.0, up), t.kick_knee) * t.kick_pitch * scale;
        let turn = compress(across.abs(), t.kick_knee) * t.kick_yaw * scale * side;
        let omega = omega(t, p);
        let quick = omega * E;
        let back = omega * 1.3 * E;
        for (speed, by) in
            self.turned_velocity
                .iter_mut()
                .zip([climb, turn, turn * t.kick_roll])
        {
            *speed += by * quick;
        }
        self.kick_velocity += minf(climb * t.kick_back, t.kick_back_max) * back;
        if up > 0.0 && t.kick_min > 0.0 {
            let lacking = maxf(0.0, t.kick_min * scale - climb);
            self.extra_pitch_velocity += lacking * quick;
            self.extra_back_velocity += lacking * t.kick_min_back * back;
        }
    }

    pub fn land(&mut self, impact: f64, t: &Tuning) {
        if impact.is_finite() {
            self.landing = minf(
                self.landing + impact.abs() / 16.0 * t.landing_dip,
                t.landing_dip * 3.0,
            );
        }
    }

    /// A swing or a throw begins.
    pub fn act(&mut self, seconds: f64) {
        self.action = 0.0;
        self.action_seconds = if seconds.is_finite() && seconds > 0.0 {
            seconds
        } else {
            0.36
        };
    }

    fn at_rest(&self, p: &Posture) -> bool {
        p.deploy >= 1.0
            && p.reload <= 0.0
            && p.aim <= 0.0
            && p.sprint <= 0.05
            && self.action >= 1.0
    }

    /// Starts the look at the gun; false when it is busy or already being looked at.
    pub fn start_inspect(&mut self, p: &Posture) -> bool {
        if !self.at_rest(p) || self.inspect < 1.0 {
            return false;
        }
        self.inspect = 0.0;
        self.inspect_weight = 1.0;
        true
    }

    pub fn cancel_inspect(&mut self) {
        if self.inspect < 1.0 {
            self.inspect_weight = minf(self.inspect_weight, 0.999);
        }
    }

    pub fn inspecting(&self) -> bool {
        self.inspect < 1.0 && self.inspect_weight >= 1.0
    }

    fn advance_inspect(&mut self, step: f64, t: &Tuning, p: &Posture) {
        if self.inspect >= 1.0 {
            return;
        }
        if !self.at_rest(p) {
            self.cancel_inspect();
        }
        if self.inspect_weight >= 1.0 {
            self.inspect = minf(1.0, self.inspect + step / maxf(0.1, t.inspect_seconds));
        } else {
            self.inspect_weight = maxf(
                0.0,
                self.inspect_weight - step / maxf(0.01, t.inspect_cancel_seconds),
            );
            if self.inspect_weight <= 0.0 {
                self.inspect = 1.0;
            }
        }
        if self.inspect >= 1.0 {
            self.inspect_weight = 0.0;
        }
    }

    fn bob_offset(&self, t: &Tuning, p: &Posture) -> Vec3 {
        if self.bob <= 0.0001 {
            return Vec3::default();
        }
        let phase = self.bob_distance * t.bob_per_metre * TAU;
        let scale =
            t.bob_amount * self.bob * p.carried() * lerpf(1.0, t.sprint_bob, p.sprint);
        let s = phase.sin();
        vec(
            (phase * 0.5).sin() * scale * t.bob_lateral,
            s * s * scale - scale * 0.5,
            0.0,
        )
    }

    /// The authored moves added up: position in metres, turn in degrees.
    fn moves(&self, p: &Posture, moves: &Moves) -> (Vec3, Vec3) {
        let shown = ease(self.inspect_weight);
        let parts = [
            (moves.draw, p.deploy, 1.0, p.deploy < 1.0),
            (moves.reload, p.reload, 1.0, p.reload > 0.0),
            (
                moves.reload,
                p.release_at,
                p.release,
                p.reload <= 0.0 && p.release > 0.0,
            ),
            (moves.action, self.action, 1.0, self.action < 1.0),
            (moves.inspect, self.inspect, shown, self.inspect < 1.0),
        ];
        let mut sum = (Vec3::default(), Vec3::default());
        for (keys, at, share, plays) in parts {
            if plays {
                sum.0 = sum.0 + sample_field(keys, at, false).scale(share);
                sum.1 = sum.1 + sample_field(keys, at, true).scale(share);
            }
        }
        sum
    }

    /// Where the gun sits off its rest place.
    pub fn offset(&self, t: &Tuning, p: &Posture, moves: &Moves) -> Xform {
        let steady = (1.0 - p.aim * clampf(p.aim_steadiness, 0.0, 1.0))
            * lerpf(1.0, clampf(p.aim_sway_scale, 0.0, 1.0), p.aim);
        let steady_x = steady * (1.0 - p.aim * 0.8);
        let leaned = self.strafe * p.carried() * p.strafe_tilt;
        let bob = self.bob_offset(t, p).scale(p.bob);
        let breath = steady * p.idle_breath * maxf(0.0, p.feel) * maxf(0.0, minf(p.bob, p.kick));
        let (moved, turned) = self.moves(p, moves);
        let position = vec(
            (self.sway_x * p.sway - leaned * t.strafe_slide + f64::from(bob.x)) * steady_x
                + (self.breath * 1.1).sin() * 0.0022 * breath,
            (self.sway_y * p.sway + f64::from(bob.y)) * steady - self.landing * p.landing
                + (self.breath * 1.7 + 0.8).sin() * 0.0032 * breath,
            (self.kick + self.extra_back) * maxf(0.0, p.kick) + p.charge * t.charge_pull,
        ) + p.aim_shift.scale(p.aim)
            + moved
            + t.sprint_offset.scale(p.sprint);
        let strafe_hold = lerpf(1.0, clampf(p.strafe_aimed, 0.0, 1.0), p.aim);
        let roll = self.roll * p.sway * steady_x + leaned * t.strafe_roll * strafe_hold;
        let acted = turned
            + t.sprint_rotation.scale(p.sprint)
            + vec(
                0.0,
                leaned * t.strafe_yaw * p.strafe_yaw * strafe_hold,
                (self.bob_distance * t.bob_per_metre * PI).sin()
                    * t.sprint_bob_roll
                    * p.sprint
                    * self.bob,
            );
        let held =
            (1.0 - p.aim * clampf(p.aim_kick_steadiness, 0.0, 1.0)) * maxf(0.0, p.kick);
        let euler = |x: f64, y: f64, z: f64| {
            euler_yxz(vec(deg_to_rad(x), deg_to_rad(y), deg_to_rad(z)))
        };
        let hand = euler(
            f64::from(acted.x),
            f64::from(acted.y),
            f64::from(acted.z),
        );
        let kick = euler(
            (self.turned[0] + self.extra_pitch) * held,
            self.turned[1] * held,
            self.turned[2] * held,
        );
        let mut about_grip = Xform {
            rows: basis_mul(&hand, &kick),
            origin: Vec3::default(),
        };
        about_grip.origin = p.pivot - about_grip.basis_xform(p.pivot);
        Xform {
            rows: euler(0.0, 0.0, roll),
            origin: position,
        }
        .mul(&about_grip)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tuning() -> Tuning {
        Tuning {
            sway_reference: 220.0,
            sway_response: 9.0,
            kick_pitch: 4.0,
            kick_knee: 0.45,
            kick_yaw: 3.0,
            kick_back: 0.008,
            kick_back_max: 0.045,
            kick_response: 22.0,
            kick_rate_ref: 0.12,
            kick_rate_max: 1.8,
            landing_dip: 0.07,
            landing_response: 8.0,
            inspect_seconds: 2.6,
            inspect_cancel_seconds: 0.2,
            ..Tuning::default()
        }
    }

    fn held() -> Posture {
        Posture {
            deploy: 1.0,
            weight: 1.0,
            feel: 1.0,
            kick: 1.0,
            ..Posture::default()
        }
    }

    #[test]
    fn a_punch_climbs_and_comes_back() {
        let (t, p) = (tuning(), held());
        let mut pose = ZeePose::default();
        pose.punch(1.0, 0.0, 1.0, &t, &p);
        let mut peak = 0.0;
        for _ in 0..240 {
            pose.advance(1.0 / 60.0, &Moved::default(), &t, &p);
            peak = maxf(peak, pose.turned[0]);
        }
        assert!(peak > 1.0, "climbed {peak}");
        assert!(pose.turned[0].abs() < 0.01, "rests at {}", pose.turned[0]);
    }

    #[test]
    fn at_rest_the_gun_is_where_it_was_put() {
        let pose = ZeePose::default();
        let at = pose.offset(&tuning(), &held(), &Moves::default());
        assert_eq!(at.origin, Vec3::default());
    }

    #[test]
    fn aiming_ends_an_inspect() {
        let (t, mut p) = (tuning(), held());
        let mut pose = ZeePose::default();
        assert!(pose.start_inspect(&p));
        p.aim = 0.5;
        for _ in 0..60 {
            pose.advance(1.0 / 60.0, &Moved::default(), &t, &p);
        }
        assert!(pose.inspect >= 1.0 && !pose.inspecting());
    }
}
