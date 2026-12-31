use crate::game_frame::num;
use crate::stock::Stock;
use godot::classes::{Control, InputEventScreenTouch};
use godot::prelude::*;

pub(super) static BUTTONS: Stock = Stock::new(
    "gs_touch_buttons.gd",
    &[
        "contains_point",
        "_hit",
        "_to_local",
        "_centre",
        "is_held",
        "_release",
    ],
);

fn hit(widget: &Gd<Control>, screen: Vector2) -> StringName {
    let local = widget.get_global_transform_with_canvas().affine_inverse() * screen;
    let scale = num(widget.upcast_ref(), "button_scale") as f32;
    let margin = num(widget.upcast_ref(), "margin") as f32;
    let corner = widget.get_size() - Vector2::new(margin, margin);
    let padding = 1.0 + num(widget.upcast_ref(), "slop") as f32;
    let mut best = StringName::default();
    let mut distance = f32::INFINITY;
    for button in widget
        .get("_buttons")
        .to::<Array<VarDictionary>>()
        .iter_shared()
    {
        let center = corner - button.at("offset").to::<Vector2>() * scale;
        let radius = crate::game_frame::float(&button.at("radius")) as f32 * scale * padding;
        let d = local.distance_to(center);
        if d <= radius && d < distance {
            distance = d;
            best = StringName::from(&button.at("id").stringify());
        }
    }
    best
}

pub(crate) fn contains(ignore: &Callable, point: Vector2) -> bool {
    if ignore.get_bound_arguments_count() == 0
        && ignore.method_name() == Some(StringName::from("contains_point"))
        && let Some(widget) = ignore
            .object()
            .and_then(|obj| obj.try_cast::<Control>().ok())
        && BUTTONS.extends(&widget)
        && BUTTONS.own(&widget) & 15 == 0
    {
        return widget.is_visible() && hit(&widget, point).len() != 0;
    }
    ignore.call(&[point.to_variant()]).booleanize()
}

pub(super) fn input(widget: &mut Gd<Control>, touch: Gd<InputEventScreenTouch>) {
    if !widget.is_visible() {
        return;
    }
    let mut fingers = widget.get("_fingers").to::<VarDictionary>();
    let index = touch.get_index();
    let hooks = BUTTONS.own(widget);
    if touch.is_pressed() {
        let point = touch.get_position();
        let id = if hooks & 14 != 0 {
            let local = widget.call("_to_local", &[point.to_variant()]);
            widget.call("_hit", &[local]).to::<StringName>()
        } else {
            hit(widget, point)
        };
        if id.len() == 0 {
            return;
        }
        let held = if hooks & 16 != 0 {
            widget.call("is_held", &[id.to_variant()]).booleanize()
        } else {
            fingers
                .values_array()
                .iter_shared()
                .any(|v| v == id.to_variant())
        };
        if held {
            return;
        }
        fingers.set(index, &id);
        widget.queue_redraw();
        widget.emit_signal("button_down", &[id.to_variant()]);
    } else if let Some(id) = fingers.get(index) {
        if hooks & 32 != 0 {
            widget.call("_release", &[index.to_variant()]);
        } else {
            fingers.remove(index);
            widget.queue_redraw();
            widget.emit_signal("button_up", &[id]);
        }
    } else {
        return;
    }
    if let Some(mut viewport) = widget.get_viewport() {
        viewport.set_input_as_handled();
    }
}
