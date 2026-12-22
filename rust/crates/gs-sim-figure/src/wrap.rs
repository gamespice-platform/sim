//! The support hand of gs-player-char's figure: the forearm links stretched to the fore-end
//! (`GSHumanoidFigure._reach_support`), then the palm rolled up under it, the fingers closed round it
//! and the arm set so the palm, not the wrist, is on it (`GSHumanoidSupportWrap`, `_wrap_support`).
//! Order and precision are the script's: script floats in `f64`, vectors and rotations in `f32`.

use gs_sim_math::{Quat, Vec3, Xform, clampf, minf, quat_mul, quat_normalized, quat_slerp};

use crate::{
    IDENTITY_Q, Pose, basis_rotation, chain_pose, finite, global_pose, quat_arc, quat_axis_angle,
    quat_inverse, quat_xform, two_bone_under,
};

/// `GSHumanoidSupportWrap.ROLL_MAX`, radians.
pub const ROLL_MAX: f64 = 1.6;
/// `GSHumanoidSupportWrap.CLOSE_FAN`.
pub const CLOSE_FAN: f64 = 0.8;
/// `GSHumanoidSupportWrap.HAND_ACROSS`, radians.
pub const HAND_ACROSS: f64 = 0.75;
/// `GSHumanoidSupportWrap.ACROSS_SLACK`, metres.
pub const ACROSS_SLACK: f64 = 0.05;
/// `GSHumanoidSupportWrap.RESEAT_PASSES`.
pub const RESEAT_PASSES: usize = 3;
/// `GSHumanoidFigure.PALM_SEAT`.
pub const PALM_SEAT: f64 = 0.7;
/// `GSHumanoidFigure.REACH_STRETCH`.
pub const REACH_STRETCH: f64 = 1.25;

/// The support hand as the script measured it on one skeleton. A "run" is a finger root followed by
/// its first child, that one's first child and so on to the tip.
#[derive(Default, Clone)]
pub struct Hand {
    pub arm: i32,
    /// The palm finger's run: its first bone is the script's `_palm_root`.
    pub palm_run: Vec<i32>,
    /// Which way the palm faces, in the palm finger's root's frame.
    pub palm: Vec3,
    /// From the root down to the arm's parent.
    pub chain: Vec<i32>,
    /// The finger segments and each one's closed rotation.
    pub curls: Vec<(i32, Quat)>,
    /// The runs of the fingers closed toward the palm finger.
    pub fingers: Vec<Vec<i32>>,
    /// The thumb's run; empty without a thumb.
    pub thumb: Vec<i32>,
    /// Every child of the arm, in the engine's order.
    pub under: Vec<i32>,
}

/// The links the reach stretches: the bones after the shoulder down to the hand with each rest
/// origin, and their rest length in all.
#[derive(Default, Clone)]
pub struct Links {
    pub links: Vec<(i32, Vec3)>,
    pub rest: f64,
}

/// What one tick asks of the support hand, in skeleton space.
#[derive(Clone, Copy)]
pub struct Hold {
    pub target: Vec3,
    pub pole: Vec3,
    pub up: Vec3,
    pub reach: f64,
    pub wrap: f64,
    pub seat: f64,
}

/// One figure's support hand and what it keeps between ticks.
pub struct SupportHand {
    hand: Option<Hand>,
    links: Links,
    reached: bool,
    across: f64,
}

impl Default for SupportHand {
    fn default() -> Self {
        Self {
            hand: None,
            links: Links::default(),
            reached: false,
            across: 1.0,
        }
    }
}

/// `Vector3.signed_angle_to()`.
fn signed_angle(from: Vec3, to: Vec3, axis: Vec3) -> f32 {
    let cross = from.cross(to);
    let angle = cross.length().atan2(from.dot(to));
    if cross.dot(axis) < 0.0 { -angle } else { angle }
}

/// `v` without its part along the unit vector `n`.
fn flat(v: Vec3, n: Vec3) -> Vec3 {
    v - n.scale(f64::from(v.dot(n)))
}

/// The direction from a run's root to its tip, with the arm at `lower`.
fn tip<P: Pose>(p: &P, lower: &Xform, run: &[i32]) -> Vec3 {
    let mut t = *lower;
    let mut start = lower.origin;
    for (i, &bone) in run.iter().enumerate() {
        t = t.mul(&p.pose(bone));
        if i == 0 {
            start = t.origin;
        }
    }
    (t.origin - start).normalized()
}

/// Turns `bone` by `turn` (skeleton space), its parent turned `parent` there.
fn turn_bone<P: Pose>(p: &mut P, bone: i32, parent: Quat, turn: Quat) {
    let global = quat_mul(parent, p.rot(bone));
    let local = quat_mul(quat_mul(quat_inverse(parent), turn), global);
    p.set_rot(bone, quat_normalized(local));
}

