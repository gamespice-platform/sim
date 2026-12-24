//! The infected animals' poses (`zhm_pose.gd`): a gait under a clip, summed per bone.

use std::f64::consts::PI;

use gs_sim_hold::{Basis, basis_mul, euler_degrees};
use gs_sim_math::{Quat, Vec3, clampf, rotation_quaternion};

use crate::turn;

/// The script's `Anim`, by number.
pub mod anim {
    pub const WALK: i64 = 1;
    pub const RUN: i64 = 2;
    pub const BITE: i64 = 3;
    pub const ROAR: i64 = 4;
    pub const SWEEP: i64 = 5;
    pub const CHARGE_WIND: i64 = 6;
    pub const CHARGE: i64 = 7;
    pub const STAGGER: i64 = 8;
    pub const STALK: i64 = 9;
    pub const POUNCE_WIND: i64 = 10;
    pub const LEAP: i64 = 11;
    pub const MAUL: i64 = 12;
    pub const SLAM_WIND: i64 = 13;
    pub const SLAM: i64 = 14;
    pub const DEAD: i64 = 15;
    pub const LAND: i64 = 16;
}

/// The bones a pose turns, in the order [`Pose::bones`] keeps them.
pub const BONES: [&str; 22] = [
    "head", "jaw", "neck", "spine", "pelvis", "tail1", "tail2", "tail3", "armL", "armR", "armL_up",
    "armL_lo", "armL_ft", "armR_up", "armR_lo", "armR_ft", "legL_up", "legL_lo", "legL_ft",
    "legR_up", "legR_lo", "legR_ft",
];

const HEAD: usize = 0;
const JAW: usize = 1;
const NECK: usize = 2;
const SPINE: usize = 3;
const PELVIS: usize = 4;
const TAIL1: usize = 5;
const TAIL2: usize = 6;
const TAIL3: usize = 7;
const ARM_L: usize = 8;
const ARM_R: usize = 9;
/// Each limb's upper bone; its lower and its foot follow it.
const FORE_L: usize = 10;
const FORE_R: usize = 13;
const HIND_L: usize = 16;
const HIND_R: usize = 19;
const LO: usize = 1;
const FT: usize = 2;

/// Which archetype's pose a species takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Trex,
    Cat,
    Bear,
}

impl Kind {
    #[must_use]
    pub fn from_index(i: i64) -> Option<Self> {
        match i {
            0 => Some(Self::Trex),
            1 => Some(Self::Cat),
            2 => Some(Self::Bear),
            _ => None,
        }
    }
}

/// What a body is doing: the action, seconds into it, the gait's phase (radians), its speed (m/s)
/// and which side of a combo.
#[derive(Clone, Copy, Debug)]
pub struct Act {
    pub anim: i64,
    pub t: f64,
    pub phase: f64,
    pub speed: f64,
    pub variant: i64,
}

/// Degrees per bone in the model's axes; the root's tip, and its lift and lunge as fractions of
/// the body's size.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    pub bones: [Vec3; 22],
    pub root: Vec3,
    pub lift: f64,
    pub lunge: f64,
}

impl Pose {
    /// Several clips add to one bone (a gait and a lunge), so a second call sums.
    fn add(&mut self, bone: usize, pitch: f64, yaw: f64, roll: f64) {
        self.bones[bone] = self.bones[bone] + turn(pitch, yaw, roll);
    }

    fn pitch(&mut self, bone: usize, pitch: f64) {
        self.add(bone, pitch, 0.0, 0.0);
    }

    fn yaw(&mut self, bone: usize, yaw: f64) {
        self.add(bone, 0.0, yaw, 0.0);
    }

    fn both(&mut self, bones: [usize; 2], pitch: f64) {
        for bone in bones {
            self.pitch(bone, pitch);
        }
    }
}

fn ease(x: f64) -> f64 {
    let c = clampf(x, 0.0, 1.0);
    c * c * (3.0 - 2.0 * c)
}

