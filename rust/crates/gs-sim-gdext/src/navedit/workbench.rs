// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::game_frame::{num, obj};
use crate::net_glue::flag;
use crate::stock::Stock;
use godot::classes::{
    Camera3D, INode3D, InputEvent, InputEventKey, InputEventMouseButton, Node3D,
    PhysicsRayQueryParameters3D,
};
use godot::global::{Key, MouseButton};
use godot::prelude::*;

type Obj = Gd<Object>;
type Event = Gd<InputEvent>;

fn point(p: Vector3) -> GString {
    GString::from(&format!("{:.3},{:.3},{:.3}", p.x, p.y, p.z))
}

fn pick(editor: &mut Obj, from: Vector3, dir: Vector3) -> Vector3 {
    static NAV: Stock = Stock::new("gs_workbench_nav_editor.gd", &["pick"]);
    if NAV.own(editor) != 0 {
        return editor.call("pick", vslice![from, dir]).to();
    }
    let blob = editor.get("_blob").to::<PackedByteArray>();
    if blob.is_empty() || obj(editor, "_tool").is_none() {
        return Vector3::INF;
    }
    let window = super::window_of(&blob);
    window
        .pick(super::v3(from), super::v3(dir), 0.6)
        .map_or(Vector3::INF, |i| super::gv(window.points[i]))
}

fn run(editor: &mut Obj, verb: &str, args: VarArray) {
    editor.call("run", vslice![verb, args]);
}

fn message(editor: &mut Obj, text: &str) {
    editor.call("_say", &[text.to_variant()]);
}

fn nav_key(editor: &mut Obj, key: &Gd<InputEventKey>, from: Vector3, dir: Vector3) -> bool {
    let code = key.get_keycode();
    if key.is_ctrl_pressed() {
        let verb = match code {
            Key::Z => "undo",
            Key::S => "save",
            _ => return false,
        };
        run(editor, verb, VarArray::new());
        return true;
    }
    let selected = editor.get("_selected").to::<Vector3>();
    match code {
        Key::N => {
            let ray = editor.get("ray_fn").to::<Callable>();
            let hit = if ray.is_valid() {
                ray.call(vslice![from, dir])
                    .try_to::<VarDictionary>()
                    .unwrap_or_default()
            } else {
                editor
                    .clone()
                    .cast::<Node3D>()
                    .get_world_3d()
                    .and_then(|world| world.get_direct_space_state())
                    .and_then(|mut space| {
                        let query = PhysicsRayQueryParameters3D::create(from, from + dir * 200.)?;
                        Some(space.intersect_ray(&query))
                    })
                    .unwrap_or_default()
            };
            if let Some(pos) = hit.get("position") {
                run(editor, "add", varray![&point(pos.to())]);
                editor.set("_selected", &pos);
            } else {
                message(editor, "Aim at the ground to add a point.");
            }
        }
        Key::C | Key::V | Key::P => {
            let other = pick(editor, from, dir);
            if selected == Vector3::INF || other == Vector3::INF {
                message(editor, "Select a point, then aim at the other one.");
            } else {
                let verb = match code {
                    Key::C => "connect",
                    Key::V => "disconnect",
                    _ => "path",
                };
                run(editor, verb, varray![&point(selected), &point(other)]);
            }
        }
        Key::X | Key::DELETE => {
            if selected == Vector3::INF {
                message(editor, "Select a point first.");
            } else {
                run(editor, "remove", varray![&point(selected)]);
                editor.set("_selected", &Vector3::INF.to_variant());
            }
        }
        Key::K => run(editor, "check", VarArray::new()),
        _ => {
            let names = ["crouch", "jump", "avoid", "stop", "walk", "door", "nohide"];
            let Some(attr) = names.get((code.ord() - Key::KEY_1.ord()) as usize) else {
                return false;
            };
            editor.call("toggle", &[attr.to_variant()]);
        }
    }
    true
}

fn nav(node: Gd<Node3D>, event: Event) {
    let mut editor = node.clone().upcast::<Object>();
    if !node.is_visible_in_tree() || !flag(&editor, "editing") {
        return;
    }
    let Some(mut vp) = node.get_viewport() else {
        return;
    };
    let Some(eye) = editor
        .get("camera")
        .try_to::<Gd<Camera3D>>()
        .ok()
        .or_else(|| vp.get_camera_3d())
    else {
        return;
    };
    let centre = vp.get_visible_rect().size * 0.5;
    if let Ok(click) = event.clone().try_cast::<InputEventMouseButton>()
        && click.is_pressed()
        && click.get_button_index() == MouseButton::LEFT
    {
        let pos = if flag(&editor, "aim_centre") {
            centre
        } else {
            click.get_position()
        };
        let at = pick(
            &mut editor,
            eye.project_ray_origin(pos),
            eye.project_ray_normal(pos),
        );
        editor.call("select", &[at.to_variant()]);
        vp.set_input_as_handled();
    } else if let Ok(key) = event.try_cast::<InputEventKey>()
        && key.is_pressed()
        && !key.is_echo()
    {
        let pos = if flag(&editor, "aim_centre") {
            centre
        } else {
            vp.get_mouse_position()
        };
        if nav_key(
            &mut editor,
            &key,
            eye.project_ray_origin(pos),
            eye.project_ray_normal(pos),
        ) {
            vp.set_input_as_handled();
        }
    }
}

