//! A menu preview shares one MSAA viewport across a warm run. The frame after
//! a draw reads the image before the next model goes on the stage.
use godot::builtin::math::ApproxEq;
use super::{GSSimRigHooks, Model, Obj, TABLE, pending, script};
use crate::gs_weapon::model_cache;
use godot::classes::{
    Camera3D, DirectionalLight3D, DisplayServer, Environment, ImageTexture, SubViewport, Texture2D,
    Time, WorldEnvironment,
};
use godot::prelude::*;

type Port = Gd<SubViewport>;
type Preview = Gd<Node>;

pub(super) fn table() -> VarDictionary {
    let Some(mut art) = script(TABLE) else {
        return VarDictionary::new();
    };
    let rows = art.get("_table").to::<VarDictionary>();
    if rows.is_empty() || art.get("_built_pending").booleanize() && !pending() {
        return art.call("table", &[]).to();
    }
    rows
}

pub(super) fn path_of(rows: &VarDictionary, id: &StringName) -> Option<Obj> {
    let art = rows.get(id)?.try_to::<Obj>().ok()?;
    (!art.get("model_path").to::<GString>().is_empty()).then_some(art)
}

fn stale(preview: &mut Preview) {
    if preview.get("_cached_pending").booleanize() && !pending() {
        preview.get("_textures").to::<VarDictionary>().clear();
        preview.set("_cached_pending", &false.to_variant());
    }
}

fn port(preview: &mut Preview) -> Port {
    let mut port = SubViewport::new_alloc();
    port.set_size(preview.get("size").to());
    port.set_transparent_background(true);
    port.set("own_world_3d", &true.to_variant());
    port.set("msaa_3d", &preview.get("msaa"));
    // SubViewport.UPDATE_ONCE.
    port.set("render_target_update_mode", &1i64.to_variant());
    let mut env = Environment::new_gd();
    env.set("ambient_light_source", &2i64.to_variant());
    env.set_ambient_light_color(Color::from_rgb(0.7, 0.7, 0.75));
    let mut world = WorldEnvironment::new_alloc();
    world.set_environment(&env);
    port.add_child(&world);
    let mut sun = DirectionalLight3D::new_alloc();
    sun.set_rotation_degrees(Vector3::new(-35., -30., 0.));
    port.add_child(&sun);
    preview.add_child(&port);
    let count = preview.get("_ports_made").to::<i64>();
    preview.set("_ports_made", &(count + 1).to_variant());
    port
}

fn camera(port: &mut Port) -> Gd<Camera3D> {
    let mut camera = Camera3D::new_alloc();
    // Orthographic, preserving the horizontal extent.
    camera.set("projection", &1i64.to_variant());
    camera.set("keep_aspect", &0i64.to_variant());
    camera.set_position(Vector3::new(0., 0., 10.));
    port.add_child(&camera);
    camera.set_current(true);
    camera
}

fn frame(preview: &Preview, art: &Obj, model: &mut Model, camera: &mut Gd<Camera3D>) {
    let forward = art
        .get("model_forward")
        .to::<Vector3>()
        .normalized_or_zero();
    if forward.approx_eq(&Vector3::LEFT) {
        model.set_basis(Basis::from_axis_angle(Vector3::UP, std::f32::consts::PI));
    } else if forward != Vector3::ZERO && !forward.approx_eq(&Vector3::RIGHT) {
        let turn = Quaternion::from_rotation_arc(forward, Vector3::RIGHT);
        model.set_basis(Basis::from_quaternion(turn));
    }
    let bounds = model_cache::bounds(&art.get("model_path"), false);
    let box_ = Transform3D::new(model.get_basis(), Vector3::ZERO) * bounds;
    model.set_position(-box_.center());
    let size = preview.get("size").to::<Vector2i>();
    let width = box_
        .size
        .x
        .max(box_.size.y * size.x as f32 / size.y.max(1) as f32);
    camera.set_size(width * 1.08);
}

fn texture(preview: &mut Preview, id: &StringName) -> Option<Gd<Texture2D>> {
    stale(preview);
    let mut cache = preview.get("_textures").to::<VarDictionary>();
    if let Some(texture) = cache.get(id) {
        return texture.try_to().ok();
    }
    let made = path_of(&table(), id).and_then(|art| {
        let mut model = model_cache::instance(&art.get("model_path"), false)?;
        let mut port = port(preview);
        port.add_child(&model);
        let mut camera = camera(&mut port);
        frame(preview, &art, &mut model, &mut camera);
        port.get_texture().map(Gd::upcast::<Texture2D>)
    });
    cache.set(id, &made.to_variant());
    if pending() {
        preview.set("_cached_pending", &true.to_variant());
    }
    made
}

