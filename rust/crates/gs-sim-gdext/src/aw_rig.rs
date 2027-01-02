//! First-person arm IK. Bind the rest pose once, then pose the skeleton directly.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use godot::classes::Skeleton3D;
use godot::prelude::*;

const MAX_STRETCH: f32 = 0.96;
pub(super) const FINGER_THICKNESS: f32 = 0.011;

struct Joint {
    bone: i32,
    direction: Vector3,
    global: Basis,
    local: Quaternion,
    length: f32,
}

struct Rig {
    skeleton: Gd<Skeleton3D>,
    upper: Joint,
    fore: Joint,
    hand: Joint,
    fingers: Vec<Joint>,
    palm_offset: Vector3,
    hand_frame: Basis,
}

#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct GSSimAwRig {
    rig: Option<Rig>,
    base: Base<Node3D>,
}

#[godot_api]
impl GSSimAwRig {
    #[func]
    pub(crate) fn bind_arm(
        &mut self,
        skeleton: Gd<Skeleton3D>,
        bones: Array<i64>,
        directions: Array<Vector3>,
        lengths: VarDictionary,
        hand_frame: Basis,
        palm_offset: Vector3,
    ) {
        crate::calls::hit("GSSimAwRig.bind_arm");
        if bones.len() != 18
            || bones.iter_shared().any(|bone| {
                bone < 0 || bone as usize >= directions.len() || !lengths.contains_key(bone)
            })
        {
            return;
        }
        let mut joints = bones.iter_shared().map(|bone| {
            let bone = bone as i32;
            Joint {
                bone,
                direction: directions.at(bone as usize),
                global: skeleton.get_bone_global_rest(bone).basis.orthonormalized(),
                local: skeleton.get_bone_rest(bone).basis.get_quaternion(),
                length: lengths.at(bone).to::<f64>() as f32,
            }
        });
        let (Some(upper), Some(fore), Some(hand)) = (joints.next(), joints.next(), joints.next())
        else {
            return;
        };
        let fingers = joints.collect();
        self.rig = Some(Rig {
            skeleton,
            upper,
            fore,
            hand,
            fingers,
            palm_offset,
            hand_frame,
        });
    }

    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    pub(crate) fn pose_arm(
        mut this: Gd<Self>,
        frame: Basis,
        hand: Vector3,
        shoulder: Vector3,
        radius: f32,
        size: f32,
        open: f32,
        outward: f32,
    ) {
        let mut node = this.clone().upcast::<Node3D>();
        let mut bound = this.bind_mut();
        let Some(rig) = bound.rig.as_mut() else {
            return;
        };
        let reach = rig.upper.length + rig.fore.length;
        let scale = size
            .max(hand.distance_to(shoulder) / (MAX_STRETCH * reach * 0.94))
            .max(0.05);
        let transform = Transform3D::new(frame.scaled(Vector3::ONE * scale), hand);
        node.set_transform(transform);
        let inv = transform.affine_inverse();
        let target = Basis::from_cols(Vector3::FORWARD, Vector3::LEFT, Vector3::DOWN);
        let turn = target * rig.hand_frame.inverse();
        let wrist = Vector3::new(radius + 0.022, 0.0, 0.012) / scale - turn * rig.palm_offset;
        let shoulder = inv * shoulder;
        let span = wrist - shoulder;
        let distance = span.length().clamp(0.001, reach * MAX_STRETCH);
        let direction = if span.length() > 0.0001 {
            span.normalized()
        } else {
            Vector3::FORWARD
        };
        let pole = inv.basis * Vector3::new(0.45 * outward, -1.0, 0.45);
        let pole = pole - direction * pole.dot(direction);
        let pole = if pole.length() > 0.0001 {
            pole.normalized()
        } else {
            direction.cross(Vector3::RIGHT).normalized_or_zero()
        };
        let upper = rig.upper.length;
        let cosine = ((upper * upper + distance * distance - rig.fore.length.powi(2))
            / (2.0 * upper * distance))
            .clamp(-1.0, 1.0);
        let elbow = direction * (upper * cosine) + pole * (upper * (1.0 - cosine * cosine).sqrt());
        let fore = (direction * distance - elbow).normalized_or_zero();
        let upper_basis = swing(rig.upper.direction, elbow.normalized_or_zero()) * rig.upper.global;
        let mut fore_basis = swing(rig.fore.direction, fore) * rig.fore.global;
        let hand_basis = turn * rig.hand.global;

        // Carry part of the wrist roll up the forearm.
        let rest = rig.fore.global.inverse() * rig.hand.global;
        let deviation = (fore_basis.inverse() * hand_basis * rest.inverse()).get_quaternion();
        let axis = rig.fore.global.inverse() * rig.fore.direction;
        let mut twist = 2.0
            * Vector3::new(deviation.x, deviation.y, deviation.z)
                .dot(axis)
                .atan2(deviation.w);
        if twist > std::f32::consts::PI {
            twist -= std::f32::consts::TAU;
        }
        if twist < -std::f32::consts::PI {
            twist += std::f32::consts::TAU;
        }
        fore_basis = Basis::from_axis_angle(fore, twist * 0.7) * fore_basis;
        let skeleton = &mut rig.skeleton;
        skeleton.set_bone_pose_position(rig.upper.bone, shoulder);
        skeleton.set_bone_pose_rotation(rig.upper.bone, upper_basis.get_quaternion());
        skeleton.set_bone_pose_rotation(
            rig.fore.bone,
            (upper_basis.inverse() * fore_basis).get_quaternion(),
        );
        skeleton.set_bone_pose_rotation(
            rig.hand.bone,
            (fore_basis.inverse() * hand_basis).get_quaternion(),
        );
        skeleton.set_bone_pose_scale(rig.fore.bone, Vector3::ONE);
        skeleton.set_bone_pose_scale(rig.hand.bone, Vector3::ONE);
        rig.curl(
            ((radius + FINGER_THICKNESS) / scale).clamp(0.004, 0.2),
            open,
        );
    }
}

fn swing(from: Vector3, to: Vector3) -> Basis {
    let dot = from.dot(to).clamp(-1.0, 1.0);
    if dot > 0.99999 {
        return Basis::IDENTITY;
    }
    let mut axis = from.cross(to);
    if dot < -0.99999 {
        axis = from.cross(Vector3::UP);
        if axis.length() < 0.01 {
            axis = from.cross(Vector3::RIGHT);
        }
    }
    Basis::from_axis_angle(axis.normalized_or_zero(), dot.acos())
}

impl Rig {
    fn curl(&mut self, radius: f32, open: f32) {
        let normal = self.hand_frame.col_b();
        let flex = self.hand_frame.col_a().cross(normal).normalized_or_zero();
        let thumb = (normal + self.hand_frame.col_c() * 0.35).normalized_or_zero();
        let closed = 1.0 - open.clamp(0.0, 1.0);
        for (index, joint) in self.fingers.iter().enumerate() {
            let (axis, weights) = if index < 3 {
                (
                    joint.direction.cross(thumb).normalized_or_zero(),
                    [0.55, 0.8, 0.8],
                )
            } else {
                (flex, [1.0, 0.95, 0.8])
            };
            let angle = (joint.length / radius).clamp(0.0, 1.65) * weights[index % 3] * closed;
            let local = (joint.global.inverse() * axis).normalized_or_zero();
            let bend = Quaternion::from_axis_angle(local, angle);
            self.skeleton
                .set_bone_pose_rotation(joint.bone, joint.local * bend);
        }
    }
}
