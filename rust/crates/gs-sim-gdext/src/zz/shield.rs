//! The riot zombie's shield: held upright where its hit box is, with the arm reaching its grip, over whatever the clip
//! did. A shield whose arm was shot off stays where it is, in front of the chest.

use godot::classes::{BoneAttachment3D, MeshInstance3D, Skeleton3D};
use godot::prelude::*;

use super::bones::{Bones, relative};

const UPPER: &str = "UpperArm.L";
const LOWER: &str = "LowerArm.L";
const TORSO: &str = "Torso";
/// Where the knuckles hold the panel, from its middle, in the body's axes (+Z is the way it faces, +X its left). How
/// far behind it they stay is worked out from the fingers: this depth is only where the first frame starts.
const GRIP: Vector3 = Vector3::new(0.12, 0.2, -0.14);
/// How far the foremost finger joint stays behind the panel's face: a finger's thickness, so its skin touches the
/// lining.
const TOUCH: f32 = 0.035;
/// The way the carrying elbow sticks out.
const ELBOW_OUT: Vector3 = Vector3::new(1.0, -0.4, 0.0);
/// The panel's half width and how far its sides bow back, metres (`COLUMNS` and `BOW` in `zz_riot_gear.gd`).
const HALF_WIDTH: f32 = 0.325;
const BOW: f32 = 0.09;

/// One of the hand's bones.
struct Finger {
    bone: i32,
    /// The index here of the finger above it; `None` right under the forearm.
    under: Option<usize>,
    /// Where it is in the forearm's space.
    at: Transform3D,
}

pub(super) struct Shield {
    view: Gd<Node3D>,
    skeleton: Gd<Skeleton3D>,
    mount: Gd<BoneAttachment3D>,
    item: Gd<MeshInstance3D>,
    upper: i32,
    lower: i32,
    torso: i32,
    wrist: Vector3,
    /// The model is drawn this many times its own size.
    unit: f32,
    /// The hit box's middle, in the view's space.
    centre: Vector3,
    /// The middle of what is drawn, from the panel's origin: the bow puts it behind.
    middle: Vector3,
    carried: bool,
    depth: f32,
    hand: Vec<Finger>,
    bones: Bones,
}

impl Shield {
    /// The shield hung on [param mount], carried by the body [param view] draws [param unit] times its own size.
    pub fn new(
        view: Gd<Node3D>,
        skeleton: Gd<Skeleton3D>,
        mount: Gd<BoneAttachment3D>,
        unit: f32,
        centre: Vector3,
    ) -> Option<Self> {
        let item = mount.get_child(0)?.try_cast::<MeshInstance3D>().ok()?;
        let [upper, lower, torso] = [UPPER, LOWER, TORSO].map(|name| skeleton.find_bone(name));
        if upper < 0 || lower < 0 || torso < 0 {
            return None;
        }
        let first = *skeleton.get_bone_children(lower).as_slice().first()?;
        let mut hand = Vec::new();
        fingers(&skeleton, lower, None, &mut hand);
        Some(Self {
            wrist: skeleton.get_bone_rest(first).origin,
            middle: item.get_mesh()?.get_aabb().center(),
            view,
            skeleton,
            mount,
            item,
            upper,
            lower,
            torso,
            unit,
            centre,
            carried: true,
            depth: GRIP.z,
            hand,
            bones: Bones::default(),
        })
    }

    /// Call last, once the frame's pose is on the bones.
    pub fn hold(&mut self) {
        if !self.item.is_instance_valid() || !self.skeleton.is_instance_valid() {
            return;
        }
        let carried = !self.arm_gone();
        if carried != self.carried {
            self.carried = carried;
            self.mount
                .set_bone_name(if carried { LOWER } else { TORSO });
        }
        self.bones.read(&self.skeleton);
        let to_skeleton = relative(&self.skeleton.clone().upcast(), &self.view).affine_inverse();
        let size = 1.0 / self.unit;
        let origin = to_skeleton * self.centre - self.middle * size;
        if carried {
            for i in 0..self.hand.len() {
                let pose = self.bones.get(self.hand[i].bone).local();
                self.hand[i].at = match self.hand[i].under {
                    Some(above) => self.hand[above].at * pose,
                    None => pose,
                };
            }
            // The forearm's slant carries the fingers forward or back with the clip's shoulder, so the reach is
            // corrected by how far they came out. Last frame's depth is where it starts, and two passes settle it.
            for _ in 0..2 {
                let grip = origin + Vector3::new(GRIP.x, GRIP.y, self.depth) * size;
                self.bones
                    .reach(self.upper, self.lower, self.wrist, grip, ELBOW_OUT);
                self.depth = (self.depth - TOUCH - self.foremost(origin)).clamp(-0.4, 0.0);
            }
            for bone in [self.upper, self.lower] {
                self.skeleton
                    .set_bone_pose_rotation(bone, self.bones.get(bone).turn);
            }
        }
        let on = if carried { self.lower } else { self.torso };
        let upright = Transform3D::new(Basis::from_scale(Vector3::splat(size)), origin);
        self.item
            .set_transform(self.bones.global(on).affine_inverse() * upright);
    }

    fn arm_gone(&self) -> bool {
        // Asking for a meta that is not there logs an error, and most bearers still have the arm.
        self.skeleton.has_meta(super::view_pose::COLLAPSED)
            && self
                .skeleton
                .get_meta(super::view_pose::COLLAPSED)
                .try_to::<VarArray>()
                .is_ok_and(|gone| {
                    gone.iter_shared()
                        .any(|bone| bone.try_to::<i64>().ok() == Some(i64::from(self.lower)))
                })
    }

    /// How far the foremost finger joint is past the bowed panel at [param panel], in metres: negative is behind.
    fn foremost(&self, panel: Vector3) -> f32 {
        let forearm = self.bones.global(self.lower);
        self.hand.iter().fold(f32::NEG_INFINITY, |most, finger| {
            let at = (forearm * finger.at.origin - panel) * self.unit;
            let out = (at.x / HALF_WIDTH).clamp(-1.0, 1.0);
            most.max(at.z + BOW * out * out)
        })
    }
}

/// Adds every bone under [param bone], parents first.
fn fingers(skeleton: &Gd<Skeleton3D>, bone: i32, under: Option<usize>, hand: &mut Vec<Finger>) {
    for child in skeleton.get_bone_children(bone).as_slice() {
        hand.push(Finger {
            bone: *child,
            under,
            at: Transform3D::IDENTITY,
        });
        let here = hand.len() - 1;
        fingers(skeleton, *child, Some(here), hand);
    }
}
