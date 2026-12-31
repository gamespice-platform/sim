//! Allocate and dress the physical parts of a corpse in its current pose.
use super::GSSimRagdollBodies;
use godot::builtin::AnyArray;
use godot::classes::{
    BoxShape3D, CollisionShape3D, MeshInstance3D, Node3D, PhysicsMaterial, RigidBody3D, Script,
};
use godot::prelude::*;
type Obj = Gd<Object>;
type Body = Gd<Node3D>;
type Mesh = Gd<MeshInstance3D>;

pub(super) fn copy(source: &Mesh) -> Mesh {
    let mut out = Mesh::new_alloc();
    out.set_name(&source.get_name());
    out.set_mesh(source.get_mesh().as_ref());
    out.set_material_override(source.get_material_override().as_ref());
    out.set_cast_shadows_setting(source.get_cast_shadows_setting());
    for i in 0..source.get_surface_override_material_count() {
        out.set_surface_override_material(i, source.get_surface_override_material(i).as_ref());
    }
    for property in source.get_property_list().iter_shared() {
        let name = property
            .get("name")
            .and_then(|v| v.try_to::<StringName>().ok())
            .unwrap_or_default();
        if name.to_string().starts_with("instance_shader_parameters/") {
            out.set(&name, &source.get(&name));
        }
    }
    out
}

fn copies(body: &Body, part: &Obj, meshes: &Array<Mesh>, frame: Transform3D) -> Aabb {
    let mut holder = part.get("body").to::<Body>();
    let inverse = frame.affine_inverse();
    let roles = body.get("_source_roles").to::<VarDictionary>();
    let mut copies = part.get("copies").to::<AnyArray>();
    let mut rest = part.get("copy_rest").to::<AnyArray>();
    let mut bounds: Option<Aabb> = None;
    for source in meshes.iter_shared() {
        let Some(mesh) = source.get_mesh() else {
            continue;
        };
        let mut item = copy(&source);
        let role = roles.get(&source).unwrap_or_else(|| {
            source
                .get_meta_ex("gs_role")
                .default(&6i64.to_variant())
                .done()
        });
        item.set_meta("gs_role", &role);
        holder.add_child(&item);
        let pose = inverse * source.get_global_transform();
        item.set_transform(pose);
        let local = pose * mesh.get_aabb();
        bounds = Some(bounds.map_or(local, |b| b.merge(local)));
        copies.push(&item.to_variant());
        rest.push(&pose.to_variant());
    }
    bounds.unwrap_or_default()
}

fn record(role: i64) -> Option<Obj> {
    let script =
        try_load::<Script>("res://addons/gs_player_char/nodes/gs_player_ragdoll_state.gd").ok()?;
    let mut class = script
        .get_script_constant_map()
        .get("Part")?
        .try_to::<Obj>()
        .ok()?;
    let mut part = class.call("new", &[]).try_to::<Obj>().ok()?;
    part.set("role", &role.to_variant());
    Some(part)
}

fn new_body(body: &mut Body, role: i64, frame: Transform3D, mass: f64) -> Option<Obj> {
    let mut part = record(role)?;
    let rules = body.get("rules").to::<Obj>();
    let mut rb = RigidBody3D::new_alloc();
    let names = [
        "Torso", "Head", "ArmL", "ArmR", "LegL", "LegR", "Other", "ForearmL", "ForearmR", "ShinL",
        "ShinR", "Hips",
    ];
    rb.set_name(*names.get(role as usize)?);
    rb.set_collision_layer(0);
    rb.set_collision_mask(rules.get("collision_mask").to::<i64>() as u32);
    rb.set_mass(mass.max(0.5) as f32);
    rb.set("linear_damp", &rules.get("linear_damp"));
    rb.set("angular_damp", &rules.get("angular_damp"));
    rb.set_gravity_scale(rules.get("gravity_scale").to());
    rb.set_use_continuous_collision_detection(true);
    rb.set_can_sleep(true);
    let mut material = PhysicsMaterial::new_gd();
    material.set_friction(0.9);
    material.set_bounce(0.05);
    rb.set_physics_material_override(&material);
    body.add_child(&rb);
    rb.set_global_transform(frame);
    part.set("body", &rb.to_variant());
    if role <= 1 {
        rb.set_contact_monitor(true);
        rb.set_max_contacts_reported(2);
        rb.connect(
            "body_entered",
            &body.callable("_on_contact").bindv(&varray![part]),
        );
    }
    body.get("_parts").to::<AnyArray>().push(&part.to_variant());
    Some(part)
}

