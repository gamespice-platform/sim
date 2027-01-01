//! Events emitted by a native zombie pose. A script that supplies its own
//! view can still replace the trail, flags or death sequence.
use super::GSSimZombieView;
use crate::stock::Stock;
use godot::{
    classes::{
        CpuParticles3D, CylinderMesh, DisplayServer, MeshInstance3D, Node3D, OmniLight3D,
        ShaderMaterial, StandardMaterial3D, geometry_instance_3d::ShadowCastingSetting,
        light_3d::Param,
    },
    prelude::*,
};

static VIEW: Stock = Stock::new("zz_zombie_view.gd", &["_trail", "_draw_flags", "die"]);

fn make_fire(owner: &Gd<Node3D>) -> Gd<CpuParticles3D> {
    use godot::classes::{
        Gradient, QuadMesh,
        base_material_3d::{BillboardMode, BlendMode, ShadingMode, Transparency},
        cpu_particles_3d::{EmissionShape, Parameter},
    };
    let height = owner
        .get("_look")
        .to::<VarDictionary>()
        .at("height")
        .to::<f64>() as f32;
    let mut fire = CpuParticles3D::new_alloc();
    fire.set_name("Fire");
    fire.set_amount(24);
    fire.set_lifetime(0.6);
    fire.set_emission_shape(EmissionShape::BOX);
    fire.set_emission_box_extents(Vector3::new(0.25, height * 0.4, 0.25));
    fire.set_position(Vector3::UP * height * 0.5);
    fire.set_direction(Vector3::UP);
    fire.set_spread(15.);
    fire.set_param_min(Parameter::INITIAL_LINEAR_VELOCITY, 1.);
    fire.set_param_max(Parameter::INITIAL_LINEAR_VELOCITY, 2.5);
    fire.set_gravity(Vector3::UP * 2.);
    fire.set_param_min(Parameter::SCALE, 0.15);
    fire.set_param_max(Parameter::SCALE, 0.35);
    let mut material = StandardMaterial3D::new_gd();
    material.set_shading_mode(ShadingMode::UNSHADED);
    material.set_billboard_mode(BillboardMode::ENABLED);
    material.set_albedo(Color::from_rgba(1., 0.55, 0.12, 0.85));
    material.set_transparency(Transparency::ALPHA);
    material.set_blend_mode(BlendMode::ADD);
    let mut quad = QuadMesh::new_gd();
    quad.set_size(Vector2::new(0.4, 0.4));
    quad.set_material(&material);
    fire.set_mesh(&quad);
    let mut ramp = Gradient::new_gd();
    ramp.set_color(0, Color::from_rgb(1., 0.8, 0.3));
    ramp.set_color(1, Color::from_rgba(0.6, 0.1, 0., 0.));
    fire.set_color_ramp(&ramp);
    fire
}

pub(super) fn flags(stock: bool, owner: &mut Gd<Node3D>, flags: i64) {
    if !stock && (!VIEW.extends(owner) || VIEW.own(owner) & 2 != 0) {
        owner.call("_draw_flags", vslice![flags]);
        return;
    }
    let burning = flags & 1 != 0;
    let mut fire = owner.get("_fire").try_to::<Gd<CpuParticles3D>>().ok();
    if burning && fire.is_none() {
        fire = if crate::zz_own::says_again(&owner.clone().upcast(), &["_make_fire"]) {
            owner.call("_make_fire", &[]).try_to().ok()
        } else {
            Some(make_fire(owner))
        };
        if let Some(fire) = &fire {
            owner.set("_fire", &fire.to_variant());
            owner.add_child(fire);
        }
    }
    if let Some(mut fire) = fire {
        fire.set_emitting(burning);
    }
    let startled = flags & (2 | 8) != 0;
    let mut eyes = owner.get("_eyes").try_to::<Gd<OmniLight3D>>().ok();
    if startled && eyes.is_none() {
        let mut light = OmniLight3D::new_alloc();
        light.set_color(Color::from_rgb(1., 0.15, 0.1));
        light.set_param(Param::RANGE, 2.5);
        light.set_param(Param::ENERGY, 1.2);
        let height = owner
            .get("_look")
            .to::<VarDictionary>()
            .at("height")
            .to::<f64>();
        light.set_position(Vector3::new(0., (height * 0.92) as f32, -0.2));
        owner.add_child(&light);
        owner.set("_eyes", &light.to_variant());
        eyes = Some(light);
    }
    if let Some(mut light) = eyes {
        light.set_visible(startled);
    }
    if owner.get("kind").to_string() == "brute"
        && let Ok(mesh) = owner.get("_mesh").try_to::<Gd<MeshInstance3D>>()
        && let Some(mut shader) = mesh
            .get_material_override()
            .and_then(|m| m.try_cast::<ShaderMaterial>().ok())
    {
        let flash = if flags & 2 != 0 { 0.6f64 } else { 0. };
        shader.set_shader_parameter("flash", &flash.to_variant());
    }
}

