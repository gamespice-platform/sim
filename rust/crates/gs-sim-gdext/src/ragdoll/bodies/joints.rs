//! Build each cone and hinge and record the brake and wall-restraint frames.
use super::part::record_kind;
use crate::any_dict::AnyPush as _;
use godot::builtin::AnyArray;
use godot::classes::{ConeTwistJoint3D, HingeJoint3D, Node3D, RigidBody3D, Skeleton3D};
use godot::prelude::*;
type Body = Gd<Node3D>;
type Obj = Gd<Object>;
type Rigid = Gd<RigidBody3D>;

fn rigid(part: &Obj) -> Rigid {
    part.get("body").to()
}
fn role(part: &Obj) -> i64 {
    part.get("role").to()
}
fn centre(part: &Obj) -> Vector3 {
    rigid(part).get_global_transform() * part.get("local_centre").to::<Vector3>()
}
fn pivot(part: &Obj) -> Vector3 {
    part.get("pivot").to()
}

fn weight(body: &Body, part: &Obj) {
    let mut rb = rigid(part);
    let size = part.get("size").to::<Vector3>();
    let sides = size * size;
    let inertia = Vector3::new(sides.y + sides.z, sides.x + sides.z, sides.x + sides.y);
    let amount = rb.get_mass() / 12.0 * 4.0 * body.get("_limb_weight").to::<f32>();
    rb.set_inertia(inertia * amount);
}

fn pivot_of(part: &Obj, torso: Vector3) -> Vector3 {
    let at = centre(part);
    let size = part.get("size").to::<Vector3>() * 0.5;
    let half = [size.x, size.y, size.z];
    let basis = rigid(part).get_global_transform().basis;
    let axes = [basis.col_a(), basis.col_b(), basis.col_c()];
    let mut longest = 0;
    for i in 1..3 {
        if half[i] > half[longest] {
            longest = i;
        }
    }
    let mut sorted = half;
    sorted.sort_by(f32::total_cmp);
    if sorted[2] > sorted[1] * 1.4 {
        let edge = axes[longest] * half[longest];
        return if (at + edge).distance_squared_to(torso) < (at - edge).distance_squared_to(torso) {
            at + edge
        } else {
            at - edge
        };
    }
    let toward = torso - at;
    let mut best = 0;
    let mut score = f32::NEG_INFINITY;
    for i in 0..3 {
        let d = toward.dot(axes[i]).abs() / half[i].max(0.01);
        if d > score {
            best = i;
            score = d;
        }
    }
    at + axes[best]
        * half[best]
        * if toward.dot(axes[best]) > 0.0 {
            1.0
        } else {
            -1.0
        }
}