fn lerp(from: f64, to: f64, weight: f64) -> f64 {
    from + (to - from) * weight
}

/// Never still: an infected body is never at rest.
fn twitch(t: f64, seed: f64) -> f64 {
    (t * 13.0 + seed).sin() * (t * 7.3 + seed * 2.1).sin()
}

/// The script's `pose`.
#[must_use]
pub fn pose(kind: Kind, act: &Act) -> Pose {
    let mut p = Pose::default();
    match kind {
        Kind::Trex => trex(&mut p, act),
        Kind::Cat => cat(&mut p, act),
        Kind::Bear => bear(&mut p, act),
    }
    if act.anim == anim::DEAD {
        let fall = clampf(act.t / 0.9, 0.0, 1.0);
        p.root = turn(0.0, 0.0, 88.0 * fall * fall * (3.0 - 2.0 * fall));
        p.lift = -0.06 * fall;
    }
    p
}

fn trex(p: &mut Pose, act: &Act) {
    let (t, ph) = (act.t, act.phase);
    let run = clampf(act.speed / 9.0, 0.0, 1.0);
    let gait = clampf(act.speed / 3.0, 0.0, 1.0);
    let s = ph.sin();
    let c = ph.cos();

    p.add(HEAD, twitch(t, 1.0) * 2.5, twitch(t, 4.0) * 5.0, 0.0);
    p.pitch(JAW, -3.0 - 2.0 * (t * 2.2).sin());
    p.yaw(TAIL1, (t * 0.9).sin() * 6.0);
    p.yaw(TAIL2, (t * 0.9 - 0.8).sin() * 8.0);
    p.yaw(TAIL3, (t * 0.9 - 1.6).sin() * 10.0);
    p.pitch(ARM_L, 20.0 + twitch(t, 7.0) * 18.0);
    p.pitch(ARM_R, 20.0 + twitch(t, 9.0) * 18.0);

    if matches!(
        act.anim,
        anim::WALK | anim::RUN | anim::CHARGE | anim::STALK
    ) {
        let amp = lerp(0.8, 1.35, run);
        let left = 0.5 + 0.5 * (ph + 1.0).sin();
        let right = 0.5 + 0.5 * (ph + 1.0 + PI).sin();
        p.pitch(HIND_L, s * 26.0 * amp * gait);
        p.pitch(HIND_R, -s * 26.0 * amp * gait);
        p.pitch(HIND_L + LO, -left * 34.0 * gait);
        p.pitch(HIND_R + LO, -right * 34.0 * gait);
        p.pitch(HIND_L + FT, left * 24.0 * gait);
        p.pitch(HIND_R + FT, right * 24.0 * gait);
        p.add(PELVIS, 0.0, 0.0, s * 4.0 * gait);
        p.yaw(SPINE, -s * 3.0 * gait);
        p.add(HEAD, -c * 3.0 * gait, -s * 5.0 * gait, 0.0);
        p.yaw(TAIL1, -s * 9.0 * gait);
        p.yaw(TAIL2, -s * 11.0 * gait);
        p.yaw(TAIL3, -s * 12.0 * gait);
        p.lift = c.abs() * 0.012 * gait;
    }
    trex_clip(p, act.anim, t);
}

