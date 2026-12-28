//! A skeleton's bones as they are posed this frame, read once and turned in Rust.

use godot::classes::{Node3D, Skeleton3D};
use godot::prelude::*;

/// One bone's pose in its parent's space.
#[derive(Clone, Copy)]
pub(super) struct Bone {
    pub parent: i32,
    pub at: Vector3,
    pub turn: Quaternion,
    pub scale: Vector3,
}

impl Bone {
    pub fn local(&self) -> Transform3D {
        let mut basis = Basis::from_quaternion(self.turn);
        basis.rows = basis.rows.map(|row| row * self.scale);
        Transform3D::new(basis, self.at)
    }
}

/// Every bone, by index.
#[derive(Default)]
pub(super) struct Bones(Vec<Bone>);

impl Bones {
    pub fn read(&mut self, skeleton: &Gd<Skeleton3D>) {
        self.0.clear();
        self.0
            .extend((0..skeleton.get_bone_count()).map(|bone| Bone {
                parent: skeleton.get_bone_parent(bone),
                at: skeleton.get_bone_pose_position(bone),
                turn: skeleton.get_bone_pose_rotation(bone),
                scale: skeleton.get_bone_pose_scale(bone),
            }));
    }

    pub fn get(&self, bone: i32) -> &Bone {
        &self.0[bone as usize]
    }

    pub fn get_mut(&mut self, bone: i32) -> &mut Bone {
        &mut self.0[bone as usize]
    }

    /// Where [param bone] is posed, in the skeleton's space; the identity above the root.
    pub fn global(&self, bone: i32) -> Transform3D {
        let mut out = Transform3D::IDENTITY;
        let mut walk = bone;
        while walk >= 0 {
            let here = self.get(walk);
            out = here.local() * out;
            walk = here.parent;
        }
        out
    }

    /// Turns [param upper] and [param lower] so that [param end], a point in the lower bone's space, reaches
    /// [param target] with the joint out toward [param pole].
    pub fn reach(&mut self, upper: i32, lower: i32, end: Vector3, target: Vector3, pole: Vector3) {
        let top = self.global(upper);
        let mid = self.global(lower);
        let a = mid.origin - top.origin;
        let b = mid * end - mid.origin;
        let (la, lb) = (a.length(), b.length());
        let to_target = target - top.origin;
        let far = to_target.length();
        if la < 0.0001 || lb < 0.0001 || far < 0.0001 {
            return;
        }
        let least = (la - lb).abs() + 0.001;
        let reach = far.min(la + lb - 0.001).max(least);
        let dir = to_target / far;
        let along = (la * la - lb * lb + reach * reach) / (2.0 * reach);
        let mut side = pole - dir * pole.dot(dir);
        side = if side.length_squared() > 0.000001 {
            side.normalized()
        } else {
            Vector3::UP
        };
        let out = (la * la - along * along).max(0.0).sqrt();
        let knee = dir * along + side * out;
        let q1 = Quaternion::from_rotation_arc(a / la, knee.normalized());
        let q2 = Quaternion::from_rotation_arc(
            (q1 * b).normalized(),
            (dir * reach - knee).normalized(),
        );
        let upper_turn = (q1 * turn_of(&top.basis)).normalized();
        let lower_turn = (q2 * q1 * turn_of(&mid.basis)).normalized();
        let above = turn_of(&self.global(self.get(upper).parent).basis);
        self.get_mut(upper).turn = (above.inverse() * upper_turn).normalized();
        self.get_mut(lower).turn = (upper_turn.inverse() * lower_turn).normalized();
    }
}

/// The rotation in [param basis], without its scale.
pub(super) fn turn_of(basis: &Basis) -> Quaternion {
    basis.orthonormalized().get_quaternion()
}

/// [param node]'s transform in the space of [param view], one of the nodes above it.
pub(super) fn relative(node: &Gd<Node3D>, view: &Gd<Node3D>) -> Transform3D {
    let mut out = node.get_transform();
    let mut up = node.get_parent();
    while let Some(at) = up.and_then(|n| n.try_cast::<Node3D>().ok()) {
        if at.instance_id() == view.instance_id() {
            break;
        }
        out = at.get_transform() * out;
        up = at.get_parent();
    }
    out
}