impl SupportHand {
    /// The hand of a newly measured skeleton, or `None` where the measuring found none. Returns the
    /// one before.
    pub fn measured(&mut self, hand: Option<Hand>) -> Option<Hand> {
        std::mem::replace(&mut self.hand, hand)
    }

    /// The links of the arm in use.
    pub fn set_links(&mut self, links: Links) {
        self.links = links;
    }

    /// The whole of a tick: reach, then wrap, reseat, wrap again and reseat again. `bones` is the
    /// support arm (shoulder, elbow, wrist) and `chain` the bones above it.
    pub fn hold<P: Pose>(&mut self, p: &mut P, bones: Option<[i32; 3]>, chain: &[i32], h: &Hold) {
        if let Some(bones) = bones {
            self.reach(p, bones[0], h);
        }
        if h.wrap <= 0.0 && h.seat <= 0.0 {
            return;
        }
        self.apply(p, h.up, h.wrap);
        let Some(bones) = bones else {
            return;
        };
        if self.reseat(p, bones, chain, h) {
            self.apply(p, h.up, h.wrap);
            self.reseat(p, bones, chain, h);
        }
    }

    /// Stretches the arm's links toward a target past their rest length, up to [`REACH_STRETCH`].
    fn reach<P: Pose>(&mut self, p: &mut P, shoulder: i32, h: &Hold) {
        let mut k = 1.0;
        if h.reach > 0.0 && self.links.rest > 0.01 {
            let want = f64::from(h.target.distance_to(global_pose(p, shoulder).origin));
            if want > self.links.rest {
                k = 1.0
                    + (minf(want / self.links.rest, REACH_STRETCH) - 1.0)
                        * clampf(h.reach, 0.0, 1.0);
            }
        }
        if k == 1.0 && !self.reached {
            return;
        }
        self.reached = k != 1.0;
        for &(link, rest) in &self.links.links {
            p.set_pos(link, rest.scale(k));
        }
    }

    /// Rolls the forearm so the palm faces `palm_up`, then closes the fingers round the fore-end.
    pub fn apply<P: Pose>(&self, p: &mut P, palm_up: Vec3, weight: f64) {
        let Some(hand) = self.hand.as_ref().filter(|_| weight > 0.0) else {
            return;
        };
        let Some(&palm_root) = hand.palm_run.first() else {
            return;
        };
        let w = clampf(weight, 0.0, 1.0);
        let upper = chain_pose(p, &hand.chain);
        let lower = upper.mul(&p.pose(hand.arm));
        let root = lower.mul(&p.pose(palm_root));
        let axis = root.origin - lower.origin;
        if f64::from(axis.length_squared()) < 1e-8 || f64::from(palm_up.length_squared()) < 1e-8 {
            return;
        }
        let axis = axis.normalized();
        let have = flat(quat_xform(basis_rotation(&root), hand.palm), axis);
        let want = flat(palm_up, axis);
        if f64::from(have.length_squared()) > 1e-8 && f64::from(want.length_squared()) > 1e-8 {
            let turned = signed_angle(have.normalized(), want.normalized(), axis);
            let angle = clampf(f64::from(turned), -ROLL_MAX, ROLL_MAX) * w;
            let rolled = quat_normalized(quat_mul(
                quat_axis_angle(axis, angle as f32),
                basis_rotation(&lower),
            ));
            let local = quat_mul(quat_inverse(basis_rotation(&upper)), rolled);
            p.set_rot(hand.arm, quat_normalized(local));
        }
        for &(bone, curled) in &hand.curls {
            let q = quat_slerp(p.rot(bone), curled, w as f32);
            p.set_rot(bone, q);
        }
        close_fan(p, hand, &upper, w);
        turn_across(p, hand, &upper, HAND_ACROSS * w * self.across);
    }

    /// Where the palm is from the wrist: `share` of the way to the palm finger's first joint.
    fn seat<P: Pose>(&self, p: &P) -> Vec3 {
        let Some(hand) = &self.hand else {
            return Vec3::new(0.0, 0.0, 0.0);
        };
        let (Some(&root), Some(&next)) = (hand.palm_run.first(), hand.palm_run.get(1)) else {
            return Vec3::new(0.0, 0.0, 0.0);
        };
        let at = chain_pose(p, &hand.chain)
            .mul(&p.pose(hand.arm))
            .mul(&p.pose(root));
        at.basis_xform(p.pose(next).origin).scale(PALM_SEAT)
    }

