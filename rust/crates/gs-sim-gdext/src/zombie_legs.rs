//! `GSSimZombieLegs`: one drawn zombie's feet on the floor under it, after its clip has posed it.
//!
//! The twin of game-zombie-zone's `zz_zombie_view_legs.gd` with `zz_zombie_view_feet.gd`: the feet
//! held where they landed, the pelvis lowered to its legs, soles off the floor, the shamble's leg
//! turn cap, a crawler's hands. Before the feet, what the gait does over the clip
//! (`gs_sim_zombie::shamble`). The kernel is `gs_sim_zombie::legs`. The script measures a body once
//! ([method bind]) and says each frame how it moves; which clip plays stays the script's. Drawing
//! only.

use godot::classes::{Engine, Skeleton3D};
use godot::prelude::*;
use gs_sim_math::{Quat, Xform};
use gs_sim_zombie::legs::{Leg, Look, Pelvis, Stride, ZombieLegs};
use gs_sim_zombie::shamble::{Bones, Frame, Gait, Numbers, Rests};

use crate::figure::{Skel, parents_of, quats, v3, xf};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZombieLegs {
    kernel: ZombieLegs,
    /// What the gait does over the clip, once told.
    gait: Option<Gait>,
    /// The skeleton the parents are for.
    armed: i64,
    parents: Vec<i32>,
    poses: Vec<Option<Xform>>,
    rots: Vec<Option<Quat>>,
}

#[godot_api]
impl GSSimZombieLegs {
    #[constant]
    const API: i64 = 1;

