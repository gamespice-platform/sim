//! The overlay loop of gs-player-char's figure (`GSHumanoidFigure._apply_overlays`,
//! `GSHumanoidBlend.toward`): a swing, a flinch, a gesture or the held-gun arms written over the
//! locomotion pose, a one-shot one no faster than its turn limit. Which clip, when and how much is
//! the script's choice. Script floats in `f64`, rotations in `f32`.

use gs_sim_math::{Quat, Vec3, quat_mul, quat_normalized, quat_slerp};

use crate::{IDENTITY_Q, Pose, quat_angle_to, quat_axis_angle, quat_inverse};

/// How an overlay is written this frame.
#[derive(Clone, Copy)]
pub struct Blend {
    pub weight: f64,
    /// Above 1.0 the turn from the pose goes past the clip's own (a flinch).
    pub gain: f64,
    /// The most a bone may turn since the last frame, radians; `None` for a loop.
    pub most: Option<f64>,
}

/// `Quaternion.get_angle()`.
fn quat_angle(q: Quat) -> f32 {
    2.0 * q[3].clamp(-1.0, 1.0).acos()
}

/// `Quaternion.get_axis()`.
fn quat_axis(q: Quat) -> Vec3 {
    let v = Vec3::new(q[0], q[1], q[2]);
    if f64::from(q[3].abs()) > 1.0 - 0.00001 {
        return v;
    }
    let r = 1.0 / (1.0 - q[3] * q[3]).sqrt();
    Vec3::new(v.x * r, v.y * r, v.z * r)
}

/// `GSHumanoidBlend.toward`.
pub fn toward(from: Quat, to: Quat, weight: f64, gain: f64) -> Quat {
    if gain == 1.0 {
        return quat_slerp(from, to, weight as f32);
    }
    let mut d = quat_normalized(quat_mul(quat_inverse(from), to));
    if d[3] < 0.0 {
        d = d.map(|c| -c);
    }
    let angle = f64::from(quat_angle(d));
    if angle < 0.0001 {
        return from;
    }
    let turn = quat_axis_angle(quat_axis(d).normalized(), (angle * weight * gain) as f32);
    quat_mul(from, turn)
}

/// `Quaternion.is_normalized()`.
fn unit(q: Quat) -> bool {
    let lsq = q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3];
    lsq == 1.0 || (lsq - 1.0).abs() < 0.001
}

/// One figure's overlay: what a one-shot one drew last, by its place in the clip's bones.
#[derive(Default)]
pub struct Overlay {
    last: Vec<Quat>,
}

impl Overlay {
    /// Nothing plays: the next one-shot overlay starts free.
    pub fn rest(&mut self) {
        self.last.clear();
    }

    /// Writes `bone`, the `slot`th of the clip, toward `sample`.
    pub fn write<P: Pose>(&mut self, p: &mut P, slot: usize, bone: i32, sample: Quat, b: &Blend) {
        let mut target = toward(p.rot(bone), sample, b.weight, b.gain);
        if let Some(most) = b.most {
            if self.last.len() <= slot {
                self.last.resize(slot + 1, IDENTITY_Q);
            }
            let last = self.last[slot];
            if last != IDENTITY_Q && unit(last) {
                let angle = f64::from(quat_angle_to(last, target));
                if angle > most && angle > 0.0 {
                    target = quat_slerp(last, target, (most / angle) as f32);
                }
            }
            self.last[slot] = target;
        }
        p.set_rot(bone, target);
    }
}

