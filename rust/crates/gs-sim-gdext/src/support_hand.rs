//! `GSSimSupportHand`: one figure's support hand on its gun, from the forearm stretched to the
//! fore-end to the fingers closed round it.
//!
//! The twin of gs-player-char's `GSHumanoidFigure._reach_support` and `_wrap_support` with
//! `GSHumanoidSupportWrap`; the kernel is `gs_sim_figure::wrap`. This side owns the measured hand,
//! the stretched links and the turn away from the thumb; the script measures each skeleton once
//! ([method measured]) and says where the hand goes. `GSSimFigureBatch.hold` runs it for every
//! figure drawn. Drawing only.

use godot::classes::Skeleton3D;
use godot::prelude::*;
use gs_sim_figure::wrap::{Hand, Hold, Links, SupportHand};
use gs_sim_math::{Quat, Vec3, Xform};

use crate::carry_state::GSSimCarryState;
use crate::figure::{Skel, parents_of, quats, v3};

/// Doubles in one figure's row: the target, the pole and up (skeleton space), then the reach, wrap
/// and seat weights and the bits below.
pub(crate) const VALUES: usize = 13;
/// The target is the grip.
pub(crate) const AT_GRIP: i64 = 1;
/// No reach without a finite grip.
pub(crate) const REACH_ON_GRIP: i64 = 2;
/// No seat without a finite grip.
pub(crate) const SEAT_ON_GRIP: i64 = 4;
/// The carry drew the arm this tick.
pub(crate) const HELD: i64 = 8;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSupportHand {
    kernel: SupportHand,
    /// The skeleton the hand was measured on.
    measured_on: i64,
    /// The skeleton and shoulder the links are for.
    linked: Option<(i64, i32)>,
    armed: i64,
    parents: Vec<i32>,
    poses: Vec<Option<Xform>>,
    rots: Vec<Option<Quat>>,
    /// The carry whose stride swings the elbow of a pole the script made.
    carry: Option<Gd<GSSimCarryState>>,
}

#[godot_api]
impl GSSimSupportHand {
    #[constant]
    const API: i64 = 1;

    /// [param skeleton] was measured: the arm bone (below 0 for no hand to wrap), the palm finger's
    /// root, the palm's facing there, the bones above the arm, the finger segments with their closed
    /// rotations (four floats each), the other fingers' roots and the thumb (below 0 for none).
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn measured(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        arm: i32,
        palm_root: i32,
        palm: Vector3,
        chain: PackedInt32Array,
        bones: PackedInt32Array,
        curled: PackedFloat32Array,
        fingers: PackedInt32Array,
        thumb: i32,
    ) {
        crate::calls::hit("GSSimSupportHand.measured");
        let Some(skeleton) = skeleton else {
            return;
        };
        self.measured_on = skeleton.instance_id().to_i64();
        self.kernel.measured((arm >= 0).then(|| {
            Hand {
                arm,
                palm_run: run(&skeleton, palm_root),
                palm: v3(palm),
                chain: chain.as_slice().to_vec(),
                curls: bones
                    .as_slice()
                    .iter()
                    .copied()
                    .zip(quats(&curled))
                    .collect(),
                fingers: fingers
                    .as_slice()
                    .iter()
                    .map(|&f| run(&skeleton, f))
                    .collect(),
                thumb: run(&skeleton, thumb),
                under: skeleton.get_bone_children(arm).as_slice().to_vec(),
            }
        }));
    }

    /// Puts the hand on the gun for one figure: the support arm's [param bones] (shoulder, elbow,
    /// wrist), the bones above it, one row of `GSSimFigureBatch.hold`'s values and the grip.
    #[func]
    fn hold(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        bones: PackedInt32Array,
        chain: PackedInt32Array,
        values: PackedFloat64Array,
        grip: Vector3,
    ) {
        crate::calls::hit("GSSimSupportHand.hold");
        if let (Some(mut skeleton), Some(row)) = (skeleton, values.as_slice().first_chunk()) {
            self.run_swung(&mut skeleton, bones.as_slice(), chain.as_slice(), row, grip);
        }
    }

