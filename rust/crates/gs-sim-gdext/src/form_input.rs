// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::game_frame::{num, obj};
use crate::net_glue::flag;
use crate::stock::Stock;
use godot::classes::{
    Button, Control, Engine, IButton, IControl, IVBoxContainer, InputEvent, InputEventJoypadButton,
    InputEventKey, InputEventMouseButton, InputEventMouseMotion, Os, StyleBoxFlat, VBoxContainer,
};
use godot::global::{JoyButton, Key, MouseButton};
use godot::obj::EngineEnum;
use godot::prelude::*;
type Obj = Gd<Object>;
type Event = Gd<InputEvent>;
fn capture_mouse(button: &mut Gd<Button>, code: MouseButton) {
    handled(&button.clone().upcast());
    button.call("_finish", vslice![format!("Mouse {}", code.ord())]);
}
fn handled(node: &Gd<Control>) {
    if let Some(mut viewport) = node.get_viewport() {
        viewport.set_input_as_handled();
    }
}
#[derive(GodotClass)]
#[class(base=Button,init)]
pub struct GSSimMenuKeyButtonNode {
    base: Base<Button>,
}
#[godot_api]
impl IButton for GSSimMenuKeyButtonNode {
    fn input(&mut self, event: Event) {
        let mut button = self.to_gd().upcast::<Button>();
        let _free = self.base_mut();
        if !button.get("listening").booleanize()
            || !button.is_visible_in_tree()
            || !event.is_pressed()
            || event.is_echo()
        {
            return;
        }
        let value = if let Ok(key) = event.clone().try_cast::<InputEventKey>() {
            let code = key.get_physical_keycode();
            match code {
                Key::ESCAPE => None,
                Key::DELETE | Key::BACKSPACE if button.get("clearable").booleanize() => {
                    Some(GString::from("None"))
                }
                _ if code.ord() == 0 => Some(GString::new()),
                _ => Some(Os::singleton().get_keycode_string(code)),
            }
        } else if let Ok(mouse) = event.try_cast::<InputEventMouseButton>() {
            if Engine::singleton().get_process_frames() as i64
                == button.get("_opened_on_frame").to::<i64>()
            {
                return;
            }
            let code = mouse.get_button_index();
            if code == MouseButton::LEFT {
                None
            } else {
                Some(
                    match code {
                        MouseButton::WHEEL_UP => "Wheel up",
                        MouseButton::WHEEL_DOWN => "Wheel down",
                        MouseButton::WHEEL_LEFT => "Wheel left",
                        MouseButton::WHEEL_RIGHT => "Wheel right",
                        MouseButton::XBUTTON1 => "Mouse back",
                        MouseButton::XBUTTON2 => "Mouse forward",
                        _ => return capture_mouse(&mut button, code),
                    }
                    .into(),
                )
            }
        } else {
            return;
        };
        handled(&button.clone().upcast());
        if let Some(text) = value {
            button.call("_finish", vslice![text]);
        } else {
            button.call("_stop", &[]);
        }
    }
}
#[derive(GodotClass)]
#[class(base=VBoxContainer,init,tool)]
pub struct GSSimBindingsPanelNode {
    base: Base<VBoxContainer>,
}
#[godot_api]
impl IVBoxContainer for GSSimBindingsPanelNode {
    fn input(&mut self, event: Event) {
        let mut panel = self.to_gd().upcast::<VBoxContainer>();
        let _free = self.base_mut();
        let action = panel.get("_capturing").to::<StringName>();
        if action.is_empty()
            || event.is_class("InputEventMouseMotion")
            || !event.is_pressed()
            || event.is_echo()
            || event.is_class("InputEventMouseButton") && !panel.get("allow_mouse").booleanize()
        {
            return;
        }
        let control = panel.clone().upcast::<Control>();
        if event
            .clone()
            .try_cast::<InputEventKey>()
            .is_ok_and(|k| k.get_keycode() == Key::ESCAPE)
        {
            panel.call("cancel_capture", &[]);
            handled(&control);
            return;
        }
        let result = panel
            .call("bind_action", vslice![action, event])
            .to::<Obj>();
        handled(&control);
        if !flag(&result, "ok")
            && let Some(error) = obj(&result, "error")
        {
            panel.emit_signal("binding_refused", vslice![action, error.get("message")]);
        }
        panel.call("cancel_capture", &[]);
    }
}
#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimFormKeypadNode {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimFormKeypadNode {
    fn input(&mut self, event: Event) {
        let mut panel = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        if panel.get("target").is_nil() {
            return;
        }
        if event.is_action_pressed("ui_cancel") {
            panel.call("close", vslice![false]);
        } else if let Ok(button) = event.try_cast::<InputEventJoypadButton>() {
            if !button.is_pressed() {
                return;
            }
            let shifted = panel.get("shifted").booleanize();
            match button.get_button_index() {
                JoyButton::X => panel.call("backspace", &[]),
                JoyButton::Y => panel.call("type", vslice![" "]),
                JoyButton::LEFT_SHOULDER | JoyButton::RIGHT_SHOULDER => {
                    panel.call("set_shifted", vslice![!shifted])
                }
                JoyButton::START => panel.call("close", vslice![true]),
                _ => return,
            };
        } else {
            return;
        }
        handled(&panel);
    }
}
fn tint(tokens: &Obj, field: &str) -> Color {
    tokens.get(field).to()
}
fn px(tokens: &Obj, n: f64) -> f32 {
    (num(tokens, "scale") * n).round() as f32
}
fn style(tokens: &Obj, colour: Color, radius: i32, edge: Color, width: i32) -> Gd<StyleBoxFlat> {
    let mut box_ = StyleBoxFlat::new_gd();
    box_.set_bg_color(colour);
    box_.set_corner_radius_all(px(tokens, radius as f64) as i32);
    box_.set_anti_aliased(true);
    if width > 0 {
        box_.set_border_color(edge);
        box_.set_border_width_all(width);
    }
    box_
}
fn alpha(mut c: Color, a: f32) -> Color {
    c.a = a;
    c
}
fn tokens(view: &Gd<Control>) -> Option<Obj> {
    obj(&view.clone().upcast(), "tokens")
}
static TOGGLE: Stock = Stock::new("gs_form_toggle.gd", &["flip"]);
#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimFormToggleNode {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimFormToggleNode {
    fn gui_input(&mut self, event: Event) {
        let mut view = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        if !event.is_action_pressed("ui_accept")
            && !event
                .try_cast::<InputEventMouseButton>()
                .is_ok_and(|m| m.is_pressed() && m.get_button_index() == MouseButton::LEFT)
        {
            return;
        }
        if TOGGLE.own(&view) != 0 {
            view.call("flip", &[]);
        } else if let Some(mut tokens) = tokens(&view) {
            let pressed = !view.get("pressed").booleanize();
            view.set("pressed", &pressed.to_variant());
            tokens.call(
                "go",
                vslice![view, view, "t", if pressed { 1. } else { 0. }, 0.16],
            );
            view.emit_signal("toggled", vslice![pressed]);
        }
        view.accept_event();
    }
    fn draw(&mut self) {
        let mut view = self.to_gd().upcast::<Control>();
        let Some(tokens) = tokens(&view) else {
            return;
        };
        let size = view.get_size();
        let h = size
            .y
            .min(px(&tokens, if flag(&tokens, "touch") { 30. } else { 26. }));
        let w = size.x.min(px(&tokens, 46.));
        let rect = Rect2::new(Vector2::new(0., (size.y - h) * 0.5), Vector2::new(w, h));
        let t = view.get("t").to::<f64>();
        let accent = tint(&tokens, "accent");
        let off = tint(
            &tokens,
            if view.get("_hover").booleanize() {
                "field_hover"
            } else {
                "field"
            },
        );
        let radius = (h as f64 / num(&tokens, "scale") / 2.) as i32;
        let edge = tint(&tokens, "border").lerp(tint(&tokens, "text_faint"), 0.4);
        let width = if !view.get("pressed").booleanize() && t < 0.5 {
            1
        } else {
            0
        };
        view.draw_style_box(
            &style(&tokens, off.lerp(accent, t), radius + 1, edge, width),
            rect,
        );
        let pad = px(&tokens, 3.);
        let d = h - pad * 2.;
        let x = pad + (w - pad * 2. - d) * t as f32;
        let dark = flag(&tokens, "is_dark");
        let dim = tint(&tokens, "text_dim");
        let knob = if dark && t < 0.5 {
            dim
        } else {
            dim.lerp(
                if dark {
                    tint(&tokens, "accent_ink")
                } else {
                    Color::WHITE
                },
                t,
            )
        };
        view.draw_circle(Vector2::new(x + d * 0.5, size.y * 0.5), d * 0.5, knob);
        if view.has_focus() {
            let ring = style(
                &tokens,
                Color::TRANSPARENT_BLACK,
                radius + 3,
                accent,
                (px(&tokens, 2.) as i32).max(2),
            );
            view.draw_style_box(&ring, rect.grow(pad));
        }
    }
}
static SLIDER: Stock = Stock::new(
    "gs_form_slider.gd",
    &[
        "_set_from_x",
        "_pad",
        "_snap",
        "_commit",
        "fraction",
        "_refresh",
    ],
);
#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimFormSliderNode {
    base: Base<Control>,
}
fn commit(view: &mut Gd<Control>, value: f64, hooks: u32) {
    if hooks & 8 != 0 {
        view.call("_commit", vslice![value]);
        return;
    }
    let min = view.get("min_value").to::<f64>();
    let max = view.get("max_value").to::<f64>();
    let step = view.get("step").to::<f64>();
    let snapped = if hooks & 4 != 0 {
        view.call("_snap", vslice![value]).to::<f64>()
    } else {
        let x = if step > 0. {
            ((value - min) / step + 0.5).floor() * step + min
        } else {
            value
        };
        let x = (x / 1e-7 + 0.5).floor() * 1e-7;
        // The engine's clampf, which accepts a reversed range; f64::clamp panics on one.
        if x < min {
            min
        } else if x > max {
            max
        } else {
            x
        }
    };
    let old = view.get("value").to::<f64>();
    if (old - snapped).abs() < 0.00001 * snapped.abs().max(1.) {
        return;
    }
    view.set("value", &snapped.to_variant());
    view.queue_redraw();
    view.emit_signal("value_changed", vslice![snapped]);
}
fn pad(view: &mut Gd<Control>, tokens: &Obj, hooks: u32) -> f32 {
    if hooks & 2 != 0 {
        view.call("_pad", &[]).to()
    } else {
        px(tokens, 10.)
    }
}
fn move_slider(view: &mut Gd<Control>, x: f32, hooks: u32) {
    if hooks & 1 != 0 {
        view.call("_set_from_x", vslice![x]);
        return;
    }
    let Some(tokens) = tokens(view) else {
        return;
    };
    let pad = pad(view, &tokens, hooks);
    let f = ((x - pad) / (view.get_size().x - pad * 2.).max(1.)).clamp(0., 1.) as f64;
    let min = view.get("min_value").to::<f64>();
    let max = view.get("max_value").to::<f64>();
    commit(view, min + f * (max - min), hooks);
}
#[godot_api]
impl IControl for GSSimFormSliderNode {
    fn gui_input(&mut self, event: Event) {
        let mut view = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        let hooks = SLIDER.own(&view);
        if let Ok(mouse) = event.clone().try_cast::<InputEventMouseButton>()
            && mouse.get_button_index() == MouseButton::LEFT
        {
            view.set("_drag", &mouse.is_pressed().to_variant());
            if mouse.is_pressed() {
                view.grab_focus();
                move_slider(&mut view, mouse.get_position().x, hooks);
            }
            if hooks & 32 != 0 {
                view.call("_refresh", &[]);
            } else if let Some(mut tokens) = tokens(&view) {
                let active =
                    mouse.is_pressed() || view.has_focus() || view.get("_hover").booleanize();
                tokens.call(
                    "go",
                    vslice![view, view, "lift", if active { 1. } else { 0. }, 0.12],
                );
            }
        } else if let Ok(mouse) = event.clone().try_cast::<InputEventMouseMotion>()
            && view.get("_drag").booleanize()
        {
            move_slider(&mut view, mouse.get_position().x, hooks);
        } else {
            let value = view.get("value").to::<f64>();
            let step = view.get("step").to::<f64>();
            let next = if event
                .is_action_pressed_ex("ui_left")
                .allow_echo(true)
                .done()
            {
                value - step
            } else if event
                .is_action_pressed_ex("ui_right")
                .allow_echo(true)
                .done()
            {
                value + step
            } else if let Ok(key) = event.try_cast::<InputEventKey>()
                && key.is_pressed()
            {
                match key.get_keycode() {
                    Key::HOME => view.get("min_value").to(),
                    Key::END => view.get("max_value").to(),
                    _ => return,
                }
            } else {
                return;
            };
            commit(&mut view, next, hooks);
        }
        view.accept_event();
    }
    fn draw(&mut self) {
        let mut view = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        let Some(tokens) = tokens(&view) else {
            return;
        };
        let hooks = SLIDER.own(&view);
        let pad = pad(&mut view, &tokens, hooks);
        let size = view.get_size();
        let th = px(&tokens, 6.);
        let cy = size.y * 0.5;
        let track = Rect2::new(
            Vector2::new(pad, cy - th * 0.5),
            Vector2::new(size.x - pad * 2., th),
        );
        let accent = tint(&tokens, "accent");
        let min = view.get("min_value").to::<f64>();
        let max = view.get("max_value").to::<f64>();
        let amount = if hooks & 16 != 0 {
            view.call("fraction", &[]).to::<f64>()
        } else if max <= min {
            0.
        } else {
            ((view.get("value").to::<f64>() - min) / (max - min)).clamp(0., 1.)
        } as f32;
        let clear = Color::TRANSPARENT_BLACK;
        view.draw_style_box(
            &style(&tokens, tint(&tokens, "field_hover"), 99, clear, 0),
            track,
        );
        let w = track.size.x * amount;
        if w > 0.5 {
            view.draw_style_box(
                &style(&tokens, accent, 99, clear, 0),
                Rect2::new(track.position, Vector2::new(w, th)),
            );
        }
        let at = Vector2::new(track.position.x + w, cy);
        let radius = px(&tokens, 8.) + px(&tokens, 2.) * view.get("lift").to::<f32>();
        view.draw_circle(at + Vector2::DOWN, radius + 1., alpha(Color::BLACK, 0.18));
        view.draw_circle(
            at,
            radius,
            if flag(&tokens, "is_dark") {
                tint(&tokens, "text")
            } else {
                Color::WHITE
            },
        );
        let width = px(&tokens, 2.);
        view.draw_arc_ex(at, radius, 0., std::f32::consts::TAU, 32, accent)
            .width(width)
            .antialiased(true)
            .done();
        if view.has_focus() {
            view.draw_arc_ex(
                at,
                radius + px(&tokens, 4.),
                0.,
                std::f32::consts::TAU,
                40,
                alpha(accent, 0.55),
            )
            .width(width)
            .antialiased(true)
            .done();
        }
    }
}

