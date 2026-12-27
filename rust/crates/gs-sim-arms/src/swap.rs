//! What the view arms do around each reach: the trunk held at its clip's mean (`_hold_trunk`), the arm
//! bones eased across a cut (`_swap_blend`), the lean that brings a short arm to the grip (`_lean_far`)
//! and the upper arm stretched the rest of the way (`_stretch_upper`). Spelled in the order and
//! precision of gs-player-char's scripts, so both leave the same pose.

use crate::reach::{below, reach_local};
use gs_sim_figure::{Pose, global_pose};
use gs_sim_math::{Quat, Vec3, Xform, lerp_f32, maxf, minf, quat_slerp};

/// `SWAP_NEAR_STEPS`, `SWAP_NEAR_SLACK` and `SWAP_NEAR_ADVANCE`.
const NEAR_STEPS: usize = 1;
const NEAR_SLACK: f64 = 0.005;
const NEAR_ADVANCE: f64 = 0.2;
/// How far (m) under the view's bottom edge every arm joint must lie to be out of sight: a hand past its knuckle.
const UNSEEN_MARGIN: f32 = 0.12;
/// The narrowest view taken for that (half-height at 1 m): under a zoom the arms keep their own lens.
const UNSEEN_EDGE_MIN: f32 = 0.5;
/// `LEAN_SLACK`.
const LEAN_SLACK: f64 = 0.97;

/// One trunk bone: its clip's mean rotation (all 0: no rotation track) and place (not finite: no position track).
#[derive(Clone, Copy, Debug)]
pub struct Trunk {
    pub bone: i32,
    pub mean: Quat,
    pub place: Vec3,
}

/// `_hold_trunk`'s loop: each bone taken `hold` of the way to its mean.
pub fn trunk_hold<P: Pose>(p: &mut P, trunk: &[Trunk], hold: f64) {
    let w = hold as f32;
    for t in trunk {
        let [x, y, z, s] = t.mean;
        if x * x + y * y + z * z + s * s > 0.5 {
            let q = quat_slerp(p.rot(t.bone), t.mean, w);
            p.set_rot(t.bone, q);
        }
        if t.place.x.is_finite() && t.place.y.is_finite() && t.place.z.is_finite() {
            let at = p.pose(t.bone).origin;
            let to = Vec3::new(
                lerp_f32(at.x, t.place.x, w),
                lerp_f32(at.y, t.place.y, w),
                lerp_f32(at.z, t.place.z, w),
            );
            p.set_pos(t.bone, to);
        }
    }
}

/// `_swap_wrist_eye`: a wrist's distance from the eye, infinite without one.
pub fn wrist_eye<P: Pose>(p: &P, skel: &Xform, eye: Vec3, wrist: i32) -> f64 {
    if wrist < 0 {
        return f64::INFINITY;
    }
    skel.xform(global_pose(p, wrist).origin).distance_to(eye) as f64
}

/// The arm bones a cut eases and the pose each was last drawn in.
#[derive(Clone, Debug, Default)]
pub struct Swap {
    pub bones: Vec<i32>,
    /// The firing and the support wrist, -1 without one.
    pub wrists: [i32; 2],
    from: Vec<Quat>,
    to: Vec<Quat>,
    /// How far the running ease was (none: the next one is new), whether this tick eased, and whether it is skipped.
    last: Option<f64>,
    eased: bool,
    cut: bool,
}

/// The camera a cut is judged from: the skeleton in its space, and the view's half-height at 1 m.
#[derive(Clone, Copy, Debug)]
pub struct SwapView {
    pub skel_to_eye: Xform,
    pub edge: f32,
}

impl Swap {
    /// Whether the kept pose lies wholly under the view: nobody sees a jump from it. Leaves the pose at `to`.
    fn unseen<P: Pose>(&self, p: &mut P, view: &SwapView) -> bool {
        for (&b, &from) in self.bones.iter().zip(&self.from) {
            p.set_rot(b, from);
        }
        let edge = view.edge.max(UNSEEN_EDGE_MIN);
        let under = self.bones.iter().all(|&b| {
            let at = view.skel_to_eye.xform(global_pose(p, b).origin);
            at.y - at.z * edge < -UNSEEN_MARGIN
        });
        for (&b, &to) in self.bones.iter().zip(&self.to) {
            p.set_rot(b, to);
        }
        under
    }

    /// Names the bones and wrists. A cut changes the wrists and eases from the pose kept before it, so
    /// that pose goes only when the bones differ.
    pub fn set(&mut self, bones: &[i32], wrists: [i32; 2]) {
        self.wrists = wrists;
        if self.bones != bones {
            self.bones = bones.to_vec();
            self.from.clear();
        }
    }