fn stage(preview: &mut Preview, art: &Obj, id: &StringName) -> bool {
    let Some(mut model) = model_cache::instance(&art.get("model_path"), false) else {
        return false;
    };
    let (mut port, mut camera) = if let (Ok(port), Ok(camera)) = (
        preview.get("_port").try_to::<Port>(),
        preview.get("_camera").try_to::<Gd<Camera3D>>(),
    ) {
        (port, camera)
    } else {
        let mut port = port(preview);
        let camera = camera(&mut port);
        preview.set("_port", &port.to_variant());
        preview.set("_camera", &camera.to_variant());
        (port, camera)
    };
    preview.set("_model", &model.to_variant());
    port.add_child(&model);
    frame(preview, art, &mut model, &mut camera);
    port.set("render_target_update_mode", &1i64.to_variant());
    preview.set("_rendering", &id.to_variant());
    true
}

fn harvest(preview: &mut Preview, cache: &mut VarDictionary, id: &StringName) {
    let mut port = preview.get("_port").try_to::<Port>().ok();
    let image = port
        .as_mut()
        .and_then(|port| port.get_texture())
        .and_then(|texture| texture.get_image());
    if !cache.contains_key(id) {
        let texture = image
            .filter(|image| !image.is_empty())
            .and_then(|image| ImageTexture::create_from_image(&image));
        cache.set(id, &texture.to_variant());
    }
    if let Ok(mut model) = preview.get("_model").try_to::<Model>() {
        if let Some(mut port) = port {
            port.remove_child(&model);
        }
        model.queue_free();
        preview.set("_model", &Variant::nil());
    }
    preview.set("_rendering", &StringName::default().to_variant());
}

fn tick(preview: &mut Preview, callback: &Callable) {
    let mut cache = preview.get("_textures").to::<VarDictionary>();
    let mut queue = preview.get("_queue").to::<VarArray>();
    let rendering = preview.get("_rendering").to::<StringName>();
    if !rendering.is_empty() {
        harvest(preview, &mut cache, &rendering);
    }
    let rows = table();
    while let Some(next) = queue.pop_front() {
        let id = next.to::<StringName>();
        if cache.contains_key(&id) {
            continue;
        }
        if let Some(art) = path_of(&rows, &id) {
            if DisplayServer::singleton().get_name().to_string() == "headless" {
                texture(preview, &id);
                break;
            }
            if stage(preview, &art, &id) {
                return;
            }
        }
        cache.set(&id, &Variant::nil());
    }
    if !queue.is_empty() {
        return;
    }
    if let Some(mut tree) = preview.get_tree_or_null()
        && tree.is_connected("process_frame", callback)
    {
        tree.disconnect("process_frame", callback);
    }
    if let Ok(mut port) = preview.get("_port").try_to::<Port>() {
        port.queue_free();
        preview.set("_port", &Variant::nil());
        preview.set("_camera", &Variant::nil());
    }
    preview.emit_signal("warmed", &[]);
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn aw_preview_texture(mut preview: Preview, id: StringName) -> Option<Gd<Texture2D>> {
        texture(&mut preview, &id)
    }

    #[func(gd_self)]
    fn aw_preview_warm(this: Gd<Self>, mut preview: Preview, ids: VarArray) {
        stale(&mut preview);
        let ids = if ids.is_empty() {
            table().keys_array()
        } else {
            ids
        };
        let cache = preview.get("_textures").to::<VarDictionary>();
        let mut queue = preview.get("_queue").to::<VarArray>();
        for value in ids.iter_shared() {
            let id = StringName::from(&value.stringify());
            if !cache.contains_key(&id) && !queue.contains(&id.to_variant()) {
                queue.push(&id.to_variant());
            }
        }
        if queue.is_empty() && preview.get("_rendering").to::<StringName>().is_empty() {
            preview.emit_signal("warmed", &[]);
            return;
        }
        let callback = this.callable("aw_preview_tick").bindv(&varray![&preview]);
        if let Some(mut tree) = preview.get_tree_or_null()
            && !tree.is_connected("process_frame", &callback)
        {
            tree.connect("process_frame", &callback);
        }
    }

    #[func(gd_self)]
    fn aw_preview_tick(this: Gd<Self>, mut preview: Preview) {
        let began = Time::singleton().get_ticks_usec();
        let callback = this.callable("aw_preview_tick").bindv(&varray![&preview]);
        tick(&mut preview, &callback);
        if preview.is_instance_valid() {
            let elapsed = (Time::singleton().get_ticks_usec() - began) as i64;
            let total = preview.get("_warm_usec").to::<i64>() + elapsed;
            preview.set("_warm_usec", &total.to_variant());
        }
    }
}