#[derive(GodotClass)]
#[class(base=MarginContainer,init)]
pub struct GSSimFormRowNode {
    base: Base<godot::classes::MarginContainer>,
}
#[godot_api]
impl godot::classes::IMarginContainer for GSSimFormRowNode {
    fn draw(&mut self) {
        let mut row = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        let amount = num(&row.clone().upcast(), "bar") as f32;
        if amount <= 0.001 {
            return;
        }
        let Some(tokens) = tokens(&row) else { return };
        let radius = tokens.get("radius").to::<i32>() - 2;
        let accent = tint(&tokens, "accent");
        let size = row.get_size();
        let fill = style(
            &tokens,
            alpha(accent, 0.09 * amount),
            radius,
            Color::TRANSPARENT_WHITE,
            0,
        );
        row.draw_style_box(&fill, Rect2::new(Vector2::ZERO, size));
        let height = size.y * 0.6;
        let bar = style(
            &tokens,
            alpha(accent, amount),
            4,
            Color::TRANSPARENT_WHITE,
            0,
        );
        row.draw_style_box(
            &bar,
            Rect2::new(
                Vector2::new(0., (size.y - height) * 0.5),
                Vector2::new(px(&tokens, 3.).max(3.), height),
            ),
        );
    }
}

#[godot_api]
impl GSSimFormRowNode {
    #[func(gd_self)]
    fn _draw_grip(this: Gd<Self>, mut grip: Gd<Control>) {
        let Some(tokens) = tokens(&this.clone().upcast()) else {
            return;
        };
        let radius = px(&tokens, 1.6).max(1.5);
        let gap = px(&tokens, 6.);
        let mid = grip.get_size() * 0.5;
        let colour = tint(&tokens, "text_faint");
        for x in [-0.4, 0.4] {
            for y in [-1., 0., 1.] {
                grip.draw_circle(mid + Vector2::new(x, y) * gap, radius, colour);
            }
        }
    }
}

#[derive(GodotClass)]
#[class(base=PanelContainer,init)]
pub struct GSSimFormGroupNode {
    base: Base<godot::classes::PanelContainer>,
}

#[godot_api]
impl GSSimFormGroupNode {
    #[func(gd_self)]
    fn _draw_chevron(this: Gd<Self>) {
        let row = this.upcast::<Control>();
        let Some(tokens) = tokens(&row) else { return };
        let Ok(mut arrow) = row.get("_chev").try_to::<Gd<Control>>() else {
            return;
        };
        let size = arrow.get_size().x;
        let centre = Vector2::ONE * (size * 0.5);
        let angle = -std::f32::consts::FRAC_PI_2 * (1. - num(&row.clone().upcast(), "chev") as f32);
        arrow.draw_set_transform_ex(centre).rotation(angle).done();
        let points = PackedVector2Array::from(
            &[
                Vector2::new(0.22, 0.38) * size - centre,
                Vector2::new(0.5, 0.66) * size - centre,
                Vector2::new(0.78, 0.38) * size - centre,
            ][..],
        );
        arrow
            .draw_polyline_ex(&points, tint(&tokens, "text_dim"))
            .width(px(&tokens, 2.))
            .antialiased(true)
            .done();
    }
}
