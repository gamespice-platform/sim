//! Blows and throws of a hand weapon as others see them: a knife slash and stab, a punch, and the
//! two releases (a knife, a grenade). Both arms are solved to keyed hand positions and the chest
//! turns and leans with them, over whatever clip the figure plays.

use crate::body::two_bone_reach;
use crate::{Pose, UP, chain_rotation, global_pose, quat_axis_angle, quat_inverse, two_bone_from};
use gs_sim_math::{Quat, Vec3, Xform, quat_mul, quat_normalized};

pub const SLASH: i64 = 0;
pub const STAB: i64 = 1;
pub const PUNCH: i64 = 2;
pub const KNIFE_THROW: i64 = 3;
pub const GRENADE_THROW: i64 = 4;
/// The body under a gun bash: hips, legs, chest and head only.
pub const BASH: i64 = 5;

/// One key. Hands are from their own shoulder in arm lengths, in the figure's frame (+X right,
/// +Y up, -Z forward). `twist` is degrees the right shoulder is drawn back, `lean` degrees the chest
/// goes forward and `hips` moves the pelvis in leg lengths, the feet staying put.
#[derive(Clone, Copy, Debug)]
pub struct Key {
    pub at: f64,
    pub right: [f32; 3],
    pub right_pole: [f32; 3],
    pub left: [f32; 3],
    pub left_pole: [f32; 3],
    pub twist: f32,
    pub lean: f32,
    pub hips: [f32; 3],
}

#[allow(clippy::too_many_arguments)]
const fn key(
    at: f64,
    right: [f32; 3],
    right_pole: [f32; 3],
    left: [f32; 3],
    left_pole: [f32; 3],
    twist: f32,
    lean: f32,
    hips: [f32; 3],
) -> Key {
    Key {
        at,
        right,
        right_pole,
        left,
        left_pole,
        twist,
        lean,
        hips,
    }
}

const fn body_key(at: f64, twist: f32, lean: f32, hips: [f32; 3]) -> Key {
    key(at, GUARD, GUARD_POLE, GUARD, GUARD_POLE, twist, lean, hips)
}

/// The free hand up at the chin, on its own side.
const GUARD: [f32; 3] = [0.08, -0.12, -0.42];
const GUARD_POLE: [f32; 3] = [-0.8, -0.8, 0.2];
/// The throwing hand fully cocked, beside and behind the ear.
const COCKED: [f32; 3] = [0.12, 0.42, 0.42];
const COCKED_POLE: [f32; 3] = [1.0, -0.1, 0.5];
/// The free arm aiming a throw.
const AIMING: [f32; 3] = [0.05, 0.05, -0.85];
const AIMING_POLE: [f32; 3] = [-1.0, -0.6, 0.1];
/// A free arm swung down and back to balance the other.
const SWUNG: [f32; 3] = [-0.4, -0.55, 0.2];
const SWUNG_POLE: [f32; 3] = [-1.0, 0.0, 0.6];

