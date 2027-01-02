use godot::classes::{
    CpuParticles3D, Curve, Gradient, GradientTexture2D, MultiMesh, MultiMeshInstance3D, Node3D,
    OmniLight3D, QuadMesh, RandomNumberGenerator, Script, Shader, ShaderMaterial,
    StandardMaterial3D,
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

const PATH: &str = "res://addons/gs_fx/runtime/gs_fx_fire.gd";

thread_local! {
    static DISC: OnceCell<Gd<GradientTexture2D>> = const { OnceCell::new() };
}

pub(crate) fn disc() -> Gd<GradientTexture2D> {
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

/// `GSFxSoftSprite.material`: a billboarded, unshaded particle material, colour times the soft disc.
pub(crate) fn soft_material(colour: Color, additive: bool) -> Gd<StandardMaterial3D> {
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
    mat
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
    let mut quad = QuadMesh::new_gd();
    quad.set_size(Vector2::ONE * size);
    quad.set_material(&soft_material(colour, additive));
    p.set_mesh(&quad);
    p.set_cast_shadows_setting(ShadowCastingSetting::OFF);
    p
}

fn ambient(
    node: &mut Gd<Node3D>,
    extents: Vector3,
    amount: f64,
    density: f64,
    embers_at: Vector3,
    smoke_at: Vector3,
) {
    let mut embers = particles(
        node,
        (30. * amount * density) as i32,
        1.6,
        Color::from_rgb(1., 0.62, 0.2),
        true,
        0.05,
    );
    embers.set_emission_box_extents(extents);
    embers.set_position(embers_at);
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
    smoke.set_position(smoke_at);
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

fn flame_mesh(node: &mut Gd<Node3D>, script: &mut Gd<Script>, count: i32) -> Gd<MultiMesh> {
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
    mesh
}

fn add_flames(node: &mut Gd<Node3D>, mesh: &Gd<MultiMesh>, bounds: Aabb) {
    let mut flames = MultiMeshInstance3D::new_alloc();
    flames.set_multimesh(mesh);
    flames.set_custom_aabb(bounds);
    flames.set_cast_shadows_setting(ShadowCastingSetting::OFF);
    node.add_child(&flames);
}

/// `GSFxFire.line`: a wall of fire between two points of the parent's space.
pub(crate) fn line(from: Vector3, to: Vector3, height: f64, width: f64) -> Option<Gd<Node3D>> {
    let (mut node, mut script) = super::new(PATH)?;
    let density = script.get("density").to::<f64>();
    node.set_position(from);
    let run = to - from;
    let length = f64::from(run.length());
    let side = run
        .cross(Vector3::UP)
        .try_normalized()
        .unwrap_or(Vector3::ZERO);
    let count = (((length * width * 9.).clamp(8., 320.) * density) as i32).max(6);
    let mut mesh = flame_mesh(&mut node, &mut script, count);
    let mut layout = random(length);
    let mut phase = random(f64::from(count));
    for i in 0..count {
        let along = (f64::from(i) + f64::from(layout.randf())) / f64::from(count);
        let across = f64::from(layout.randf_range(-0.5, 0.5)) * width;
        let tall = height * f64::from(layout.randf_range(0.5, 1.));
        let wide = tall * f64::from(layout.randf_range(0.4, 0.65));
        mesh.set_instance_transform(
            i,
            Transform3D::new(Basis::IDENTITY, run * along as f32 + side * across as f32),
        );
        mesh.set_instance_custom_data(
            i,
            Color::from_rgba(
                phase.randf() as f32,
                wide as f32,
                tall as f32,
                phase.randf() as f32,
            ),
        );
    }
    let bounds = Aabb::new(Vector3::ZERO, Vector3::ZERO)
        .expand(run)
        .grow((width + height) as f32);
    add_flames(&mut node, &mesh, bounds);
    let steps = ((length / 4.) as i32 + 1).clamp(1, 6);
    for step in 0..steps {
        let mid = run * ((step as f32 + 0.5) / steps as f32);
        ambient(
            &mut node,
            Vector3::new(2., 0.1, width as f32),
            0.8,
            density,
            mid + Vector3::UP * 0.3,
            mid + Vector3::UP * height as f32 * 0.8,
        );
    }
    lamp(
        &mut node,
        run * 0.5 + Vector3::UP * height as f32 * 0.6,
        (length * 0.5 + 4.).min(16.) as f32,
    );
    Some(node)
}

/// `GSFxFire.trail`: flame and smoke left behind a moving thing of this radius.
pub(crate) fn trail(size: f64) -> Option<Gd<Node3D>> {
    let (mut node, script) = super::new(PATH)?;
    let density = script.get("density").to::<f64>();
    let mut flame = particles(
        &mut node,
        (48. * density) as i32,
        0.45,
        Color::from_rgba(1., 0.55, 0.14, 0.95),
        true,
        (size * 1.6) as f32,
    );
    if let Some(mut material) = flame
        .get_mesh()
        .and_then(|mesh| mesh.try_cast::<QuadMesh>().ok())
        .and_then(|quad| quad.get_material())
    {
        material.set_render_priority(1);
    }
    flame.set_use_local_coordinates(false);
    flame.set_emission_shape(EmissionShape::SPHERE);
    flame.set_emission_sphere_radius((size * 0.7) as f32);
    flame.set_gravity(Vector3::UP * 1.5);
    flame.set_param_max(Parameter::INITIAL_LINEAR_VELOCITY, 1.);
    let mut shrink = Curve::new_gd();
    shrink.add_point(Vector2::new(0., 1.));
    shrink.add_point(Vector2::new(1., 0.1));
    flame.set_param_curve(Parameter::SCALE, &shrink);
    let mut smoke = particles(
        &mut node,
        (36. * density) as i32,
        1.8,
        Color::from_rgba(0.07, 0.06, 0.055, 0.6),
        false,
        (size * 2.4) as f32,
    );
    smoke.set_use_local_coordinates(false);
    smoke.set_emission_shape(EmissionShape::SPHERE);
    smoke.set_emission_sphere_radius((size * 0.6) as f32);
    smoke.set_gravity(Vector3::UP * 0.8);
    lamp(&mut node, Vector3::ZERO, (5. + size * 4.) as f32);
    Some(node)
}

fn lamp(node: &mut Gd<Node3D>, at: Vector3, reach: f32) {
    super::lamp(node, at, reach, Color::from_rgb(1., 0.5, 0.16), 2.6);
}

fn build(height: f64, radius: f64, area: bool) -> Option<Gd<Node3D>> {
    let (mut node, mut script) = super::new(PATH)?;
    let density = script.get("density").to::<f64>();
    let amount = if area {
        (radius * radius * 12.).clamp(24., 320.)
    } else {
        52.
    };
    let count = ((amount * density) as i32).max(8);
    let mut mesh = flame_mesh(&mut node, &mut script, count);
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
    let (h, r) = (height as f32, radius as f32);
    let extent = if area { r + 1. } else { 1.5 };
    let bounds = Aabb::new(
        Vector3::new(-extent, -0.5, -extent),
        Vector3::new(extent * 2., h + 2., extent * 2.),
    );
    add_flames(&mut node, &mesh, bounds);
    let (extents, amount, offset) = if area {
        (
            Vector3::new(r * 0.8, 0.1, r * 0.8),
            (radius / 3.).clamp(0.5, 2.5),
            0.,
        )
    } else {
        (Vector3::new(r, h * 0.4, r), 0.35, h * 0.4)
    };
    ambient(
        &mut node,
        extents,
        amount,
        density,
        Vector3::UP * (offset + 0.3),
        Vector3::UP * (offset + h * 0.8),
    );
    lamp(
        &mut node,
        Vector3::UP * h * 0.6,
        if area { r + 4. } else { 4. },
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