#[derive(GodotClass)]
#[class(base=Node3D,init)]
pub struct GSSimNavEditorNode {
    base: Base<Node3D>,
}
#[godot_api]
impl INode3D for GSSimNavEditorNode {
    fn unhandled_input(&mut self, event: Event) {
        let node = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        nav(node, event);
    }
}

fn fade(mut gizmo: Gd<Node3D>, eye: Vector3, from: f64, to: f64) {
    let mut strength = 1.0;
    if to > 0. {
        let local =
            gizmo.get_transform().affine_inverse() * eye - gizmo.get("centre").to::<Vector3>();
        let extent = gizmo.get("extent").to::<Vector3>();
        let away = local.distance_to(local.clamp(-extent, extent));
        strength = ((to - f64::from(away)) / (to - from).max(0.001)).clamp(0., 1.);
    }
    if godot::global::is_equal_approx(strength, gizmo.get("strength").to::<f64>()) {
        return;
    }
    gizmo.set("strength", &strength.to_variant());
    gizmo.set_visible(strength > 0.);
    let Ok(rows) = gizmo.get("_faded").try_to::<godot::builtin::AnyArray>() else {
        return;
    };
    for row in rows.iter_shared() {
        let Ok(pair) = row.try_to::<VarArray>() else {
            continue;
        };
        let Ok(mut item) = pair.at(0).try_to::<Obj>() else {
            continue;
        };
        let alpha = (pair.at(1).to::<f64>() * strength) as f32;
        let fields: &[&str] = if item.is_class("Label3D") {
            &["modulate", "outline_modulate"]
        } else {
            &["albedo_color"]
        };
        for &field in fields {
            let mut color = item.get(field).to::<Color>();
            color.a = alpha;
            item.set(field, &color.to_variant());
        }
    }
}

fn fade_markers(node: &Gd<Node3D>) {
    let mut editor = node.clone().upcast::<Object>();
    if !node.is_visible_in_tree() {
        return;
    }
    let Ok(camera) = editor.get("camera").try_to::<Gd<Camera3D>>() else {
        return;
    };
    if !camera.is_inside_tree() {
        return;
    }
    let eye = node.get_global_transform().affine_inverse() * camera.get_global_position();
    let selected = editor.get("selected");
    let from = num(&editor, "fade_from");
    let to = num(&editor, "fade_to");
    static EDITOR: Stock = Stock::new("gs_workbench_spawn_editor.gd", &["_fade"]);
    static GIZMO: Stock = Stock::new("gs_workbench_spawn_gizmo.gd", &["fade"]);
    for (id, item) in crate::any_dict::element(&editor.get("_gizmos")).iter_shared() {
        let Ok(mut gizmo) = item.try_to::<Gd<Node3D>>() else {
            continue;
        };
        let limit = if id == selected { 0.0 } else { to };
        if EDITOR.own(&editor) != 0 {
            editor.call("_fade", &[id, item]);
        } else if GIZMO.own(&gizmo) != 0 {
            gizmo.call("fade", vslice![eye, from, limit]);
        } else {
            fade(gizmo, eye, from, limit);
        }
    }
}

fn spawn(node: Gd<Node3D>, event: Event) {
    let mut editor = node.clone().upcast::<Object>();
    let Ok(camera) = editor.get("camera").try_to::<Gd<Camera3D>>() else {
        return;
    };
    if let Ok(click) = event.clone().try_cast::<InputEventMouseButton>()
        && click.is_pressed()
        && click.get_button_index() == MouseButton::LEFT
    {
        let Some(mut vp) = node.get_viewport() else {
            return;
        };
        let pos = if flag(&editor, "aim_centre") {
            vp.get_visible_rect().size * 0.5
        } else {
            click.get_position()
        };
        editor.call(
            "click",
            vslice![
                camera.project_ray_origin(pos),
                camera.project_ray_normal(pos)
            ],
        );
        vp.set_input_as_handled();
    } else if let Ok(key) = event.try_cast::<InputEventKey>()
        && key.is_pressed()
    {
        let code = key.get_keycode();
        if key.is_ctrl_pressed() {
            if code == Key::Z && !key.is_shift_pressed() {
                editor.call("undo", &[]);
            } else if code == Key::Y || code == Key::Z {
                editor.call("redo", &[]);
            }
        } else {
            editor.call("_tool_key", &[code.to_variant()]);
            if !editor.get("selected").stringify().is_empty() {
                editor.call("_key", &[code.to_variant()]);
            }
        }
    }
}

#[derive(GodotClass)]
#[class(base=Node3D,init)]
pub struct GSSimSpawnEditorNode {
    base: Base<Node3D>,
}
#[godot_api]
impl INode3D for GSSimSpawnEditorNode {
    fn process(&mut self, _delta: f64) {
        let node = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        fade_markers(&node);
    }
    fn unhandled_input(&mut self, event: Event) {
        let node = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        spawn(node, event);
    }
}
