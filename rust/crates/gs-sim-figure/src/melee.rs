//! Blows and throws of a hand weapon as others see them: a knife slash and stab, a punch, and the
//! two releases (a knife, a grenade). Both arms are solved to keyed hand positions and the chest
//! turns and leans with them, over whatever clip the figure plays.

use crate::{Pose, UP, chain_rotation, global_pose, quat_axis_angle, quat_inverse, two_bone_from};
use gs_sim_math::{Vec3, Xform, quat_mul, quat_normalized};

pub const SLASH: i64 = 0;
pub const STAB: i64 = 1;
pub const PUNCH: i64 = 2;
pub const KNIFE_THROW: i64 = 3;
pub const GRENADE_THROW: i64 = 4;

/// One key. Hands are from their own shoulder in arm lengths, in the figure's frame (+X right,
/// +Y up, -Z forward). `twist` is degrees the right shoulder is drawn back, `lean` degrees the chest
/// goes forward.
#[derive(Clone, Copy, Debug)]
pub struct Key {
    pub at: f64,
    pub right: [f32; 3],
    pub right_pole: [f32; 3],
    pub left: [f32; 3],
    pub left_pole: [f32; 3],
    pub twist: f32,
    pub lean: f32,
}

const fn key(
    at: f64,
    right: [f32; 3],
    right_pole: [f32; 3],
    left: [f32; 3],
    left_pole: [f32; 3],
    twist: f32,
    lean: f32,
) -> Key {
    Key {
        at,
        right,
        right_pole,
        left,
        left_pole,
        twist,
        lean,
    }
}

/// The free hand held up in front of the chest.
const GUARD: [f32; 3] = [0.22, -0.3, -0.45];
const GUARD_POLE: [f32; 3] = [-1.0, -0.7, 0.2];
/// The throwing hand fully cocked, beside and behind the ear.
const COCKED: [f32; 3] = [0.12, 0.42, 0.42];
const COCKED_POLE: [f32; 3] = [1.0, -0.1, 0.5];
/// The free arm aiming a throw.
const AIMING: [f32; 3] = [0.1, 0.05, -0.75];
const AIMING_POLE: [f32; 3] = [-1.0, -0.6, 0.1];

