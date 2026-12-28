//! A figure swimming or on a ladder, laid over its clip: the arms and legs put by two-bone IK
//! (crawl stroke and flutter kick, treading when still; hands and feet on rungs, driven by the
//! distance climbed) and where the held item is stowed on the back.
//!
//! Skeleton space is the kit's: +Y up the body, +Z out of the chest, +X the `.L` side. Figure space
//! is the drawn figure's: metres, +Y up, -Z forward.

use crate::{Pose, ankle, basis_rotation, global_pose, quat_inverse, quat_xform, two_bone_to};
use gs_sim_math::{Quat, Vec3, Xform, clampf, quat_mul, quat_normalized, quat_slerp};

use std::f64::consts::TAU;

pub const NONE: i32 = 0;
pub const SWIM: i32 = 1;
pub const CLIMB: i32 = 2;
/// Only the held item on the back: the body is left to its clip (an emote with the hands free).
pub const STOW: i32 = 3;
/// Drops the pose at once: a death or a seat takes the body over.
pub const DROP: i32 = -1;

/// The pose a figure wants: [`DROP`] when something else holds the body (`off`), else the water or
/// the ladder it is in, else [`STOW`] when only the item is wanted off the hands (`sling`).
pub fn mode_of(off: bool, swim: bool, climb: bool, sling: bool) -> i32 {
    match (off, swim, climb, sling) {
        (true, ..) => DROP,
        (_, true, ..) => SWIM,
        (_, _, true, _) => CLIMB,
        (.., true) => STOW,
        _ => NONE,
    }
}

/// A climbing hand's lowest grip, over its shoulder: the reach above it is the travel.
const HAND_LOW: f64 = 0.02;
const BLEND_SECONDS: f64 = 0.25;
/// Speeds (m/s) between which treading turns into the stroke.
const TREAD_SPEED: f64 = 0.2;
const STROKE_SPEED: f64 = 1.5;
/// The share of a hand's cycle it stays on its rung.
const ON_RUNG: f64 = 0.65;
/// A foot's: just half, as a short leg folds under the hip on a longer travel.
const FOOT_ON_RUNG: f64 = 0.5;
/// A climbing foot's lowest rung over the figure's floor.
const FOOT_LOW: f64 = 0.12;
/// How far short of the rung a foot's ankle stays: the shoe reaches the rest.
const FOOT_SHORT: f64 = 0.16;
/// A climber's hips over the lowest foot and back from it, in leg lengths: a leg just short of straight.
const HIPS_UP: f64 = 0.86;
const HIPS_BACK: f64 = 0.42;
/// The stowed item's muzzle, radians from straight up the back, on land and swimming.
const MUZZLE_UP: f64 = std::f64::consts::FRAC_PI_6;
const MUZZLE_DOWN: f64 = -2.5;
/// Metres the stowed item's grip sits behind the torso bone unless the figure says otherwise: a
/// thin body's own back is nearer, and the item floats behind it there.
pub const SLING_BACK: f64 = 0.17;

/// One limb: the upper and lower bones, the end bone (a hand under `lower`, or a foot control under
/// the root) and, for a foot, its place and turn at rest in the lower bone's frame and its own rest turn.
#[derive(Clone, Copy, Debug, Default)]
pub struct Limb {
    pub upper: i32,
    pub lower: i32,
    pub end: i32,
    pub end_local: Vec3,
    pub end_turn: Quat,
    pub end_rest: Quat,
}

/// The bones posed, `.L` first; `spine` are the bones put back to rest (abdomen, torso, shoulders,
/// neck) with their rest rotations.
#[derive(Clone, Debug, Default)]
pub struct Bones {
    pub arms: [Limb; 2],
    pub legs: [Limb; 2],
    pub spine: Vec<(i32, Quat)>,
    pub neck: i32,
}