/// Turns `head` forward by as much as `body` is laid back past `rest`: the held gun's chest and head are written over the
/// clip's, so a slide's own level head is lost. From the drawn pose, so it eases with the clips. The rig faces +Z.
pub fn level_head<P: Pose>(p: &mut P, body: i32, rest: Quat, head: i32) {
    let q = quat_mul(p.rot(body), quat_inverse(rest));
    let mut turn = 2.0 * f64::from(q[0]).atan2(f64::from(q[3]));
    if turn > std::f64::consts::PI {
        turn -= std::f64::consts::TAU;
    } else if turn < -std::f64::consts::PI {
        turn += std::f64::consts::TAU;
    }
    if turn < 0.0 {
        let up = quat_axis_angle(Vec3::new(1.0, 0.0, 0.0), -turn as f32);
        p.set_rot(head, quat_normalized(quat_mul(up, p.rot(head))));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gs_sim_math::Xform;

    const X: Vec3 = Vec3::new(1.0, 0.0, 0.0);

    struct One(Quat);

    impl Pose for One {
        fn parent(&self, _bone: i32) -> i32 {
            -1
        }
        fn pose(&self, _bone: i32) -> Xform {
            Xform::IDENTITY
        }
        fn rot(&self, _bone: i32) -> Quat {
            self.0
        }
        fn set_rot(&mut self, _bone: i32, q: Quat) {
            self.0 = q;
        }
        fn set_pos(&mut self, _bone: i32, _v: Vec3) {}
    }

    fn near(a: Quat, b: Quat) -> bool {
        quat_angle_to(a, b) < 0.002
    }

    #[test]
    fn a_gain_turns_past_the_clip() {
        let (from, to) = (quat_axis_angle(X, 0.1), quat_axis_angle(X, 0.3));
        assert!(near(toward(from, to, 0.5, 1.0), quat_axis_angle(X, 0.2)));
        assert!(near(toward(from, to, 1.0, 2.0), quat_axis_angle(X, 0.5)));
        assert_eq!(toward(from, from, 1.0, 2.0), from);
    }

    struct Two([Quat; 2]);

    impl Pose for Two {
        fn parent(&self, bone: i32) -> i32 {
            bone - 1
        }
        fn pose(&self, _bone: i32) -> Xform {
            Xform::IDENTITY
        }
        fn rot(&self, bone: i32) -> Quat {
            self.0[bone as usize]
        }
        fn set_rot(&mut self, bone: i32, q: Quat) {
            self.0[bone as usize] = q;
        }
        fn set_pos(&mut self, _bone: i32, _v: Vec3) {}
    }

    #[test]
    fn a_laid_back_body_keeps_its_head_level() {
        let rest = quat_axis_angle(X, 0.1);
        let mut p = Two([quat_axis_angle(X, -0.3), IDENTITY_Q]);
        level_head(&mut p, 0, rest, 1);
        assert!(near(p.0[1], quat_axis_angle(X, 0.4)));
        let mut p = Two([quat_axis_angle(X, 0.5), IDENTITY_Q]);
        level_head(&mut p, 0, rest, 1);
        assert_eq!(p.0[1], IDENTITY_Q);
    }

    #[test]
    fn a_one_shot_turns_no_faster_than_its_limit() {
        let mut o = Overlay::default();
        let b = Blend {
            weight: 1.0,
            gain: 1.0,
            most: Some(0.1),
        };
        let mut p = One(IDENTITY_Q);
        o.write(&mut p, 0, 0, quat_axis_angle(X, 0.2), &b);
        assert!(near(p.0, quat_axis_angle(X, 0.2)));
        o.write(&mut p, 0, 0, quat_axis_angle(X, 1.0), &b);
        assert!(near(p.0, quat_axis_angle(X, 0.3)));
        o.rest();
        o.write(&mut p, 0, 0, quat_axis_angle(X, 1.0), &b);
        assert!(near(p.0, quat_axis_angle(X, 1.0)));
    }

    #[test]
    fn a_loop_is_not_limited() {
        let mut o = Overlay::default();
        let b = Blend {
            weight: 1.0,
            gain: 1.0,
            most: None,
        };
        let mut p = One(quat_axis_angle(X, 0.1));
        o.write(&mut p, 0, 0, quat_axis_angle(X, 1.5), &b);
        assert!(near(p.0, quat_axis_angle(X, 1.5)));
    }
}