    /// Whether [`Swap::keep`] ran since the bones were named: there is a pose to ease from.
    pub fn kept(&self) -> bool {
        self.from.len() == self.bones.len()
    }

    /// `_swap_blend`'s ease: from the kept pose to this tick's, `t` of the way, taken further on where a
    /// wrist would pass nearer the eye than both ends. `starts` is each wrist's distance at the cut;
    /// `folded`: the support arm is folding away and has no floor. A cut made while the kept pose lay out
    /// of `view` (asked once a cut) is not eased: that held the hands off the new weapon's grips for nothing.
    #[allow(clippy::too_many_arguments)]
    pub fn ease<P: Pose>(
        &mut self,
        p: &mut P,
        skel: &Xform,
        eye: Vec3,
        mut t: f64,
        starts: [f64; 2],
        folded: bool,
        view: impl FnOnce() -> Option<SwapView>,
    ) {
        if !self.kept() {
            return;
        }
        self.to.clear();
        self.to.extend(self.bones.iter().map(|&b| p.rot(b)));
        if self.last.is_none_or(|last| t <= last) {
            self.cut = view().is_some_and(|v| self.unseen(p, &v));
        }
        self.eased = true;
        self.last = Some(t);
        if self.cut {
            return;
        }
        let [right, left] = self.wrists;
        let floor_right = minf(wrist_eye(p, skel, eye, right), starts[0]);
        let floor_left = if folded {
            0.0
        } else {
            minf(wrist_eye(p, skel, eye, left), starts[1])
        };
        for step in 0..=NEAR_STEPS {
            for ((&b, &from), &to) in self.bones.iter().zip(&self.from).zip(&self.to) {
                p.set_rot(b, quat_slerp(from, to, t as f32));
            }
            if step == NEAR_STEPS || t >= 1.0 {
                break;
            }
            if wrist_eye(p, skel, eye, right) >= floor_right - NEAR_SLACK
                && wrist_eye(p, skel, eye, left) >= floor_left - NEAR_SLACK
            {
                break;
            }
            t += (1.0 - t) * NEAR_ADVANCE;
        }
    }

    /// Keeps the pose drawn this tick; both wrists' distance from the eye.
    pub fn keep<P: Pose>(&mut self, p: &P, skel: &Xform, eye: Vec3) -> [f64; 2] {
        self.from.clear();
        self.from.extend(self.bones.iter().map(|&b| p.rot(b)));
        if !std::mem::take(&mut self.eased) {
            self.last = None;
        }
        self.wrists.map(|w| wrist_eye(p, skel, eye, w))
    }
}

/// What [`lean`] reads.
#[derive(Clone, Copy, Debug)]
pub struct LeanIn {
    /// The firing arm, and the support arm when a two-hand grip has a goal for it.
    pub right: [i32; 3],
    pub left: Option<[i32; 3]>,
    pub target: Vec3,
    pub support: Vec3,
    /// `skeleton.global_transform` and the view arms' own.
    pub skel: Xform,
    pub view: Xform,
    /// `max_lean` and `lean_shoulder_ahead`.
    pub max: f64,
    pub ahead: f64,
}

/// `_lean_far`: how far the figure moves so the arms reach, never putting a shoulder in front of the eye.
pub fn lean<P: Pose>(p: &P, a: &LeanIn) -> Vec3 {
    let to_local = a.skel.affine_inverse();
    let goal = |bones: [i32; 3], target: Vec3| {
        let shoulder = a.skel.xform(global_pose(p, bones[0]).origin);
        (shoulder, reach_local(p, bones), target)
    };
    let first = goal(a.right, a.target);
    let second = a.left.map(|bones| goal(bones, a.support));
    let mut out = Vec3::new(0.0, 0.0, 0.0);
    for _ in 0..8 {
        let mut worst = 0.0;
        let mut toward = Vec3::new(0.0, 0.0, 0.0);
        for (shoulder, reach, target) in std::iter::once(first).chain(second) {
            let to = target - (shoulder + out);
            let local = to_local.basis_xform(to).length() as f64;
            let far = (local - reach * LEAN_SLACK) * to.length() as f64 / maxf(local, 0.0001);
            if far > worst {
                worst = far;
                toward = to.normalized();
            }
        }
        if worst <= 0.001 {
            break;
        }
        out = out + toward.scale(worst).scale(0.6);
        if out.length() as f64 > a.max {
            out = out.normalized().scale(a.max);
            break;
        }
    }
    kept_behind(out, a, first.0, second.map_or(first.0, |s| s.0))
}

