use godot::classes::{
    CpuParticles3D, Gradient, GradientTexture2D, MultiMesh, MultiMeshInstance3D, Node3D,
    OmniLight3D, QuadMesh, RandomNumberGenerator, Shader, ShaderMaterial, StandardMaterial3D,
    base_material_3d::{
        BillboardMode, BlendMode, Flags, ShadingMode, TextureFilter, TextureParam, Transparency,
    },
    cpu_particles_3d::{EmissionShape, Parameter},
    geometry_instance_3d::ShadowCastingSetting,
    gradient_texture_2d::Fill,
    multi_mesh::TransformFormat,
};
use godot::prelude::*;
use std::cell::OnceCell;

thread_local! {
    static DISC: OnceCell<Gd<GradientTexture2D>> = const { OnceCell::new() };
}

fn disc() -> Gd<GradientTexture2D> {
    DISC.with(|cell| {
        cell.get_or_init(|| {
            let mut gradient = Gradient::new_gd();
            gradient.set_color(0, Color::WHITE);
            gradient.set_color(1, Color::from_rgba(1., 1., 1., 0.));
            let mut texture = GradientTexture2D::new_gd();
            texture.set_gradient(&gradient);
            texture.set_fill(Fill::RADIAL);
            texture.set_fill_from(Vector2::new(0.5, 0.5));
            texture.set_fill_to(Vector2::new(1., 0.5));
            texture.set_width(64);
            texture.set_height(64);
            texture
        })
        .clone()
    })
}

fn particles(
    node: &mut Gd<Node3D>,
    amount: i32,
    life: f64,
    colour: Color,
    additive: bool,
    size: f32,
) -> Gd<CpuParticles3D> {
    let p = bare_particles(amount, life, colour, additive, size);
    node.add_child(&p);
    node.get("_emitters")
        .to::<Array<Gd<CpuParticles3D>>>()
        .push(&p);
    p
}

pub(crate) fn bare_particles(
    amount: i32,
    life: f64,
    colour: Color,
    additive: bool,
    size: f32,
) -> Gd<CpuParticles3D> {
    let mut p = CpuParticles3D::new_alloc();
    p.set_amount(amount.max(2));
    p.set_lifetime(life);
    p.set_emission_shape(EmissionShape::BOX);
    p.set_direction(Vector3::UP);
    p.set_param_min(Parameter::SCALE, 0.6);
    p.set_param_max(Parameter::SCALE, 1.3);
    let mut gradient = Gradient::new_gd();
    gradient.set_color(0, Color::from_rgba(1., 1., 1., 0.));
    gradient.add_point(0.15, Color::WHITE);
    gradient.set_color(2, Color::from_rgba(1., 1., 1., 0.));
    p.set_color_ramp(&gradient);
    let mut mat = StandardMaterial3D::new_gd();
    mat.set_shading_mode(ShadingMode::UNSHADED);
    mat.set_billboard_mode(BillboardMode::PARTICLES);
    mat.set_particles_anim_h_frames(1);
    mat.set_particles_anim_v_frames(1);
    mat.set_flag(Flags::ALBEDO_FROM_VERTEX_COLOR, true);
    mat.set_flag(Flags::DONT_RECEIVE_SHADOWS, true);
    mat.set_albedo(colour);
    mat.set_texture(TextureParam::ALBEDO, &disc());
    mat.set_texture_filter(TextureFilter::LINEAR);
    mat.set_transparency(Transparency::ALPHA);
    mat.set_blend_mode(if additive {
        BlendMode::ADD
    } else {
        BlendMode::MIX
    });
    let mut quad = QuadMesh::new_gd();
    quad.set_size(Vector2::ONE * size);
    quad.set_material(&mat);
    p.set_mesh(&quad);
    p.set_cast_shadows_setting(ShadowCastingSetting::OFF);
    p
}

fn ambient(node: &mut Gd<Node3D>, height: f32, radius: f32, density: f64, area: bool) {
    let extents = if area {
        Vector3::new(radius * 0.8, 0.1, radius * 0.8)
    } else {
        Vector3::new(radius, height * 0.4, radius)
    };
    let amount = if area {
        (f64::from(radius) / 3.).clamp(0.5, 2.5)
    } else {
        0.35
    };
    let offset = if area { 0. } else { height * 0.4 };
    let mut embers = particles(
        node,
        (30. * amount * density) as i32,
        1.6,
        Color::from_rgb(1., 0.62, 0.2),
        true,
        0.05,
    );
    embers.set_emission_box_extents(extents);
    embers.set_position(Vector3::UP * (offset + 0.3));
    embers.set_gravity(Vector3::UP * 1.4);
    embers.set_spread(35.);
    embers.set_param_min(Parameter::INITIAL_LINEAR_VELOCITY, 0.6);
    embers.set_param_max(Parameter::INITIAL_LINEAR_VELOCITY, 2.2);
    let mut smoke = particles(
        node,
        (16. * amount * density) as i32,
        2.6,
        Color::from_rgba(0.05, 0.045, 0.04, 0.42),
        false,
        1.1,
    );
    smoke.set_emission_box_extents(extents);
    smoke.set_position(Vector3::UP * (offset + height * 0.8));
    smoke.set_gravity(Vector3::UP * 0.9);
    smoke.set_param_max(Parameter::INITIAL_LINEAR_VELOCITY, 0.8);
}

