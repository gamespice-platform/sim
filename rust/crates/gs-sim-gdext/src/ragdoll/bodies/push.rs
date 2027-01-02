//! Initial fall motion, wall correction and animation momentum.
use crate::ragdoll::{crossing, topple::GSSimRagdollTopple};
use godot::builtin::AnyArray;
use godot::classes::{
    MeshInstance3D, Node3D, PhysicsRayQueryParameters3D, ProjectSettings, RandomNumberGenerator,
    RigidBody3D, Skeleton3D,
};
use godot::prelude::*;
type Body = Gd<Node3D>;
type Obj = Gd<Object>;
type Rng = Gd<RandomNumberGenerator>;
type Rigid = Gd<RigidBody3D>;

fn parts(body: &Body) -> Vec<Obj> {
    body.get("_parts")
        .to::<AnyArray>()
        .iter_shared()
        .map(|v| v.to())
        .collect()
}
fn role(part: &Obj) -> i64 {
    part.get("role").to()
}
fn centre(part: &Obj) -> Vector3 {
    part.get("body").to::<Body>().get_global_transform() * part.get("local_centre").to::<Vector3>()
}
fn rigid(part: &Obj) -> Rigid {
    part.get("body").to()
}
fn unit(v: Vector3, fallback: Vector3) -> Vector3 {
    let big = v.x.abs().max(v.y.abs()).max(v.z.abs());
    if v.is_finite() && big >= 0.01 {
        (v / big).normalized()
    } else {
        fallback
    }
}
fn spin(rng: &mut Rng) -> Vector3 {
    Vector3::new(
        rng.randf_range(-1., 1.),
        rng.randf_range(-1., 1.),
        rng.randf_range(-1., 1.),
    )
}
fn add(rb: &mut Rigid, v: Vector3, w: Vector3) {
    let linear_velocity = rb.get_linear_velocity() + v;
    rb.set_linear_velocity(linear_velocity);
    let angular_velocity = rb.get_angular_velocity() + w;
    rb.set_angular_velocity(angular_velocity);
}
fn step_out(body: &Body, parts: &[Obj], rules: &Obj) {
    if !rules.get("hold_walls").booleanize() || !body.is_inside_tree() {
        return;
    }
    let Some(torso) = parts.iter().find(|p| role(p) == 0) else {
        return;
    };
    let Some(mut space) = body.get_world_3d().and_then(|w| w.get_direct_space_state()) else {
        return;
    };
    let mut ray = PhysicsRayQueryParameters3D::new_gd();
    let from = centre(torso);
    let mut back = Vector3::ZERO;
    for part in parts {
        let rb = rigid(part);
        ray.set_collision_mask(rb.get_collision_mask());
        let basis = rb.get_global_transform().basis.orthonormalized();
        let centre = centre(part);
        let half = part.get("size").to::<Vector3>() * 0.5;
        for corner in 0..8 {
            let sign = |bit: i32| if corner & bit == 0 { -1.0 } else { 1.0 };
            let at = centre + basis * (half * Vector3::new(sign(1), sign(2), sign(4)));
            let Some((point, normal)) = crossing(&mut space, &mut ray, from, at) else {
                continue;
            };
            if normal.y.abs() > 0.5 {
                continue;
            }
            let mut out = Vector3::new(normal.x, 0., normal.z).normalized_or_zero();
            if out.dot(from - point) < 0. {
                out = -out;
            }
            let need = (point - at).dot(out) + 0.01 - back.dot(out);
            if need > 0. {
                back += out * need;
            }
        }
    }
    back = back.limit_length(Some(0.6));
    if back == Vector3::ZERO {
        return;
    }
    for part in parts {
        let mut rb = rigid(part);
        let global_position_now = rb.get_global_position() + back;
        rb.set_global_position(global_position_now);
        rb.force_update_transform();
        if let Ok(mut joint) = part.get("joint").try_to::<Body>() {
            let global_position = joint.get_global_position() + back;
            joint.set_global_position(global_position);
        }
    }
}