/// High on the right, across the front, out low on the left; the free arm leads, then swings out.
const SLASH_KEYS: [Key; 3] = [
    key(
        0.22,
        [0.5, 0.42, 0.12],
        [1.0, -0.3, 0.5],
        [0.05, -0.1, -0.7],
        GUARD_POLE,
        36.0,
        -7.0,
        [0.08, -0.04, 0.1],
    ),
    key(
        0.48,
        [-0.1, 0.0, -0.95],
        [1.0, -0.6, 0.1],
        [-0.45, -0.3, -0.2],
        SWUNG_POLE,
        -12.0,
        14.0,
        [-0.03, -0.1, -0.16],
    ),
    key(
        0.7,
        [-0.75, -0.52, -0.38],
        [0.4, -1.0, 0.2],
        SWUNG,
        SWUNG_POLE,
        -44.0,
        22.0,
        [-0.1, -0.12, -0.12],
    ),
];
/// Drawn back to the hip, driven straight ahead with the weight behind it, held, and back.
const STAB_KEYS: [Key; 3] = [
    key(
        0.25,
        [0.22, -0.36, 0.3],
        [0.6, -0.2, 1.0],
        [0.0, -0.05, -0.75],
        GUARD_POLE,
        36.0,
        -9.0,
        [0.03, -0.07, 0.16],
    ),
    key(
        0.57,
        [-0.16, -0.04, -0.98],
        [1.0, -1.0, 0.0],
        SWUNG,
        SWUNG_POLE,
        -28.0,
        20.0,
        [0.0, -0.15, -0.26],
    ),
    key(
        0.7,
        [-0.16, -0.06, -0.94],
        [1.0, -0.8, 0.0],
        SWUNG,
        SWUNG_POLE,
        -30.0,
        18.0,
        [0.0, -0.13, -0.23],
    ),
];
/// The rear hand chambered at the ribs and driven through the mark, the lead hand back to the chin.
const PUNCH_KEYS: [Key; 3] = [
    key(
        0.26,
        [0.25, -0.22, 0.08],
        [0.8, -0.6, 0.6],
        [0.08, 0.0, -0.68],
        GUARD_POLE,
        34.0,
        -5.0,
        [0.06, -0.06, 0.12],
    ),
    key(
        0.57,
        [-0.2, 0.08, -0.98],
        [1.0, -0.4, 0.0],
        [0.0, -0.1, -0.2],
        GUARD_POLE,
        -34.0,
        15.0,
        [-0.04, -0.1, -0.24],
    ),
    key(
        0.69,
        [-0.2, 0.05, -0.93],
        [1.0, -0.5, 0.0],
        [0.0, -0.1, -0.24],
        GUARD_POLE,
        -32.0,
        14.0,
        [-0.04, -0.09, -0.21],
    ),
];
/// A quick flick from the ear, straight at the mark, the hand carried on down.
const KNIFE_KEYS: [Key; 3] = [
    key(
        0.1,
        COCKED,
        COCKED_POLE,
        AIMING,
        AIMING_POLE,
        34.0,
        -12.0,
        [0.05, -0.02, 0.14],
    ),
    key(
        0.38,
        [-0.02, 0.2, -0.95],
        [1.0, -0.6, 0.2],
        [-0.3, -0.35, -0.15],
        SWUNG_POLE,
        -18.0,
        16.0,
        [-0.03, -0.1, -0.2],
    ),
    key(
        0.68,
        [-0.55, -0.55, -0.55],
        [1.0, -0.4, 0.3],
        SWUNG,
        SWUNG_POLE,
        -36.0,
        28.0,
        [-0.07, -0.14, -0.22],
    ),
];
/// A long overhand lob: down and far back, over the shoulder, down across the body.
const GRENADE_KEYS: [Key; 4] = [
    key(
        0.22,
        [0.4, -0.05, 0.72],
        [0.6, -1.0, 0.2],
        [0.05, 0.25, -0.9],
        AIMING_POLE,
        48.0,
        -18.0,
        [0.08, -0.09, 0.2],
    ),
    key(
        0.4,
        [0.25, 0.75, 0.05],
        [1.0, 0.0, 0.3],
        AIMING,
        AIMING_POLE,
        10.0,
        -4.0,
        [0.0, -0.04, 0.0],
    ),
    key(
        0.56,
        [-0.02, 0.45, -0.88],
        [1.0, -0.2, 0.2],
        [-0.35, -0.35, -0.3],
        SWUNG_POLE,
        -22.0,
        18.0,
        [-0.03, -0.1, -0.22],
    ),
    key(
        0.78,
        [-0.6, -0.6, -0.45],
        [1.0, -0.3, 0.4],
        SWUNG,
        SWUNG_POLE,
        -42.0,
        32.0,
        [-0.08, -0.17, -0.24],
    ),
];
/// The body under a gun bash: the hands are the carry's ([`crate::strike`]), this is the weight
/// going back onto the rear leg and then behind the blow.
const BASH_KEYS: [Key; 3] = [
    body_key(0.22, 14.0, -4.0, [0.05, -0.05, 0.14]),
    body_key(0.42, -16.0, 8.0, [-0.03, -0.13, -0.26]),
    body_key(0.62, -14.0, 7.0, [-0.03, -0.11, -0.22]),
];

fn keys(kind: i64) -> Option<(&'static [Key], f64)> {
    Some(match kind {
        SLASH => (&SLASH_KEYS, 0.65),
        STAB => (&STAB_KEYS, 0.78),
        PUNCH => (&PUNCH_KEYS, 0.76),
        KNIFE_THROW => (&KNIFE_KEYS, 0.45),
        GRENADE_THROW => (&GRENADE_KEYS, 0.8),
        BASH => (&BASH_KEYS, 0.5),
        _ => return None,
    })
}

/// Seconds a stroke of `kind` lasts, 0 for a kind there is none of.
pub fn seconds(kind: i64) -> f64 {
    keys(kind).map_or(0.0, |k| k.1)
}

fn mix(a: [f32; 3], b: [f32; 3], w: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * w)
}