fn trex_clip(p: &mut Pose, anim: i64, t: f64) {
    match anim {
        anim::BITE => {
            let back = ease(t / 0.28);
            let drive = ease((t - 0.28) / 0.12);
            let shut = ease((t - 0.42) / 0.12);
            p.pitch(NECK, 14.0 * back - 52.0 * drive + 30.0 * shut);
            p.pitch(HEAD, 10.0 * back - 18.0 * drive + 8.0 * shut);
            p.pitch(JAW, -(50.0 * (back + drive) - 52.0 * shut) * 0.8);
            p.pitch(SPINE, 4.0 * back - 14.0 * drive + 8.0 * shut);
            p.lunge = 0.07 * drive * (1.0 - shut);
        }
        anim::ROAR => {
            let up = ease(t / 0.45);
            let shake = (t * 55.0).sin() * 2.2;
            p.pitch(SPINE, 16.0 * up);
            p.pitch(NECK, 28.0 * up);
            p.add(HEAD, 26.0 * up + shake, shake * 1.4, 0.0);
            p.pitch(JAW, -58.0 * up);
            p.add(ARM_L, 40.0 * up, 14.0 * up, 0.0);
            p.add(ARM_R, 40.0 * up, -14.0 * up, 0.0);
            p.yaw(TAIL2, shake * 2.0);
            p.root = turn(8.0 * up, 0.0, 0.0);
        }
        anim::SWEEP => {
            let w = ease(t / 0.35);
            p.yaw(SPINE, 25.0 * w);
            p.yaw(PELVIS, 10.0 * w);
            p.yaw(TAIL1, -34.0 * w);
            p.yaw(TAIL2, -42.0 * w);
            p.yaw(TAIL3, -48.0 * w);
            p.yaw(HEAD, 12.0 * w);
        }
        anim::CHARGE_WIND => {
            let d = ease(t / 0.5);
            p.pitch(NECK, -22.0 * d);
            p.pitch(HEAD, -14.0 * d + twitch(t * 3.0, 2.0) * 2.0);
            p.pitch(JAW, -14.0 * d);
            p.pitch(SPINE, -9.0 * d);
            let rake = (t * 11.0).sin() * 0.5 + 0.5;
            p.pitch(HIND_R, 24.0 * d * rake);
            p.pitch(HIND_R + LO, -30.0 * d * rake);
            p.lift = -0.03 * d;
        }
        anim::CHARGE => {
            p.pitch(NECK, -24.0);
            p.pitch(HEAD, -12.0);
            p.pitch(JAW, -30.0 - 8.0 * (t * 18.0).sin());
            p.pitch(SPINE, -10.0);
            p.root = turn(-5.0, 0.0, 0.0);
        }
        anim::STAGGER => {
            let k = (t * 14.0).sin() * (-t * 1.6).exp();
            p.pitch(NECK, -20.0 + 14.0 * k);
            p.add(HEAD, -14.0, 24.0 * k, 0.0);
            p.pitch(JAW, -24.0 + 6.0 * k);
            p.add(SPINE, -6.0, 8.0 * k, 0.0);
            p.lift = -0.02;
        }
        _ => {}
    }
}

/// Diagonal pairs: front left with back right.
fn quad_legs(p: &mut Pose, ph: f64, amp: f64, bend: f64, gait: f64) {
    for (limb, o) in [(FORE_L, 0.0), (HIND_R, 0.0), (FORE_R, PI), (HIND_L, PI)] {
        let fold = 0.5 + 0.5 * (ph + o + 1.1).sin();
        p.pitch(limb, (ph + o).sin() * amp * gait);
        p.pitch(limb + LO, -fold * bend * gait);
        p.pitch(limb + FT, fold * bend * 0.5 * gait);
    }
}