    /// The carry whose elbow swing `hold` adds to its pole; null for none.
    #[func]
    pub(crate) fn elbows_of(&mut self, carry: Option<Gd<GSSimCarryState>>) {
        crate::calls::hit("GSSimSupportHand.elbows_of");
        self.carry = carry;
    }

    /// Whether the hand told last is [param skeleton]'s.
    pub(crate) fn knows(&self, skeleton: &Gd<Skeleton3D>) -> bool {
        self.measured_on == skeleton.instance_id().to_i64()
    }

    /// [`Self::run`] for a row with the script's own pole, which does not swing yet.
    pub(crate) fn run_swung(
        &mut self,
        skeleton: &mut Gd<Skeleton3D>,
        bones: &[i32],
        chain: &[i32],
        row: &[f64; VALUES],
        grip: Vector3,
    ) {
        let mut row = *row;
        if let Some(carry) = &self.carry {
            let by = carry.bind().pole_by();
            for (at, add) in row[3..6].iter_mut().zip(by.to_array()) {
                *at += f64::from(add);
            }
        }
        self.run(skeleton, bones, chain, &row, grip);
    }

    pub(crate) fn run(
        &mut self,
        skeleton: &mut Gd<Skeleton3D>,
        bones: &[i32],
        chain: &[i32],
        row: &[f64; VALUES],
        grip: Vector3,
    ) {
        let id = skeleton.instance_id().to_i64();
        if id != self.armed || self.parents.len() != skeleton.get_bone_count() as usize {
            self.armed = id;
            self.parents = parents_of(skeleton);
        }
        let arm = bones.first_chunk::<3>().copied();
        if let Some(arm) = arm.filter(|arm| self.linked != Some((id, arm[0]))) {
            self.linked = Some((id, arm[0]));
            self.kernel.set_links(links(skeleton, &self.parents, arm));
        }
        let at = |i: usize| Vec3::new(row[i] as f32, row[i + 1] as f32, row[i + 2] as f32);
        let bits = row[12] as i64;
        let on_grip = |bit: i64, w: f64| {
            if bits & bit != 0 && !grip.is_finite() {
                0.0
            } else {
                w
            }
        };
        let hold = Hold {
            target: if bits & AT_GRIP != 0 { v3(grip) } else { at(0) },
            pole: at(3),
            up: at(6),
            reach: on_grip(REACH_ON_GRIP, row[9]),
            wrap: row[10],
            seat: on_grip(SEAT_ON_GRIP, row[11]),
        };
        // A skeleton not measured yet has no hand; the measured one is kept for its own.
        let other = (id != self.measured_on).then(|| self.kernel.measured(None));
        let mut pose = Skel::new(skeleton, &self.parents, &mut self.poses, &mut self.rots);
        self.kernel.hold(&mut pose, arm, chain, &hold);
        if let Some(hand) = other {
            self.kernel.measured(hand);
        }
    }
}

/// `root`, its first child, that one's first child and so on; empty for no bone.
fn run(skeleton: &Gd<Skeleton3D>, root: i32) -> Vec<i32> {
    let mut out = Vec::new();
    let mut at = (root >= 0).then_some(root);
    while let Some(bone) = at {
        out.push(bone);
        at = skeleton.get_bone_children(bone).get(0);
    }
    out
}

/// The bones from the wrist up to the one under the shoulder, with their rest origins.
fn links(skeleton: &Gd<Skeleton3D>, parents: &[i32], arm: [i32; 3]) -> Links {
    let mut out = Links::default();
    let mut at = arm[2];
    while at >= 0 && at != arm[0] {
        let rest = v3(skeleton.get_bone_rest(at).origin);
        out.links.push((at, rest));
        out.rest += f64::from(rest.length());
        at = parents.get(at as usize).copied().unwrap_or(-1);
    }
    out
}
