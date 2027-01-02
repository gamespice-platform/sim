//! A loadout picture needs one render after its model scene becomes available.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::*;
use crate::gs_weapon::model_cache;
use godot::builtin::math::ApproxEq;
use godot::classes::{
    Camera3D, DirectionalLight3D, DisplayServer, Environment, Os, RenderingServer, ResourceLoader,
    Script, WorldEnvironment, resource_loader::ThreadLoadStatus,
};
use godot::global::Error;
type Obj = Gd<Object>;
static RENDER: Stock = Stock::new(
    "fc_hud_weapon_render.gd",
    &["_model_for", "_request_model", "_art", "_build", "_studio"],
);
fn borrowed(id: &StringName) -> bool {
    let Ok(modern) = try_load::<Script>("res://addons/fc_weapons/modern/aw_modern.gd") else {
        return false;
    };
    if !modern.get("_rows").to::<AnyDictionary>().contains_key(id) {
        return false;
    }
    let Ok(art) = try_load::<Script>("res://addons/fc_weapons/aw_weapon_art.gd") else {
        return true;
    };
    !art.get_script_constant_map()
        .get("_OWN")
        .is_some_and(|v| v.to::<VarDictionary>().contains_key(id))
}
fn art(renders: &mut Obj, id: &StringName) -> Option<Obj> {
    if RENDER.own(renders) & 4 != 0 {
        return renders.call("_art", vslice![*id]).try_to().ok();
    }
    if id.is_empty() || DisplayServer::singleton().get_name() == "headless" || borrowed(id) {
        return None;
    }
    crate::gs_weapon::aw_build::preview_art(id)
}
pub(super) fn path(renders: &mut Obj, id: &StringName) -> Variant {
    if RENDER.own(renders) & 1 != 0 {
        return renders.call("_model_for", vslice![*id]);
    }
    art(renders, id).map_or_else(|| "".to_variant(), |art| art.get("model_path"))
}
fn reading(path: &GString) -> bool {
    let Some(cache) = model_cache::class(false) else {
        return false;
    };
    if cache
        .get("_scenes")
        .to::<VarDictionary>()
        .contains_key(path)
    {
        return false;
    }
    let mut reading = cache.get("_reading").to::<VarDictionary>();
    let mut loader = ResourceLoader::singleton();
    let actual = if let Some(actual) = reading.get(path) {
        actual.stringify()
    } else {
        let os = Os::singleton();
        if os.has_feature("web")
            && (!os.has_feature("threads")
                || !os
                    .get_cmdline_user_args()
                    .as_slice()
                    .iter()
                    .any(|arg| *arg == "--web_loader_threads=1"))
        {
            return false;
        }
        let actual = model_cache::locate(&cache, &path.to_string(), false);
        if !loader.exists(&actual)
            || !model_cache::imported(&actual, false)
            || crate::threaded_load::request(&mut loader, &actual, "") != Error::OK
        {
            return false;
        }
        reading.set(path, actual.as_str());
        GString::from(&actual)
    };
    let status = crate::threaded_load::status(&mut loader, &actual);
    if status == ThreadLoadStatus::INVALID_RESOURCE {
        reading.remove(path);
    }
    status == ThreadLoadStatus::IN_PROGRESS
}
fn studio() -> Gd<SubViewport> {
    let mut port = SubViewport::new_alloc();
    port.set_size(Vector2i::new(384, 160));
    port.set_transparent_background(true);
    port.set("own_world_3d", &true.to_variant());
    port.set("positional_shadow_atlas_size", &0i64.to_variant());
    let compatibility = RenderingServer::singleton()
        .call("get_current_rendering_method", &[])
        .stringify()
        == "gl_compatibility";
    let msaa = if Os::singleton().has_feature("web") || compatibility {
        0i64
    } else {
        2
    };
    port.set("msaa_3d", &msaa.to_variant());
    port.set("render_target_update_mode", &1i64.to_variant());
    let mut environment = Environment::new_gd();
    environment.set("background_mode", &1i64.to_variant());
    environment.set("ambient_light_source", &2i64.to_variant());
    environment.set_ambient_light_color(Color::from_rgb(0.85, 0.89, 0.98));
    environment.set("ambient_light_energy", &0.8f64.to_variant());
    let mut holder = WorldEnvironment::new_alloc();
    holder.set_environment(&environment);
    port.add_child(&holder);
    let mut sun = DirectionalLight3D::new_alloc();
    sun.set_rotation_degrees(Vector3::new(-40., -30., 0.));
    sun.set("light_energy", &1.6f64.to_variant());
    port.add_child(&sun);
    port
}
fn build(renders: &mut Obj, art: &Obj) {
    let frame = Engine::singleton().get_process_frames() as i64;
    let path = art.get("model_path").to::<GString>();
    if renders.get("_built_frame").to::<i64>() == frame || reading(&path) {
        return;
    }
    renders.set("_built_frame", &frame.to_variant());
    let views = renders.get("_views").to::<AnyDictionary>();
    let Some(mut model) = model_cache::instance(&path.to_variant(), false) else {
        views
            .to_variant()
            .call("set", vslice![path, Variant::nil()]);
        return;
    };
    let mut view = if RENDER.own(renders) & 16 != 0 {
        renders.call("_studio", &[]).to::<Gd<SubViewport>>()
    } else {
        studio()
    };
    let forward = art
        .get("model_forward")
        .to::<Vector3>()
        .normalized_or_zero();
    let turn = if forward.approx_eq(&Vector3::LEFT) {
        Basis::from_axis_angle(Vector3::UP, std::f32::consts::PI)
    } else if forward == Vector3::ZERO || forward.approx_eq(&Vector3::RIGHT) {
        Basis::IDENTITY
    } else {
        Basis::from_quaternion(Quaternion::from_rotation_arc(forward, Vector3::RIGHT))
    };
    let bounds =
        Transform3D::new(turn, Vector3::ZERO) * model_cache::bounds(&path.to_variant(), false);
    model.set_basis(turn);
    model.set_position(-bounds.center());
    model.set_process_mode(godot::classes::node::ProcessMode::DISABLED);
    view.add_child(&model);
    let mut camera = Camera3D::new_alloc();
    camera.set("projection", &1i64.to_variant());
    camera.set("keep_aspect", &0i64.to_variant());
    camera.set_position(Vector3::new(0., 0., 10.));
    camera.set_size(bounds.size.x.max(bounds.size.y * 2.4) * 1.04);
    view.add_child(&camera);
    renders.clone().cast::<Node>().add_child(&view);
    camera.set_current(true);
    views.to_variant().call("set", vslice![path, view]);
    renders.get("_built_at").call("set", vslice![path, frame]);
}
pub(super) fn request(renders: &mut Obj, id: &StringName) {
    if RENDER.own(renders) & 2 != 0 {
        renders.call("_request_model", vslice![*id]);
        return;
    }
    let Some(art) = art(renders, id) else {
        return;
    };
    if renders
        .get("_views")
        .to::<AnyDictionary>()
        .contains_key(&art.get("model_path"))
    {
        return;
    }
    if RENDER.own(renders) & 8 != 0 {
        renders.call("_build", vslice![art]);
    } else {
        build(renders, &art);
    }
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimFcWeaponRender {
    base: Base<Node>,
}
#[godot_api]
impl GSSimFcWeaponRender {
    #[func(gd_self)]
    fn _model_for(this: Gd<Self>, id: StringName) -> GString {
        let _entered = crate::stock::entered(&this, "_model_for");
        path(&mut this.upcast(), &id).to()
    }
    #[func(gd_self)]
    fn _request_model(this: Gd<Self>, id: StringName) {
        let _entered = crate::stock::entered(&this, "_request_model");
        request(&mut this.upcast(), &id);
    }
}
