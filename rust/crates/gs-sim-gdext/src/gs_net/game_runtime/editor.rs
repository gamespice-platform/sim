//! Editor viewport, free camera and one-at-a-time prop thumbnails.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::stock::Stock;
use godot::builtin::math::ApproxEq;
use godot::classes::object::ConnectFlags;
use godot::classes::{
    Camera2D, Camera3D, DisplayServer, INode, ISubViewport, ImageTexture, MeshInstance3D, Node,
    Node3D, RenderingServer, SubViewport, image::Format, sub_viewport::UpdateMode,
};
use godot::prelude::*;
mod gizmo;
mod model;
mod shell;
type Obj = Gd<Object>;
fn field(host: &Obj, key: &str) -> Option<Obj> {
    host.get(key).try_to().ok()
}
fn flag(host: &Obj, key: &str) -> bool {
    host.get(key).booleanize()
}
fn camera(host: &Obj) -> Option<Gd<Camera3D>> {
    host.get("camera").try_to().ok()
}
fn follow(host: &Obj) {
    let (Some(mut cam), Ok(get)) = (camera(host), host.get("camera2d_fn").try_to::<Callable>())
    else {
        return;
    };
    if !get.is_valid() {
        return;
    }
    let Ok(view) = get.call(&[]).try_to::<Gd<Camera2D>>() else {
        return;
    };
    let Some(viewport) = host.clone().cast::<Node>().get_viewport() else {
        return;
    };
    let pos = view.get_screen_center_position();
    let zoom = view.get_zoom().y.max(0.0001);
    cam.set_position(Vector3::new(pos.x, -pos.y, 50.));
    cam.set_size((viewport.get_visible_rect().size.y / zoom).max(0.001));
}
fn fit(host: &Obj) {
    let (Some(cam), Ok(markers)) = (camera(host), host.get("gizmo_host").try_to::<Gd<Node3D>>())
    else {
        return;
    };
    let scale = Vector3::ONE * (cam.get_size() / 30.).max(1.);
    for child in markers.get_children().iter_shared() {
        if let Ok(mut node) = child.try_cast::<Node3D>()
            && !node.get_scale().approx_eq(&scale)
        {
            node.set_scale(scale);
        }
    }
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimMapEditPlane {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimMapEditPlane {
    fn process(&mut self, _delta: f64) {
        static PLANE: Stock = Stock::new("gs_game_map_edit_plane.gd", &["follow", "fit_gizmos"]);
        let mut host = self.to_gd().upcast::<Object>();
        let hooks = PLANE.own(&host);
        if hooks & 1 == 0 {
            follow(&host);
        } else {
            host.call("follow", &[]);
        }
        if hooks & 2 == 0 {
            fit(&host);
        } else {
            host.call("fit_gizmos", &[]);
        }
    }
}
#[godot_api]
impl GSSimMapEditPlane {
    #[func(gd_self)]
    fn follow(this: Gd<Self>) {
        follow(&this.upcast());
    }
    #[func(gd_self)]
    fn fit_gizmos(this: Gd<Self>) {
        fit(&this.upcast());
    }
}
fn bounds(node: &Gd<Node>, at: Transform3D) -> Aabb {
    let mut out = node
        .clone()
        .try_cast::<MeshInstance3D>()
        .ok()
        .and_then(|mi| mi.get_mesh())
        .map_or(Aabb::default(), |mesh| at * mesh.get_aabb());
    for child in node.get_children().iter_shared() {
        let xf = child
            .clone()
            .try_cast::<Node3D>()
            .map_or(at, |node| at * node.get_transform());
        let part = bounds(&child, xf);
        if part.has_surface() {
            out = if out.has_surface() {
                out.merge(part)
            } else {
                part
            };
        }
    }
    out
}
fn render(node: &mut Gd<SubViewport>, prop: GString) {
    let host = node.clone().upcast::<Object>();
    let Some(model) = super::props::instantiate(&host, &prop) else {
        return;
    };
    let Ok(mut camera) = host.get("_camera").try_to::<Gd<Camera3D>>() else {
        model.free();
        return;
    };
    node.set("_busy", &true.to_variant());
    node.add_child(&model);
    let box_ = bounds(&model.clone().upcast(), model.get_transform());
    let reach = box_.size.length().max(0.05);
    let centre = box_.position + box_.size * 0.5;
    camera.set_size(reach * 1.05);
    camera.set_far(reach * 8.);
    camera.set_position(centre + Vector3::new(0.7, 0.6, 1.).normalized() * reach * 2.);
    camera.look_at(centre);
    node.set_update_mode(UpdateMode::ONCE);
    let next = node.callable("_finish_icon").bindv(&varray![&prop, &model]);
    RenderingServer::singleton().connect_flags("frame_post_draw", &next, ConnectFlags::ONE_SHOT);
}
#[derive(GodotClass)]
#[class(base=SubViewport,init)]
pub struct GSSimMapEditThumbs {
    base: Base<SubViewport>,
}
#[godot_api]
impl ISubViewport for GSSimMapEditThumbs {
    fn process(&mut self, _delta: f64) {
        let mut node = self.to_gd().upcast::<SubViewport>();
        let host = node.clone().upcast::<Object>();
        if flag(&host, "_busy")
            || !flag(&host, "_running")
            || host.get("_camera").is_nil()
            || DisplayServer::singleton().get_name() == "headless"
        {
            return;
        }
        let queue = host.get("_queue");
        if queue.call("is_empty", &[]).booleanize() {
            return;
        }
        let id = queue.call("pop_front", &[]).to::<GString>();
        render(&mut node, id);
    }
}
#[godot_api]
impl GSSimMapEditThumbs {
    #[func]
    fn bounds(node: Gd<Node>, at: Transform3D) -> Aabb {
        bounds(&node, at)
    }
    #[func(gd_self)]
    fn _render(this: Gd<Self>, prop: GString) {
        render(&mut this.upcast(), prop);
    }
    #[func(gd_self)]
    fn _finish_icon(this: Gd<Self>, prop: GString, model: Gd<Node3D>) {
        let mut node = this.upcast::<SubViewport>();
        if let Some(mut image) = node.get_texture().and_then(|texture| texture.get_image())
            && !image.is_empty()
            && let Some(mut icon) = node
                .get("_icons")
                .to::<godot::builtin::AnyDictionary>()
                .get(&prop)
                .and_then(|v| v.try_to::<Gd<ImageTexture>>().ok())
        {
            image.convert(Format::RGBA8);
            icon.set_image(&image);
        }
        if model.is_instance_valid() {
            node.remove_child(&model);
            model.free();
        }
        node.set("_busy", &false.to_variant());
    }
}