    /// Solves the arm again so the palm is on the target, not the wrist. False when it had nothing
    /// to do or, for a target past the arm's reach, brought the palm no nearer (the arm is put back).
    pub fn reseat<P: Pose>(&mut self, p: &mut P, bones: [i32; 3], chain: &[i32], h: &Hold) -> bool {
        let grip = h.target;
        let mut offset = self.seat(p);
        if f64::from(offset.length_squared()) < 1e-8 || !finite(grip) {
            return false;
        }
        let shoulder = global_pose(p, bones[0]).origin;
        let elbow = global_pose(p, bones[1]).origin;
        let wrist = global_pose(p, bones[2]).origin;
        let slack = f64::from(shoulder.distance_to(elbow)) + f64::from(elbow.distance_to(wrist))
            - f64::from((grip - offset).distance_to(shoulder));
        let past = slack <= 0.002;
        self.across = clampf(slack / ACROSS_SLACK, 0.0, 1.0);
        let gap = (wrist + offset).distance_to(grip);
        let was = [p.rot(bones[0]), p.rot(bones[1])];
        let parent = chain_pose(p, chain);
        for _ in 0..RESEAT_PASSES {
            two_bone_under(p, bones, &parent, grip - offset, h.pole, h.seat);
            offset = self.seat(p);
        }
        if past && (global_pose(p, bones[2]).origin + offset).distance_to(grip) >= gap {
            p.set_rot(bones[0], was[0]);
            p.set_rot(bones[1], was[1]);
            return false;
        }
        true
    }
}

/// Turns the other fingers' roots most of the way onto the palm finger's direction.
fn close_fan<P: Pose>(p: &mut P, hand: &Hand, upper: &Xform, w: f64) {
    let lower = upper.mul(&p.pose(hand.arm));
    let lower_rot = basis_rotation(&lower);
    let target = tip(p, &lower, &hand.palm_run);
    if f64::from(target.length_squared()) < 1e-8 {
        return;
    }
    for run in &hand.fingers {
        let at = tip(p, &lower, run);
        if f64::from(at.length_squared()) < 1e-8 {
            continue;
        }
        let turn = quat_slerp(
            quat_arc(at, target),
            IDENTITY_Q,
            (1.0 - CLOSE_FAN * w) as f32,
        );
        turn_bone(p, run[0], lower_rot, turn);
    }
}

