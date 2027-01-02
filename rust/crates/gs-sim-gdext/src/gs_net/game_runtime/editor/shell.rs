//! Map edit input and the throttled hover path.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::model;
use super::{Obj, camera, field, flag, gizmo};
use crate::stock::Stock;
use godot::classes::{
    Control, IControl, INode, INode3D, Input, InputEvent, InputEventKey, InputEventMouseButton,
    InputEventMouseMotion, Node, Node3D, Os, Time, input::MouseMode,
};
use godot::global::{Key, MouseButton};
use godot::prelude::*;
static SHELL: Stock = Stock::new(
    "gs_game_map_edit_shell.gd",
    &[
        "_hover",
        "_move_fly",
        "turn_fly",
        "_hit",
        "_shape_of",
        "drag_to",
    ],
);
fn num(host: &Obj, key: &str) -> i64 {
    host.get(key).try_to().unwrap_or_default()
}
fn move_fly(host: &Obj, delta: f64) {
    let input = Input::singleton();
    if input.is_key_pressed(Key::CTRL) || input.is_key_pressed(Key::META) {
        return;
    }
    let Ok(mut cam) = host.get("_fly").try_to::<Gd<godot::classes::Camera3D>>() else {
        return;
    };
    let held = |key| {
        if input.is_physical_key_pressed(key) {
            1.
        } else {
            0.
        }
    };
    let horizontal = Vector3::new(held(Key::D) - held(Key::A), 0., held(Key::S) - held(Key::W));
    let movement = cam.get_global_transform().basis * horizontal
        + Vector3::UP * (held(Key::SPACE) - held(Key::C));
    if movement.length_squared() > 0. {
        let speed = if input.is_key_pressed(Key::SHIFT) {
            24.
        } else {
            8.
        };
        let global_position =
            cam.get_global_position() + movement.normalized() * (speed * delta as f32);
        cam.set_global_position(global_position);
    }
}
fn turn(host: &Obj, by: Vector2) {
    let Ok(mut cam) = host.get("_fly").try_to::<Gd<godot::classes::Camera3D>>() else {
        return;
    };
    let angles = cam.get_global_rotation();
    cam.set_global_rotation(Vector3::new(
        (angles.x - by.y * 0.0025).clamp(-1.55, 1.55),
        angles.y - by.x * 0.0025,
        0.,
    ));
}
fn hit(host: &Obj, ray: &Array<Vector3>) -> VarDictionary {
    if SHELL.own(host) & 8 != 0 {
        return host.clone().call("_hit", vslice![*ray]).to();
    }
    if let Ok(get) = host.get("ray_fn").try_to::<Callable>()
        && get.is_valid()
    {
        return get
            .call(vslice![ray.at(0), ray.at(1)])
            .try_to()
            .unwrap_or_default();
    }
    VarDictionary::new()
}
fn hover(host: &mut Obj, at: Vector2, ray: Array<Vector3>) {
    let now = Time::singleton().get_ticks_msec() as i64;
    if now - num(host, "_hovered_at") < 50 || ray.len() < 2 {
        return;
    }
    let (Some(mut gizmo), Some(mut model)) = (field(host, "gizmo"), field(host, "model")) else {
        return;
    };
    host.set("_hovered_at", &now.to_variant());
    let brush = model.get("brush").to::<GString>();
    let hot = if brush.is_empty() {
        gizmo::handle(&gizmo, at)
    } else {
        GString::new()
    };
    gizmo.set("hot", &hot.to_variant());
    let mut shape = VarDictionary::new();
    let mut label = GString::new();
    let corner = host.get("_corner");
    if !corner.is_nil() || !brush.is_empty() {
        if let Some(pos) = hit(host, &ray).get("position") {
            if !corner.is_nil() {
                let box_ = model::area(&mut model, corner.to(), pos.to());
                let base = Vector3::new(-box_.size.x * 0.5, 0., -box_.size.z * 0.5);
                shape = vdict! {"pos"=>box_.position,"yaw"=>0.,"box"=>Aabb::new(base,box_.size),"size"=>Vector3::ZERO};
                label = model::area_label(&mut model, box_);
            } else {
                let ground = model::ground(&mut model, pos.to());
                shape = vdict! {"pos"=>ground,"yaw"=>0.,"box"=>Aabb::new(Vector3::new(-0.4,0.,-0.4),Vector3::new(0.8,1.8,0.8)),"size"=>Vector3::ZERO};
                label = brush;
            }
        }
    } else if hot.is_empty() {
        let under = model::under(&mut model, ray.at(0), ray.at(1));
        if !under.is_empty() {
            shape = if SHELL.own(host) & 16 != 0 {
                host.call("_shape_of", vslice![under]).to()
            } else {
                model::shape(&model, &under)
            };
            label = model::label(&mut model, &under);
        }
    }
    gizmo.set("hover_shape", &shape.to_variant());
    gizmo.set("hover_text", &label.to_variant());
    gizmo.cast::<Control>().queue_redraw();
}
fn frame(host: &mut Obj, delta: f64) {
    let hooks = SHELL.own(host);
    if flag(host, "looking") {
        if flag(host, "flying") {
            if hooks & 2 == 0 {
                move_fly(host, delta);
            } else {
                host.call("_move_fly", vslice![delta]);
            }
        }
        if Os::singleton().has_feature("web")
            && Input::singleton().get_mouse_mode() != MouseMode::CAPTURED
            && Time::singleton().get_ticks_msec() as i64 - num(host, "_looking_since") > 500
        {
            host.call("set_looking", vslice![false]);
        }
    }
    let looking = flag(host, "looking");
    if !looking && host.get("_corner").is_nil() {
        return;
    }
    let Some(gizmo) = field(host, "gizmo").filter(gizmo::ready) else {
        return;
    };
    let at = if looking {
        host.get("size").to::<Vector2>() * 0.5
    } else {
        host.get("_cursor").to()
    };
    let ray = gizmo::ray(&gizmo, at);
    if hooks & 1 == 0 {
        hover(host, at, ray);
    } else {
        host.call("_hover", vslice![at, ray]);
    }
}
fn key(host: &mut Obj, key: Gd<InputEventKey>) -> bool {
    if key.get_keycode() == Key::TAB {
        return true;
    }
    if !flag(host, "looking") {
        return false;
    }
    let code = key.get_physical_keycode();
    let command = key.is_command_or_control_pressed();
    if code == Key::V && !command {
        if key.is_pressed() && !key.is_echo() {
            let set_flying = !flag(host, "flying");
            host.call("set_flying", vslice![set_flying]);
        }
        return true;
    }
    if flag(host, "flying")
        && !command
        && matches!(
            code,
            Key::W | Key::S | Key::A | Key::D | Key::SPACE | Key::C | Key::SHIFT
        )
    {
        return true;
    }
    let keycode = key.get_keycode();
    if key.is_pressed()
        && (command && matches!(keycode, Key::Z | Key::Y | Key::S)
            || matches!(
                keycode,
                Key::ESCAPE
                    | Key::DELETE
                    | Key::BACKSPACE
                    | Key::Q
                    | Key::E
                    | Key::G
                    | Key::H
                    | Key::M
            ))
    {
        return host.call("take_key", vslice![key]).booleanize();
    }
    false
}
fn mouse(host: &mut Obj, event: Gd<InputEvent>) -> bool {
    if !flag(host, "looking") {
        return false;
    }
    if let Ok(motion) = event.clone().try_cast::<InputEventMouseMotion>()
        && flag(host, "flying")
    {
        if SHELL.own(host) & 4 != 0 {
            host.call("turn_fly", vslice![motion.get_relative()]);
        } else {
            turn(host, motion.get_relative());
        }
        return true;
    }
    let Ok(button) = event.try_cast::<InputEventMouseButton>() else {
        return false;
    };
    let index = button.get_button_index();
    if !matches!(
        index,
        MouseButton::LEFT | MouseButton::RIGHT | MouseButton::WHEEL_UP | MouseButton::WHEEL_DOWN
    ) {
        return false;
    }
    if !button.is_pressed() {
        return true;
    }
    match index {
        MouseButton::LEFT => {
            host.call(
                "aim_press",
                vslice![button.is_shift_pressed() || button.is_ctrl_pressed()],
            );
        }
        MouseButton::RIGHT => {
            if Input::singleton().is_key_pressed(Key::TAB) {
                host.call("set_looking", vslice![false]);
            } else if !host.get("_corner").is_nil()
                || field(host, "model").is_some_and(|model| {
                    !model.get("brush").to::<GString>().is_empty()
                        || !model.get("selection").to::<PackedStringArray>().is_empty()
                })
            {
                host.call("_step_back", &[]);
            }
        }
        _ => {
            host.call(
                "cycle_brush",
                vslice![if index == MouseButton::WHEEL_UP {
                    -1
                } else {
                    1
                }],
            );
        }
    }
    true
}
fn gui(host: &mut Obj, event: Gd<InputEvent>) -> bool {
    if let Ok(click) = event.clone().try_cast::<InputEventMouseButton>() {
        let at = click.get_position();
        host.set("_cursor", &at.to_variant());
        if click.get_button_index() == MouseButton::LEFT
            && field(host, "gizmo").is_some_and(|g| gizmo::ready(&g))
        {
            let add = click.is_shift_pressed() || click.is_ctrl_pressed();
            host.call(
                if click.is_pressed() {
                    "press"
                } else {
                    "release"
                },
                vslice![at, add],
            );
            return true;
        }
        if click.get_button_index() == MouseButton::RIGHT
            && click.is_pressed()
            && flag(host, "frees_pointer")
        {
            if !host.get("_corner").is_nil() {
                host.call("_drop_corner", &[]);
            } else {
                host.call("set_looking", vslice![true]);
            }
            return true;
        }
    } else if let Ok(motion) = event.try_cast::<InputEventMouseMotion>()
        && field(host, "gizmo").is_some_and(|g| gizmo::ready(&g))
    {
        let at = motion.get_position();
        host.set("_cursor", &at.to_variant());
        host.call("drag_to", vslice![at]);
    }
    false
}
fn handled(node: &Gd<Node>) {
    if let Some(mut view) = node.get_viewport() {
        view.set_input_as_handled();
    }
}
#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimMapEditShell {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimMapEditShell {
    fn process(&mut self, delta: f64) {
        frame(&mut self.to_gd().upcast(), delta);
    }
    fn input(&mut self, event: Gd<InputEvent>) {
        let node = self.to_gd().upcast::<Node>();
        let mut host = node.clone().upcast::<Object>();
        let used = if let Ok(input) = event.clone().try_cast::<InputEventKey>() {
            key(&mut host, input)
        } else {
            mouse(&mut host, event)
        };
        if used {
            handled(&node);
        }
    }
    fn gui_input(&mut self, event: Gd<InputEvent>) {
        let mut control = self.to_gd().upcast::<Control>();
        if gui(&mut control.clone().upcast(), event) {
            control.accept_event();
        }
    }
    fn unhandled_key_input(&mut self, event: Gd<InputEvent>) {
        let node = self.to_gd().upcast::<Node>();
        let mut host = node.clone().upcast::<Object>();
        if let Ok(key) = event.try_cast::<InputEventKey>()
            && key.is_pressed()
            && !flag(&host, "looking")
            && host.call("take_key", vslice![key]).booleanize()
        {
            handled(&node);
        }
    }
}
#[godot_api]
impl GSSimMapEditShell {
    #[func(gd_self)]
    fn _shape_of(this: Gd<Self>, object_id: GString) -> VarDictionary {
        field(&this.upcast(), "model")
            .map_or_else(VarDictionary::new, |model| model::shape(&model, &object_id))
    }
    #[func(gd_self)]
    fn _move_fly(this: Gd<Self>, delta: f64) {
        move_fly(&this.upcast(), delta);
    }
    #[func(gd_self)]
    fn turn_fly(this: Gd<Self>, by: Vector2) {
        turn(&this.upcast(), by);
    }
    #[func(gd_self)]
    fn _hover(this: Gd<Self>, at: Vector2, ray: Array<Vector3>) {
        hover(&mut this.upcast(), at, ray);
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimMapEditMode {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimMapEditMode {
    fn input(&mut self, event: Gd<InputEvent>) {
        if !event.is_class("InputEventKey") {
            return;
        }
        let node = self.to_gd().upcast::<Node>();
        let mut host = node.clone().upcast::<Object>();
        let down = |name: &str| {
            event
                .is_action_pressed_ex(&host.get(name).to::<StringName>())
                .exact_match(true)
                .done()
        };
        let world = down("world_toggle_action");
        if !world && !down("toggle_action") {
            return;
        }
        let Some(viewport) = node.get_viewport() else {
            return;
        };
        if super::super::workbench::typing(&host, viewport.gui_get_focus_owner()) {
            return;
        }
        let result = host.call(if world { "toggle_world" } else { "toggle" }, &[]);
        if let Ok(status) = result.try_to::<Obj>()
            && !flag(&status, "ok")
        {
            let why = field(&status, "error").map_or_else(
                || GString::from("refused"),
                |err| err.get("message").stringify(),
            );
            if let Some(mut log) = field(&host, "_log_script") {
                log.call(
                    "warn",
                    vslice![
                        "game.mapedit",
                        "map editor key refused",
                        vdict! {"reason"=>&why}
                    ],
                );
            }
            host.emit_signal("refused", vslice![why]);
        }
        handled(&node);
    }
}
#[derive(GodotClass)]
#[class(base=Node3D,init)]
pub struct GSSimMapEditWorld {
    base: Base<Node3D>,
}
#[godot_api]
impl INode3D for GSSimMapEditWorld {
    fn unhandled_input(&mut self, event: Gd<InputEvent>) {
        let node = self.to_gd().upcast::<Node>();
        let mut host = node.clone().upcast::<Object>();
        if host.get("doc").is_nil() || !event.is_pressed() {
            return;
        }
        if let Ok(typing) = host.get("typing_fn").try_to::<Callable>()
            && typing.is_valid()
            && typing.call(&[]).booleanize()
        {
            return;
        }
        if let Ok(button) = event.clone().try_cast::<InputEventMouseButton>()
            && button.get_button_index() == MouseButton::LEFT
        {
            let Some(cam) = camera(&host).filter(|cam| cam.is_inside_tree()) else {
                return;
            };
            let Some(viewport) = node.get_viewport() else {
                return;
            };
            let point = if flag(&host, "aim_centre") {
                viewport.get_visible_rect().size * 0.5
            } else {
                viewport.get_mouse_position()
            };
            host.call(
                "click",
                vslice![cam.project_ray_origin(point), cam.project_ray_normal(point)],
            );
            handled(&node);
        } else if let Ok(key) = event.try_cast::<InputEventKey>()
            && host.call("handle_key", vslice![key]).booleanize()
        {
            handled(&node);
        }
    }
}
