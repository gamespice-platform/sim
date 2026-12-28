//! A drawn weapon's hands, a pass a frame: fc-weapons' `AwViewModel._place_hands` and the steps under it (the bolt and
//! pump cycle, the hip support hand's place on screen, the stow, the hands frame and its eased near limit).
//!
//! The script keeps every field and stays the spec; `examples/aw_selftest_hands_native.gd` in fc-weapons compares the two.

use std::f64::consts::PI;

use gs_sim_math::{
    Quat, Vec3, Xform, basis_from_quat, clampf, determinant, maxf, minf, orthonormalized,
    quat_normalized, quat_slerp, quaternion, rotation_quaternion,
};

use crate::reload_seq::smoothstep;
use crate::{basis_mul, deg_to_rad, euler_yxz, lerp_v};

/// The bits of [`Input::flags`].
pub mod flag {
    /// A composed reload is playing.
    pub const IN_SEQUENCE: i64 = 1;
    /// ... and it is a turn-bolt's.
    pub const BOLT_SEQUENCE: i64 = 2;
    /// The firing hand works the bolt (`_grip_works_bolt`).
    pub const GRIP_WORKS_BOLT: i64 = 4;
    /// The cycle style is `slide`: the support hand stays.
    pub const SLIDE: i64 = 8;
    /// The support hand's place is given (a reload), in [`super::point::SUPPORT`].
    pub const SUPPORT_GIVEN: i64 = 16;
    /// There is a weapon node.
    pub const WEAPON: i64 = 32;
    /// A sidearm: its support hand is not moved into view.
    pub const SIDEARM: i64 = 64;
    /// The arms hang under the animated node, so their shoulders are held in the view.
    pub const ARMS_UNDER: i64 = 128;
}

/// The places of [`Input::numbers`].
pub mod number {
    pub const AIM: usize = 0;
    pub const RELOAD: usize = 1;
    pub const CYCLE_T: usize = 2;
    pub const CYCLE_WAIT: usize = 3;
    pub const CYCLE_LEN: usize = 4;
    /// The composed reload's own reach to the handle.
    pub const HANDLE_REACH: usize = 5;
    pub const CYCLE_LIFT: usize = 6;
    pub const BOLT_LIFT: usize = 7;
    pub const STOW: usize = 8;
    /// The camera's field of view, degrees; 0 without a camera.
    pub const FOV: usize = 9;
    pub const SCREEN_MARGIN: usize = 10;
    pub const FORE_LIFT: usize = 11;
    pub const HANDS_SCALE: usize = 12;
    pub const MIN_DISTANCE: usize = 13;
    pub const MIN_DEPTH: usize = 14;
    /// The art's `hands_life`, or its `world_scale`.
    pub const LIFE: usize = 15;
    pub const KEEP_EASED: usize = 16;
    pub const DELTA: usize = 17;
    pub const CYCLE_GRIP: usize = 18;
    pub const COUNT: usize = 19;
}

/// The places of [`Input::points`].
pub mod point {
    pub const GRIP: usize = 0;
    pub const FORE: usize = 1;
    pub const FORE_AIMED: usize = 2;
    pub const CYCLE_AT: usize = 3;
    pub const CYCLE_SHIFT: usize = 4;
    pub const GRIP_AXIS: usize = 5;
    pub const FORE_AXIS: usize = 6;
    /// `_fore_flank`, z unused.
    pub const FLANK: usize = 7;
    /// The composed reload's `right_offset`.
    pub const RIGHT_OFFSET: usize = 8;
    pub const SUPPORT: usize = 9;
    pub const BOLT_AXIS: usize = 10;
    /// `bolt_hand_turn`, degrees.
    pub const BOLT_TURN: usize = 11;
    pub const HAND_AXIS: usize = 12;
    pub const COUNT: usize = 13;
}