/// High on the right, across the front, out low on the left.
const SLASH_KEYS: [Key; 3] = [
    key(
        0.22,
        [0.55, 0.32, -0.05],
        [1.0, -0.4, 0.6],
        GUARD,
        GUARD_POLE,
        28.0,
        -5.0,
    ),
    key(
        0.46,
        [-0.15, -0.02, -0.9],
        [1.0, -0.7, 0.1],
        GUARD,
        GUARD_POLE,
        -6.0,
        12.0,
    ),
    key(
        0.66,
        [-0.7, -0.42, -0.45],
        [0.6, -1.0, 0.2],
        GUARD,
        GUARD_POLE,
        -34.0,
        18.0,
    ),
];
/// Drawn back to the hip, driven straight ahead with the chest behind it, held, and back.
const STAB_KEYS: [Key; 3] = [
    key(
        0.27,
        [0.15, -0.38, 0.12],
        [0.6, -0.2, 1.0],
        GUARD,
        GUARD_POLE,
        30.0,
        -7.0,
    ),
    key(
        0.55,
        [-0.16, -0.04, -0.98],
        [1.0, -1.0, 0.0],
        GUARD,
        GUARD_POLE,
        -24.0,
        20.0,
    ),
    key(
        0.68,
        [-0.16, -0.06, -0.97],
        [1.0, -1.0, 0.0],
        GUARD,
        GUARD_POLE,
        -24.0,
        20.0,
    ),
];
const PUNCH_KEYS: [Key; 3] = [
    key(
        0.26,
        [0.05, -0.22, -0.05],
        [0.5, -0.6, 1.0],
        [0.2, -0.05, -0.42],
        GUARD_POLE,
        28.0,
        -4.0,
    ),
    key(
        0.54,
        [-0.22, 0.04, -0.98],
        [1.0, -0.8, 0.0],
        [0.24, -0.02, -0.34],
        GUARD_POLE,
        -30.0,
        14.0,
    ),
    key(
        0.66,
        [-0.22, 0.03, -0.96],
        [1.0, -0.8, 0.0],
        [0.24, -0.02, -0.34],
        GUARD_POLE,
        -28.0,
        13.0,
    ),
];
/// A quick flick from the ear, straight at the mark.
const KNIFE_KEYS: [Key; 3] = [
    key(0.1, COCKED, COCKED_POLE, AIMING, AIMING_POLE, 24.0, -5.0),
    key(
        0.38,
        [0.0, 0.2, -0.93],
        [1.0, -0.6, 0.2],
        GUARD,
        GUARD_POLE,
        -10.0,
        14.0,
    ),
    key(
        0.66,
        [-0.14, -0.36, -0.76],
        [1.0, -0.4, 0.3],
        GUARD,
        GUARD_POLE,
        -22.0,
        20.0,
    ),
];
/// A long overhand lob: down and far back, over the shoulder, down across the body.
const GRENADE_KEYS: [Key; 4] = [
    key(
        0.2,
        [0.35, 0.05, 0.7],
        [1.0, -0.5, 0.2],
        [0.05, 0.3, -0.85],
        AIMING_POLE,
        40.0,
        -15.0,
    ),
    key(
        0.4,
        [0.3, 0.8, 0.15],
        [1.0, 0.0, 0.3],
        AIMING,
        AIMING_POLE,
        10.0,
        -4.0,
    ),
    key(
        0.56,
        [0.0, 0.6, -0.72],
        [1.0, -0.2, 0.2],
        [0.05, -0.35, -0.5],
        GUARD_POLE,
        -18.0,
        15.0,
    ),
    key(
        0.8,
        [-0.36, -0.45, -0.62],
        [1.0, -0.3, 0.4],
        [-0.1, -0.75, 0.15],
        GUARD_POLE,
        -36.0,
        30.0,
    ),
];

fn keys(kind: i64) -> Option<(&'static [Key], f64)> {
    Some(match kind {
        SLASH => (&SLASH_KEYS, 0.55),
        STAB => (&STAB_KEYS, 0.65),
        PUNCH => (&PUNCH_KEYS, 0.6),
        KNIFE_THROW => (&KNIFE_KEYS, 0.45),
        GRENADE_THROW => (&GRENADE_KEYS, 0.8),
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

/// The bones a stroke turns: upper arm, lower arm and hand of each side, and the chest.
#[derive(Clone, Copy, Debug)]
pub struct Bones {
    pub chest: i32,
    pub right: [i32; 3],
    pub left: [i32; 3],
}

fn v(a: [f32; 3]) -> Vec3 {
    Vec3::new(a[0], a[1], a[2])
}

/// Turns the chest and reaches both hands to `key` by `weight`. `to_figure` takes skeleton space to
/// the figure's frame.
pub fn apply<P: Pose>(p: &mut P, bones: &Bones, to_figure: &Xform, key: &Key, weight: f64) {
    if weight.is_nan() || weight <= 0.0 {
        return;
    }
    let back = to_figure.affine_inverse();
    let axis = |a: Vec3| back.basis_xform(a).normalized();
    if bones.chest >= 0 {
        let parent = p.parent(bones.chest);
        let above = if parent < 0 {
            [0.0, 0.0, 0.0, 1.0]
        } else {
            chain_rotation(p, parent)
        };
        let w = weight as f32;
        let turn = quat_mul(
            quat_axis_angle(axis(UP), -key.twist.to_radians() * w),
            quat_axis_angle(axis(Vec3::new(1.0, 0.0, 0.0)), -key.lean.to_radians() * w),
        );
        let q = quat_mul(
            quat_mul(quat_mul(quat_inverse(above), turn), above),
            p.rot(bones.chest),
        );
        p.set_rot(bones.chest, quat_normalized(q));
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
}