fn cat(p: &mut Pose, act: &Act) {
    let (t, ph) = (act.t, act.phase);
    let run = clampf(act.speed / 9.0, 0.0, 1.0);
    let walk = clampf(act.speed / 1.6, 0.0, 1.0);
    let s = ph.sin();

    p.add(HEAD, twitch(t, 2.0) * 3.0, twitch(t, 5.0) * 7.0, 0.0);
    p.pitch(JAW, -6.0 - 4.0 * (t * 3.1).sin());
    p.yaw(TAIL1, (t * 1.6).sin() * 10.0);
    p.yaw(TAIL2, (t * 1.6 - 1.0).sin() * 16.0);
    p.yaw(TAIL3, (t * 1.6 - 2.0).sin() * 24.0);
    p.yaw(SPINE, twitch(t, 3.0) * 2.0);

    if matches!(
        act.anim,
        anim::WALK | anim::RUN | anim::STALK | anim::CHARGE
    ) {
        quad_legs(p, ph, lerp(22.0, 42.0, run), lerp(30.0, 55.0, run), walk);
        p.pitch(SPINE, (ph + 0.6).sin() * lerp(2.0, 8.0, run) * walk);
        p.pitch(PELVIS, -(ph + 0.6).sin() * lerp(1.0, 6.0, run) * walk);
        p.yaw(TAIL1, -s * 8.0 * walk);
        p.lift = s.abs() * lerp(0.01, 0.03, run) * walk;
    }
    cat_clip(p, act.anim, t);
}

fn cat_clip(p: &mut Pose, anim: i64, t: f64) {
    let fore = [FORE_L, FORE_R];
    let fore_lo = [FORE_L + LO, FORE_R + LO];
    let hind = [HIND_L, HIND_R];
    let hind_lo = [HIND_L + LO, HIND_R + LO];
    match anim {
        anim::STALK => {
            p.pitch(NECK, -18.0);
            p.pitch(HEAD, -10.0);
            p.pitch(SPINE, 6.0);
            p.both(fore, -20.0);
            p.both(hind, 30.0);
            p.lift -= 0.16;
        }
        anim::BITE => {
            let back = ease(t / 0.2);
            let drive = ease((t - 0.2) / 0.1);
            let shut = ease((t - 0.34) / 0.1);
            p.pitch(NECK, 12.0 * back - 40.0 * drive + 22.0 * shut);
            p.pitch(HEAD, 8.0 * back - 20.0 * drive);
            p.pitch(JAW, -(58.0 * (back + drive)) * (1.0 - shut) * 0.8);
            p.pitch(SPINE, -6.0 * drive);
            p.both(fore, 24.0 * drive * (1.0 - shut));
            p.lunge = 0.08 * drive * (1.0 - shut);
        }
        anim::ROAR => {
            let u = ease(t / 0.3);
            p.pitch(NECK, 18.0 * u);
            p.add(HEAD, 14.0 * u, (t * 50.0).sin() * 3.0, 0.0);
            p.pitch(JAW, -62.0 * u);
        }
        anim::POUNCE_WIND => {
            let d = ease(t / 0.5);
            p.lift = -0.24 * d;
            p.pitch(SPINE, 16.0 * d);
            p.pitch(NECK, -22.0 * d);
            p.pitch(HEAD, -8.0 * d);
            p.both(hind, 45.0 * d);
            p.both(hind_lo, -50.0 * d);
            p.both(fore, -30.0 * d);
            p.yaw(TAIL1, (t * 17.0).sin() * 18.0 * d);
            p.yaw(TAIL3, (t * 17.0 - 1.0).sin() * 36.0 * d);
        }
        anim::LEAP => {
            p.both(fore, 62.0);
            p.both(fore_lo, 16.0);
            p.both(hind, -52.0);
            p.both(hind_lo, -8.0);
            p.pitch(SPINE, -10.0);
            p.pitch(NECK, -8.0);
            p.pitch(JAW, -64.0);
        }
        anim::LAND => {
            let d = 1.0 - ease(t / 0.4);
            p.lift = -0.2 * d;
            p.pitch(SPINE, 10.0 * d);
            p.pitch(JAW, -40.0 * d);
            p.both(fore, 30.0 * d);
        }
        anim::STAGGER => {
            let k = (t * 15.0).sin() * (-t * 1.8).exp();
            p.pitch(NECK, -16.0);
            p.add(HEAD, -10.0, 28.0 * k, 0.0);
            p.lift = -0.05;
        }
        _ => {}
    }
}