/// `_lean_kept_behind`.
fn kept_behind(lean: Vec3, a: &LeanIn, shoulder_a: Vec3, shoulder_b: Vec3) -> Vec3 {
    if a.ahead < 0.0 {
        return lean;
    }
    let to_eye = a.view.affine_inverse();
    let mut local = to_eye.basis_xform(lean);
    local.y = minf(local.y as f64, 0.0) as f32;
    if local.z < 0.0 {
        let front = minf(
            to_eye.xform(shoulder_a).z as f64,
            to_eye.xform(shoulder_b).z as f64,
        );
        local.z = maxf(local.z as f64, minf(0.0, -a.ahead - front)) as f32;
    }
    a.view.basis_xform(local)
}

/// What [`stretch`] reads.
#[derive(Clone, Copy, Debug)]
pub struct StretchIn {
    pub bones: [i32; 3],
    /// World to skeleton space, and the target (world).
    pub to_skel: Xform,
    pub target: Vec3,
    /// `_extend_limit_to` (below 0: none), `extend_limit()` when `reach_extend_max` is on (else 0) and `reach_forearm_max`.
    pub leave: f64,
    pub max: f64,
    pub forearm_max: f64,
}

/// `_stretch_upper`: moves the forearm out along the upper arm and every bone off the forearm by the
/// wrist's own move. `wrist_scale` reads a bone's X scale, `bones` counts the skeleton's. Fills `moved`
/// with the bones set and returns the metres the arm was short by, 0 when it reached.
pub fn stretch<P: Pose>(
    p: &mut P,
    a: &StretchIn,
    bones: i32,
    wrist_scale: impl Fn(&P, i32) -> f64,
    moved: &mut Vec<i32>,
) -> f64 {
    moved.clear();
    let [up_bone, fore_bone, hand] = a.bones;
    let upper = global_pose(p, up_bone);
    let mut short =
        (a.to_skel.xform(a.target) - upper.origin).length() as f64 - reach_local(p, a.bones);
    if a.leave >= 0.0 {
        short -= a.leave;
    }
    if a.max > 0.0 {
        short = minf(short, a.max);
    }
    let lower = below(p, up_bone, &upper, fore_bone).unwrap_or_else(|| global_pose(p, fore_bone));
    let length = (lower.origin - upper.origin).length() as f64;
    if short.is_nan() || short <= 0.0 || length < 0.01 {
        return 0.0;
    }
    let mut wrist = hand;
    while wrist >= 0 && p.parent(wrist) != fore_bone {
        wrist = p.parent(wrist);
    }
    let forearm = if wrist >= 0 {
        let at = below(p, fore_bone, &lower, wrist).unwrap_or_else(|| global_pose(p, wrist));
        (at.origin - lower.origin).length() as f64
    } else {
        0.0
    };
    let mut factor = (length + forearm + short) / (length + forearm);
    let mut upper_factor = factor;
    if forearm > 0.0 && a.forearm_max > 1.0 && factor > a.forearm_max && wrist_scale(p, wrist) < 0.5
    {
        factor = a.forearm_max;
        upper_factor = (length + forearm + short - forearm * factor) / length;
    }
    let at = p.pose(fore_bone).origin.scale(upper_factor);
    p.set_pos(fore_bone, at);
    moved.push(fore_bone);
    if forearm > 0.0 {
        let shift = p.pose(wrist).origin.scale(factor - 1.0);
        moved.push(wrist);
        moved.extend((0..bones).filter(|&b| b != wrist && p.parent(b) == fore_bone));
        for &b in &moved[1..] {
            let to = p.pose(b).origin + shift;
            p.set_pos(b, to);
        }
    }
    short
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shoulder, upper arm, forearm, wrist and a finger root off the forearm, all along +Y.
    struct Arm {
        at: [Vec3; 5],
        rot: [Quat; 5],
    }

    const PARENTS: [i32; 5] = [-1, 0, 1, 2, 2];
    const BONES: [i32; 3] = [1, 2, 3];

    impl Arm {
        fn new() -> Self {
            let up = |y| Vec3::new(0.0, y, 0.0);
            Self {
                at: [up(0.0), up(0.1), up(0.3), up(0.25), up(0.25)],
                rot: [[0.0, 0.0, 0.0, 1.0]; 5],
            }
        }
    }

    impl Pose for Arm {
        fn parent(&self, bone: i32) -> i32 {
            PARENTS[bone as usize]
        }

        fn pose(&self, bone: i32) -> Xform {
            Xform {
                origin: self.at[bone as usize],
                ..Xform::IDENTITY
            }
        }

        fn rot(&self, bone: i32) -> Quat {
            self.rot[bone as usize]
        }

        fn set_rot(&mut self, bone: i32, q: Quat) {
            self.rot[bone as usize] = q;
        }

        fn set_pos(&mut self, bone: i32, v: Vec3) {
            self.at[bone as usize] = v;
        }
    }

    fn stretch_in(y: f32) -> StretchIn {
        StretchIn {
            bones: BONES,
            to_skel: Xform::IDENTITY,
            target: Vec3::new(0.0, y, 0.0),
            leave: -1.0,
            max: 0.0,
            forearm_max: 0.0,
        }
    }

    #[test]
    fn a_reached_target_stretches_nothing() {
        let mut arm = Arm::new();
        let mut moved = vec![9];
        assert_eq!(
            stretch(&mut arm, &stretch_in(0.5), 5, |_, _| 1.0, &mut moved),
            0.0
        );
        assert!(moved.is_empty());
    }

    #[test]
    fn a_far_target_moves_the_forearm_and_all_off_it() {
        let mut arm = Arm::new();
        let mut moved = Vec::new();
        let short = stretch(&mut arm, &stretch_in(0.8), 5, |_, _| 1.0, &mut moved);
        assert!((short - 0.16).abs() < 1e-5, "{short}");
        assert_eq!(moved, [2, 3, 4]);
        let end = arm.at[1].y + arm.at[2].y + arm.at[3].y;
        assert!((end - 0.81).abs() < 1e-5, "{end}");
        assert_eq!(arm.at[3], arm.at[4]);
    }

    #[test]
    fn a_lean_stops_at_its_limit() {
        let arm = Arm::new();
        let a = LeanIn {
            right: BONES,
            left: None,
            target: Vec3::new(0.0, 5.0, 0.0),
            support: Vec3::new(0.0, 0.0, 0.0),
            skel: Xform::IDENTITY,
            view: Xform::IDENTITY,
            max: 0.2,
            ahead: -1.0,
        };
        assert!((lean(&arm, &a).length() - 0.2).abs() < 1e-6);
    }

    #[test]
    fn an_ease_starts_from_the_kept_pose() {
        let mut arm = Arm::new();
        let mut swap = Swap::default();
        swap.set(&BONES, [3, -1]);
        assert!(!swap.kept());
        let eye = Vec3::new(0.0, 0.0, 0.0);
        let near = swap.keep(&arm, &Xform::IDENTITY, eye);
        assert!(swap.kept() && near[1].is_infinite());
        swap.set(&BONES, [-1, 3]);
        assert!(swap.kept());
        arm.rot[1] = [0.0, 0.0, 1.0, 0.0];
        swap.ease(&mut arm, &Xform::IDENTITY, eye, 0.0, near, false, || None);
        assert_eq!(arm.rot[1], [0.0, 0.0, 0.0, 1.0]);
    }

    /// The arm rotations after a cut to a turned pose, eased to `t` with the skeleton `down` metres under the eye.
    fn cut_at(swap: &mut Swap, arm: &mut Arm, down: f32, t: f64) -> Quat {
        let view = SwapView {
            skel_to_eye: Xform {
                origin: Vec3::new(0.0, -down, -0.4),
                ..Xform::IDENTITY
            },
            edge: 0.7,
        };
        arm.rot[1] = [0.0, 0.0, 1.0, 0.0];
        let far = [f64::INFINITY; 2];
        swap.ease(
            arm,
            &Xform::IDENTITY,
            Vec3::default(),
            t,
            far,
            false,
            || Some(view),
        );
        arm.rot[1]
    }

    #[test]
    fn a_cut_out_of_sight_is_not_eased() {
        let (old, new) = ([0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 0.0]);
        let mut arm = Arm::new();
        let mut swap = Swap::default();
        swap.set(&BONES, [3, -1]);
        swap.keep(&arm, &Xform::IDENTITY, Vec3::default());
        assert_eq!(cut_at(&mut swap, &mut arm, 1.5, 0.0), new);
        // Decided once a cut: arms that rise into view later stay on the new pose.
        assert_eq!(cut_at(&mut swap, &mut arm, 0.3, 0.2), new);
        // The next cut starts over, seen this time.
        arm.rot[1] = old;
        swap.keep(&arm, &Xform::IDENTITY, Vec3::default());
        assert_eq!(cut_at(&mut swap, &mut arm, 0.3, 0.0), old);
        assert_ne!(cut_at(&mut swap, &mut arm, 1.5, 0.5), new);
    }

    #[test]
    fn a_full_hold_is_the_mean() {
        let mut arm = Arm::new();
        let place = Vec3::new(0.5, 0.25, 0.0);
        let mean = [0.0, 0.0, 0.0, 0.0];
        trunk_hold(
            &mut arm,
            &[Trunk {
                bone: 0,
                mean,
                place,
            }],
            1.0,
        );
        assert_eq!(arm.at[0], place);
        assert_eq!(arm.rot[0], [0.0, 0.0, 0.0, 1.0]);
    }
}
