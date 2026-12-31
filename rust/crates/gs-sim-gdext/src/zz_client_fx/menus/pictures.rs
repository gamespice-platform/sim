//! Menu art uses one viewport at a time. The pending texture stays shared
//! with its consumer while the model loads and the viewport draws.
use super::GSSimZzPicturesNode;
use crate::gs_weapon::{model_cache, zee};
use godot::classes::{
    Camera3D, DirectionalLight3D, DisplayServer, Engine, Environment, Image, ImageTexture, Node,
    ProceduralSkyMaterial, ResourceLoader, SceneTree, Script, Sky, SubViewport,
    camera_3d::ProjectionType,
    environment::{AmbientSource, BgMode, ReflectionSource, ToneMapper},
    image::Format,
    light_3d::Param,
    sky::RadianceSize,
    sub_viewport::UpdateMode,
    viewport::Msaa,
};
use godot::prelude::*;

const SIZE: Vector2i = Vector2i::new(640, 360);
const PICTURES: &str = "res://game/zz_weapon_pictures.gd";

fn art(id: &StringName) -> Option<Gd<Object>> {
    zee::table()?.get(id)?.try_to().ok()
}

fn wake(script: &mut Gd<Script>) -> Option<()> {
    let mut worker = script
        .get("_worker")
        .try_to::<Gd<Node>>()
        .ok()
        .filter(Gd::is_instance_valid);
    if worker.is_none() {
        let made = script.call("new", &[]).try_to::<Gd<Node>>().ok()?;
        let tree = Engine::singleton()
            .get_main_loop()?
            .try_cast::<SceneTree>()
            .ok()?;
        let mut root = tree.get_root()?;
        root.call_deferred("add_child", vslice![made]);
        script.set("_worker", &made.to_variant());
        worker = Some(made);
    }
    worker?.set_process(true);
    Some(())
}

pub(crate) fn texture(id: &StringName) -> Option<Gd<ImageTexture>> {
    if id.is_empty() || DisplayServer::singleton().get_name() == "headless" {
        return None;
    }
    let mut script = godot::tools::try_load::<Script>(PICTURES).ok()?;
    let mut textures = script.get("_textures").to::<VarDictionary>();
    let texture = if let Some(made) = textures.get(id) {
        made.try_to::<Gd<ImageTexture>>().ok()?
    } else {
        if art(id)?.get("model_path").stringify().is_empty() {
            return None;
        }
        let image = Image::create_empty(SIZE.x, SIZE.y, false, Format::RGBA8)?;
        let made = ImageTexture::create_from_image(&image)?;
        textures.set(id, &made);
        made
    };
    let done = script.get("_done").to::<VarDictionary>();
    let mut queue = script.get("_queue").to::<Array<StringName>>();
    if !done.contains_key(id) && !queue.contains(id) {
        queue.push(id);
        wake(&mut script)?;
    }
    Some(texture)
}

fn finish(worker: &mut Gd<Node>, settled: bool) {
    if settled && let Some(script) = worker.get_script() {
        script
            .get("_done")
            .to::<VarDictionary>()
            .set(worker.get("_id"), true);
    }
    worker.set("_held", &Variant::nil());
    worker.set("_id", &StringName::new().to_variant());
}

pub(super) fn request(worker: &mut Gd<Node>) {
    let id = worker.get("_id").to::<StringName>();
    let (Some(art), Some(cache)) = (art(&id), model_cache::class(true)) else {
        return;
    };
    let path = model_cache::locate(&cache, &art.get("model_path").stringify().to_string(), true);
    let mut loader = ResourceLoader::singleton();
    if loader.exists(&path) && loader.load_threaded_request(&path) == godot::global::Error::OK {
        worker.set("_loading", &path.to_variant());
    }
}

fn studio(script: &mut Gd<Script>) -> Gd<Environment> {
    if let Ok(env) = script.get("_environment").try_to::<Gd<Environment>>() {
        return env;
    }
    let mut env = Environment::new_gd();
    env.set_background(BgMode::CLEAR_COLOR);
    env.set_ambient_source(AmbientSource::COLOR);
    env.set_ambient_light_color(Color::from_rgb(0.75, 0.8, 0.9));
    env.set_ambient_light_energy(0.7);
    let mut sky = Sky::new_gd();
    sky.set_material(&ProceduralSkyMaterial::new_gd());
    sky.set_radiance_size(RadianceSize::SIZE_64);
    env.set_sky(&sky);
    env.set_reflection_source(ReflectionSource::SKY);
    env.set_tonemapper(ToneMapper::FILMIC);
    script.set("_environment", &env.to_variant());
    env
}