fn smooth(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn blend(a: Key, b: Key, w: f32) -> Key {
    Key {
        at: a.at + (b.at - a.at) * f64::from(w),
        right: mix(a.right, b.right, w),
        right_pole: mix(a.right_pole, b.right_pole, w),
        left: mix(a.left, b.left, w),
        left_pole: mix(a.left_pole, b.left_pole, w),
        twist: a.twist + (b.twist - a.twist) * w,
        lean: a.lean + (b.lean - a.lean) * w,
        hips: mix(a.hips, b.hips, w),
    }
}

/// The key at `t` (0 to 1) through a stroke and how much of it is drawn: eased in from `entry` (the
/// share already drawn, as a wind-up is) up to the first key, out after the last. `from` is the pose
/// a stroke begun inside another starts at, so the arms do not jump.
pub fn sample(kind: i64, t: f64, entry: f64, from: Option<Key>) -> Option<(Key, f64)> {
    let (keys, _) = keys(kind)?;
    if !(0.0..1.0).contains(&t) {
        return None;
    }
    let (first, last) = (keys[0], keys[keys.len() - 1]);
    if t <= first.at {
        let entry = entry.clamp(0.0, 1.0);
        let s = smooth(t / first.at);
        let key = from.map_or(first, |k| blend(k, first, s as f32));
        return Some((key, entry + (1.0 - entry) * s));
    }
    if t >= last.at {
        return Some((last, 1.0 - smooth((t - last.at) / (1.0 - last.at))));
    }
    let next = keys.iter().position(|k| k.at > t)?;
    let (a, b) = (keys[next - 1], keys[next]);
    let w = smooth((t - a.at) / (b.at - a.at)) as f32;
    Some((blend(a, b, w), 1.0))
}

/// The bones a stroke turns: upper arm, lower arm and hand of each side, the chest, the head, and
/// for the weight shift the pelvis both legs hang from with each leg's thigh, shin and foot.
#[derive(Clone, Copy, Debug)]
pub struct Bones {
    pub chest: i32,
    pub head: i32,
    pub right: [i32; 3],
    pub left: [i32; 3],
    pub pelvis: i32,
    pub legs: [[i32; 3]; 2],
}

/// The pelvis and legs as last written, so that a clip which does not key them cannot pile shifts up.
#[derive(Clone, Copy, Default)]
pub struct Stance {
    wrote: Option<(Quat, Vec3)>,
    base: (Quat, Vec3),
    /// Each thigh and knee as last written and as the clip had it.
    legs: [(Quat, Quat); 4],
}

/// Share of the chest's twist the hips take, over planted feet.
const HIPS_TWIST: f32 = 0.35;
/// Share of the lean the head takes back, so the eyes stay on the mark.
const EYES_LEAN: f32 = 0.7;
const EYES_TWIST: f32 = 0.85;
const RIGHT: Vec3 = Vec3::new(1.0, 0.0, 0.0);

fn v(a: [f32; 3]) -> Vec3 {
    Vec3::new(a[0], a[1], a[2])
}

/// Turns `bone` by `turn`, given in skeleton space.
fn turn_in_skeleton<P: Pose>(p: &mut P, bone: i32, turn: Quat) {
    let parent = p.parent(bone);
    let above = if parent < 0 {
        [0.0, 0.0, 0.0, 1.0]
    } else {
        chain_rotation(p, parent)
    };
    let q = quat_mul(
        quat_mul(quat_mul(quat_inverse(above), turn), above),
        p.rot(bone),
    );
    p.set_rot(bone, quat_normalized(q));
}

/// Moves the pelvis by `hips` (figure frame, in leg lengths), turns it by `yaw` radians and solves
/// both legs so the feet stay where the clip had them. False on a rig without the bones.
fn shift_weight<P: Pose>(
    p: &mut P,
    bones: &Bones,
    back: &Xform,
    hips: Vec3,
    yaw: f32,
    stance: &mut Stance,
) -> bool {
    let pelvis = bones.pelvis;
    if pelvis < 0 || bones.legs.iter().flatten().any(|&b| b < 0) {
        return false;
    }
    let (rot, pos) = (p.rot(pelvis), p.pose(pelvis).origin);
    let base = match stance.wrote {
        Some((r, at)) if r == rot && (at - pos).length() < 0.0001 => stance.base,
        _ => (rot, pos),
    };
    p.set_rot(pelvis, base.0);
    p.set_pos(pelvis, base.1);
    // A leg nothing rewrote since the last solve goes back to the clip's first, like the pelvis.
    let joints = bones.legs.map(|[thigh, knee, _]| [thigh, knee]);
    if stance.wrote.is_some() {
        for (b, (wrote, was)) in joints.into_iter().flatten().zip(stance.legs) {
            if p.rot(b) == wrote {
                p.set_rot(b, was);
            }
        }
    }
    let clip = joints.map(|leg| leg.map(|b| p.rot(b)));
    // Each leg as the clip has it: its ankle on the shin and the way its knee points.
    let ahead = back.basis_xform(Vec3::new(0.0, 0.0, -1.0)).normalized();
    let held = bones.legs.map(|[thigh, knee, foot]| {
        let [hip, shin, ankle] = [thigh, knee, foot].map(|b| global_pose(p, b));
        let long = (shin.origin - hip.origin).length() + (ankle.origin - shin.origin).length();
        let on_shin = shin
            .affine_inverse()
            .basis_xform(ankle.origin - shin.origin);
        let bent = shin.origin - (hip.origin + ankle.origin).scale(0.5);
        (
            ankle.origin,
            on_shin,
            bent + ahead.scale(f64::from(long) * 0.2),
            long,
        )
    });
    let long = f64::from(held[0].3);
    let far = f64::from(hips.length());
    let parent = p.parent(pelvis);
    let above = if parent < 0 {
        Xform::IDENTITY
    } else {
        global_pose(p, parent)
    };
    if far > 0.0001 {
        let by = back.basis_xform(hips).normalized().scale(far * long);
        p.set_pos(pelvis, base.1 + above.affine_inverse().basis_xform(by));
    }
    let up = back.basis_xform(UP).normalized();
    turn_in_skeleton(p, pelvis, quat_axis_angle(up, yaw));
    for ([thigh, knee, _], (target, on_shin, pole, _)) in bones.legs.into_iter().zip(held) {
        let parent = p.parent(thigh);
        let above = if parent < 0 {
            Xform::IDENTITY
        } else {
            global_pose(p, parent)
        };
        let upper = above.mul(&p.pose(thigh));
        let lower = global_pose(p, knee);
        let end = lower.origin + lower.basis_xform(on_shin);
        two_bone_reach(
            p,
            [thigh, knee],
            &above,
            &upper,
            &lower,
            end,
            target,
            pole,
            1.0,
        );
    }
    let mut was = clip.into_iter().flatten();
    for (slot, b) in stance.legs.iter_mut().zip(joints.into_iter().flatten()) {
        *slot = (p.rot(b), was.next().unwrap_or([0.0, 0.0, 0.0, 1.0]));
    }
    stance.wrote = Some((p.rot(pelvis), p.pose(pelvis).origin));
    stance.base = base;
    true
}

/// Writes `key` over the pose by `weight`. `to_figure` is skeleton space to the figure's frame.
/// `drive` scales the hips, legs and head (0: arms and chest only). `arms` off leaves the hands to
/// whoever holds them (a gun bash).
#[allow(clippy::too_many_arguments)]
pub fn apply<P: Pose>(
    p: &mut P,
    bones: &Bones,
    to_figure: &Xform,
    key: &Key,
    weight: f64,
    drive: f64,
    arms: bool,
    stance: &mut Stance,
) {
    if weight.is_nan() || weight <= 0.0 {
        return;
    }
    let back = to_figure.affine_inverse();
    let axis = |a: Vec3| back.basis_xform(a).normalized();
    let w = weight as f32;
    let drive = if drive.is_finite() {
        drive.max(0.0) as f32
    } else {
        0.0
    };
    let twist = key.twist.to_radians() * w;
    let lean = key.lean.to_radians() * w;
    let turned = |twist: f32, lean: f32| {
        quat_mul(
            quat_axis_angle(axis(UP), -twist),
            quat_axis_angle(axis(RIGHT), -lean),
        )
    };
    let hips_twist = twist * HIPS_TWIST * drive.min(1.0);
    let shifted = drive > 0.0
        && shift_weight(
            p,
            bones,
            &back,
            v(key.hips).scale(f64::from(w * drive)),
            -hips_twist,
            stance,
        );
    if bones.chest >= 0 {
        let own = if shifted { twist - hips_twist } else { twist };
        turn_in_skeleton(p, bones.chest, turned(own, lean));
    }
    if bones.head >= 0 && drive > 0.0 {
        let share = drive.min(1.0);
        let eyes = turned(twist * EYES_TWIST * share, lean * EYES_LEAN * share);
        turn_in_skeleton(p, bones.head, quat_inverse(eyes));
    }
    if !arms {
        return;
    }
    for (arm, hand, pole) in [
        (bones.right, key.right, key.right_pole),
        (bones.left, key.left, key.left_pole),
    ] {
        if arm.iter().any(|&b| b < 0) {
            continue;
        }
        let [shoulder, elbow, end] = arm.map(|b| global_pose(p, b).origin);
        let long = (elbow - shoulder).length() + (end - elbow).length();
        let parent = p.parent(arm[0]);
        let above = if parent < 0 {
            Xform::IDENTITY
        } else {
            global_pose(p, parent)
        };
        let at = axis(v(hand));
        let reach = v(hand).length() * long;
        let target = shoulder + Vec3::new(at.x * reach, at.y * reach, at.z * reach);
        two_bone_from(p, arm, &above, None, target, axis(v(pole)), weight);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_stroke_eases_in_reaches_forward_and_eases_out() {
        for kind in SLASH..=GRENADE_THROW {
            assert!(seconds(kind) > 0.0);
            assert!(sample(kind, 0.0, 0.0, None).unwrap().1 == 0.0);
            assert!(sample(kind, 0.999, 0.0, None).unwrap().1 < 0.01);
            assert!(sample(kind, 1.0, 0.0, None).is_none());
            let ahead = (1..100)
                .filter_map(|i| sample(kind, i as f64 / 100.0, 0.0, None))
                .map(|(k, _)| k.right[2])
                .fold(0.0_f32, f32::min);
            assert!(ahead < -0.6, "{kind} {ahead}");
        }
        assert!(sample(9, 0.5, 0.0, None).is_none());
    }

    #[test]
    fn a_throw_starts_from_its_wind_up() {
        let (key, weight) = sample(KNIFE_THROW, 0.0, 1.0, None).unwrap();
        assert!(weight == 1.0 && key.right == COCKED);
    }

    #[test]
    fn a_stroke_begun_inside_another_starts_where_it_was() {
        let (was, drawn) = sample(PUNCH, 0.8, 0.0, None).unwrap();
        let (key, weight) = sample(PUNCH, 0.0, drawn, Some(was)).unwrap();
        assert!(weight == drawn && key.right == was.right);
    }

    #[test]
    fn the_two_throws_and_the_blows_differ() {
        let at = |kind| sample(kind, 0.4, 0.0, None).unwrap().0.right;
        assert!(at(GRENADE_THROW)[1] > at(KNIFE_THROW)[1] + 0.3);
        assert!(at(SLASH) != at(STAB) && at(STAB) != at(PUNCH));
    }

    /// Root; Body; a leg each side under Body; each foot under Root, at its shin's end.
    struct Rig {
        parent: [i32; 8],
        rot: [Quat; 8],
        pos: [Vec3; 8],
    }

    impl Pose for Rig {
        fn parent(&self, bone: i32) -> i32 {
            self.parent[bone as usize]
        }
        fn pose(&self, bone: i32) -> Xform {
            Xform {
                rows: gs_sim_math::basis_from_quat(self.rot[bone as usize]),
                origin: self.pos[bone as usize],
            }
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
    fn the_weight_moves_over_planted_feet_and_does_not_pile_up() {
        let at = Vec3::new;
        let mut rig = Rig {
            parent: [-1, 0, 1, 2, 1, 4, 0, 0],
            rot: [[0.0, 0.0, 0.0, 1.0]; 8],
            pos: [
                at(0.0, 0.0, 0.0),
                at(0.0, 0.5, 0.0),
                at(-0.12, 0.0, 0.0),
                at(0.0, -0.25, -0.02),
                at(0.12, 0.0, 0.0),
                at(0.0, -0.25, -0.02),
                at(-0.12, 0.02, 0.0),
                at(0.12, 0.02, 0.0),
            ],
        };
        let bones = Bones {
            chest: -1,
            head: -1,
            right: [-1; 3],
            left: [-1; 3],
            pelvis: 1,
            legs: [[2, 3, 6], [4, 5, 7]],
        };
        let feet = |rig: &Rig| {
            [3, 5].map(|shin| {
                let x = global_pose(rig, shin);
                x.origin + x.basis_xform(at(0.0, -0.23, 0.02))
            })
        };
        let mut stance = Stance::default();
        let back = Xform::IDENTITY;
        for _ in 0..3 {
            assert!(shift_weight(
                &mut rig,
                &bones,
                &back,
                at(0.0, -0.1, -0.2),
                0.0,
                &mut stance
            ));
        }
        assert!((rig.pos[1].z + 0.1).abs() < 0.01, "{}", rig.pos[1].z);
        assert!((rig.pos[1].y - 0.45).abs() < 0.01, "{}", rig.pos[1].y);
        for (now, want) in feet(&rig).into_iter().zip([rig.pos[6], rig.pos[7]]) {
            assert!((now - want).length() < 0.01, "{now:?} {want:?}");
        }
    }
}