fn cone(body: &mut Body, parent: &Obj, part: &mut Obj, looseness: f32) {
    let upper = rigid(parent);
    let mut child = rigid(part);
    let held = child.get_global_transform();
    let at = if pivot(part) == Vector3::INF {
        pivot_of(part, centre(parent))
    } else {
        pivot(part)
    };
    let delta = centre(part) - at;
    let along = if delta.length_squared() > 0.0001 {
        delta.normalized()
    } else {
        Vector3::DOWN
    };
    let hint = if along.y.abs() < 0.95 {
        Vector3::UP
    } else {
        Vector3::FORWARD
    };
    let z = along.cross(hint).normalized();
    let local = held.affine_inverse()
        * Transform3D::new(Basis::from_cols(along, z.cross(along).normalized(), z), at);
    part.set("joint_local", &local.to_variant());
    let (swing, twist) = match role(part) {
        1 => (40.0, 35.0),
        2 | 3 => (95.0, 40.0),
        4 | 5 => (60.0, 15.0),
        11 => (45.0, 25.0),
        _ => (45.0, 20.0),
    };
    let swing = (swing * looseness).to_radians();
    let twist = (twist * looseness).to_radians();
    let mut joint = ConeTwistJoint3D::new_alloc();
    joint.set_name(&format!("Joint{}", child.get_name()));
    body.add_child(&joint);
    let script = body.get_script();
    let dir = part.get("swing_centre").to::<Vector3>();
    if dir != Vector3::ZERO {
        let mut turn = Quaternion::from_rotation_arc(
            (held.basis * local.basis.col_a()).normalized(),
            (upper.get_global_transform().basis * dir).normalized(),
        );
        if script
            .as_ref()
            .is_some_and(|s| s.get("start_inside").booleanize())
        {
            turn = Quaternion::IDENTITY
                .slerp(turn, (swing * 0.85 / turn.get_angle().max(0.0001)).min(1.0));
        }
        let basis = Basis::from_quaternion(turn);
        let pivot = held * local.origin;
        child.set_global_transform(Transform3D::new(
            basis * held.basis,
            pivot + basis * (held.origin - pivot),
        ));
        child.force_update_transform();
    }
    joint.set_global_transform(child.get_global_transform() * local);
    let bias = script
        .and_then(|s| s.get("cone_bias").try_to_relaxed::<f32>().ok())
        .unwrap_or(0.1);
    // ConeTwistJoint3D parameters in engine order: swing, twist, bias, softness, relaxation.
    for (index, value) in [swing.max(0.01), twist.max(0.01), bias, 0.9, 1.0]
        .into_iter()
        .enumerate()
    {
        joint.call("set_param", vslice![index as i64, value]);
    }
    let node_a_now = joint.get_path_to(&upper);
    joint.set_node_a(&node_a_now);
    let node_b_now = joint.get_path_to(&child);
    joint.set_node_b(&node_b_now);
    if let Some(mut record) = record_kind("Cone") {
        let inverse = upper
            .get_global_transform()
            .basis
            .orthonormalized()
            .inverse();
        record.set("parent", &upper.to_variant());
        record.set("child", &child.to_variant());
        record.set(
            "axis",
            &(inverse * joint.get_global_transform().basis.col_a())
                .normalized()
                .to_variant(),
        );
        record.set("along", &local.basis.col_a().normalized().to_variant());
        record.set(
            "rest",
            &(inverse * child.get_global_transform().basis.orthonormalized())
                .inverse()
                .to_variant(),
        );
        record.set("swing", &swing.to_variant());
        record.set("twist", &twist.to_variant());
        part.set("cone", &record.to_variant());
    }
    child.set_global_transform(held);
    child.force_update_transform();
    part.set("joint", &joint.to_variant());
    body.set("_offered_to", &Variant::nil());
    weight(body, part);
}

fn end(body: &Body, part: &Obj) -> Vector3 {
    if let Ok(sk) = body.get("_skel").try_to::<Gd<Skeleton3D>>() {
        for &bone in part.get("bones").to::<PackedInt32Array>().as_slice() {
            let name = sk
                .get_bone_name(bone)
                .to_string()
                .to_lowercase()
                .replace(['_', '-', '.', ' '], "");
            if ["ctrl", "ik", "roll", "pole"]
                .iter()
                .any(|v| name.contains(v))
            {
                continue;
            }
            if ["foot", "hand", "wrist"].iter().any(|v| name.contains(v)) {
                return body.get("_skel_base").to::<Transform3D>()
                    * sk.get_bone_global_pose(bone).origin;
            }
        }
    }
    centre(part)
}