    /// A body as measured. Per leg: [param bones] upper, lower, foot, shoe (-1 for none); [param
    /// points] the ankle and the foot's rest (skeleton space), the heel and the toe (shoe space);
    /// [param lengths] the leg, the ankle's height, the sole ahead of it and behind; [param turns]
    /// the foot's rest turn and the shoe's rest rotation (four floats each). [param arms] is upper
    /// and lower per side; a side with a -1 is left out.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn bind(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        bones: PackedInt32Array,
        points: PackedVector3Array,
        lengths: PackedFloat64Array,
        turns: PackedFloat32Array,
        arms: PackedInt32Array,
        height: f64,
        run_duty: f64,
        limited: bool,
    ) {
        crate::calls::hit("GSSimZombieLegs.bind");
        let Some(skeleton) = skeleton else {
            return;
        };
        self.know(&skeleton);
        let turns = quats(&turns);
        let legs = bones
            .as_slice()
            .as_chunks::<4>()
            .0
            .iter()
            .zip(points.as_slice().as_chunks::<4>().0)
            .zip(lengths.as_slice().as_chunks::<4>().0)
            .zip(turns.as_chunks::<2>().0)
            .map(|(((b, p), l), t)| Leg {
                upper: b[0],
                lower: b[1],
                foot: b[2],
                shoe: b[3],
                ankle: v3(p[0]),
                rest: v3(p[1]),
                sole: [v3(p[2]), v3(p[3])],
                length: l[0],
                up: l[1],
                ahead: l[2],
                behind: l[3],
                rest_turn: t[0],
                shoe_rest: t[1],
            })
            .collect();
        let arms = arms
            .as_slice()
            .as_chunks::<2>()
            .0
            .iter()
            .filter(|arm| arm[0] >= 0 && arm[1] >= 0)
            .map(|&[upper, lower]| (upper, lower, under(&skeleton, lower)))
            .collect();
        let look = Look {
            height,
            run_duty,
            run_stride: 1.0,
            limited,
        };
        self.kernel.bind(legs, look, arms);
    }

    /// The plants and headings forgotten: the legs are the clip's again.
    #[func]
    fn let_go(&mut self) {
        crate::calls::hit("GSSimZombieLegs.let_go");
        self.kernel.let_go();
    }

    /// The leg bones' last turns forgotten.
    #[func]
    fn forget_turns(&mut self) {
        crate::calls::hit("GSSimZombieLegs.forget_turns");
        self.kernel.forget_turns();
    }

    /// A pose that does not stand: nothing held, the shoes on their shins' own angle.
    #[func]
    fn rest(&mut self, skeleton: Option<Gd<Skeleton3D>>) {
        crate::calls::hit("GSSimZombieLegs.rest");
        if let Some(mut skeleton) = skeleton {
            self.know(&skeleton);
            let mut pose = Skel::new(
                &mut skeleton,
                &self.parents,
                &mut self.poses,
                &mut self.rots,
            );
            self.kernel.rest(&mut pose);
        }
    }

    /// The feet of a body whose legs are the clip's, off the floor they sank in. [param base] and
    /// [param mean] are the clip's pelvis now and over its cycle.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn ground(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        to_world: Transform3D,
        base: Vector3,
        mean: Vector3,
        held: f64,
        still: bool,
    ) {
        crate::calls::hit("GSSimZombieLegs.ground");
        if let Some(mut skeleton) = skeleton {
            self.know(&skeleton);
            let mut pose = Skel::new(
                &mut skeleton,
                &self.parents,
                &mut self.poses,
                &mut self.rots,
            );
            self.kernel
                .ground(&mut pose, &xf(&to_world), &pelvis(base, mean), held, still);
        }
    }

    /// The feet of a walking or running body on the spots they landed on; gives the pelvis drop kept
    /// for the next frame. [param frame_delta] is the frame's, [param delta] the gait's.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn plant(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        to_world: Transform3D,
        velocity: Vector3,
        base: Vector3,
        mean: Vector3,
        phase: f64,
        speed: f64,
        held: f64,
        delta: f64,
        running: bool,
        drop_kept: f64,
        lean: f64,
        frame_delta: f64,
    ) -> f64 {
        crate::calls::hit("GSSimZombieLegs.plant");
        let Some(mut skeleton) = skeleton else {
            return drop_kept;
        };
        self.know(&skeleton);
        let stride = Stride {
            to_world: xf(&to_world),
            velocity: v3(velocity),
            pelvis: pelvis(base, mean),
            phase,
            speed,
            held,
            delta,
            running,
            crawling: false,
            drop_kept,
            lean,
            frame: Engine::singleton().get_process_frames() as i64,
            frame_delta,
        };
        let mut pose = Skel::new(
            &mut skeleton,
            &self.parents,
            &mut self.poses,
            &mut self.rots,
        );
        self.kernel.plant(&mut pose, &stride)
    }

    /// A crawler's or long-armed body's arms held on the floor; [param to_self] takes the skeleton
    /// to the body's own space.
    #[func]
    fn floor_hands(&mut self, skeleton: Option<Gd<Skeleton3D>>, to_self: Transform3D) {
        crate::calls::hit("GSSimZombieLegs.floor_hands");
        if let Some(mut skeleton) = skeleton {
            self.know(&skeleton);
            let mut pose = Skel::new(
                &mut skeleton,
                &self.parents,
                &mut self.poses,
                &mut self.rots,
            );
            self.kernel.floor_hands(&mut pose, &xf(&to_self));
        }
    }

    /// A seated body's [param hips] let down onto the floor.
    #[func]
    fn seat(&mut self, skeleton: Option<Gd<Skeleton3D>>, hips: i32) {
        crate::calls::hit("GSSimZombieLegs.seat");
        if let Some(mut skeleton) = skeleton {
            self.know(&skeleton);
            let mut pose = Skel::new(
                &mut skeleton,
                &self.parents,
                &mut self.poses,
                &mut self.rots,
            );
            self.kernel.seat(&mut pose, hips);
        }
    }

    /// What the gait turns. [param bones]: abdomen, torso and head to pitch, then torso, hips and
    /// head of the body's own, then left and right of the upper leg, lower leg, foot, upper arm and
    /// lower arm (-1 for none). [param rests]: the rest rotations of both upper legs, both lower
    /// legs and the hips. [param numbers]: stoop, head, arms, hang, trail, sway, hip, lurch, tuck.
    #[func]
    fn bind_gait(
        &mut self,
        bones: PackedInt32Array,
        rests: PackedFloat32Array,
        numbers: PackedFloat64Array,
    ) {
        crate::calls::hit("GSSimZombieLegs.bind_gait");
        let rests = quats(&rests);
        self.gait = match (bones.as_slice(), rests.as_slice(), numbers.as_slice()) {
            (
                &[
                    abdomen,
                    chest,
                    face,
                    torso,
                    hips,
                    head,
                    ul,
                    ur,
                    ll,
                    lr,
                    fl,
                    fr,
                    al,
                    ar,
                    el,
                    er,
                ],
                &[tl, tr, sl, sr, seat],
                &[stoop, nod, arms, hang, trail, sway, hip, lurch, tuck],
            ) => Some(Gait {
                bones: Bones {
                    spine: [abdomen, chest, face],
                    torso,
                    hips,
                    head,
                    upper_leg: [ul, ur],
                    lower_leg: [ll, lr],
                    foot: [fl, fr],
                    upper_arm: [al, ar],
                    lower_arm: [el, er],
                },
                rests: Rests {
                    upper_leg: [tl, tr],
                    lower_leg: [sl, sr],
                    hips: seat,
                },
                numbers: Numbers {
                    stoop,
                    head: nod,
                    arms,
                    hang,
                    trail,
                    sway,
                    hip,
                    lurch,
                    tuck,
                },
            }),
            _ => {
                godot_error!("GSSimZombieLegs.bind_gait: 16 bones, 5 rests and 9 numbers");
                None
            }
        };
    }

    /// The shamble, the run's lean ([param lean], 0 when it does not run) and the tucked arms over
    /// the clip's pose.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn gait(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        shamble: f64,
        phase: f64,
        stride: f64,
        variant: i64,
        lean: f64,
        tucked: bool,
    ) {
        crate::calls::hit("GSSimZombieLegs.gait");
        let (Some(mut skeleton), Some(gait)) = (skeleton, self.gait) else {
            return;
        };
        self.know(&skeleton);
        let mut pose = Skel::new(
            &mut skeleton,
            &self.parents,
            &mut self.poses,
            &mut self.rots,
        );
        let frame = Frame {
            shamble,
            phase,
            stride,
            variant,
            lean,
            tucked,
        };
        gait.apply(&mut pose, &frame);
    }

    fn know(&mut self, skeleton: &Gd<Skeleton3D>) {
        let id = skeleton.instance_id().to_i64();
        if id != self.armed || self.parents.len() != skeleton.get_bone_count() as usize {
            self.armed = id;
            self.parents = parents_of(skeleton);
        }
    }
}

pub(crate) fn pelvis(base: Vector3, mean: Vector3) -> Pelvis {
    Pelvis {
        base: v3(base),
        mean: v3(mean),
    }
}

/// Every bone under `bone`, the last child first, as the script walks them.
pub(crate) fn under(skeleton: &Gd<Skeleton3D>, bone: i32) -> Vec<i32> {
    let mut out = Vec::new();
    let mut open = skeleton.get_bone_children(bone).to_vec();
    while let Some(next) = open.pop() {
        out.push(next);
        open.extend_from_slice(skeleton.get_bone_children(next).as_slice());
    }
    out
}