fn bear(p: &mut Pose, act: &Act) {
    let (t, ph) = (act.t, act.phase);
    let run = clampf(act.speed / 7.0, 0.0, 1.0);
    let walk = clampf(act.speed / 1.6, 0.0, 1.0);
    let s = ph.sin();

    p.add(HEAD, twitch(t, 3.0) * 4.0, twitch(t, 6.0) * 9.0, 0.0);
    p.pitch(JAW, -8.0 - 5.0 * (t * 2.6).sin());
    p.yaw(SPINE, twitch(t, 8.0) * 2.0);

    if matches!(act.anim, anim::WALK | anim::RUN | anim::CHARGE) {
        let amp = lerp(20.0, 36.0, run);
        for (pair, swing, fold) in [
            ([FORE_L, HIND_R], ph.sin(), (ph + 1.1).sin()),
            ([FORE_R, HIND_L], (ph + PI).sin(), (ph + 1.1 + PI).sin()),
        ] {
            p.both(pair, swing * amp * walk);
            p.both(pair.map(|b| b + LO), -(0.5 + 0.5 * fold) * 30.0 * walk);
        }
        p.add(SPINE, 0.0, -s * 4.0 * walk, s * 3.0 * walk);
        p.yaw(PELVIS, s * 4.0 * walk);
        p.yaw(HEAD, s * 6.0 * walk);
        p.lift = ph.cos().abs() * 0.015 * walk;
    }
    bear_clip(p, act.anim, t, act.variant);
}

fn bear_clip(p: &mut Pose, anim: i64, t: f64, variant: i64) {
    let fore = [FORE_L, FORE_R];
    match anim {
        anim::BITE => {
            let back = ease(t / 0.3);
            let drive = ease((t - 0.3) / 0.12);
            let shut = ease((t - 0.46) / 0.12);
            p.pitch(NECK, 14.0 * back - 44.0 * drive + 24.0 * shut);
            p.pitch(HEAD, 8.0 * back - 16.0 * drive);
            p.pitch(JAW, -(54.0 * (back + drive)) * (1.0 - shut) * 0.8);
            p.lunge = 0.07 * drive * (1.0 - shut);
        }
        anim::ROAR => {
            let u = ease(t / 0.4);
            p.root = turn(20.0 * u, 0.0, 0.0);
            p.pitch(NECK, 14.0 * u);
            p.add(HEAD, 18.0 * u, (t * 48.0).sin() * 3.0, 0.0);
            p.pitch(JAW, -60.0 * u);
            p.both(fore, 60.0 * u);
        }
        anim::MAUL => {
            let (arm, side) = if variant % 2 == 0 {
                (FORE_L, 1.0)
            } else {
                (FORE_R, -1.0)
            };
            let raise = ease(t / 0.28);
            let rake = ease((t - 0.28) / 0.1);
            let rec = ease((t - 0.45) / 0.2);
            p.add(
                arm,
                95.0 * raise - 150.0 * rake + 55.0 * rec,
                30.0 * side * rake,
                0.0,
            );
            p.pitch(arm + LO, 25.0 * raise - 40.0 * rake + 15.0 * rec);
            p.yaw(SPINE, -22.0 * side * rake + 22.0 * side * rec);
            p.pitch(NECK, -10.0 * rake);
            p.pitch(JAW, -30.0 * raise);
            p.lunge = 0.05 * rake * (1.0 - rec);
            p.root = turn(8.0 * raise * (1.0 - rec), 0.0, 0.0);
        }
        anim::SLAM_WIND => {
            let u = ease(t / 0.8);
            p.root = turn(44.0 * u, 0.0, 0.0);
            p.both(fore, 150.0 * u);
            p.both(fore.map(|b| b + LO), 25.0 * u);
            p.pitch(NECK, 20.0 * u);
            p.pitch(HEAD, 14.0 * u);
            p.pitch(JAW, -64.0 * u);
            p.lift = 0.05 * u;
        }
        anim::SLAM => {
            let d = ease(t / 0.12);
            let rec = ease((t - 0.35) / 0.4);
            p.root = turn(-14.0 * d + 14.0 * rec, 0.0, 0.0);
            p.both(fore, 150.0 * (1.0 - d) - 10.0 * d + 10.0 * rec);
            p.pitch(NECK, -30.0 * d * (1.0 - rec));
            p.pitch(JAW, -50.0 * (1.0 - rec));
            p.lift = -0.04 * d * (1.0 - rec);
        }
        anim::STAGGER => {
            let k = (t * 13.0).sin() * (-t * 1.6).exp();
            p.pitch(NECK, -18.0);
            p.add(HEAD, -12.0, 26.0 * k, 0.0);
            p.yaw(SPINE, 6.0 * k);
            p.lift = -0.03;
        }
        _ => {}
    }
}

