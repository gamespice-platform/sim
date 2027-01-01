//! The attachment screen tracks the current arsenal and presents the studio on its own canvas.
use super::*;
use crate::held_slot;
use godot::classes::{
    Camera3D, CanvasLayer, ICanvasLayer, IControl, IPanelContainer, Input, InputEvent,
    InputEventJoypadButton, InputEventKey, InputEventMouseButton, InputEventMouseMotion, InputMap,
    PanelContainer,
};
use godot::global::{JoyAxis, JoyButton, Key, MouseButton};
use godot::obj::EngineEnum;
mod layout;
mod paint;
type View = Gd<Control>;
type Event = Gd<InputEvent>;
static PANEL: Stock = Stock::new("fc_attach_panel.gd", &["_arsenal", "close"]);
static STUDIO: Stock = Stock::new(
    "fc_attach_studio.gd",
    &[
        "_options",
        "_mount",
        "_pick_slot",
        "_set_row",
        "_socket",
        "_place_camera",
        "_layout",
        "_fit_rows",
        "_project",
        "_column_rect",
        "_row_rect",
        "_equip",
        "_aim_camera",
        "show_fitting",
        "_draw_overlay",
    ],
);
static MENU: Stock = Stock::new("gs_weapon_attach_menu.gd", &["focus_row"]);
static FIT: Stock = Stock::new("gs_weapon_fitting.gd", &["attachment_on"]);
const ACTION: &str = "gs_menu_weapon_attach";
fn cancel(event: &Event) -> bool {
    event.is_action_pressed("ui_cancel")
        || InputMap::singleton().has_action(ACTION) && event.is_action_pressed(ACTION)
}
fn digit(event: &Event, count: usize) -> Option<usize> {
    let n = event
        .clone()
        .try_cast::<InputEventKey>()
        .ok()?
        .get_keycode()
        .ord()
        - 49;
    (n >= 0 && (n as usize) < count.min(9)).then_some(n as usize)
}
fn handled(view: &View) {
    if let Some(mut port) = view.get_viewport() {
        port.set_input_as_handled();
    }
}
#[derive(GodotClass)]
#[class(base=PanelContainer,init)]
pub struct GSSimWeaponAttachMenuNode {
    base: Base<PanelContainer>,
}
#[godot_api]
impl IPanelContainer for GSSimWeaponAttachMenuNode {
    fn input(&mut self, event: Event) {
        let mut view = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        if !view.is_visible_in_tree() || !event.is_pressed() || event.is_echo() {
            return;
        }
        if cancel(&event) {
            view.emit_signal("closed", &[]);
        } else {
            let rows = view.get("_rows").to::<AnyArray>();
            let Some(i) = digit(&event, rows.len()) else {
                return;
            };
            if MENU.own(&view) != 0 {
                view.call("focus_row", vslice![i as i64]);
            } else if let Ok(row) = rows.at(i).try_to::<Gd<Node>>() {
                let mut first = None;
                for mut button in row
                    .get_children()
                    .iter_shared()
                    .filter_map(|n| n.try_cast::<godot::classes::Button>().ok())
                {
                    if button.is_pressed() {
                        first = Some(button);
                        break;
                    }
                    if first.is_none() {
                        first = Some(button);
                    }
                }
                if let Some(mut button) = first {
                    button.grab_focus();
                }
            }
        }
        handled(&view);
    }
}
#[derive(GodotClass)]
#[class(base=CanvasLayer,init)]
pub struct GSSimFcAttachPanelNode {
    base: Base<CanvasLayer>,
}
#[godot_api]
impl ICanvasLayer for GSSimFcAttachPanelNode {
    fn process(&mut self, _delta: f64) {
        let mut panel = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        let Some(mut menu) = obj(&panel, "menu") else {
            return;
        };
        let arsenal = if PANEL.own(&panel) & 1 != 0 {
            panel.call("_arsenal", &[])
        } else {
            let source = panel.get("arsenal_fn").to::<Callable>();
            if source.is_valid() {
                source.call(&[])
            } else {
                Variant::nil()
            }
        };
        let slot = whole(&panel, "_slot");
        let active = arsenal.try_to::<Obj>().ok().filter(|a| {
            held_slot::current_slot(a).to::<i64>() == slot && !held_slot::current(a).is_nil()
        });
        let Some(mut arsenal) = active else {
            if PANEL.own(&panel) & 2 != 0 {
                panel.call("close", &[]);
            } else if flag(&menu, "visible") {
                close(&mut menu);
                panel.clone().cast::<Node>().set_process(false);
                panel.emit_signal("open_changed", vslice![false]);
            }
            return;
        };
        let code = crate::gs_weapon::net_pull::fitting_code(&arsenal).unwrap_or(0);
        if code == whole(&panel, "_code") {
            return;
        }
        panel.set("_code", &code.to_variant());
        let current = held_slot::current(&arsenal).to::<Obj>();
        let fit = obj(&current, "fitting")
            .map(|f| f.to_variant())
            .unwrap_or_else(|| arsenal.call("fitting_at", vslice![slot]));
        if STUDIO.own(&menu) & 8192 != 0 {
            menu.call("show_fitting", vslice![fit]);
        } else {
            menu.set("_fitting", &fit);
            let mut pending = menu.get("_pending").to::<VarDictionary>();
            for mount in pending.keys_array().iter_shared() {
                if pending.get_or_nil(&mount) == on(&menu, &mount.to::<StringName>()).to_variant() {
                    pending.remove(&mount);
                }
            }
            menu.call("_redress", &[]);
            menu.call("_measure", &[]);
        }
    }
}
fn close(menu: &mut Obj) {
    let mut view = menu.clone().cast::<Control>();
    view.hide();
    view.set_process(false);
    menu.set("_dragging", &false.to_variant());
}
fn mounts(view: &Obj) -> Array<StringName> {
    view.get("_mounts").to()
}
fn mount(view: &mut Obj) -> StringName {
    if STUDIO.own(view) & 2 != 0 {
        return view.call("_mount", &[]).to();
    }
    mounts(view)
        .get(whole(view, "_slot") as usize)
        .unwrap_or_default()
}
fn on(view: &Obj, mount: &StringName) -> StringName {
    let Some(mut fit) = obj(view, "_fitting") else {
        return StringName::default();
    };
    if FIT.own(&fit) != 0 {
        return fit.call("attachment_on", vslice![*mount]).to();
    }
    fit.get("_fitted")
        .to::<VarDictionary>()
        .get(mount)
        .map(|v| v.to())
        .unwrap_or_default()
}
fn options(view: &mut Obj) -> Array<StringName> {
    if STUDIO.own(view) & 1 != 0 {
        return view.call("_options", &[]).to();
    }
    let mut list = view.get("_option_list").to::<Array<StringName>>();
    list.clear();
    list.push(&StringName::default());
    let mount = mount(view);
    if let Some(data) = view.get("_choices").to::<VarDictionary>().get(&mount) {
        for id in data.to::<AnyArray>().iter_shared() {
            list.push(&id.to::<StringName>());
        }
    }
    list
}
fn row(view: &mut Obj, index: i64) {
    if STUDIO.own(view) & 8 != 0 {
        view.call("_set_row", vslice![index]);
        return;
    }
    let choices = options(view);
    let index = index.clamp(0, choices.len() as i64 - 1);
    view.set("_row", &index.to_variant());
    let selected = varray![&mount(view), &choices.at(index as usize)];
    view.set("_shown", &selected.to_variant());
    view.call("_redress", &[]);
    view.call("_measure", &[]);
    aim(view);
}
fn slot(view: &mut Obj, index: i64) {
    if STUDIO.own(view) & 4 != 0 {
        view.call("_pick_slot", vslice![index, false]);
        return;
    }
    let mounts = mounts(view);
    if mounts.is_empty() {
        return;
    }
    let index = index.rem_euclid(mounts.len() as i64);
    view.set("_slot_t", &0f64.to_variant());
    view.set("_slot", &index.to_variant());
    let current = on(view, &mounts.at(index as usize));
    let index = options(view)
        .iter_shared()
        .position(|v| v == current)
        .unwrap_or(0);
    row(view, index as i64);
}
fn equip(view: &mut Obj) {
    if STUDIO.own(view) & 2048 != 0 {
        view.call("_equip", &[]);
        return;
    }
    let id = options(view).at(whole(view, "_row") as usize);
    let mount = mount(view);
    if obj(view, "_fitting").is_some() && on(view, &mount) == id {
        return;
    }
    view.get("_pending").to::<VarDictionary>().set(&mount, &id);
    view.emit_signal("requested", vslice![mount, id]);
}
fn socket(view: &mut Obj, mount: &StringName) -> Option<Gd<Node3D>> {
    if STUDIO.own(view) & 16 != 0 {
        return view.call("_socket", vslice![*mount]).try_to().ok();
    }
    if mount.is_empty() {
        return None;
    }
    let model = obj(view, "_model")?.try_cast::<Node3D>().ok()?;
    model
        .find_child_ex(&format!("socket_{mount}"))
        .owned(false)
        .done()?
        .try_cast()
        .ok()
}
fn aim(view: &mut Obj) {
    if STUDIO.own(view) & 4096 != 0 {
        view.call("_aim_camera", &[]);
        return;
    }
    let mount = mount(view);
    let mut target = Vector3::ZERO;
    let mut zoom = num(view, "_user_zoom");
    if let Some(socket) = socket(view, &mount)
        && let Some(pivot) = obj(view, "_pivot")
            .and_then(|n| n.try_cast::<Node3D>().ok())
            .filter(|p| p.is_inside_tree())
    {
        target = pivot.get_global_transform().affine_inverse() * socket.get_global_position() * 0.3;
        zoom *= 0.88;
    }
    view.set("_focus_to", &target.to_variant());
    view.set("_zoom_to", &zoom.to_variant());
}
fn animate(view: &mut Obj, delta: f64) -> f64 {
    let time_now = (num(view, "_time") + delta).to_variant();
    view.set("_time", &time_now);
    let seconds = num(view, "ease_seconds").max(0.01);
    let k = 1. - (-delta * 3. / seconds).exp();
    let slow = 1. - (-delta * 1.5 / seconds).exp();
    for (field, time) in [("_open_t", 0.28), ("_slot_t", 0.22)] {
        let raised_now = (num(view, field) + delta / time).min(1.).to_variant();
        view.set(
            field,
            &raised_now,
        );
    }
    let input = Input::singleton();
    let stick = Vector2::new(
        input.get_joy_axis(0, JoyAxis::RIGHT_X),
        input.get_joy_axis(0, JoyAxis::RIGHT_Y),
    );
    if stick.length() > 0.2 {
        let speed = num(view, "spin_speed") * delta;
        let yaw_to = (num(view, "_yaw_to") + stick.x as f64 * speed).to_variant();
        view.set(
            "_yaw_to",
            &yaw_to,
        );
        let pitch_to = (num(view, "_pitch_to") + stick.y as f64 * speed * 0.5)
                .clamp(-0.9, 0.9)
                .to_variant();
        view.set(
            "_pitch_to",
            &pitch_to,
        );
    }
    for (field, target) in [
        ("_yaw", "_yaw_to"),
        ("_pitch", "_pitch_to"),
        ("_zoom", "_zoom_to"),
    ] {
        let value = num(view, field);
        let raised = (value + (num(view, target) - value) * slow).to_variant();
        view.set(
            field,
            &raised,
        );
    }
    let focus = view
        .get("_focus")
        .to::<Vector3>()
        .lerp(view.get("_focus_to").to(), slow as f32);
    view.set("_focus", &focus.to_variant());
    for (field, target) in [
        ("_bars_now", "_bars_now_to"),
        ("_bars_then", "_bars_then_to"),
    ] {
        let mut values = view.get(field).to::<Array<f64>>();
        let dst = view.get(target).to::<Array<f64>>();
        for i in 0..values.len().min(dst.len()) {
            let value = values.at(i);
            values.set(i, value + (dst.at(i) - value) * k);
        }
    }
    let count = options(view).len();
    let mut glow = view.get("_row_glow").to::<Array<f64>>();
    glow.resize(count, 0.);
    let selected = whole(view, "_row");
    let hover = whole(view, "_hover_row");
    for i in 0..count {
        let value = glow.at(i);
        let target = if i as i64 == selected {
            1.
        } else if i as i64 == hover {
            0.5
        } else {
            0.
        };
        glow.set(i, value + (target - value) * k);
    }
    k
}
fn keys(view: &mut Obj, event: Event) -> bool {
    if !event.is_pressed()
        || event.is_echo() && !event.is_action("ui_up") && !event.is_action("ui_down")
    {
        return false;
    }
    let pad = event.is_class("InputEventJoypadButton") || event.is_class("InputEventJoypadMotion");
    let key = event
        .clone()
        .try_cast::<InputEventKey>()
        .ok()
        .map(|k| k.get_physical_keycode());
    if pad || key.is_some() {
        view.set("_pad", &pad.to_variant());
    }
    let button = event
        .clone()
        .try_cast::<InputEventJoypadButton>()
        .ok()
        .map(|b| b.get_button_index());
    if cancel(&event) {
        view.emit_signal("closed", &[]);
    } else if event.is_action_pressed_ex("ui_up").allow_echo(true).done()
        || event
            .is_action_pressed_ex("ui_down")
            .allow_echo(true)
            .done()
    {
        let delta = if event.is_action_pressed_ex("ui_up").allow_echo(true).done() {
            -1
        } else {
            1
        };
        let count = options(view).len() as i64;
        row(view, (whole(view, "_row") + delta).rem_euclid(count));
    } else if event
        .is_action_pressed_ex("ui_left")
        .allow_echo(true)
        .done()
        || key == Some(Key::Q)
        || button == Some(JoyButton::LEFT_SHOULDER)
    {
        slot(view, whole(view, "_slot") - 1);
    } else if event
        .is_action_pressed_ex("ui_right")
        .allow_echo(true)
        .done()
        || key == Some(Key::E)
        || button == Some(JoyButton::RIGHT_SHOULDER)
    {
        slot(view, whole(view, "_slot") + 1);
    } else if event.is_action_pressed("ui_accept") {
        equip(view);
    } else if let Some(index) = digit(&event, mounts(view).len()) {
        slot(view, index as i64);
    } else {
        return false;
    }
    true
}
fn mouse(control: &mut View, event: Event) {
    let mut view = control.clone().upcast::<Object>();
    if let Ok(motion) = event.clone().try_cast::<InputEventMouseMotion>() {
        view.set("_pad", &false.to_variant());
        if flag(&view, "_dragging") {
            let rel = motion.get_relative();
            view.set(
                "_drag_moved",
                &(num(&view, "_drag_moved") + rel.length() as f64).to_variant(),
            );
            view.set(
                "_yaw_to",
                &(num(&view, "_yaw_to") - rel.x as f64 * 0.008).to_variant(),
            );
            view.set(
                "_pitch_to",
                &(num(&view, "_pitch_to") - rel.y as f64 * 0.006)
                    .clamp(-0.9, 0.9)
                    .to_variant(),
            );
            control.accept_event();
            return;
        }
        let at = motion.get_position();
        let mut hover = -1;
        for i in 0..options(&mut view).len() {
            if layout::row_rect(&mut view, i).contains_point(at) {
                hover = i as i64;
            }
        }
        let mut chip = -1;
        let mounts = mounts(&view);
        for (key, rect) in view.get("_chips").to::<VarDictionary>().iter_shared() {
            if rect.to::<Rect2>().contains_point(at) {
                chip = mounts
                    .iter_shared()
                    .position(|m| m == key.to::<StringName>())
                    .map_or(-1, |i| i as i64);
            }
        }
        view.set("_hover_row", &hover.to_variant());
        view.set("_hover_chip", &chip.to_variant());
        if hover >= 0 && hover != whole(&view, "_row") {
            row(&mut view, hover);
        }
        use godot::classes::control::CursorShape;
        control.set_default_cursor_shape(if hover >= 0 || chip >= 0 {
            CursorShape::POINTING_HAND
        } else {
            CursorShape::DRAG
        });
    } else if let Ok(button) = event.try_cast::<InputEventMouseButton>() {
        let index = button.get_button_index();
        let pressed = button.is_pressed();
        if pressed && (index == MouseButton::WHEEL_UP || index == MouseButton::WHEEL_DOWN) {
            let zoom = num(&view, "_user_zoom")
                * if index == MouseButton::WHEEL_UP {
                    0.9
                } else {
                    1. / 0.9
                };
            view.set("_user_zoom", &zoom.clamp(0.45, 1.6).to_variant());
            aim(&mut view);
        } else if index == MouseButton::LEFT && pressed {
            let hover = whole(&view, "_hover_row");
            let chip = whole(&view, "_hover_chip");
            if hover >= 0 {
                row(&mut view, hover);
                equip(&mut view);
            } else if chip >= 0 {
                slot(&mut view, chip);
            } else {
                view.set("_dragging", &true.to_variant());
                view.set("_drag_moved", &0f64.to_variant());
            }
        } else if index == MouseButton::RIGHT || index == MouseButton::LEFT {
            view.set("_dragging", &pressed.to_variant());
        }
        control.accept_event();
    }
}
#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimFcAttachStudioNode {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimFcAttachStudioNode {
    fn input(&mut self, event: Event) {
        let control = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        if control.is_visible_in_tree() && keys(&mut control.clone().upcast(), event) {
            handled(&control);
        }
    }
    fn gui_input(&mut self, event: Event) {
        let mut control = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        mouse(&mut control, event);
    }
    fn process(&mut self, delta: f64) {
        let mut control = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        if !control.is_visible_in_tree() {
            return;
        }
        let mut view = control.clone().upcast::<Object>();
        let blend = animate(&mut view, delta);
        layout::place(&mut view, control.get_size(), blend);
        if let Some(mut overlay) = child(&view, "_overlay") {
            overlay.queue_redraw();
        }
        control.queue_redraw();
    }
    fn draw(&mut self) {
        let mut control = self.to_gd().upcast::<Control>();
        paint::backdrop(&mut control);
    }
}
#[godot_api]
impl GSSimFcAttachStudioNode {
    #[func(gd_self)]
    fn _draw_overlay(this: Gd<Self>) {
        paint::overlay(&mut this.upcast());
    }
}
