//! One shared spark mesh, with a new emitter and colour ramp for each effect.
use godot::classes::{
    BoxMesh, CpuParticles3D, Gradient, Node, StandardMaterial3D,
    base_material_3d::{BlendMode, Flags, ShadingMode, Transparency},
    cpu_particles_3d::{Parameter, ParticleFlags},
    geometry_instance_3d::ShadowCastingSetting,
};
use godot::prelude::*;
use std::cell::OnceCell;

thread_local! {
    static MESH: OnceCell<Gd<BoxMesh>> = const { OnceCell::new() };
}

fn mesh() -> Gd<BoxMesh> {
    MESH.with(|cell| {
        cell.get_or_init(|| {
            let mut material = StandardMaterial3D::new_gd();
            material.set_shading_mode(ShadingMode::UNSHADED);
            material.set_flag(Flags::ALBEDO_FROM_VERTEX_COLOR, true);
            material.set_transparency(Transparency::ALPHA);
            material.set_blend_mode(BlendMode::ADD);
            let mut mesh = BoxMesh::new_gd();
            mesh.set_size(Vector3::new(0.012, 0.11, 0.012));
            mesh.set_material(&material);
            mesh
        })
        .clone()
    })
}

fn make(amount: i64, colour: Color) -> Gd<CpuParticles3D> {
    let mut particles = CpuParticles3D::new_alloc();
    particles.set_amount(amount.max(2) as i32);
    particles.set_lifetime(0.55);
    particles.set_lifetime_randomness(0.6);
    particles.set_mesh(&mesh());
    particles.set_direction(Vector3::UP);
    particles.set_spread(80.);
    particles.set_param_min(Parameter::INITIAL_LINEAR_VELOCITY, 2.);
    particles.set_param_max(Parameter::INITIAL_LINEAR_VELOCITY, 6.);
    particles.set_gravity(Vector3::new(0., -12., 0.));
    particles.set_particle_flag(ParticleFlags::ALIGN_Y_TO_VELOCITY, true);
    particles.set_color(colour);
    let mut ramp = Gradient::new_gd();
    ramp.set_color(0, Color::from_rgba(1.6, 1.5, 1.2, 1.));
    ramp.set_color(1, Color::from_rgba(1., 0.35, 0.05, 0.));
    particles.set_color_ramp(&ramp);
    particles.set_cast_shadows_setting(ShadowCastingSetting::OFF);
    particles
}

pub(crate) fn burst(
    parent: &mut Gd<Node>,
    at: Vector3,
    colour: Color,
    amount: i64,
) -> Gd<CpuParticles3D> {
    let mut particles = make(amount, colour);
    particles.set_one_shot(true);
    particles.set_explosiveness_ratio(0.95);
    particles.set_position(at);
    parent.add_child(&particles);
    let free = particles.callable("queue_free");
    particles.connect("finished", &free);
    particles
}

pub(crate) fn emitter(amount: i64, colour: Color) -> Gd<CpuParticles3D> {
    let mut particles = make(amount, colour);
    particles.set_explosiveness_ratio(0.5);
    particles.set_randomness_ratio(1.);
    particles
}

#[derive(GodotClass)]
#[class(base=RefCounted, init)]
pub struct GSSimFxSparks {}

#[godot_api]
impl GSSimFxSparks {
    #[func]
    fn burst(mut parent: Gd<Node>, at: Vector3, colour: Color, amount: i64) -> Gd<CpuParticles3D> {
        burst(&mut parent, at, colour, amount)
    }

    #[func]
    fn emitter(amount: i64, colour: Color) -> Gd<CpuParticles3D> {
        emitter(amount, colour)
    }
}