fn give_box(body: &Body, part: &mut Obj, bounds: Aabb) {
    let mut holder = part.get("body").to::<Body>();
    let mut shape = CollisionShape3D::new_alloc();
    let mut box_ = BoxShape3D::new_gd();
    let size = bounds.size.max(Vector3::ONE * 0.08);
    box_.set_size(size);
    let ease = body
        .get_script()
        .and_then(|s| s.get("contact_ease").try_to::<f64>().ok())
        .unwrap_or(0.1);
    if ease > 0.0 && !body.get("_in_flight").booleanize() {
        box_.set("custom_solver_bias", &ease.to_variant());
    }
    shape.set_shape(&box_);
    shape.set_position(bounds.center());
    holder.add_child(&shape);
    part.set("size", &size.to_variant());
    part.set("local_centre", &bounds.center().to_variant());
}

fn frame(node: &Body) -> Transform3D {
    let pose = node.get_global_transform();
    let basis = pose.basis;
    let basis = if [basis.col_a(), basis.col_b(), basis.col_c()]
        .iter()
        .all(|v| v.is_finite() && v.length_squared() >= 0.000001)
        && basis.determinant().abs() >= 0.000001
    {
        basis.orthonormalized()
    } else {
        Basis::IDENTITY
    };
    Transform3D::new(basis, pose.origin)
}

fn make(
    body: &mut Body,
    role: i64,
    meshes: &Array<Mesh>,
    pose: Transform3D,
    mass: f64,
) -> Option<Obj> {
    let mut part = new_body(body, role, pose, mass)?;
    let bounds = if meshes.is_empty() {
        Aabb::new(Vector3::ZERO, Vector3::ONE * 0.08)
    } else {
        copies(body, &part, meshes, pose)
    };
    give_box(body, &mut part, bounds);
    Some(part)
}

pub(super) fn one(body: &mut Body, meshes: &Array<Mesh>, figure: &Body, physical: bool) {
    let pose = frame(figure);
    let mass = body.get("rules").to::<Obj>().get("mass").to();
    let part = if physical {
        let Some(part) = make(body, 0, meshes, pose, mass) else {
            return;
        };
        part
    } else {
        let Some(mut part) = record(0) else { return };
        let mut holder = Node3D::new_alloc();
        holder.set_name("Body");
        body.add_child(&holder);
        holder.set_global_transform(pose);
        part.set("body", &holder.to_variant());
        let bounds = copies(body, &part, meshes, pose);
        part.set("size", &bounds.size.to_variant());
        part.set("local_centre", &bounds.center().to_variant());
        body.get("_parts").to::<AnyArray>().push(&part.to_variant());
        part
    };
    if let Ok(skeleton) = body.get("_skel").try_to::<Gd<godot::classes::Skeleton3D>>() {
        let mut bones = VarArray::new();
        for i in 0..skeleton.get_bone_count() {
            bones.push(&i.to_variant());
        }
        let points = body.call("_skeletal_points", &[]);
        body.call(
            "_carry_bones",
            &vslice![part, bones, points, physical, physical],
        );
    }
}

pub(super) fn jointed(body: &mut Body, groups: &VarDictionary) {
    if !body.get("_skel").is_nil() {
        body.call("_build_jointed_skeletal", &vslice![groups]);
        return;
    }
    let shares = [0.46, 0.08, 0.055, 0.055, 0.175, 0.175];
    let total = shares
        .iter()
        .enumerate()
        .filter(|(i, _)| groups.contains_key(*i as i64))
        .map(|(_, v)| v)
        .sum::<f64>();
    let mass = body.get("rules").to::<Obj>().get("mass").to::<f64>();
    let mut torso = None;
    for (i, share) in shares.iter().enumerate() {
        let Some(list) = groups.get(i as i64).map(|v| v.to::<Array<Mesh>>()) else {
            continue;
        };
        let pose = frame(&list.at(0).upcast());
        let part = make(body, i as i64, &list, pose, mass * share / total);
        if i == 0 {
            torso = part;
        }
    }
    body.call("_finish_joints", &vslice![torso]);
}

#[godot_api(secondary)]
impl GSSimRagdollBodies {
    #[func]
    fn new_body(mut body: Body, role: i64, frame: Transform3D, mass: f64) -> Option<Obj> {
        new_body(&mut body, role, frame, mass)
    }
    #[func]
    fn give_box(body: Body, mut part: Obj, bounds: Aabb) {
        give_box(&body, &mut part, bounds);
    }
    #[func]
    fn copy_meshes(body: Body, part: Obj, meshes: Array<Mesh>, frame: Transform3D) -> Aabb {
        copies(&body, &part, &meshes, frame)
    }
    #[func]
    fn build_one(mut body: Body, meshes: Array<Mesh>, figure: Body, physical: bool) {
        one(&mut body, &meshes, &figure, physical);
    }
    #[func]
    fn build_jointed(mut body: Body, groups: VarDictionary) {
        jointed(&mut body, &groups);
    }
}
