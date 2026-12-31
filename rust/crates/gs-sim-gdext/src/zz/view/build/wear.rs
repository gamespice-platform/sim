//! Bone-mounted details are authored in the body's rest axes. Convert once to
//! the bone's local frame so the animation can carry them without a callback.
use super::{GSSimZombieView, Obj, constant, num, table};
use godot::classes::{
    BoneAttachment3D, CpuParticles3D, CylinderMesh, MeshInstance3D, Node3D, Script, Skeleton3D,
    SphereMesh, StandardMaterial3D, cpu_particles_3d::Parameter,
};
use godot::prelude::*;

mod riot;

fn material(view: &Gd<Script>, colour: &str, emit: &str) -> Gd<StandardMaterial3D> {
    let colour = Color::from_html(colour).unwrap_or(Color::BLACK);
    let emit = Color::from_html(emit).unwrap_or(Color::BLACK);
    let key = GString::from(format!("flat|{}|{}", colour.to_html(), emit.to_html()).as_str());
    let mut cache = table(view, "_materials");
    if let Some(hit) = cache.get(&key).and_then(|v| v.try_to().ok()) {
        return hit;
    }
    let mut made = StandardMaterial3D::new_gd();
    made.set_albedo(colour);
    made.set_roughness(0.6);
    if emit != Color::BLACK {
        made.set_feature(godot::classes::base_material_3d::Feature::EMISSION, true);
        made.set_emission(emit)
    }
    cache.set(&key, &made);
    made
}

fn sphere(view: &Gd<Script>, radius: f32, colour: &str, emit: &str) -> Gd<Node3D> {
    let mut mesh = MeshInstance3D::new_alloc();
    let mut shape = SphereMesh::new_gd();
    shape.set_radius(radius);
    shape.set_height(radius * 2.);
    shape.set_radial_segments(8);
    shape.set_rings(4);
    mesh.set_mesh(&shape);
    mesh.set_material_override(&material(view, colour, emit));
    mesh.upcast()
}

fn cone(view: &Gd<Script>) -> Gd<Node3D> {
    let mut mesh = MeshInstance3D::new_alloc();
    let mut shape = CylinderMesh::new_gd();
    shape.set_top_radius(0.);
    shape.set_bottom_radius(0.1);
    shape.set_height(0.62);
    shape.set_radial_segments(6);
    mesh.set_mesh(&shape);
    mesh.set_material_override(&material(view, "d8cdb0", "000000"));
    mesh.upcast()
}

fn drip(view: &Gd<Script>) -> Gd<CpuParticles3D> {
    let mut drip = CpuParticles3D::new_alloc();
    drip.set_name("Drip");
    drip.set_amount(8);
    drip.set_lifetime(0.8);
    drip.set_direction(Vector3::DOWN);
    drip.set_spread(10.);
    drip.set_param_min(Parameter::INITIAL_LINEAR_VELOCITY, 0.2);
    drip.set_param_max(Parameter::INITIAL_LINEAR_VELOCITY, 0.5);
    drip.set_gravity(Vector3::DOWN * 6.);
    drip.set_param_min(Parameter::SCALE, 0.03);
    drip.set_param_max(Parameter::SCALE, 0.06);
    drip.set_use_local_coordinates(false);
    let mut quad = SphereMesh::new_gd();
    quad.set_radius(0.5);
    quad.set_height(1.);
    quad.set_radial_segments(4);
    quad.set_rings(2);
    quad.set_material(&material(view, "9cff3a", "5cc010"));
    drip.set_mesh(&quad);
    drip
}

fn hang(
    skeleton: &Gd<Skeleton3D>,
    scale: f32,
    bone: &str,
    mut item: Gd<Node3D>,
    offset: Vector3,
    turn: Vector3,
) {
    let index = skeleton.find_bone(bone);
    if index < 0 {
        item.free();
        return;
    }
    let mut mount = BoneAttachment3D::new_alloc();
    mount.set_bone_name(bone);
    skeleton.clone().add_child(&mount);
    let rest = skeleton.get_bone_global_rest(index);
    let axes = Basis::from_euler(EulerOrder::YXZ, turn).scaled(item.get_scale() / scale);
    item.set_transform(
        rest.affine_inverse() * Transform3D::new(axes, rest.origin + offset / scale),
    );
    mount.add_child(&item);
}