fn plank(body: &mut Body, parts: &[Obj], forward: Vector3, velocity: Vector3) {
    let axis = Vector3::UP.cross(forward).normalized_or_zero();
    let mut lowest = f32::INFINITY;
    let mut front = f32::NEG_INFINITY;
    for part in parts {
        let c = centre(part);
        let half = part.get("size").to::<Vector3>() * 0.5;
        lowest = lowest.min(c.y - half.y);
        front = front.max(c.dot(forward) + half.z);
    }
    let at = parts
        .iter()
        .find(|p| role(p) == 0)
        .map_or_else(|| body.get_global_position(), centre);
    let feet = Vector3::new(at.x, lowest, at.z) + forward * (front - at.dot(forward));
    let omega = axis * 1.6;
    for part in parts {
        let mut rb = rigid(part);
        rb.set("angular_damp", &0.0.to_variant());
        rb.set_angular_velocity(omega);
        rb.set_linear_velocity(velocity + omega.cross(centre(part) - feet));
    }
    if parts.len() == 1 {
        body.set("_plank_axis", &axis.to_variant());
        body.set("_plank_pivot", &feet.to_variant());
        body.set("_plank_time", &0.0.to_variant());
    }
}

#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
fn air(
    body: &Body,
    rules: &Obj,
    parts: &[Obj],
    shot: Vector3,
    forward: Vector3,
    base: Vector3,
    tumble: Vector3,
    torque: f32,
    rng: &mut Rng,
) {
    let flat = Vector3::new(base.x, 0., base.z);
    let way = if flat.length() > 2.0 {
        flat.normalized()
    } else if body.get("_air_plant").booleanize() {
        forward
    } else {
        shot
    };
    let gravity = ProjectSettings::singleton()
        .get_setting("physics/3d/default_gravity")
        .try_to_relaxed::<f32>()
        .unwrap_or(9.8);
    let pull = (gravity * rules.get("gravity_scale").to::<f32>()).max(0.1);
    let drop = body.get("_air_drop").to::<f32>();
    let sink = if drop > 0.5 { 0.0 } else { 0.7 };
    let rise = base.y;
    let flight = (rise + (rise * rise + 2. * pull * (drop + sink)).sqrt()) / pull;
    let rate = (1.9 * rng.randf_range(0.85, 1.15) / flight.max(0.1)).clamp(1.5, 5.5);
    let omega = (Vector3::UP.cross(way).normalized_or_zero() * rate + tumble * 0.4) * torque;
    let Some(torso) = parts.iter().position(|p| role(p) == 0) else {
        return;
    };
    let mut speeds = vec![Vector3::ZERO; parts.len()];
    let mut turns = vec![omega; parts.len()];
    let mut drift = Vector3::ZERO;
    let mut mass = rigid(&parts[torso]).get_mass();
    for (i, part) in parts.iter().enumerate() {
        if i == torso {
            continue;
        }
        let r = role(part);
        let upper = if (7..=10).contains(&r) {
            parts[..i]
                .iter()
                .position(|p| role(p) == r - 5)
                .unwrap_or(torso)
        } else {
            torso
        };
        let pivot = part.get("pivot").to::<Vector3>();
        let rb = rigid(part);
        let at = if pivot != Vector3::INF {
            pivot
        } else {
            rb.get_global_transform() * part.get("joint_local").to::<Transform3D>().origin
        };
        let swing = spin(rng) * 3.;
        if !matches!(r, 1 | 11) {
            turns[i] = turns[upper] * 0.9 + swing;
        }
        speeds[i] = speeds[upper]
            + turns[upper].cross(at - centre(&parts[upper]))
            + turns[i].cross(centre(part) - at);
        drift += speeds[i] * rb.get_mass();
        mass += rb.get_mass();
    }
    drift /= mass;
    for (i, part) in parts.iter().enumerate() {
        let mut rb = rigid(part);
        rb.set("angular_damp", &0.15.to_variant());
        add(&mut rb, speeds[i] - drift, turns[i]);
    }
}

