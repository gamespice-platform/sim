//! The glass, reticle and mount of a red-dot sight.
use super::{hand_model, optic, rig_hooks::GSSimRigHooks};
use godot::classes::{
    ArrayMesh, BoxMesh, CylinderMesh, MeshInstance3D, Script, Shader, ShaderMaterial, SphereMesh,
    StandardMaterial3D, TorusMesh,
    mesh::{ArrayType, PrimitiveType},
};
use godot::prelude::*;
type Model = Gd<Node3D>;
const AW: &str = "res://addons/fc_weapons/view/aw_sight_fit.gd";
const ZEE: &str = "res://addons/zee_weapons/view/zee_sight_fit.gd";
fn class(zee: bool) -> Option<Gd<Script>> {
    godot::tools::try_load::<Script>(if zee { ZEE } else { AW }).ok()
}
fn tube() -> Gd<ArrayMesh> {
    let outer = 1.2;
    let back = -1.7;
    let front = 0.12;
    let walls = [
        (outer, back, outer, front, 1., 0.),
        (outer, front, 1., front, 0., 1.),
        (1., front, 1., back, -1., 0.),
        (1., back, outer, back, 0., -1.),
    ];
    let mut vertices = PackedVector3Array::new();
    let mut normals = PackedVector3Array::new();
    for (r0, y0, r1, y1, radial, vertical) in walls {
        for i in 0..40 {
            let mut corners = [Vector3::ZERO; 4];
            let mut normal = [Vector3::ZERO; 4];
            for (k, (side, r, y)) in [(i, r0, y0), (i + 1, r0, y0), (i + 1, r1, y1), (i, r1, y1)]
                .into_iter()
                .enumerate()
            {
                let angle = std::f32::consts::TAU * side as f32 / 40.;
                let (x, z) = (angle.cos(), angle.sin());
                corners[k] = Vector3::new(r * x, y, r * z);
                normal[k] = Vector3::new(radial * x, vertical, radial * z);
            }
            for k in [0, 2, 1, 0, 3, 2] {
                vertices.push(corners[k]);
                normals.push(normal[k]);
            }
        }
    }
    let mut arrays = VarArray::new();
    arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
    arrays.set(ArrayType::VERTEX.ord() as usize, &vertices.to_variant());
    arrays.set(ArrayType::NORMAL.ord() as usize, &normals.to_variant());
    let mut mesh = ArrayMesh::new_gd();
    mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
    mesh
}
fn material(name: &str) -> Gd<StandardMaterial3D> {
    let mut mat = StandardMaterial3D::new_gd();
    mat.set("disable_receive_shadows", &true.to_variant());
    if name == "housing_material" {
        mat.set_albedo(Color::from_rgb(0.045, 0.047, 0.052));
        mat.set("metallic", &0.6f64.to_variant());
        mat.set("roughness", &0.45f64.to_variant());
    } else {
        mat.set("roughness", &0.3f64.to_variant());
        if name == "lens_material" {
            mat.set_albedo(Color::from_rgba(0.55, 0.85, 1., 0.035));
            mat.set("transparency", &1i64.to_variant());
            mat.set("cull_mode", &2i64.to_variant());
            mat.set("shading_mode", &0i64.to_variant());
        } else {
            mat.set_albedo(Color::from_rgb(0.06, 0.06, 0.07));
        }
    }
    mat
}
fn part(name: &str, zee: bool) -> Variant {
    let Some(script) = class(zee) else {
        return Variant::nil();
    };
    let mut cache = script.get("_parts").to::<VarDictionary>();
    if let Some(value) = cache.get(name) {
        return value;
    }
    let part = match name {
        "lens" | "housing_cap" => {
            let mut cylinder = CylinderMesh::new_gd();
            cylinder.set_top_radius(1.);
            cylinder.set_bottom_radius(1.);
            cylinder.set_height(if name == "lens" { 0.01 } else { 1. });
            cylinder.set_radial_segments(if name == "lens" { 32 } else { 20 });
            cylinder.set_rings(1);
            if name == "lens" {
                cylinder.set("cap_bottom", &false.to_variant());
            }
            cylinder.to_variant()
        }
        "rim" => {
            let mut ring = TorusMesh::new_gd();
            ring.set("inner_radius", &1f64.to_variant());
            ring.set("outer_radius", &1.07f64.to_variant());
            ring.set("rings", &48i64.to_variant());
            ring.set("ring_segments", &6i64.to_variant());
            ring.to_variant()
        }
        "dot" => {
            let mut sphere = SphereMesh::new_gd();
            sphere.set_radius(1.);
            sphere.set_height(2.);
            sphere.set_radial_segments(12);
            sphere.set_rings(6);
            sphere.to_variant()
        }
        "housing_tube" => tube().to_variant(),
        "housing_box" => {
            let mut mesh = BoxMesh::new_gd();
            mesh.set_size(Vector3::ONE);
            mesh.to_variant()
        }
        "rim_material" | "lens_material" | "housing_material" => material(name).to_variant(),
        _ => return Variant::nil(),
    };
    cache.set(name, &part);
    part
}
fn glow(colour: Color, zee: bool) -> Option<Gd<StandardMaterial3D>> {
    let mut cache = class(zee)?.get("_parts").to::<VarDictionary>();
    let key = format!("glow|{}", colour.to_variant().stringify());
    if let Some(mat) = cache.get(key.as_str()) {
        return mat.try_to().ok();
    }
    let mut mat = StandardMaterial3D::new_gd();
    mat.set("shading_mode", &0i64.to_variant());
    mat.set_albedo(colour);
    mat.set("no_depth_test", &true.to_variant());
    mat.set_render_priority(127);
    cache.set(key, &mat);
    Some(mat)
}
fn piece(name: &str, mesh: &str, material: Variant, zee: bool) -> Gd<MeshInstance3D> {
    let mut node = MeshInstance3D::new_alloc();
    node.set_name(name);
    node.set("mesh", &part(mesh, zee));
    node.set("material_override", &material);
    node
}
fn housing(window: f32) -> Model {
    let mut root = Node3D::new_alloc();
    root.set_name("Housing");
    root.set_scale(Vector3::ONE * window);
    let mid = (0.12 - 1.7) * 0.5;
    let outer = 1.2;
    let half = std::f32::consts::FRAC_PI_2;
    let material = part("housing_material", false);
    for (name, mesh, at, rotation, size) in [
        (
            "Tube",
            "housing_tube",
            Vector3::ZERO,
            Vector3::ZERO,
            Vector3::ONE,
        ),
        (
            "Mount",
            "housing_box",
            Vector3::new(0., mid, -outer - 0.2),
            Vector3::ZERO,
            Vector3::new(0.9, 1.7 * 0.8, 0.45),
        ),
        (
            "Clamp",
            "housing_box",
            Vector3::new(0., mid, -outer - 0.5),
            Vector3::ZERO,
            Vector3::new(1.5, 1.7 * 0.9, 0.2),
        ),
        (
            "TurretTop",
            "housing_cap",
            Vector3::new(0., -0.7, outer + 0.12),
            Vector3::new(half, 0., 0.),
            Vector3::new(0.38, 0.32, 0.38),
        ),
        (
            "TurretSide",
            "housing_cap",
            Vector3::new(outer + 0.12, -0.7, 0.),
            Vector3::new(0., 0., half),
            Vector3::new(0.42, 0.32, 0.42),
        ),
    ] {
        let mut node = piece(name, mesh, material.clone(), false);
        node.set_position(at);
        node.set_rotation(rotation);
        node.set_scale(size);
        root.add_child(&node);
    }
    root
}
fn halo(colour: Color) -> Option<Gd<MeshInstance3D>> {
    let mut script = class(false)?;
    let shader = if let Ok(shader) = script.get("_halo_shader").try_to::<Gd<Shader>>() {
        shader
    } else {
        let mut shader = Shader::new_gd();
        let code = hand_model::constant(
            "res://addons/fc_weapons/view/aw_optic_materials.gd",
            "HALO_CODE",
        )
        .to::<GString>();
        shader.set_code(&code);
        script.set("_halo_shader", &shader.to_variant());
        shader
    };
    let mut mat = ShaderMaterial::new_gd();
    mat.set_shader(&shader);
    mat.set_shader_parameter("colour", &colour.to_variant());
    mat.set_render_priority(127);
    let mut halo = piece("Halo", "dot", mat.to_variant(), false);
    halo.set_scale(Vector3::ONE * 3.4);
    Some(halo)
}
pub(super) fn build(cone: &VarDictionary, depth: f64, red: &VarDictionary, zee: bool) -> Model {
    let mut root = Node3D::new_alloc();
    root.set_name("RedDot");
    let axis = cone.at("axis").to::<Vector3>();
    let centre = cone.at("eye").to::<Vector3>() + axis * depth as f32;
    let window = depth * cone.at("tan").to::<f64>();
    root.set_transform(Transform3D::new(
        Basis::from_quaternion(Quaternion::from_rotation_arc(Vector3::UP, axis)),
        centre,
    ));
    root.set_meta("axis", &axis.to_variant());
    root.set_meta("window", &window.to_variant());
    if !zee {
        root.set_meta(
            "hip",
            &red.get("hip").is_none_or(|v| v.booleanize()).to_variant(),
        );
    }
    let mat = if zee {
        part("lens_material", true)
    } else {
        let area = Aabb::new(Vector3::new(-1., 0., -1.), Vector3::new(2., 0., 2.));
        optic::window(area, 0, 0.03, Vector3::DOWN, Vector3::BACK, false).to_variant()
    };
    let mut lens = piece("Lens", "lens", mat, zee);
    lens.set_scale(Vector3::ONE * window as f32);
    root.add_child(&lens);
    let mut rim = piece("Rim", "rim", part("rim_material", zee), zee);
    rim.set_scale(Vector3::ONE * window as f32);
    root.add_child(&rim);
    if !zee {
        root.add_child(&housing(window as f32));
    }
    let colour = red.at("color").to::<Color>();
    let brightness = red.at("brightness").to::<f64>();
    let factor = (brightness * 0.25).max(1.) as f32;
    let glow = glow(
        Color::from_rgb(colour.r * factor, colour.g * factor, colour.b * factor),
        zee,
    );
    let mut dot = piece("Reticle", "dot", glow.to_variant(), zee);
    let size = depth * red.at("size").to::<f64>().to_radians().tan();
    dot.set_scale(Vector3::ONE * size as f32);
    dot.set_meta("glow", &brightness.to_variant());
    if !zee && let Some(halo) = halo(colour) {
        dot.add_child(&halo);
    }
    root.add_child(&dot);
    root
}
#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn red_dot(cone: VarDictionary, depth: f64, red: VarDictionary, zee: bool) -> Model {
        build(&cone, depth, &red, zee)
    }
    #[func]
    fn red_part(name: GString, zee: bool) -> Variant {
        part(&name.to_string(), zee)
    }
    #[func]
    fn red_glow(colour: Color, zee: bool) -> Option<Gd<StandardMaterial3D>> {
        glow(colour, zee)
    }
}