const DEPTH_KEEP_FLOOR: f64 = 0.7;
const KEEP_HARD: f64 = 0.7;
const SUPPORT_LIFT_MAX: f64 = 0.12;
const SUPPORT_WRAP: f64 = 0.025;
const SEQ_EDGE: f64 = 0.1;
const BOLT_ARC: Vec3 = Vec3::new(0.06, -0.02, 0.0);
const BOLT_GRASP: Vec3 = Vec3::new(0.03, -0.03, 0.0);
const BOLT_ON: f64 = 0.2;
const BOLT_DOWN_BY: f64 = 0.7;
const STOW_ORIGIN: Vec3 = Vec3::new(0.14, -0.62, -0.34);
const STOW_DEGREES: Vec3 = Vec3::new(-35.0, -12.0, 50.0);
const STOW_FORE: Vec3 = Vec3::new(0.0, 0.03, -0.2);
const STOW_GRIP_AXIS: Vec3 = Vec3::new(0.0, 1.0, 0.25);
const STOW_FORE_AXIS: Vec3 = Vec3::new(0.0, 1.0, -0.1);
const RIGHT: Vec3 = Vec3::new(1.0, 0.0, 0.0);
const UP: Vec3 = Vec3::new(0.0, 1.0, 0.0);
const FAR: Vec3 = Vec3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);

/// One frame's inputs. The transforms are the nodes' own, but `weapon_global`, which is in the world.
pub struct Input<'a> {
    pub flags: i64,
    pub numbers: &'a [f64; number::COUNT],
    pub points: &'a [Vec3; point::COUNT],
    pub view: Xform,
    pub animated: Xform,
    pub aim: Xform,
    pub holder: Xform,
    pub weapon: Xform,
    pub weapon_global: Xform,
    /// The recoil's carry of the hands (`kick_carry`).
    pub carry: Xform,
}

/// Both hands and the axes their fists close round.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hands {
    pub grip: Vec3,
    pub fore: Vec3,
    pub grip_axis: Vec3,
    pub fore_axis: Vec3,
}

/// Where a frame puts the hands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// In the animated node's space.
    pub hands: Hands,
    /// In the arms' own space.
    pub reach: Hands,
    /// The hands frame's transform, when a size or a near limit asks for one.
    pub frame: Option<Xform>,
    /// The arms' transform, when they hang under the animated node.
    pub arms: Option<Xform>,
    pub bolt_forward: Vec3,
    pub bolt_up: Vec3,
    pub bolt_w: f64,
    pub cycle_grip: f64,
    pub keep_eased: f64,
}

/// `AwViewModel.cycle_reach`.
fn cycle_reach(f: f64, lead: f64) -> f64 {
    if f >= 1.0 {
        return 0.0;
    }
    smoothstep(-lead, 0.05, f) * (1.0 - smoothstep(0.8, 1.0, f))
}

/// `AwViewModel.bolt_reach`.
fn bolt_reach(f: f64, lead: f64) -> f64 {
    if f >= 1.0 {
        return 0.0;
    }
    smoothstep(-lead, BOLT_ON, f) * (1.0 - smoothstep(BOLT_DOWN_BY, 1.0, f))
}

/// `AwViewModel.seq_edge_weight`.
fn edge_weight(f: f64) -> f64 {
    maxf(
        1.0 - smoothstep(0.0, SEQ_EDGE, f),
        smoothstep(1.0 - SEQ_EDGE, 1.0, f),
    )
}

/// `AwHandsFrame.keep_distance` and `keep_depth`.
fn keep_out(scale: f64, drawn: f64, nearest: f64) -> f64 {
    if nearest > 0.0 && drawn > 0.0 {
        minf(scale, drawn / nearest)
    } else {
        scale
    }
}