fn model(id: &StringName) -> Option<(Gd<godot::classes::Node3D>, Aabb)> {
    let mut art = art(id)?;
    let path = art.get("model_path");
    let mut model = model_cache::instance(&path, true)?;
    #[cfg(feature = "world_hold")]
    let turn = if !crate::zz_own::says_again(&art, &["orientation"]) {
        crate::weapon_fx::aim::orientation(art.get("model_forward").to())
    } else {
        art.call("orientation", &[]).to::<Basis>()
    };
    #[cfg(not(feature = "world_hold"))]
    let turn = art.call("orientation", &[]).to::<Basis>();
    let bounds = Transform3D::new(turn, Vector3::ZERO) * model_cache::bounds(&path, true);
    model.set_transform(Transform3D::new(turn, -bounds.center()));
    Some((model, bounds))
}

pub(super) fn build(worker: &mut Gd<Node>) {
    let id = worker.get("_id").to::<StringName>();
    let Some((model, bounds)) = model(&id) else {
        #[cfg(feature = "motor")]
        let pending = crate::fc_tick::global("GSCloudAddonSet")
            .is_some_and(|mut cloud| cloud.call("late_pending", &[]).booleanize());
        #[cfg(not(feature = "motor"))]
        let pending = false;
        finish(worker, !pending);
        return;
    };
    let Some(mut script) = worker.get_script() else {
        model.free();
        finish(worker, false);
        return;
    };
    let mut view = SubViewport::new_alloc();
    view.set_size(SIZE);
    view.set_transparent_background(true);
    view.set_use_own_world_3d(true);
    view.set_msaa_3d(Msaa::MSAA_4X);
    view.set_update_mode(UpdateMode::ONCE);
    view.add_child(&model);
    worker.add_child(&view);
    worker.set("_view", &view.to_variant());

    let mut camera = Camera3D::new_alloc();
    camera.set_environment(&studio(&mut script));
    camera.set_projection(ProjectionType::ORTHOGONAL);
    camera.set_size(
        (bounds
            .size
            .y
            .max(bounds.size.z * SIZE.y as f32 / SIZE.x as f32)
            * 1.1)
            .max(0.05),
    );
    camera.set_near(0.01);
    camera.set_far((bounds.size.length() * 4.).max(10.));
    view.add_child(&camera);
    camera.set_position(Vector3::new((bounds.size.length() * 2.).max(2.), 0., 0.));
    camera.set_rotation(Vector3::new(0., std::f32::consts::FRAC_PI_2, 0.));
    for (pitch, yaw, energy) in [(-35., 55., 1.4), (-10., 120., 0.5), (-40., -110., 1.1)] {
        let mut light = DirectionalLight3D::new_alloc();
        light.set_param(Param::ENERGY, energy);
        light.set_rotation_degrees(Vector3::new(pitch, yaw, 0.));
        view.add_child(&light);
    }
    worker.set("_wait", &2i64.to_variant());
}

pub(super) fn take(worker: &mut Gd<Node>) {
    let Ok(mut view) = worker.get("_view").try_to::<Gd<SubViewport>>() else {
        return;
    };
    if let Some(mut image) = view.get_texture().and_then(|texture| texture.get_image())
        && !image.is_empty()
        && let Some(script) = worker.get_script()
        && let Some(value) = script
            .get("_textures")
            .to::<VarDictionary>()
            .get(worker.get("_id"))
        && let Ok(mut texture) = value.try_to::<Gd<ImageTexture>>()
    {
        image.generate_mipmaps();
        texture.set_image(&image);
    }
    view.queue_free();
    worker.set("_view", &Variant::nil());
    finish(worker, true);
}

#[godot_api]
impl GSSimZzPicturesNode {
    #[func]
    fn picture(id: StringName) -> Option<Gd<ImageTexture>> {
        texture(&id)
    }
}