pub(super) fn drive(body: &mut Body, forward: Vector3, velocity: Vector3) {
    let parts = parts(body);
    let rules = body.get("rules").to::<Obj>();
    step_out(body, &parts, &rules);
    let reaction = body.get("reaction").to::<Obj>();
    let death = body.get("death").to::<Obj>();
    let pose = reaction.get("pose").to::<i64>();
    if pose == 1 {
        plank(body, &parts, forward, velocity);
        return;
    }
    let mut rng = body.get("_rng").to::<Rng>();
    let scale = rules.get("force_scale").to::<f32>();
    let wild = if rules.get("exaggerate").booleanize() {
        1.0
    } else {
        0.0
    };
    let torque = rules.get("torque_scale").to::<f32>();
    let dir = death.get("direction").to::<Vector3>();
    let flat = Vector3::new(dir.x, 0., dir.z);
    let dir = if flat.length() < 0.1 {
        Vector3::ZERO
    } else {
        unit(
            unit(flat, Vector3::FORWARD) + Vector3::UP * dir.y.clamp(-0.3, 0.3),
            Vector3::ZERO,
        )
    };
    let strength = death.get("damage").to::<f32>().clamp(0., 300.) / 100.;
    let base = velocity
        + dir * reaction.get("push").to::<f32>() * strength * scale
        + dir * reaction.get("launch_along").to::<f32>() * scale * wild
        + Vector3::UP * reaction.get("launch_up").to::<f32>() * scale * wild;
    let torso = parts.iter().find(|p| role(p) == 0);
    if pose == 2 {
        let axis = Vector3::UP.cross(forward).normalized_or_zero();
        let back = if rng.randf() < 0.5 { 1. } else { -1. };
        let mut thigh = Vector3::ZERO;
        for part in &parts {
            let mut rb = rigid(part);
            rb.set_linear_velocity(base + Vector3::DOWN * 1.2);
            match role(part) {
                4 | 5 => {
                    thigh = -axis * rng.randf_range(4., 6.5) * torque;
                    rb.set_angular_velocity(thigh);
                    add(&mut rb, forward * 1.4, Vector3::ZERO);
                }
                9 | 10 => {
                    rb.set_angular_velocity(thigh * (-0.8));
                    add(&mut rb, forward * 0.7, Vector3::ZERO);
                }
                0 => rb.set_angular_velocity(axis * back * rng.randf_range(0.8, 1.6) * torque),
                _ => {}
            }
        }
    } else {
        for part in &parts {
            rigid(part).set_linear_velocity(base);
        }
    }
    let hit = if death.get("headshot").booleanize() {
        parts.iter().find(|p| role(p) == 1).or(torso)
    } else {
        torso
    };
    if let Some(hit) = hit
        && dir != Vector3::ZERO
    {
        let power = if wild > 0. || pose != 3 { 1.0 } else { 0.2 };
        add(
            &mut rigid(hit),
            dir * reaction.get("hit_push").to::<f32>() * scale * power,
            Vector3::ZERO,
        );
    }
    let Some(torso) = torso else { return };
    let fall = if dir != Vector3::ZERO { dir } else { -forward };
    let axis = Vector3::UP.cross(fall).normalized_or_zero();
    let tip = axis * (1.2 + strength * 0.4);
    let spin_rate = reaction.get("spin").to::<f32>();
    let tumble = spin(&mut rng) * spin_rate * 0.35 * wild;
    let flip = axis * spin_rate * scale * wild;
    if body.get("_in_flight").booleanize() {
        air(
            body, &rules, &parts, fall, forward, base, tumble, torque, &mut rng,
        );
        return;
    }
    add(
        &mut rigid(torso),
        Vector3::ZERO,
        (tip + tumble + flip) * torque,
    );
    if let Some(hips) = parts.iter().find(|p| role(p) == 11) {
        add(
            &mut rigid(hips),
            Vector3::ZERO,
            (tip * 0.5 + tumble + flip) * torque,
        );
    }
}