/// `Vector3.slerp`: turned about the cross product, its length eased between the two.
fn slerp_v(from: Vec3, to: Vec3, weight: f64) -> Vec3 {
    let w = weight as f32;
    let (from_sq, to_sq) = (from.length_squared(), to.length_squared());
    if from_sq == 0.0 || to_sq == 0.0 {
        return lerp_v(from, to, weight);
    }
    let axis = from.cross(to);
    let axis_sq = axis.length_squared();
    if axis_sq == 0.0 {
        return lerp_v(from, to, weight);
    }
    let axis = axis.div_scalar(axis_sq.sqrt() as f64);
    let length = from_sq.sqrt();
    let end = gs_sim_math::lerp_f32(length, to_sq.sqrt(), w);
    let turned = Xform::from_axis_angle(axis, from.angle_to(to) * w).xform(from);
    turned.scale((end / length) as f64)
}

/// `Quaternion * Vector3`.
fn turn_v(q: Quat, v: Vec3) -> Vec3 {
    let u = Vec3::new(q[0], q[1], q[2]);
    let uv = u.cross(v);
    v + (uv.scale(q[3] as f64) + u.cross(uv)).scale(2.0)
}

/// `Basis.from_scale` as a transform at the origin.
fn scaling(s: Vec3) -> Xform {
    Xform {
        rows: [
            Vec3::new(s.x, 0.0, 0.0),
            Vec3::new(0.0, s.y, 0.0),
            Vec3::new(0.0, 0.0, s.z),
        ],
        origin: Vec3::default(),
    }
}

/// `Basis.get_scale()`: the columns' lengths, negative for a mirrored basis.
fn scale_of(x: &Xform) -> Vec3 {
    let det = determinant(&x.rows);
    let sign = if det > 0.0 {
        1.0
    } else if det < 0.0 {
        -1.0
    } else {
        0.0
    };
    Vec3::new(
        x.basis_xform(RIGHT).length(),
        x.basis_xform(UP).length(),
        x.basis_xform(Vec3::new(0.0, 0.0, 1.0)).length(),
    )
    .scale(sign)
}

fn finite(v: Vec3) -> bool {
    v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
}

/// The rigid part (turn and place, no scale).
fn rigid(x: &Xform) -> Xform {
    Xform {
        rows: orthonormalized(&x.rows),
        origin: x.origin,
    }
}

/// How much of the stow at `deploy`: 1 at 0, easing to 0 when the gun is up.
pub fn stow_weight(deploy: f64) -> f64 {
    if !deploy.is_finite() {
        return 0.0;
    }
    let x = clampf(deploy, 0.0, 1.0);
    1.0 - x * x * (3.0 - 2.0 * x)
}

/// The animated node's transform `w` of the way to the common stowed pose, keeping the gun's scale (`aw_view_stow.gd`'s
/// `animated`); `below` is the aim, holder and model under it.
pub fn stowed(animated: &Xform, below: &Xform, w: f64) -> Xform {
    if w <= 0.0 {
        return *animated;
    }
    let gun = animated.mul(below);
    let size = scale_of(&gun);
    let from = rigid(&gun);
    let to = Xform {
        rows: euler_yxz(STOW_DEGREES.scale(PI / 180.0)),
        origin: STOW_ORIGIN,
    };
    let w = clampf(w, 0.0, 1.0);
    let turn = quat_normalized(quat_slerp(
        rotation_quaternion(&from.rows),
        rotation_quaternion(&to.rows),
        w as f32,
    ));
    let mixed = scaling(lerp_v(scale_of(&from), scale_of(&to), w));
    let rows = orthonormalized(&basis_mul(&basis_from_quat(turn), &mixed.rows));
    let placed = Xform {
        rows: basis_mul(&rows, &scaling(size).rows),
        origin: lerp_v(from.origin, to.origin, w),
    };
    placed.mul(&below.affine_inverse())
}