fn random(salt: f64) -> Gd<RandomNumberGenerator> {
    let mut rng = RandomNumberGenerator::new_gd();
    rng.set_seed(u64::from(salt.to_variant().hash_u32()) + 31);
    rng
}

pub(crate) fn engulf(height: f64, radius: f64) -> Option<Gd<Node3D>> {
    build(height, radius, false)
}

pub(crate) fn area(radius: f64, height: f64) -> Option<Gd<Node3D>> {
    build(height, radius, true)
}

fn build(height: f64, radius: f64, area: bool) -> Option<Gd<Node3D>> {
    let (mut node, mut script) = super::new("res://addons/gs_fx/runtime/gs_fx_fire.gd")?;
    let density = script.get("density").to::<f64>();
    let amount = if area {
        (radius * radius * 12.).clamp(24., 320.)
    } else {
        52.
    };
    let count = ((amount * density) as i32).max(8);
    let shader = script
        .get("_shader")
        .try_to::<Gd<Shader>>()
        .unwrap_or_else(|_| {
            let mut shader = Shader::new_gd();
            shader.set_code(&script.get_script_constant_map().at("SHADER").stringify());
            script.set("_shader", &shader.to_variant());
            shader
        });
    let mut material = ShaderMaterial::new_gd();
    material.set_shader(&shader);
    material.set_shader_parameter("noise", &super::noise().to_variant());
    node.set("_material", &material.to_variant());
    let mut quad = QuadMesh::new_gd();
    quad.set_size(Vector2::ONE);
    quad.set_center_offset(Vector3::new(0., 0.5, 0.));
    quad.set_material(&material);
    let mut mesh = MultiMesh::new_gd();
    mesh.set_transform_format(TransformFormat::TRANSFORM_3D);
    mesh.set_use_custom_data(true);
    mesh.set_mesh(&quad);
    mesh.set_instance_count(count);
    let mut layout = random(if area { radius } else { height });
    let mut phase = random(f64::from(count));
    for i in 0..count {
        let angle = f64::from(layout.randf()) * std::f64::consts::TAU;
        let (far, y, tall, width) = if area {
            let far = f64::from(layout.randf()).sqrt() * radius;
            let tall = height
                * f64::from(layout.randf_range(0.6, 1.))
                * (1.1 - 0.4 * far / radius.max(0.01));
            (
                far,
                0.,
                tall as f32,
                (tall * f64::from(layout.randf_range(0.55, 0.8))) as f32,
            )
        } else {
            let tall = layout.randf_range(0.35, 0.7);
            (
                radius * 1.05,
                f64::from(i) / f64::from(count) * height * 0.82,
                tall,
                tall * 0.55,
            )
        };
        let at = Vector3::new(
            (angle.cos() * far) as f32,
            y as f32,
            (angle.sin() * far) as f32,
        );
        mesh.set_instance_transform(i, Transform3D::new(Basis::IDENTITY, at));
        mesh.set_instance_custom_data(
            i,
            Color::from_rgba(phase.randf() as f32, width, tall, phase.randf() as f32),
        );
    }
    let mut flames = MultiMeshInstance3D::new_alloc();
    flames.set_multimesh(&mesh);
    let extent = if area { radius as f32 + 1. } else { 1.5 };
    flames.set_custom_aabb(Aabb::new(
        Vector3::new(-extent, -0.5, -extent),
        Vector3::new(extent * 2., height as f32 + 2., extent * 2.),
    ));
    flames.set_cast_shadows_setting(ShadowCastingSetting::OFF);
    node.add_child(&flames);
    ambient(&mut node, height as f32, radius as f32, density, area);
    super::lamp(
        &mut node,
        Vector3::UP * height as f32 * 0.6,
        if area { radius as f32 + 4. } else { 4. },
        Color::from_rgb(1., 0.5, 0.16),
        2.6,
    );
    Some(node)
}

pub(crate) fn put_out(node: &mut Gd<Node3D>, seconds: f64) {
    if node.get("_out").booleanize() {
        return;
    }
    node.set("_out", &true.to_variant());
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
    tween.set_parallel();
    if let Ok(material) = node.get("_material").try_to::<Gd<ShaderMaterial>>() {
        tween.tween_property(
            &material,
            "shader_parameter/fade",
            &0f64.to_variant(),
            seconds,
        );
    }
    if let Ok(light) = node.get("_light").try_to::<Gd<OmniLight3D>>() {
        tween.tween_property(&light, "light_energy", &0f64.to_variant(), seconds);
    }
    tween.chain().tween_interval(2.);
    tween.chain().tween_callback(&node.callable("queue_free"));
}