pub(super) fn animation(body: &Body) {
    let speed = body.get("_bone_speeds").to::<PackedVector3Array>();
    let Ok(sk) = body.get("_skel").try_to::<Gd<Skeleton3D>>() else {
        return;
    };
    if speed.len() != sk.get_bone_count() as usize {
        return;
    }
    let lost = body.get("_lost").to::<VarDictionary>();
    let base = body.get("_skel_base").to::<Transform3D>();
    for part in parts(body) {
        let mut points = Vec::new();
        for &bone in part.get("bones").to::<PackedInt32Array>().as_slice() {
            let name = sk.get_bone_name(bone).to_string().to_lowercase();
            if lost.contains_key(bone)
                || ["ctrl", "ik", "roll", "pole"]
                    .iter()
                    .any(|v| name.contains(v))
            {
                continue;
            }
            let children = sk.get_bone_children(bone);
            for &i in std::iter::once(&bone).chain(children.as_slice()) {
                if !lost.contains_key(i) {
                    points.push((base * sk.get_bone_global_pose(i).origin, speed[i as usize]));
                }
            }
        }
        if points.is_empty() {
            continue;
        }
        let mut middle = Vector3::ZERO;
        let mut drift = Vector3::ZERO;
        for &(at, v) in &points {
            middle += at / points.len() as f32;
            drift += v / points.len() as f32;
        }
        let mut turn = Vector3::ZERO;
        let mut spread = 0.;
        for (at, v) in points {
            turn += (at - middle).cross(v - drift);
            spread += at.distance_squared_to(middle);
        }
        let spin = if spread > 0.0001 {
            (turn / spread).limit_length(Some(12.))
        } else {
            Vector3::ZERO
        };
        add(
            &mut rigid(&part),
            (drift + spin.cross(centre(&part) - middle)).limit_length(Some(6.)),
            spin,
        );
    }
}

pub(super) fn topple(body: &mut Body, forward: Vector3) {
    let mut dir = body
        .get("death")
        .to::<Obj>()
        .get("direction")
        .to::<Vector3>();
    dir.y = 0.;
    let fall = if body.get("reaction").to::<Obj>().get("pose").to::<i64>() == 1 {
        forward
    } else {
        unit(dir, -forward)
    };
    let parts = parts(body);
    let Some(part) = parts.first() else { return };
    let holder = part.get("body").to::<Body>();
    let pose = holder.get_global_transform();
    let mut bounds: Option<Aabb> = None;
    for copy in part.get("copies").to::<AnyArray>().iter_shared() {
        let mesh = copy.to::<Gd<MeshInstance3D>>();
        let Some(resource) = mesh.get_mesh() else {
            continue;
        };
        let box_ = pose * mesh.get_transform() * resource.get_aabb();
        bounds = Some(bounds.map_or(box_, |b| b.merge(box_)));
    }
    if !body.get("_skel").is_nil() {
        let size = part.get("size").to::<Vector3>();
        let box_ = pose * Aabb::new(part.get("local_centre").to::<Vector3>() - size * 0.5, size);
        bounds = Some(bounds.map_or(box_, |b| b.merge(box_)));
    }
    let bounds = bounds.unwrap_or_default();
    let reach = (fall.x.abs() * bounds.size.x + fall.z.abs() * bounds.size.z) * 0.5;
    let centre = bounds.center();
    let pivot = Vector3::new(centre.x, bounds.position.y, centre.z) + fall * reach;
    let axis = Vector3::UP.cross(fall).normalized_or_zero();
    let mut topple = GSSimRagdollTopple::new_gd();
    topple.bind_mut().begin(
        holder,
        pivot,
        if axis == Vector3::ZERO {
            Vector3::RIGHT
        } else {
            axis
        },
    );
    body.set("_topple_pivot", &pivot.to_variant());
    body.set("_topple", &topple.to_variant());
}