pub(super) fn attach(
    owner: &mut Gd<Node3D>,
    skeleton: &Gd<Skeleton3D>,
    view: &Gd<Script>,
    name: &GString,
) {
    let scale = num(&owner.clone().upcast(), "_scale").max(0.01) as f32;
    let at = |bone: &str, item: Gd<Node3D>, offset: Vector3| {
        hang(skeleton, scale, bone, item, offset, Vector3::ZERO)
    };
    match name.to_string().as_str() {
        "boils" => {
            for (bone, x, y, z, radius) in [
                ("Abdomen", 0.14, 0.05, 0.18, 0.17),
                ("Abdomen", -0.2, 0.12, 0.12, 0.14),
                ("Torso", 0.08, 0.12, 0.2, 0.15),
                ("Torso", -0.3, 0.24, -0.1, 0.15),
                ("Abdomen", 0.22, -0.05, -0.12, 0.15),
                ("Torso", 0.26, 0.12, -0.06, 0.11),
            ] {
                at(
                    bone,
                    sphere(view, radius, "c4bf5a", "2a2a00"),
                    Vector3::new(x, y, z),
                );
            }
        }
        "neck_growth" => {
            at(
                "Neck",
                sphere(view, 0.16, "b9a55a", "000000"),
                Vector3::new(0.17, 0.08, 0.02),
            );
            at(
                "Neck",
                sphere(view, 0.12, "a3904a", "000000"),
                Vector3::new(0.22, 0.22, -0.06),
            );
            at(
                "Torso",
                sphere(view, 0.15, "b9a55a", "000000"),
                Vector3::new(0.3, 0.26, -0.02),
            );
        }
        "acid_mouth" => {
            let mut sac = sphere(view, 0.15, "8fdc3a", "3f8a0c");
            sac.set_scale(Vector3::new(1.1, 0.9, 1.));
            at("Neck", sac, Vector3::new(0., 0., 0.1));
            let mut mouth = sphere(view, 0.06, "b6ff5a", "6cd018");
            let drops = drip(view);
            mouth.add_child(&drops);
            owner.set("_drip", &drops.to_variant());
            at("Head", mouth, Vector3::new(0., 0.12, 0.3));
        }
        "spikes" => {
            for i in 0..5 {
                let offset =
                    Vector3::new(-0.34 + 0.17 * i as f32, 0.3 + 0.08 * (i % 2) as f32, -0.3);
                let turn = Vector3::new(
                    (-45f32).to_radians(),
                    0.,
                    (55. - 27.5 * i as f32).to_radians(),
                );
                hang(skeleton, scale, "Torso", cone(view), offset, turn);
            }
        }
        "red_eyes" => {
            for x in [0.09, -0.09] {
                at(
                    "Head",
                    sphere(view, 0.04, "ff2010", "ff1008"),
                    Vector3::new(x, 0.26, 0.3),
                );
            }
        }
        "hood" => {
            let mut hood = sphere(view, 0.2, "262d3d", "000000");
            hood.set_scale(Vector3::new(1.05, 1., 1.1));
            at("Head", hood, Vector3::new(0., 0.14, -0.05));
        }
        "gore" => at(
            "Hips",
            sphere(view, 0.13, "5a1010", "1a0000"),
            Vector3::new(0., -0.05, 0.),
        ),
        "helmet" | "shield" => {
            let Ok(mut gear) = constant(view, "ZzRiotGear").try_to::<Obj>() else {
                return;
            };
            if *name == "helmet" {
                if let Some(helmet) = riot::helmet(&mut gear) {
                    at("Head", helmet.upcast(), Vector3::new(0., 0.32, -0.03))
                }
            } else {
                owner.set("_shield", &riot::shield(&mut gear, skeleton).to_variant());
            }
        }
        _ => {}
    }
}

#[godot_api(secondary)]
impl GSSimZombieView {
    #[func]
    fn wear_item(mut owner: Gd<Node3D>, item: StringName) {
        if let Some(view) = owner.get_script()
            && let Ok(skeleton) = owner.get("_skeleton").try_to::<Gd<Skeleton3D>>()
        {
            attach(&mut owner, &skeleton, &view, &GString::from(&item));
        }
    }
}