fn hinge(body: &mut Body, upper: &Obj, lower: &mut Obj, forward: Vector3) {
    let leg = role(lower) >= 9;
    let p = pivot(lower);
    let up = (p - pivot(upper)).normalized_or_zero();
    let up = if up == Vector3::ZERO {
        Vector3::DOWN
    } else {
        up
    };
    let low = (end(body, lower) - p).normalized_or_zero();
    let low = if low == Vector3::ZERO { up } else { low };
    let mut natural = up.cross(if leg { -forward } else { forward });
    if natural.length_squared() < 0.01 {
        natural = up.cross(if leg { Vector3::DOWN } else { Vector3::UP });
    }
    let bent = up.cross(low);
    let mut axis = if bent.length() > 0.26 {
        bent.normalized()
    } else {
        natural.normalized_or_zero()
    };
    if axis == Vector3::ZERO {
        axis = up.cross(Vector3::RIGHT).normalized_or_zero();
    }
    let now = up.signed_angle_to(low, axis);
    let most = if leg { 115.0f32 } else { 145.0f32 }.to_radians();
    let give = 4.0f32.to_radians();
    let mut joint = HingeJoint3D::new_alloc();
    joint.set_name(&format!("Bend{}", role(lower)));
    body.add_child(&joint);
    let x = (up - axis * up.dot(axis)).normalized();
    joint.set_global_transform(Transform3D::new(
        Basis::from_cols(x, axis.cross(x), axis),
        p,
    ));
    joint.call("set_flag", vslice![0i64, true]);
    joint.call("set_param", vslice![2i64, -(most - now).max(give)]);
    joint.call("set_param", vslice![1i64, now.max(0.0) + give]);
    let parent = rigid(upper);
    let child = rigid(lower);
    let node_a = joint.get_path_to(&parent);
    joint.set_node_a(&node_a);
    let node_b = joint.get_path_to(&child);
    joint.set_node_b(&node_b);
    lower.set("joint", &joint.to_variant());
    let script = body.get_script();
    if !leg {
        let friction = script
            .as_ref()
            .and_then(|s| s.get("arm_friction").try_to_relaxed::<f32>().ok())
            .unwrap_or(0.1);
        for rb in [&parent, &child] {
            if let Some(mut mat) = rb.get_physics_material_override() {
                mat.set_friction(friction);
            }
        }
    }
    if let Some(mut record) = record_kind("Bend") {
        let inverse = parent.get_global_transform().basis.inverse();
        record.set("upper", &parent.to_variant());
        record.set("lower", &child.to_variant());
        record.set("axis", &(inverse * axis).normalized().to_variant());
        record.set(
            "rest",
            &(inverse * child.get_global_transform().basis)
                .inverse()
                .to_variant(),
        );
        record.set("start", &now.to_variant());
        record.set("least", &now.min(8.0f32.to_radians()).to_variant());
        record.set("most", &most.max(now + give).to_variant());
        body.get("_bends")
            .to::<AnyArray>()
            .push(&record.to_variant());
    }
    if script.is_some_and(|s| s.get("brake").booleanize()) {
        weight(body, lower);
    }
}

pub(super) fn finish(body: &mut Body, torso: Option<Obj>) {
    let Some(torso) = torso else { return };
    let parts = body
        .get("_parts")
        .to::<AnyArray>()
        .iter_shared()
        .map(|v| v.to::<Obj>())
        .collect::<Vec<_>>();
    let mut links = body.get("_links").to::<AnyArray>();
    links.clear();
    body.set("_tied_to", &Variant::nil());
    let forward = -body
        .get("_skel_base")
        .to::<Transform3D>()
        .basis
        .col_c()
        .normalized_or_zero();
    let looseness = body
        .get("reaction")
        .to::<Obj>()
        .get("looseness")
        .to::<f32>();
    let mut pairs = Vec::new();
    for mut part in parts.iter().cloned() {
        if part == torso {
            continue;
        }
        let r = role(&part);
        let upper = if matches!(r, 7..=10) && pivot(&part) != Vector3::INF {
            parts.iter().find(|p| role(p) == r - 5)
        } else {
            None
        };
        let parent = if let Some(upper) = upper {
            hinge(body, upper, &mut part, forward);
            upper
        } else {
            let parent = if matches!(r, 4 | 5) {
                parts.iter().find(|p| role(p) == 11).unwrap_or(&torso)
            } else {
                &torso
            };
            cone(body, parent, &mut part, looseness);
            parent
        };
        pairs.push((rigid(parent), part));
    }
    let mut held = vec![rigid(&torso)];
    let mut i = 0;
    while i < held.len() {
        let parent = held[i].clone();
        i += 1;
        for (upper, part) in &pairs {
            if *upper != parent {
                continue;
            }
            let child = rigid(part);
            let pose = child.get_global_transform();
            let at = if pivot(part) != Vector3::INF {
                pivot(part)
            } else {
                pose * part.get("joint_local").to::<Transform3D>().origin
            };
            if let Some(mut link) = record_kind("Link") {
                link.set("parent", &parent.to_variant());
                link.set("child", &child.to_variant());
                link.set(
                    "in_parent",
                    &(parent.get_global_transform().affine_inverse() * at).to_variant(),
                );
                link.set("in_child", &(pose.affine_inverse() * at).to_variant());
                links.push(&link.to_variant());
            }
            held.push(child);
        }
    }
    for (i, part) in parts.iter().enumerate() {
        let mut rb = rigid(part);
        for other in &parts[i + 1..] {
            rb.add_collision_exception_with(&rigid(other));
        }
    }
}
