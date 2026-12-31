use godot::classes::{
    ArrayMesh, MultiMesh, MultiMeshInstance3D, Node3D, Script, Shader, ShaderMaterial,
    geometry_instance_3d::ShadowCastingSetting,
    mesh::{ArrayType, PrimitiveType},
    multi_mesh::TransformFormat,
};
use godot::prelude::*;

fn ribbon(script: &mut Gd<Script>) -> Gd<ArrayMesh> {
    if let Ok(mesh) = script.get("_strip").try_to::<Gd<ArrayMesh>>() {
        return mesh;
    }
    let mut vertices = PackedVector3Array::new();
    let mut uv = PackedVector2Array::new();
    for i in 0..=18 {
        for side in [0., 1.] {
            vertices.push(Vector3::new(side * 2. - 1., 0., 0.));
            uv.push(Vector2::new(side, i as f32 / 18.));
        }
    }
    let mut arrays = VarArray::new();
    arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
    arrays.set(ArrayType::VERTEX.ord() as usize, &vertices.to_variant());
    arrays.set(ArrayType::TEX_UV.ord() as usize, &uv.to_variant());
    let mut mesh = ArrayMesh::new_gd();
    mesh.add_surface_from_arrays(PrimitiveType::TRIANGLE_STRIP, &arrays.upcast_any_array());
    script.set("_strip", &mesh.to_variant());
    mesh
}

pub(crate) fn shock(height: f64, radius: f64, bolts: i64) -> Option<Gd<Node3D>> {
    build(height, radius * 1.1, bolts, true)
}

pub(crate) fn ball(radius: f64, bolts: i64) -> Option<Gd<Node3D>> {
    build(0., radius, bolts, false)
}

fn build(height: f64, radius: f64, bolts: i64, body: bool) -> Option<Gd<Node3D>> {
    let (mut node, mut script) = super::new("res://addons/gs_fx/runtime/gs_fx_arcs.gd")?;
    let shader = script
        .get("_arc_shader")
        .try_to::<Gd<Shader>>()
        .unwrap_or_else(|_| {
            let mut shader = Shader::new_gd();
            shader.set_code(&script.get_script_constant_map().at("ARC").stringify());
            script.set("_arc_shader", &shader.to_variant());
            shader
        });
    let mut material = ShaderMaterial::new_gd();
    material.set_shader(&shader);
    material.set_shader_parameter("body", &body.to_variant());
    material.set_shader_parameter("radius", &radius.to_variant());
    material.set_shader_parameter("height", &height.to_variant());
    material.set_shader_parameter(
        "width",
        &(if body { 0.03 } else { 0.035 * radius + 0.012 }).to_variant(),
    );
    let mut mesh = MultiMesh::new_gd();
    mesh.set_transform_format(TransformFormat::TRANSFORM_3D);
    mesh.set_use_custom_data(true);
    mesh.set_mesh(&ribbon(&mut script));
    mesh.set_instance_count(bolts as i32);
    for i in 0..bolts as i32 {
        mesh.set_instance_transform(i, Transform3D::IDENTITY);
        let phase = (i + 1) as f32 / (bolts + 1) as f32;
        mesh.set_instance_custom_data(
            i,
            Color::from_rgba(phase, godot::global::randf() as f32, 0., 0.),
        );
    }
    let mut strip = MultiMeshInstance3D::new_alloc();
    strip.set_multimesh(&mesh);
    strip.set_material_override(&material);
    let reach = (radius.max(height) * 2. + 0.5) as f32;
    strip.set_custom_aabb(Aabb::new(-Vector3::ONE * reach, Vector3::ONE * reach * 2.));
    strip.set_cast_shadows_setting(ShadowCastingSetting::OFF);
    node.add_child(&strip);
    if !body {
        let mut core = godot::classes::SphereMesh::new_gd();
        core.set_radius(radius as f32 * 0.34);
        core.set_height(radius as f32 * 0.68);
        let shader = script
            .get("_core_shader")
            .try_to::<Gd<Shader>>()
            .unwrap_or_else(|_| {
                let mut shader = Shader::new_gd();
                shader.set_code(&script.get_script_constant_map().at("CORE").stringify());
                script.set("_core_shader", &shader.to_variant());
                shader
            });
        let mut material = ShaderMaterial::new_gd();
        material.set_shader(&shader);
        material.set_shader_parameter("noise", &super::noise().to_variant());
        core.set_material(&material);
        let mut mesh = godot::classes::MeshInstance3D::new_alloc();
        mesh.set_mesh(&core);
        mesh.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        node.add_child(&mesh);
    }
    super::lamp(
        &mut node,
        Vector3::UP * height as f32 * 0.6,
        if body { 5. } else { radius as f32 * 5. },
        Color::from_rgb(0.55, 0.7, 1.),
        1.,
    );
    Some(node)
}

pub(crate) fn strike(
    mut parent: Gd<godot::classes::Node>,
    from: Vector3,
    to: Vector3,
    seconds: f64,
) {
    let side = (to - from).cross(Vector3::UP).normalized_or_zero();
    for (width, colour) in [
        (0.09f64, Color::from_rgba(0.35, 0.55, 1., 0.5)),
        (0.025, Color::from_rgb(0.92, 0.96, 1.)),
    ] {
        let mut last = from;
        for i in 1..=6 {
            let end = if i == 6 {
                to
            } else {
                let jitter = side * godot::global::randf_range(-0.3, 0.3) as f32
                    + Vector3::UP * godot::global::randf_range(-0.3, 0.3) as f32;
                from.lerp(to, i as f32 / 6.) + jitter
            };
            let mut node = Node3D::new_alloc();
            node.set_as_top_level(true);
            parent.add_child(&node);
            let mut tube = godot::classes::ClassDb::singleton()
                .instantiate("GSSimFxBeam")
                .to::<Gd<crate::gs_fx::beam::GSSimFxBeam>>();
            tube.set("width", &width.to_variant());
            tube.set("colour", &colour.to_variant());
            tube.set("lifetime", &seconds.to_variant());
            node.add_child(&tube);
            tube.bind_mut().set_ends(last, end);
            last = end;
        }
    }
}
