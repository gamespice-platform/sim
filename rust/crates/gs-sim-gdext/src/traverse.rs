//! A figure's swim and ladder pose and its stowed item ([`gs_sim_figure::traverse`]), in one call
//! per figure per step while it swims, climbs or eases out of either.

use godot::classes::{BoneAttachment3D, Node3D, Skeleton3D};
use godot::prelude::*;
use gs_sim_figure::quat_inverse;
use gs_sim_figure::traverse::{Bones, Limb, Motion, SLING_BACK, Traverse, mode_of};
use gs_sim_math::{Quat, Vec3, Xform, quat_mul, rotation_quaternion};

use crate::figure::{Skel, parents_of, xf};

#[derive(Default)]
struct Rig {
    seen: (i64, i32),
    parents: Vec<i32>,
    bones: Option<Bones>,
    torso: i32,
    torso_rest: Quat,
}

fn rest(skeleton: &Gd<Skeleton3D>, bone: i32) -> Xform {
    xf(&skeleton.get_bone_global_rest(bone))
}

impl Rig {
    fn of(skeleton: &Gd<Skeleton3D>, seen: (i64, i32)) -> Self {
        let mut missing = false;
        let mut find = |name: &str| {
            let bone = skeleton.find_bone(name);
            missing |= bone < 0;
            bone
        };
        let arms = [".L", ".R"].map(|side| Limb {
            upper: find(&format!("UpperArm{side}")),
            lower: find(&format!("LowerArm{side}")),
            end: find(&format!("Middle1{side}")),
            ..Limb::default()
        });
        let mut legs = [".L", ".R"].map(|side| Limb {
            upper: find(&format!("UpperLeg{side}")),
            lower: find(&format!("LowerLeg{side}")),
            end: find(&format!("Foot{side}")),
            ..Limb::default()
        });
        let spine = ["Abdomen", "Torso", "Neck", "Shoulder.L", "Shoulder.R"].map(&mut find);
        let (torso, neck) = (spine[1], spine[2]);
        if missing {
            return Self {
                seen,
                ..Self::default()
            };
        }
        for leg in &mut legs {
            let (lower, foot) = (rest(skeleton, leg.lower), rest(skeleton, leg.end));
            leg.end_local = lower.affine_inverse().xform(foot.origin);
            leg.end_rest = rotation_quaternion(&foot.rows);
            leg.end_turn = quat_mul(quat_inverse(rotation_quaternion(&lower.rows)), leg.end_rest);
        }
        let spine = spine
            .iter()
            .map(|&b| (b, rotation_quaternion(&xf(&skeleton.get_bone_rest(b)).rows)))
            .collect();
        Self {
            seen,
            parents: parents_of(skeleton),
            bones: Some(Bones {
                arms,
                legs,
                spine,
                neck,
            }),
            torso,
            torso_rest: rotation_quaternion(&rest(skeleton, torso).rows),
        }
    }
}

#[derive(GodotClass)]
#[class(init, base=RefCounted)]
pub struct GSSimTraverse {
    state: Traverse,
    rig: Rig,
    poses: Vec<Option<Xform>>,
    rots: Vec<Option<Quat>>,
    /// The stowed mount and its own transform, to give back.
    mount: Option<(InstanceId, Transform3D)>,
    /// The item is wanted on the back though the figure neither swims nor climbs.
    slung: bool,
    /// Degrees a shoe turns off its shin at most in a swim or on a ladder; 0 leaves it as posed.
    /// Since API 237.
    #[var]
    #[init(val = gs_sim_figure::ankle::ANKLE_DEG)]
    ankle_deg: f64,
    /// Metres the stowed item's grip sits behind the torso bone. Since API 314.
    #[var]
    #[init(val = SLING_BACK)]
    sling_back: f64,
}

#[godot_api]
impl GSSimTraverse {
    /// Wants the held item on the back (`on`) from the next step, the body left to its clip; kept
    /// until told again. Since API 218.
    #[func]
    pub(crate) fn sling(&mut self, on: bool) {
        crate::calls::hit("GSSimTraverse.sling");
        self.slung = on;
    }