/// Turns every finger root about the palm's normal, by up to `across` radians away from the thumb
/// against the forearm's line.
fn turn_across<P: Pose>(p: &mut P, hand: &Hand, upper: &Xform, across: f64) {
    if hand.thumb.is_empty() {
        return;
    }
    let lower = upper.mul(&p.pose(hand.arm));
    let lower_rot = basis_rotation(&lower);
    let root = lower.mul(&p.pose(hand.palm_run[0]));
    let normal = quat_xform(basis_rotation(&root), hand.palm);
    if f64::from(normal.length_squared()) < 1e-8 {
        return;
    }
    let normal = normal.normalized();
    let forearm = flat(root.origin - lower.origin, normal);
    let along = flat(tip(p, &lower, &hand.palm_run), normal);
    let mut thumb = flat(tip(p, &lower, &hand.thumb), normal);
    if f64::from(forearm.length_squared()) > 1e-10 {
        thumb = flat(thumb, forearm.normalized());
    }
    if f64::from(forearm.length_squared()) < 1e-10
        || f64::from(along.length_squared()) < 1e-8
        || f64::from(thumb.length_squared()) < 1e-8
    {
        return;
    }
    let forearm = forearm.normalized();
    let mut want = across;
    if quat_xform(quat_axis_angle(normal, want as f32), forearm).dot(thumb) > 0.0 {
        want = -want;
    }
    let have = f64::from(signed_angle(forearm, along.normalized(), normal));
    let turn = quat_axis_angle(normal, (want - have) as f32);
    for &finger in &hand.under {
        turn_bone(p, finger, lower_rot, turn);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ZERO: Vec3 = Vec3::new(0.0, 0.0, 0.0);
    const UP: Vec3 = Vec3::new(0.0, 1.0, 0.0);

    /// A line of bones along +Z, each the child of the one before, but bone 5 (the thumb), which
    /// hangs off the hand (bone 2) as bone 3 does.
    struct Bones(Vec<(Quat, Vec3)>);

    impl Pose for Bones {
        fn parent(&self, bone: i32) -> i32 {
            if bone == 5 { 2 } else { bone - 1 }
        }
        fn pose(&self, bone: i32) -> Xform {
            let (q, at) = self.0[bone as usize];
            let axes = [
                quat_xform(q, Vec3::new(1.0, 0.0, 0.0)),
                quat_xform(q, UP),
                quat_xform(q, Vec3::new(0.0, 0.0, 1.0)),
            ];
            Xform {
                rows: [
                    Vec3::new(axes[0].x, axes[1].x, axes[2].x),
                    Vec3::new(axes[0].y, axes[1].y, axes[2].y),
                    Vec3::new(axes[0].z, axes[1].z, axes[2].z),
                ],
                origin: at,
            }
        }
        fn rot(&self, bone: i32) -> Quat {
            self.0[bone as usize].0
        }
        fn set_rot(&mut self, bone: i32, q: Quat) {
            self.0[bone as usize].0 = q;
        }
        fn set_pos(&mut self, bone: i32, v: Vec3) {
            self.0[bone as usize].1 = v;
        }
    }

    const LINK: Vec3 = Vec3::new(0.0, 0.0, 0.3);
    const SEGMENT: Vec3 = Vec3::new(0.0, 0.0, 0.1);
    const ARM: [i32; 3] = [0, 1, 2];

    fn arm() -> Bones {
        let bend = quat_axis_angle(Vec3::new(1.0, 0.0, 0.0), 0.4);
        Bones(vec![
            (IDENTITY_Q, ZERO),
            (bend, LINK),
            (IDENTITY_Q, LINK),
            (IDENTITY_Q, SEGMENT),
            (IDENTITY_Q, SEGMENT),
            (IDENTITY_Q, Vec3::new(0.03, 0.0, 0.05)),
        ])
    }

    fn hand() -> SupportHand {
        let mut s = SupportHand::default();
        s.measured(Some(Hand {
            arm: 2,
            palm_run: vec![3, 4],
            palm: Vec3::new(1.0, 0.0, 0.0),
            chain: vec![0, 1],
            curls: Vec::new(),
            fingers: Vec::new(),
            thumb: Vec::new(),
            under: vec![3, 5],
        }));
        s.set_links(Links {
            links: vec![(2, LINK), (1, LINK)],
            rest: 0.6,
        });
        s
    }

    fn held(target: Vec3) -> Hold {
        Hold {
            target,
            pole: UP,
            up: UP,
            reach: 1.0,
            wrap: 1.0,
            seat: 1.0,
        }
    }

    #[test]
    fn signed_angle_follows_the_axis() {
        let (x, z) = (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
        let quarter = std::f32::consts::FRAC_PI_2;
        assert!((signed_angle(z, x, UP) - quarter).abs() < 1e-6);
        assert!((signed_angle(x, z, UP) + quarter).abs() < 1e-6);
    }

    #[test]
    fn a_far_target_stretches_the_links_and_a_near_one_puts_them_back() {
        let (mut s, mut p) = (hand(), arm());
        s.reach(&mut p, 0, &held(Vec3::new(0.0, 0.0, 0.66)));
        assert!((p.0[1].1.z - 0.33).abs() < 1e-5);
        s.reach(&mut p, 0, &held(Vec3::new(0.0, 0.0, 5.0)));
        assert!((p.0[2].1.z - 0.375).abs() < 1e-5);
        s.reach(&mut p, 0, &held(Vec3::new(0.0, 0.0, 0.4)));
        assert_eq!((p.0[1].1, p.0[2].1), (LINK, LINK));
    }

    #[test]
    fn the_palm_rolls_up() {
        let (s, mut p) = (hand(), arm());
        s.apply(&mut p, UP, 1.0);
        let root = global_pose(&p, 3);
        let palm = quat_xform(basis_rotation(&root), Vec3::new(1.0, 0.0, 0.0));
        let axis = (root.origin - global_pose(&p, 2).origin).normalized();
        assert!((palm.dot(flat(UP, axis).normalized()) - 1.0).abs() < 1e-4);
    }

    #[test]
    fn reseat_puts_the_palm_on_the_target() {
        let (mut s, mut p) = (hand(), arm());
        let grip = Vec3::new(0.05, -0.1, 0.5);
        assert!(s.reseat(&mut p, ARM, &[], &held(grip)));
        let palm = global_pose(&p, 2).origin + s.seat(&p);
        assert!(palm.distance_to(grip) < 0.02);
    }

    #[test]
    fn nothing_moves_unmeasured_or_at_no_weight() {
        let (mut s, mut p) = (SupportHand::default(), arm());
        let was = p.0.clone();
        s.hold(&mut p, Some(ARM), &[], &held(Vec3::new(0.0, 0.0, 0.5)));
        assert_eq!(p.0, was);
        let mut none = held(Vec3::new(0.0, 0.0, 0.5));
        (none.reach, none.wrap, none.seat) = (0.0, 0.0, 0.0);
        hand().hold(&mut p, Some(ARM), &[], &none);
        assert_eq!(p.0, was);
    }
}