impl Input<'_> {
    fn has(&self, bit: i64) -> bool {
        self.flags & bit != 0
    }

    fn number(&self, at: usize) -> f64 {
        self.numbers[at]
    }

    fn point(&self, at: usize) -> Vec3 {
        self.points[at]
    }

    fn cycling(&self) -> bool {
        self.number(number::CYCLE_T) >= 0.0
    }

    fn handle_set(&self) -> bool {
        self.point(point::CYCLE_AT).length_squared() as f64 > 0.000001
    }

    /// The cycle's own share, and its wait before that.
    fn cycle(&self) -> (f64, f64) {
        let (wait, len) = (
            self.number(number::CYCLE_WAIT),
            self.number(number::CYCLE_LEN),
        );
        ((self.number(number::CYCLE_T) - wait) / len, wait / len)
    }

    /// `_support_hand`, and the cycle's pinch.
    pub fn support(&self) -> (Vec3, f64) {
        let pinch = self.number(number::CYCLE_GRIP);
        if self.has(flag::SUPPORT_GIVEN) {
            return (self.point(point::SUPPORT), pinch);
        }
        let aim = self.number(number::AIM);
        let fore = self.point(point::FORE);
        let rest = if aim.is_finite() {
            lerp_v(fore, self.point(point::FORE_AIMED), clampf(aim, 0.0, 1.0))
        } else {
            fore
        };
        if !self.cycling() || self.has(flag::SLIDE) || self.has(flag::GRIP_WORKS_BOLT) {
            return (rest, pinch);
        }
        let set = self.handle_set();
        let handle = if set {
            self.holder.xform(self.point(point::CYCLE_AT))
        } else {
            rest
        };
        let (f, lead) = self.cycle();
        let w = cycle_reach(f, lead);
        let hand = lerp_v(rest, handle + self.point(point::CYCLE_SHIFT), w);
        (hand, if set { w } else { 0.0 })
    }

    /// `_fore_in_view`.
    fn fore_in_view(&self, fore: Vec3, up: Vec3, right: Vec3) -> Vec3 {
        let aim = self.number(number::AIM);
        let hip = 1.0
            - if aim.is_finite() {
                smoothstep(0.0, 1.0, clampf(aim, 0.0, 1.0))
            } else {
                0.0
            };
        let fov = self.number(number::FOV);
        let margin = self.number(number::SCREEN_MARGIN);
        if fov <= 0.0
            || margin <= 0.0
            || hip <= 0.0
            || self.has(flag::SIDEARM)
            || !finite(up)
            || !finite(right)
        {
            return fore;
        }
        let to_cam = self.view.mul(&self.animated);
        let eye = to_cam.affine_inverse().origin;
        let to_right = (eye - fore).dot(right) >= 0.0;
        let flank = self.point(point::FLANK);
        let side = (if to_right { flank.x } else { flank.y } as f64 - SUPPORT_WRAP) * hip;
        let mut fore = fore;
        if side > 0.0 {
            fore = fore + right.scale(if to_right { side } else { -side });
        }
        let lift_max = minf(SUPPORT_LIFT_MAX, self.number(number::FORE_LIFT));
        let floor_y = -(1.0 - 2.0 * margin) * (deg_to_rad(fov) * 0.5).tan();
        let mut lift = 0.0;
        for _ in 0..4 {
            let p = to_cam.xform(fore + up.scale(lift));
            let depth = -(p.z as f64);
            if depth <= 0.01 {
                return fore;
            }
            let over = floor_y - p.y as f64 / depth;
            if over <= 0.0005 {
                break;
            }
            let rate = to_cam.basis_xform(up).y as f64 / depth;
            if rate <= 0.0001 {
                break;
            }
            lift = minf(lift + over / rate, lift_max);
        }
        fore + up.scale(lift * hip)
    }

    /// `_bolt_hand`: the firing hand, and how far it is on the handle.
    fn bolt_hand(&self) -> (Vec3, f64) {
        let handle =
            self.holder.xform(self.point(point::CYCLE_AT)) + self.point(point::CYCLE_SHIFT);
        let w = if self.has(flag::IN_SEQUENCE) {
            self.number(number::HANDLE_REACH)
        } else {
            let (f, lead) = self.cycle();
            bolt_reach(f, lead)
        };
        let eased = smoothstep(0.0, 1.0, w);
        let hand = lerp_v(self.point(point::GRIP), handle + BOLT_GRASP, eased)
            + BOLT_ARC.scale((PI * w).sin());
        (hand, w)
    }

    /// `_turn_bolt_hand`: the firing hand's forward and up in the world, `w` of the way to the handle.
    fn bolt_axes(&self, w: f64) -> (Vec3, Vec3) {
        let angle = deg_to_rad(self.number(number::BOLT_LIFT) * self.number(number::CYCLE_LIFT));
        let lift = Xform::from_axis_angle(self.point(point::BOLT_AXIS).normalized(), angle as f32);
        let hand = euler_yxz(self.point(point::BOLT_TURN).scale(PI / 180.0));
        let turn = quat_normalized(quaternion(&basis_mul(&lift.rows, &hand)));
        let eased = quat_slerp([0.0, 0.0, 0.0, 1.0], turn, clampf(w, 0.0, 1.0) as f32);
        let gun = rigid(&self.weapon_global);
        let axis = self.point(point::HAND_AXIS).normalized();
        (
            gun.basis_xform(turn_v(eased, axis)).normalized(),
            gun.basis_xform(turn_v(eased, UP)).normalized(),
        )
    }

    /// The hands on the stowed gun, by the stow's share.
    fn stow(&self, hands: Hands, w: f64) -> Hands {
        let gun = rigid(&self.aim.mul(&self.holder).mul(&self.weapon));
        let axis =
            |own: Vec3, to: Vec3| slerp_v(own.normalized(), gun.basis_xform(to).normalized(), w);
        Hands {
            grip: lerp_v(hands.grip, gun.origin, w),
            fore: lerp_v(hands.fore, gun.xform(STOW_FORE), w),
            grip_axis: axis(hands.grip_axis, STOW_GRIP_AXIS),
            fore_axis: axis(hands.fore_axis, STOW_FORE_AXIS),
        }
    }

    /// The hands frame's transform and the eased near limit.
    fn frame(&self, hands: &Hands, stow: f64) -> (Xform, f64) {
        let nearest = self.number(number::MIN_DISTANCE);
        let to_eye = self.view.mul(&self.animated);
        let across = to_eye
            .mul(&self.aim)
            .mul(&self.holder)
            .basis_xform(RIGHT)
            .length();
        let life = self.number(number::LIFE);
        let life = if life <= 0.0 { 1.0 } else { life };
        let raw = maxf(across as f64 / life, 0.001) / maxf(self.number(number::HANDS_SCALE), 0.01);
        let grip = to_eye.xform(hands.grip);
        let drawn = minf(
            grip.length() as f64,
            to_eye.xform(hands.fore).length() as f64,
        );
        let far = keep_out(raw, drawn, nearest);
        let deep = keep_out(far, -(grip.z as f64), self.number(number::MIN_DEPTH));
        let kept = maxf(deep, far * DEPTH_KEEP_FLOOR);
        let share = kept / maxf(raw, 0.0001);
        let before = self.number(number::KEEP_EASED);
        let eased = if before <= 0.0 {
            share
        } else {
            before + (share - before) * (1.0 - (-14.0 * self.number(number::DELTA)).exp())
        };
        let scale = keep_out(raw * eased, drawn, nearest * KEEP_HARD);
        let eased = scale / maxf(raw, 0.0001);
        let scale = if stow <= 0.0 || !scale.is_finite() || scale <= 0.0 {
            scale
        } else {
            let log = scale.ln();
            (log + (0.0 - log) * clampf(stow, 0.0, 1.0)).exp()
        };
        let shrink = scaling(Vec3::new(1.0, 1.0, 1.0).div_scalar(scale));
        let frame = self
            .view
            .affine_inverse()
            .mul(&shrink)
            .mul(&self.view)
            .mul(&self.animated);
        (frame, eased)
    }

    /// The frame's hands.
    pub fn place(&self) -> Placed {
        let in_sequence = self.has(flag::IN_SEQUENCE);
        let works_bolt = self.has(flag::GRIP_WORKS_BOLT);
        let reload = self.number(number::RELOAD);
        let (support, mut cycle_grip) = self.support();
        let mut fore = self.aim.xform(support);
        let rides_fore = self.cycling() && !self.handle_set() && !works_bolt;
        let edge = if in_sequence {
            edge_weight(reload)
        } else {
            1.0
        };
        if (!self.cycling() || rides_fore) && edge > 0.0 {
            let gun = Xform {
                rows: basis_mul(&self.aim.rows, &self.holder.rows),
                origin: Vec3::default(),
            };
            let up = gun.basis_xform(UP).normalized();
            let kept = self.fore_in_view(fore, up, gun.basis_xform(RIGHT).normalized());
            fore = if in_sequence {
                lerp_v(fore, kept, edge)
            } else {
                kept
            };
        }
        let on_bolt = works_bolt
            && if in_sequence {
                self.has(flag::BOLT_SEQUENCE)
            } else {
                self.cycling()
            };
        let mut bolt_w = 0.0;
        let grip = if on_bolt {
            let (hand, w) = self.bolt_hand();
            bolt_w = w;
            cycle_grip = 0.0;
            hand
        } else if in_sequence {
            self.point(point::GRIP) + self.point(point::RIGHT_OFFSET)
        } else {
            self.point(point::GRIP)
        };
        let turned = bolt_w > 0.0 && self.has(flag::WEAPON);
        let (bolt_forward, bolt_up) = if turned {
            self.bolt_axes(bolt_w)
        } else {
            (FAR, FAR)
        };
        let mut hands = Hands {
            grip: self.aim.xform(grip),
            fore,
            grip_axis: self.aim.basis_xform(self.point(point::GRIP_AXIS)),
            fore_axis: self.aim.basis_xform(self.point(point::FORE_AXIS)),
        };
        let stow = self.number(number::STOW);
        if stow > 0.0 {
            hands = self.stow(hands, stow);
        }
        let framed = self.number(number::HANDS_SCALE) != 1.0
            || self.number(number::MIN_DISTANCE) > 0.0
            || self.number(number::MIN_DEPTH) > 0.0;
        let frame = framed.then(|| self.frame(&hands, stow));
        let arms = self
            .has(flag::ARMS_UNDER)
            .then(|| self.carry.mul(&self.animated.affine_inverse()));
        Placed {
            hands,
            reach: arms.map_or(hands, |x| hands.into_space(&x.affine_inverse())),
            frame: frame.map(|(x, _)| x),
            arms,
            bolt_forward,
            bolt_up,
            bolt_w: if turned { bolt_w } else { 0.0 },
            cycle_grip,
            keep_eased: frame.map_or(self.number(number::KEEP_EASED), |(_, eased)| eased),
        }
    }
}