    /// Puts the stowed item back in the hand and drops the pose now, not over the ease: a shot is
    /// fired from the hand. Since API 314.
    #[func]
    pub(crate) fn unsling(&mut self) {
        crate::calls::hit("GSSimTraverse.unsling");
        self.slung = false;
        self.state = Traverse::default();
        if let Some((id, own)) = self.mount.take()
            && let Ok(mut mount) = Gd::<Node3D>::try_from_instance_id(id)
        {
            mount.set_transform(own);
        }
    }

    /// Poses `skeleton` swimming or climbing, or drops the pose at once (`off`), and moves `mount`
    /// (the hand's, under a `BoneAttachment3D`, or null) to the back. Returns the pose's weight.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn step(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        mount: Option<Gd<Node3D>>,
        to_figure: Transform3D,
        off: bool,
        swim: bool,
        climb: bool,
        delta: f64,
        speed: f64,
        vertical: f64,
        height: f64,
        rung: f64,
        reach: f64,
    ) -> f64 {
        crate::calls::hit("GSSimTraverse.step");
        let Some(mut skeleton) = skeleton else {
            return 0.0;
        };
        let seen = (skeleton.instance_id().to_i64(), skeleton.get_bone_count());
        if self.rig.seen != seen {
            self.rig = Rig::of(&skeleton, seen);
        }
        let Some(bones) = &self.rig.bones else {
            return 0.0;
        };
        let motion = Motion {
            mode: mode_of(off, swim, climb, self.slung),
            delta,
            speed,
            vertical,
            height,
            rung,
            reach,
            ankle: self.ankle_deg.to_radians(),
        };
        self.state.advance(&motion);
        let weight = self.state.weight();
        let into = xf(&to_figure);
        let mut stow = None;
        if weight > 0.0 {
            let mut pose = Skel::new(
                &mut skeleton,
                &self.rig.parents,
                &mut self.poses,
                &mut self.rots,
            );
            self.state.apply(&mut pose, bones, &into, &motion);
            stow = self
                .state
                .stow(&pose, self.rig.torso, self.rig.torso_rest, self.sling_back);
        }
        self.stow(&skeleton, mount, stow, weight);
        weight
    }
}

impl GSSimTraverse {
    fn stow(
        &mut self,
        skeleton: &Gd<Skeleton3D>,
        mount: Option<Gd<Node3D>>,
        at: Option<Xform>,
        weight: f64,
    ) {
        let Some(mut mount) = mount else {
            return;
        };
        let Some(bone) = mount
            .get_parent()
            .and_then(|p| p.try_cast::<BoneAttachment3D>().ok())
            .map(|a| a.get_bone_idx())
        else {
            return;
        };
        let id = mount.instance_id();
        let own = match self.mount {
            Some((held, own)) if held == id => own,
            _ if at.is_some() => mount.get_transform(),
            _ => return,
        };
        let Some(at) = at else {
            mount.set_transform(own);
            self.mount = None;
            return;
        };
        self.mount = Some((id, own));
        // The bone as just posed: the attachment moves later in the frame.
        let hand = skeleton.get_bone_global_pose(bone);
        let drawn = hand * own;
        let size = drawn.basis.get_scale().abs();
        let want = Transform3D::new(
            Basis::from_cols(
                gd(Vec3::new(at.rows[0].x, at.rows[1].x, at.rows[2].x)) * size.x,
                gd(Vec3::new(at.rows[0].y, at.rows[1].y, at.rows[2].y)) * size.y,
                gd(Vec3::new(at.rows[0].z, at.rows[1].z, at.rows[2].z)) * size.z,
            ),
            gd(at.origin),
        );
        let w = (weight as f32).clamp(0.0, 1.0);
        mount.set_transform(hand.affine_inverse() * drawn.interpolate_with(&want, w));
    }
}

fn gd(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}