/// One bone at rest: which of [`BONES`] it is (none for a bone no pose turns), its local rest, its
/// rest in the model's axes and that one's inverse, both as the engine worked them out.
#[derive(Clone, Copy, Debug)]
pub struct Rest {
    pub slot: Option<usize>,
    pub local: Basis,
    pub global: Basis,
    pub inverse: Basis,
}

impl Rest {
    /// The bone's local pose rotation: the pose's turn, which is in the model's axes, brought into
    /// the bone's own rest frame.
    #[must_use]
    pub fn rotation(&self, pose: &Pose) -> Quat {
        let turned = euler_degrees(self.slot.map_or(Vec3::default(), |s| pose.bones[s]));
        let own = basis_mul(&basis_mul(&self.inverse, &turned), &self.global);
        rotation_quaternion(&basis_mul(&self.local, &own))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn act(anim: i64, t: f64) -> Act {
        Act {
            anim,
            t,
            phase: 0.0,
            speed: 0.0,
            variant: 0,
        }
    }

    #[test]
    fn a_death_tips_the_body_onto_its_side() {
        for kind in [Kind::Trex, Kind::Cat, Kind::Bear] {
            let p = pose(kind, &act(anim::DEAD, 2.0));
            assert_eq!(p.root, Vec3::new(0.0, 0.0, 88.0));
            assert_eq!(p.lift, -0.06);
        }
    }

    #[test]
    fn a_leap_stretches_the_forelegs_and_trails_the_hind() {
        let p = pose(Kind::Cat, &act(anim::LEAP, 0.1));
        assert_eq!(p.bones[FORE_L].x, 62.0);
        assert_eq!(p.bones[HIND_R].x, -52.0);
        assert_eq!(p.bones[HIND_R + LO].x, -8.0);
    }

    #[test]
    fn an_odd_maul_uses_the_other_arm() {
        let mut a = act(anim::MAUL, 0.28);
        assert_eq!(pose(Kind::Bear, &a).bones[FORE_L].x, 95.0);
        a.variant = 1;
        let p = pose(Kind::Bear, &a);
        assert_eq!(p.bones[FORE_L].x, 0.0);
        assert_eq!(p.bones[FORE_R].x, 95.0);
    }

    #[test]
    fn a_standing_body_takes_no_step() {
        let mut a = act(anim::WALK, 0.0);
        a.phase = 1.0;
        for kind in [Kind::Trex, Kind::Cat, Kind::Bear] {
            assert_eq!(pose(kind, &a).bones[HIND_L].x, 0.0);
        }
        a.speed = 5.0;
        assert!(pose(Kind::Trex, &a).bones[HIND_L].x > 5.0);
    }

    #[test]
    fn a_bone_no_pose_turns_keeps_its_rest() {
        let one = [
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ];
        let rest = Rest {
            slot: None,
            local: one,
            global: one,
            inverse: one,
        };
        let q = rest.rotation(&pose(Kind::Cat, &act(anim::LEAP, 0.0)));
        assert_eq!(q, [0.0, 0.0, 0.0, 1.0]);
    }
}
