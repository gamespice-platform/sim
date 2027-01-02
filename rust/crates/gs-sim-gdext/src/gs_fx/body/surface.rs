//! Acid and lava pools share shader noise, material, particle and drain rules.
use godot::classes::{
    CpuParticles3D, Gradient, MeshInstance3D, Node3D, PlaneMesh, Shader, ShaderMaterial,
    cpu_particles_3d::Parameter, geometry_instance_3d::ShadowCastingSetting,
};
use godot::prelude::*;

#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
fn rise(
    node: &mut Gd<Node3D>,
    radius: f32,
    amount: f64,
    life: f64,
    size: f32,
    colour: Color,
    additive: bool,
    speed: f32,
) {
    let density = godot::tools::try_load::<godot::classes::Script>(
        "res://addons/gs_fx/runtime/gs_fx_fire.gd",
    )
    .map_or(1., |s| s.get("density").to::<f64>());
    let mut p = super::fire::bare_particles(
        ((amount.floor() * density) as i32).clamp(2, 160),
        life,
        colour,
        additive,
        size,
    );
    p.set_pre_process_time(life);
    p.set_emission_box_extents(Vector3::new(radius * 0.7, 0.02, radius * 0.7));
    p.set_gravity(Vector3::ZERO);
    p.set_spread(25.);
    p.set_param_min(Parameter::INITIAL_LINEAR_VELOCITY, speed * 0.3);
    p.set_param_max(Parameter::INITIAL_LINEAR_VELOCITY, speed);
    p.set_param_min(Parameter::SCALE, 0.4);
    p.set_param_max(Parameter::SCALE, 1.4);
    let mut ramp = Gradient::new_gd();
    ramp.set_color(0, Color::from_rgba(1., 1., 1., 0.));
    ramp.add_point(0.25, Color::WHITE);
    ramp.set_color(2, Color::from_rgba(1., 1., 1., 0.));
    p.set_color_ramp(&ramp);
    p.set_position(Vector3::UP * 0.1);
    node.add_child(&p);
    node.get("_emitters")
        .to::<Array<Gd<CpuParticles3D>>>()
        .push(&p);
}

pub(crate) fn surface(radius: f64, lava: bool) -> Option<Gd<Node3D>> {
    let (mut node, script) = super::new("res://addons/gs_fx/runtime/gs_fx_surface.gd")?;
    let key = StringName::from(if lava { "lava" } else { "acid" });
    let mut shaders = script.get("_shaders").to::<VarDictionary>();
    let shader = shaders.get(&key).map_or_else(
        || {
            let mut shader = Shader::new_gd();
            shader.set_code(
                &script
                    .get_script_constant_map()
                    .at(if lava { "LAVA" } else { "ACID" })
                    .stringify(),
            );
            shaders.set(&key, &shader);
            shader
        },
        |v| v.to::<Gd<Shader>>(),
    );
    let mut material = ShaderMaterial::new_gd();
    material.set_shader(&shader);
    material.set_shader_parameter("noise", &super::noise().to_variant());
    material.set_shader_parameter("radius", &radius.to_variant());
    node.set("_material", &material.to_variant());
    let mut plane = PlaneMesh::new_gd();
    plane.set_size(Vector2::ONE * radius as f32 * 2.);
    plane.set_material(&material);
    let mut mesh = MeshInstance3D::new_alloc();
    mesh.set_mesh(&plane);
    mesh.set_position(Vector3::UP * 0.03);
    mesh.set_cast_shadows_setting(ShadowCastingSetting::OFF);
    node.add_child(&mesh);
    if lava {
        rise(
            &mut node,
            radius as f32,
            radius * radius * 1.5,
            1.6,
            0.07,
            Color::from_rgb(1., 0.55, 0.12),
            true,
            1.4,
        );
        rise(
            &mut node,
            radius as f32,
            radius * 4.,
            2.8,
            1.3,
            Color::from_rgba(0.08, 0.05, 0.04, 0.25),
            false,
            0.7,
        );
    } else {
        rise(
            &mut node,
            radius as f32,
            radius * radius * 3.,
            0.8,
            0.1,
            Color::from_rgba(0.6, 1., 0.25, 0.8),
            true,
            0.35,
        );
        rise(
            &mut node,
            radius as f32,
            radius * 6.,
            2.4,
            0.9,
            Color::from_rgba(0.32, 0.45, 0.14, 0.3),
            false,
            0.5,
        );
    }
    Some(node)
}

pub(crate) fn drain(node: &mut Gd<Node3D>, seconds: f64) {
    if !node.is_inside_tree() {
        node.queue_free();
        return;
    }
    for mut emitter in node
        .get("_emitters")
        .to::<Array<Gd<CpuParticles3D>>>()
        .iter_shared()
    {
        emitter.set_emitting(false);
    }
    let mut tween = node.create_tween();
    if let Ok(mut material) = node.get("_material").try_to::<Gd<ShaderMaterial>>() {
        material.set_shader_parameter("fade", &1f64.to_variant());
        tween.tween_property(
            &material,
            "shader_parameter/fade",
            &0f64.to_variant(),
            seconds,
        );
    }
    tween.tween_interval(2.);
    tween.tween_callback(&node.callable("queue_free"));
}
