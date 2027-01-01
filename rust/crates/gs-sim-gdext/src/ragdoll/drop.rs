//! The gun dropped by a falling body, as a single rigid prop with its weapon meshes.
use crate::any_dict::AnyPush as _;
use super::bodies::{GSSimRagdollBodies, meshes};
use godot::builtin::AnyArray;
use godot::classes::node::DuplicateFlags;
use godot::classes::{
    BoxShape3D, CollisionShape3D, MeshInstance3D, Node, Node3D, Os, PhysicsMaterial, RigidBody3D,
};
use godot::obj::EngineBitfield as _;
use godot::prelude::*;

pub(crate) fn cap(yard: &Gd<Node3D>, rules: &Gd<Object>) -> usize {
    let server = rules.get("max_count").to::<i64>().max(0);
    let mut local = yard.get("local_cap").to::<i64>();
    if local < 0 {
        let os = Os::singleton();
        let small = os.has_feature("android")
            || os.has_feature("ios")
            || (os.has_feature("web") && !os.has_feature("threads"));
        local = if small { 4 } else { 0 };
    }
    if local == 0 {
        server as usize
    } else if server == 0 {
        local as usize
    } else {
        local.min(server) as usize
    }
}

fn is_effect(mesh: &Gd<MeshInstance3D>, root: &Gd<Node3D>) -> bool {
    let mut parent = mesh.get_parent();
    while let Some(node) = parent {
        if node.instance_id() == root.instance_id() {
            break;
        }
        if node.has_method("is_showing") && node.has_method("fire") {
            return true;
        }
        parent = node.get_parent();
    }
    false
}

fn frame(model: &Gd<Node3D>) -> Transform3D {
    let at = model.get_global_transform();
    let basis = at.basis;
    let axes = [basis.col_a(), basis.col_b(), basis.col_c()];
    let basis = if axes
        .iter()
        .all(|v| v.is_finite() && v.length_squared() >= 0.000001)
        && basis.determinant().abs() >= 0.000001
    {
        basis.orthonormalized()
    } else {
        Basis::IDENTITY
    };
    Transform3D::new(basis, at.origin)
}

#[godot_api(secondary)]
impl GSSimRagdollBodies {
    #[func(gd_self)]
    pub(crate) fn drop_prop(
        this: Gd<Self>,
        mut yard: Gd<Node3D>,
        model: Option<Gd<Node3D>>,
        velocity: Vector3,
    ) -> Option<Gd<RigidBody3D>> {
        let model = model?;
        let rules = yard.get("rules").try_to::<Gd<Object>>().ok()?;
        if !rules.get("weapon_drop").booleanize() || !model.is_inside_tree() {
            return None;
        }
        let pieces = meshes(&model.clone().upcast::<Node>(), false)
            .iter_shared()
            .filter(|mesh| !is_effect(mesh, &model))
            .collect::<Vec<_>>();
        if pieces.is_empty() {
            return None;
        }
        let pose = frame(&model);
        let inverse = pose.affine_inverse();
        let mut bounds: Option<Aabb> = None;
        for mesh in &pieces {
            let box_ = (inverse * mesh.get_global_transform()) * mesh.get_aabb();
            bounds = Some(bounds.map_or(box_, |b| b.merge(box_)));
        }
        let bounds = bounds?;
        let mut body = RigidBody3D::new_alloc();
        body.set_name("DroppedWeapon");
        body.set_collision_layer(0);
        body.set_collision_mask(rules.get("collision_mask").to::<i64>() as u32);
        body.set_mass(4.0);
        body.set_gravity_scale(rules.get("gravity_scale").to::<f32>());
        body.set_use_continuous_collision_detection(true);
        body.set("linear_damp", &rules.get("linear_damp"));
        body.set("angular_damp", &0.5.to_variant());
        let mut material = PhysicsMaterial::new_gd();
        material.set_friction(0.8);
        material.set_bounce(0.25);
        body.set_physics_material_override(&material);
        yard.add_child(&body);
        body.set_global_transform(pose);
        let mut shape = CollisionShape3D::new_alloc();
        let mut box_ = BoxShape3D::new_gd();
        box_.set_size(bounds.size.coord_max(Vector3::ONE * 0.06));
        shape.set_shape(&box_);
        shape.set_position(bounds.center());
        body.add_child(&shape);
        for mesh in pieces {
            let Some(mut copy) = mesh
                .duplicate_node_ex()
                .flags(DuplicateFlags::from_ord(0))
                .done_or_null()
                .and_then(|v| v.try_cast::<MeshInstance3D>().ok())
            else {
                continue;
            };
            body.add_child(&copy);
            copy.set_visible(true);
            copy.set_global_transform(mesh.get_global_transform());
        }
        body.set_linear_velocity(velocity + Vector3::DOWN * 1.5);
        body.set_angular_velocity(Vector3::new(
            0.0,
            0.0,
            if velocity.x >= 0.0 { 2.0 } else { -2.0 },
        ));
        let cap = cap(&yard, &rules);
        let mut props = yard.get("_props").to::<AnyArray>();
        while cap > 0 && props.len() >= cap {
            if let Ok(mut old) = props.remove(0).try_to::<Gd<Node>>() {
                old.queue_free();
            }
        }
        props.push(&body.to_variant());
        if let Some(mut timer) = yard
            .get_tree_or_null()
            .map(|mut t| t.create_timer(rules.get("weapon_lifetime").to()))
        {
            timer.connect(
                "timeout",
                &this.callable("expire_prop").bindv(&varray![&yard, &body]),
            );
        }
        Some(body)
    }

    #[func]
    fn expire_prop(&self, yard: Variant, body: Variant) {
        // The cap frees old props before their timer fires, so both may be gone by now.
        let Ok(mut body) = body.try_to::<Gd<RigidBody3D>>() else {
            return;
        };
        if let Ok(yard) = yard.try_to::<Gd<Node3D>>() {
            let mut props = yard.get("_props").to::<AnyArray>();
            if let Some(index) = props
                .iter_shared()
                .position(|item| item == body.to_variant())
            {
                props.remove(index);
            }
        }
        body.set_freeze_enabled(true);
        let mut tween = body.create_tween();
        tween.tween_property(&body, "scale", &(Vector3::ONE * 0.01).to_variant(), 0.4);
        tween.tween_callback(&body.callable("queue_free"));
    }
}