impl Hands {
    fn into_space(self, to: &Xform) -> Self {
        Self {
            grip: to.xform(self.grip),
            fore: to.xform(self.fore),
            grip_axis: to.basis_xform(self.grip_axis),
            fore_axis: to.basis_xform(self.fore_axis),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers() -> [f64; number::COUNT] {
        let mut n = [0.0; number::COUNT];
        n[number::CYCLE_T] = -1.0;
        n[number::CYCLE_LEN] = 1.0;
        n[number::HANDS_SCALE] = 1.0;
        n[number::LIFE] = 1.0;
        n[number::FORE_LIFT] = 0.1;
        n
    }

    fn points() -> [Vec3; point::COUNT] {
        let mut p = [Vec3::default(); point::COUNT];
        p[point::GRIP] = Vec3::new(0.1, -0.2, -0.4);
        p[point::FORE] = Vec3::new(0.1, -0.2, -0.7);
        p[point::FORE_AIMED] = Vec3::new(0.0, -0.1, -0.7);
        p[point::GRIP_AXIS] = UP;
        p[point::FORE_AXIS] = UP;
        p[point::HAND_AXIS] = Vec3::new(0.0, 0.0, -1.0);
        p[point::BOLT_AXIS] = Vec3::new(0.0, 0.0, 1.0);
        p
    }

    fn place(flags: i64, n: &[f64; number::COUNT], p: &[Vec3; point::COUNT]) -> Placed {
        Input {
            flags,
            numbers: n,
            points: p,
            view: Xform::IDENTITY,
            animated: Xform::IDENTITY,
            aim: Xform::IDENTITY,
            holder: Xform::IDENTITY,
            weapon: Xform::IDENTITY,
            weapon_global: Xform::IDENTITY,
            carry: Xform::IDENTITY,
        }
        .place()
    }

    #[test]
    fn hands_rest_on_the_gun() {
        let (n, p) = (numbers(), points());
        let placed = place(flag::WEAPON | flag::ARMS_UNDER, &n, &p);
        assert_eq!(placed.hands.grip, p[point::GRIP]);
        assert_eq!(placed.hands.fore, p[point::FORE]);
        assert_eq!(placed.reach, placed.hands);
        assert_eq!(placed.frame, None);
        assert_eq!(placed.bolt_forward, FAR);
    }

    #[test]
    fn the_support_hand_is_lifted_into_view() {
        let (mut n, mut p) = (numbers(), points());
        n[number::FOV] = 50.0;
        n[number::SCREEN_MARGIN] = 0.18;
        p[point::FORE] = Vec3::new(0.0, -0.3, -0.7);
        let hip = place(flag::WEAPON, &n, &p).hands.fore;
        assert!(hip.y > -0.3 && hip.y <= -0.2 + 1e-6);
        let sidearm = place(flag::WEAPON | flag::SIDEARM, &n, &p).hands.fore;
        assert_eq!(sidearm, p[point::FORE]);
    }

    #[test]
    fn the_firing_hand_goes_to_the_bolt_and_back() {
        let (mut n, mut p) = (numbers(), points());
        p[point::CYCLE_AT] = Vec3::new(0.05, 0.0, -0.1);
        let flags = flag::WEAPON | flag::GRIP_WORKS_BOLT;
        n[number::CYCLE_T] = 0.4;
        let on = place(flags, &n, &p);
        assert_eq!(on.bolt_w, 1.0);
        assert!(on.hands.grip.distance_to(p[point::CYCLE_AT] + BOLT_GRASP) < 1e-5);
        assert!(on.bolt_forward.is_equal_approx(p[point::HAND_AXIS]));
        n[number::CYCLE_T] = 1.0;
        let back = place(flags, &n, &p);
        assert_eq!((back.bolt_w, back.bolt_up), (0.0, FAR));
        assert!(back.hands.grip.distance_to(p[point::GRIP]) < 1e-6);
    }

    #[test]
    fn a_near_hand_shrinks_the_frame_over_time() {
        let (mut n, p) = (numbers(), points());
        n[number::MIN_DISTANCE] = 0.916_515_16;
        n[number::DELTA] = 0.01;
        let first = place(flag::WEAPON, &n, &p);
        assert!((first.keep_eased - 0.5).abs() < 1e-3);
        n[number::KEEP_EASED] = 0.7;
        let next = place(flag::WEAPON, &n, &p);
        assert!(next.keep_eased > first.keep_eased && next.keep_eased < 0.7);
        assert!(next.frame.is_some());
    }

    #[test]
    fn the_whole_stow_is_one_pose() {
        let below = scaling(Vec3::new(0.5, 0.5, 0.5));
        let a = stowed(&Xform::IDENTITY, &below, 1.0);
        let gun = a.mul(&below);
        assert!(gun.origin.distance_to(STOW_ORIGIN) < 1e-6);
        assert!((scale_of(&gun).x - 0.5).abs() < 1e-5);
        assert_eq!(stowed(&Xform::IDENTITY, &below, 0.0), Xform::IDENTITY);
    }

    #[test]
    fn a_quarter_slerp_keeps_its_length() {
        let half = slerp_v(RIGHT, UP, 0.5);
        assert!((half.length() - 1.0).abs() < 1e-6 && (half.x - half.y).abs() < 1e-6);
    }
}