pub(crate) fn fall(
    stock: bool,
    owner: &mut Gd<Node3D>,
    view: &Gd<GSSimZombieView>,
    reaction: StringName,
    push: Vector3,
    seed: i64,
) {
    if !stock && (!VIEW.extends(owner) || VIEW.own(owner) & 4 != 0) {
        owner.call("die", vslice![reaction, push, seed]);
        return;
    }
    if !owner.get("_death").to::<VarDictionary>().is_empty() {
        return;
    }
    let region = view.bind().m.last_region;
    let from = owner.get_transform();
    owner.set(
        "_death",
        &vdict! {"reaction"=>&reaction.clone(),"push"=>push,"seed"=>seed,"region"=>region}
            .to_variant(),
    );
    owner.set("_death_from", &from.to_variant());
    let mut yaw = f64::from(owner.get_rotation().y);
    if Vector2::new(push.x, push.z).length() > 0.05 {
        yaw = f64::from(push.x).atan2(f64::from(push.z));
        if region == 4 {
            yaw += std::f64::consts::PI;
        }
    }
    if let Ok(mut drip) = owner.get("_drip").try_to::<Gd<CpuParticles3D>>() {
        drip.set_emitting(false);
    }
    if region == 2
        && reaction == "power_launch"
        && push.length() > 0.05
        && let Some(gore) = crate::zz_tick::global("GSNpcGore")
        && gore.get("level").to::<i64>() >= 3
        && let Some(script) = owner.get_script()
    {
        let mut base = Some(script);
        while let Some(script) = base {
            if let Some(torso) = script.get_script_constant_map().get("TORSO_GIB") {
                let key = StringName::from("torso");
                let force = push.normalized() * push.length().clamp(1.5, 4.);
                #[cfg(feature = "npc_limbs")]
                if let Ok(def) = torso.try_to::<VarDictionary>()
                    && super::cuts::draw(owner, &key, &def, force, false).is_some()
                {
                    break;
                }
                owner.call("sever_limb", vslice![key, torso, force]);
                break;
            }
            base = script.get_base_script();
        }
    }
    view.clone().bind_mut().die(reaction, push, seed, from, yaw);
}

#[cfg(not(feature = "npc_limbs"))]
fn pool_mesh(gibs: &mut Gd<Object>) -> Gd<CylinderMesh> {
    if let Ok(mesh) = gibs.get("_pool_mesh").try_to::<Gd<CylinderMesh>>() {
        return mesh;
    }
    let mut material = StandardMaterial3D::new_gd();
    material.set_albedo(Color::from_rgb(0.28, 0., 0.02));
    material.set_roughness(0.1);
    let mut mesh = CylinderMesh::new_gd();
    mesh.set_top_radius(1.);
    mesh.set_bottom_radius(1.);
    mesh.set_height(0.004);
    mesh.set_radial_segments(10);
    mesh.set_rings(1);
    mesh.set_material(&material);
    gibs.set("_pool_mat", &material.to_variant());
    gibs.set("_pool_mesh", &mesh.to_variant());
    mesh
}

pub(super) fn trail(stock: bool, owner: &mut Gd<Node3D>, at: Vector3) {
    if !stock && (!VIEW.extends(owner) || VIEW.own(owner) & 1 != 0) {
        owner.call("_trail", vslice![at]);
        return;
    }
    #[cfg(feature = "npc_limbs")]
    {
        if let Some(tree) = owner.get_tree_or_null() {
            crate::npc_limbs::gibs::wounds::pool(tree, at, 0.2);
        }
    }
    #[cfg(not(feature = "npc_limbs"))]
    {
        if !owner.is_inside_tree() || DisplayServer::singleton().get_name() == "headless" {
            return;
        }
        thread_local! {
            static GORE:Option<Gd<Object>>=crate::zz_tick::global("GSNpcGore");
            static GIBS:Option<Gd<Object>>=crate::zz_tick::global("GSNpcGibs");
        }
        let Some(gore) = GORE.with(Clone::clone) else {
            return;
        };
        if gore
            .get("level")
            .to::<i64>()
            .min(gore.get("view_cap").to::<i64>())
            < 2
        {
            return;
        }
        let Some(mut gibs) = GIBS.with(Clone::clone) else {
            return;
        };
        let mut tree = owner.get_tree();
        let Some(mut parent) = tree
            .get_current_scene()
            .or_else(|| crate::tree_root::of(&tree).map(|root| root.upcast()))
        else {
            return;
        };
        let limit = gore.get("max_wounds").to::<i64>();
        if limit > 0 {
            let live = tree.get_nodes_in_group("gs_npc_wounds");
            let remove = live.len().saturating_sub(limit as usize - 1);
            for mut old in live.iter_shared().take(remove) {
                if let Some(mut host) = old.get_parent() {
                    host.remove_child(&old);
                }
                old.queue_free();
            }
        }
        let mut pool = MeshInstance3D::new_alloc();
        pool.set_mesh(&pool_mesh(&mut gibs));
        pool.add_to_group("gs_npc_wounds");
        pool.set_scale(Vector3::new(0.2, 1., 0.16));
        pool.set_rotation(Vector3::new(
            0.,
            godot::global::randf() as f32 * std::f32::consts::TAU,
            0.,
        ));
        pool.set_position(at + Vector3::UP * 0.012);
        pool.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        parent.add_child(&pool);
        tree.create_timer(25.)
            .connect("timeout", &pool.callable("queue_free"));
    }
}

#[godot_api(secondary)]
impl GSSimZombieView {
    #[func]
    fn fire(owner: Gd<Node3D>) -> Gd<CpuParticles3D> {
        make_fire(&owner)
    }

    #[func]
    fn draw_flags(mut owner: Gd<Node3D>, bits: i64) {
        let _entered = crate::stock::entered(&owner, "_draw_flags");
        flags(true, &mut owner, bits)
    }
    #[func]
    fn trail(mut owner: Gd<Node3D>, at: Vector3) {
        let _entered = crate::stock::entered(&owner, "_trail");
        trail(true, &mut owner, at)
    }
    #[func]
    fn fall_event(mut owner: Gd<Node3D>, reaction: StringName, push: Vector3, seed: i64) {
        let _entered = crate::stock::entered(&owner, "die");
        if let Ok(view) = owner.get("_core").try_to::<Gd<Self>>() {
            fall(true, &mut owner, &view, reaction, push, seed);
        }
    }
}