#[derive(Clone, Copy, Debug)]
pub struct Motion {
    pub mode: i32,
    pub delta: f64,
    pub speed: f64,
    pub vertical: f64,
    /// The figure's height in the world.
    pub height: f64,
    /// Rung spacing in metres; 0 leaves the ladder to the clip.
    pub rung: f64,
    /// How far ahead of the figure the rungs are.
    pub reach: f64,
    /// Radians a shoe turns off its shin at most; 0 holds nothing.
    pub ankle: f64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Traverse {
    weight: f64,
    mode: i32,
    stroke: f64,
    swim_phase: f64,
    climbed: f64,
    last_height: Option<f64>,
    /// How far the stowed item is swung over, muzzle to the hip: a swimmer's head is up where it was.
    slung_down: f64,
}

fn smooth(a: f64, b: f64, x: f64) -> f64 {
    let t = clampf((x - a) / (b - a), 0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn v(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x as f32, y as f32, z as f32)
}

fn mix(a: Vec3, b: Vec3, t: f64) -> Vec3 {
    a + (b - a).scale(t)
}

/// A limb's height over its rung cycle: 1 at the top of its travel, 0 at the bottom. It sinks with
/// the body while it holds the rung and goes up in the rest of the cycle. Also how far off the rung.
fn rung_cycle(u: f64, on: f64) -> (f64, f64) {
    let u = u.rem_euclid(1.0);
    if u < on {
        (1.0 - u / on, 0.0)
    } else {
        let t = (u - on) / (1.0 - on);
        (smooth(0.0, 1.0, t), (t * TAU / 2.0).sin())
    }
}

impl Traverse {
    pub fn weight(&self) -> f64 {
        self.weight
    }

    /// Eases the pose in or out and advances its phases.
    pub fn advance(&mut self, m: &Motion) {
        let on = m.mode == SWIM || m.mode == STOW || (m.mode == CLIMB && m.rung > 0.0);
        if m.mode == DROP {
            *self = Self::default();
            return;
        }
        if on {
            if self.mode != m.mode {
                self.mode = m.mode;
                self.stroke = smooth(TREAD_SPEED, STROKE_SPEED, m.speed);
                self.climbed = 0.0;
                self.last_height = None;
            }
            let to = if m.mode == SWIM { 1.0 } else { 0.0 };
            let step = m.delta / BLEND_SECONDS;
            self.slung_down = if self.weight > 0.0 {
                self.slung_down + clampf(to - self.slung_down, -step, step)
            } else {
                to
            };
            self.weight = (self.weight + step).min(1.0);
        } else {
            self.weight = (self.weight - m.delta / BLEND_SECONDS).max(0.0);
        }
        if m.mode == SWIM {
            let to = smooth(TREAD_SPEED, STROKE_SPEED, m.speed);
            self.stroke += clampf(to - self.stroke, -2.0 * m.delta, 2.0 * m.delta);
            // A stroke cycle is quicker the faster the swimmer; treading keeps its own beat.
            let rate = 0.8 + self.stroke * (clampf(m.speed / 4.0, 0.3, 1.0) - 0.3);
            self.swim_phase = (self.swim_phase + m.delta * rate).rem_euclid(1.0);
        } else if m.mode == CLIMB {
            // The distance the figure really moved; a figure held still by its drawer goes by its velocity.
            let moved = self.last_height.map_or(0.0, |y| m.height - y);
            self.climbed += if moved.abs() > 1e-5 && moved.abs() < 0.5 {
                moved
            } else {
                m.vertical * m.delta
            };
            self.last_height = Some(m.height);
        }
    }

    /// Lays the pose on the skeleton at its weight. `to_figure` is skeleton space to figure space.
    pub fn apply<P: Pose>(&self, p: &mut P, bones: &Bones, to_figure: &Xform, m: &Motion) {
        let w = self.weight;
        if w <= 0.0 || self.mode == STOW {
            return;
        }
        for &(bone, rest) in &bones.spine {
            let q = quat_slerp(p.rot(bone), rest, w as f32);
            p.set_rot(bone, q);
        }
        if self.mode == SWIM {
            self.swim(p, bones, m.ankle);
        } else {
            self.climb(p, bones, to_figure, m);
        }
    }

    fn swim<P: Pose>(&self, p: &mut P, bones: &Bones, ankle: f64) {
        let (w, s) = (self.weight, self.stroke);
        // The head up out of the water while the body lies forward.
        turn_about_x(p, bones.neck, -0.55 * s * w);
        for (i, arm) in bones.arms.iter().enumerate() {
            let out = if i == 0 { 1.0 } else { -1.0 };
            let half = i as f64 * 0.5;
            let shoulder = global_pose(p, arm.upper).origin;
            let len = limb_length(p, arm);
            // Crawl: reach ahead (+Y), pull under the chest (+Z), recover over the back (-Z).
            let a = (self.swim_phase + half) * TAU;
            let (sin, cos) = (a.sin(), a.cos());
            let recover = (-sin).max(0.0);
            let crawl = v(
                out * (0.1 + 0.45 * recover) * len,
                cos * 0.96 * len,
                sin * if sin > 0.0 { 0.55 } else { 0.4 } * len,
            );
            // Treading: the hands scull in and out in front of the chest.
            let b = (self.swim_phase * 2.0) * TAU;
            let tread = v(
                out * (0.55 + 0.25 * b.sin()) * len,
                (-0.3 + 0.05 * (2.0 * b).sin()) * len,
                (0.55 + 0.12 * b.cos()) * len,
            );
            let pole = v(out, -0.3, -0.6 * s - 0.2);
            two_bone_to(
                p,
                arm.upper,
                arm.lower,
                p.pose(arm.end).origin,
                shoulder + mix(tread, crawl, s),
                pole,
                w,
            );
        }
        for (i, leg) in bones.legs.iter().enumerate() {
            let out = if i == 0 { 1.0 } else { -1.0 };
            let half = i as f64 * 0.5;
            let hip = global_pose(p, leg.upper).origin;
            let len = limb_length(p, leg);
            // Flutter: three beats a stroke, the legs opposite.
            let k = (self.swim_phase * 3.0 + half) * TAU;
            let swing = 0.38 * k.sin();
            let bend = 0.96 - 0.05 * (k + 1.2).sin().max(0.0);
            let flutter = v(
                out * 0.04 * len,
                -swing.cos() * bend * len,
                swing.sin() * len,
            );
            // Eggbeater: each foot circles under its hip, knees bent and apart.
            let e = (self.swim_phase * 2.0 + half) * TAU;
            let beater = v(
                out * (0.22 + 0.16 * e.cos()) * len,
                (-0.72 - 0.14 * e.sin()) * len,
                (0.02 + 0.26 * e.cos()) * len,
            );
            let goal = hip + mix(beater, flutter, s);
            let pole = v(out * 0.4 * (1.0 - s), 0.0, 1.0);
            // Toes pointed in the stroke, level in the tread.
            pose_leg(p, leg, goal, pole, w, Some(0.35 * s + 0.3), ankle);
        }
    }

    fn climb<P: Pose>(&self, p: &mut P, bones: &Bones, to_figure: &Xform, m: &Motion) {
        let w = self.weight;
        let into = to_figure.affine_inverse();
        let period = 2.0 * m.rung.max(0.01);
        let travel = ON_RUNG * period;
        let u = self.climbed / period;
        self.stand_on_rungs(p, bones, to_figure, m);
        for (i, arm) in bones.arms.iter().enumerate() {
            let shoulder = global_pose(p, arm.upper).origin;
            let at = to_figure.xform(shoulder);
            let side = if at.x < 0.0 { -1.0 } else { 1.0 };
            let (up, off) = rung_cycle(u + i as f64 * 0.5, ON_RUNG);
            let goal = v(
                side * 0.2,
                f64::from(at.y) + HAND_LOW + up * travel,
                -(m.reach - 0.06 * off),
            );
            let pole = into.xform(v(side, -0.6, 0.1)) - into.xform(Vec3::default());
            two_bone_to(
                p,
                arm.upper,
                arm.lower,
                p.pose(arm.end).origin,
                into.xform(goal),
                pole,
                w,
            );
        }
        // Each foot goes with the other side's hand.
        for (i, leg) in bones.legs.iter().enumerate() {
            let at = to_figure.xform(global_pose(p, leg.upper).origin);
            let side = if at.x < 0.0 { -1.0 } else { 1.0 };
            let (up, off) = rung_cycle(u + (1 - i) as f64 * 0.5, FOOT_ON_RUNG);
            let goal = v(
                side * 0.15,
                FOOT_LOW + up * FOOT_ON_RUNG * period,
                -(m.reach - FOOT_SHORT - 0.07 * off),
            );
            let pole = into.xform(v(side * 0.5, 0.0, -1.0)) - into.xform(Vec3::default());
            pose_leg(p, leg, into.xform(goal), pole, w, None, m.ankle);
        }
    }

    /// Lifts the body over its feet: the climb clip squats, which folds the legs up past the hips.
    fn stand_on_rungs<P: Pose>(&self, p: &mut P, bones: &Bones, to_figure: &Xform, m: &Motion) {
        let legs = &bones.legs;
        let hip = |i: usize| to_figure.xform(global_pose(p, legs[i].upper).origin);
        let now = mix(hip(0), hip(1), 0.5);
        let scale = f64::from((to_figure.xform(v(0.0, 1.0, 0.0)) - to_figure.origin).length());
        let len = limb_length(p, &legs[0]) * scale;
        let to = v(
            f64::from(now.x),
            FOOT_LOW + HIPS_UP * len,
            HIPS_BACK * len - (m.reach - FOOT_SHORT),
        );
        let into = to_figure.affine_inverse();
        let by = (into.xform(to) - into.xform(now)).scale(self.weight);
        let body = p.parent(legs[0].upper);
        let parent = global_pose(p, p.parent(body)).affine_inverse();
        let at = p.pose(body).origin + (parent.xform(by) - parent.xform(Vec3::default()));
        p.set_pos(body, at);
    }

    /// Where the held item goes on the back, in skeleton space, with -Z (its muzzle) up over the
    /// shoulder, or down past the hip for a swimmer: none unless posing. `torso_rest` is the torso's skeleton-space rest rotation,
    /// `back` the metres behind the torso bone ([`SLING_BACK`]).
    pub fn stow<P: Pose>(&self, p: &P, torso: i32, torso_rest: Quat, back: f64) -> Option<Xform> {
        if self.weight <= 0.0 {
            return None;
        }
        let at = global_pose(p, torso);
        let turn = quat_normalized(quat_mul(basis_rotation(&at), quat_inverse(torso_rest)));
        let x = quat_xform(turn, v(0.0, 0.0, 1.0));
        let down = smooth(0.0, 1.0, self.slung_down);
        let (sin, cos) = (MUZZLE_UP + (MUZZLE_DOWN - MUZZLE_UP) * down).sin_cos();
        let y = quat_xform(turn, v(-cos, sin, 0.0));
        let z = quat_xform(turn, v(-sin, -cos, 0.0));
        let grip = mix(v(-0.07, -0.02, -back), v(0.05, -0.05, -back), down);
        Some(Xform {
            rows: [
                Vec3::new(x.x, y.x, z.x),
                Vec3::new(x.y, y.y, z.y),
                Vec3::new(x.z, y.z, z.z),
            ],
            origin: at.origin + quat_xform(turn, grip),
        })
    }
}

fn limb_length<P: Pose>(p: &P, limb: &Limb) -> f64 {
    let upper = global_pose(p, limb.upper);
    let lower = global_pose(p, limb.lower);
    let end = if limb.end_local == Vec3::default() {
        p.pose(limb.end).origin
    } else {
        limb.end_local
    };
    f64::from((lower.origin - upper.origin).length())
        + f64::from((lower.xform(end) - lower.origin).length())
}

/// Turns `bone` about the skeleton's X axis.
fn about_x(angle: f64) -> Quat {
    let half = angle as f32 * 0.5;
    [half.sin(), 0.0, 0.0, half.cos()]
}

fn turn_about_x<P: Pose>(p: &mut P, bone: i32, angle: f64) {
    let parent = basis_rotation(&global_pose(p, p.parent(bone)));
    let turn = about_x(angle);
    let q = quat_mul(
        quat_mul(quat_mul(quat_inverse(parent), turn), parent),
        p.rot(bone),
    );
    p.set_rot(bone, quat_normalized(q));
}

/// A leg to `goal`, then its foot control to where the shin ends: with `point` following the
/// shin with the toes turned down by that angle, else sole down, within `ankle` of the shin (0 leaves it
/// as posed: a clip's own shoe turns as its body does, not as this leg).
fn pose_leg<P: Pose>(
    p: &mut P,
    leg: &Limb,
    goal: Vec3,
    pole: Vec3,
    w: f64,
    point: Option<f64>,
    ankle: f64,
) {
    let reached = two_bone_to(p, leg.upper, leg.lower, leg.end_local, goal, pole, w);
    let parent = global_pose(p, p.parent(leg.end));
    let local = parent.affine_inverse().xform(reached);
    let now = p.pose(leg.end).origin;
    p.set_pos(leg.end, mix(now, local, w));
    let shin = basis_rotation(&global_pose(p, leg.lower));
    let turn = basis_rotation(&parent);
    let toes = match point {
        Some(angle) => ankle::held(about_x(angle), ankle),
        None if ankle > 0.0 => {
            let flat = quat_mul(leg.end_rest, quat_inverse(leg.end_turn));
            ankle::held(quat_mul(quat_inverse(shin), flat), ankle)
        }
        None => return,
    };
    let want = quat_mul(shin, quat_mul(toes, leg.end_turn));
    let q = quat_normalized(quat_mul(quat_inverse(turn), want));
    p.set_rot(leg.end, quat_slerp(p.rot(leg.end), q, w as f32));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn motion(mode: i32, vertical: f64) -> Motion {
        Motion {
            mode,
            delta: 0.1,
            speed: 0.0,
            vertical,
            height: 0.0,
            rung: 0.3,
            reach: 0.34,
            ankle: 0.0,
        }
    }

    #[test]
    fn eases_in_out_and_drops() {
        let mut t = Traverse::default();
        t.advance(&motion(SWIM, 0.0));
        assert!(t.weight() > 0.3 && t.weight() < 0.5);
        for _ in 0..5 {
            t.advance(&motion(SWIM, 0.0));
        }
        assert_eq!(t.weight(), 1.0);
        t.advance(&motion(NONE, 0.0));
        assert!(t.weight() < 1.0 && t.weight() > 0.0);
        t.advance(&motion(DROP, 0.0));
        assert_eq!(t.weight(), 0.0);
    }

    #[test]
    fn a_sling_stows_without_posing() {
        assert_eq!(mode_of(false, false, false, true), STOW);
        assert_eq!(mode_of(false, false, true, true), CLIMB);
        assert_eq!(mode_of(true, false, false, true), DROP);
        let mut t = Traverse::default();
        for _ in 0..4 {
            t.advance(&motion(STOW, 0.0));
        }
        assert_eq!(t.weight(), 1.0);
    }

    #[test]
    fn climbs_by_distance() {
        let mut t = Traverse::default();
        for _ in 0..6 {
            t.advance(&motion(CLIMB, 1.0));
        }
        assert!((t.climbed - 0.6).abs() < 1e-9);
        let mut off = Traverse::default();
        off.advance(&Motion {
            rung: 0.0,
            ..motion(CLIMB, 1.0)
        });
        assert_eq!(off.weight(), 0.0);
    }

    #[test]
    fn a_held_limb_sinks_with_the_body() {
        let period = 0.6;
        let (a, _) = rung_cycle(0.1, ON_RUNG);
        let (b, _) = rung_cycle(0.1 + 0.06 / period, ON_RUNG);
        assert!(((a - b) * ON_RUNG * period - 0.06).abs() < 1e-9);
    }

    /// Body (0) with a thigh, shin and shoe control each side; the shoes hang off the root bone.
    fn climber() -> (crate::tests::Bones, Bones) {
        let mut b = crate::tests::Bones {
            parent: vec![-1, 0, 1, 2, 0, 1, 5, 0],
            rot: vec![[0.0, 0.0, 0.0, 1.0]; 8],
            pos: vec![
                v(0.0, 0.0, 0.0),
                v(0.0, 0.3, -0.12),
                v(0.12, 0.0, 0.0),
                v(0.0, -0.25, 0.0),
                v(0.12, 0.0, 0.0),
                v(-0.12, 0.0, 0.0),
                v(0.0, -0.25, 0.0),
                v(-0.12, 0.0, 0.0),
            ],
        };
        b.parent[3] = 2;
        let leg = |upper: i32, lower: i32, end: i32| Limb {
            upper,
            lower,
            end,
            end_local: v(0.0, -0.25, 0.0),
            end_turn: [0.0, 0.0, 0.0, 1.0],
            end_rest: [0.0, 0.0, 0.0, 1.0],
        };
        let bones = Bones {
            legs: [leg(2, 3, 4), leg(5, 6, 7)],
            ..Bones::default()
        };
        (b, bones)
    }

    #[test]
    fn a_climber_stands_over_the_rungs_with_its_feet_in_reach() {
        // Figure space is the skeleton turned to face -Z.
        let to_figure = Xform {
            rows: [v(-1.0, 0.0, 0.0), v(0.0, 1.0, 0.0), v(0.0, 0.0, -1.0)],
            origin: Vec3::default(),
        };
        let m = Motion {
            ankle: 0.7,
            ..motion(CLIMB, 1.0)
        };
        let t = Traverse {
            weight: 1.0,
            mode: CLIMB,
            ..Traverse::default()
        };
        for step in 0..12 {
            let (mut p, bones) = climber();
            let t = Traverse {
                climbed: step as f64 * 0.05,
                ..t
            };
            t.stand_on_rungs(&mut p, &bones, &to_figure, &m);
            for (i, leg) in bones.legs.iter().enumerate() {
                let hip = to_figure.xform(global_pose(&p, leg.upper).origin);
                let (up, off) = rung_cycle(t.climbed / 0.6 + (1 - i) as f64 * 0.5, FOOT_ON_RUNG);
                let foot = v(
                    f64::from(hip.x),
                    FOOT_LOW + up * FOOT_ON_RUNG * 0.6,
                    -(m.reach - FOOT_SHORT - 0.07 * off),
                );
                assert!(foot.y < hip.y - 0.1);
                assert!((foot - hip).length() < 0.5);
            }
        }
    }

    #[test]
    fn a_climbers_shoe_ignores_the_clips_turn() {
        let bone = |turn: Quat| {
            let (mut p, bones) = climber();
            p.rot[4] = turn;
            let leg = &bones.legs[0];
            pose_leg(
                &mut p,
                leg,
                v(0.12, -0.1, 0.1),
                v(0.12, 0.1, 0.5),
                1.0,
                None,
                0.7,
            );
            p.rot[4]
        };
        let (a, b) = (bone([0.0, 0.0, 0.0, 1.0]), bone([1.0, 0.0, 0.0, 0.0]));
        let dot: f32 = (0..4).map(|i| a[i] * b[i]).sum();
        assert!(dot.abs() > 0.9999);
    }

    #[test]
    fn the_stowed_item_sits_as_far_back_as_asked() {
        let (p, _) = climber();
        let mut t = Traverse::default();
        for _ in 0..6 {
            t.advance(&motion(CLIMB, 0.0));
        }
        let z = |back: f64| t.stow(&p, 0, [0.0, 0.0, 0.0, 1.0], back).unwrap().origin.z;
        assert!((z(0.12) - z(SLING_BACK) - 0.05).abs() < 1e-4);
    }

    #[test]
    fn a_swimmers_item_points_down_the_back() {
        let (p, _) = climber();
        let muzzle = |mode: i32| {
            let mut t = Traverse::default();
            for _ in 0..6 {
                t.advance(&motion(mode, 0.0));
            }
            let at = t.stow(&p, 0, [0.0, 0.0, 0.0, 1.0], SLING_BACK).unwrap();
            -at.rows[1].z
        };
        assert!(muzzle(CLIMB) > 0.8);
        assert!(muzzle(SWIM) < -0.7);
    }
}
