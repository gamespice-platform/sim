//! The floating stick and automatic-fire ring use the HUD's own units.
use super::{Control, flag, ink, int, num, obj, touch};
use godot::prelude::*;

fn ring(widget: &mut Gd<Control>, at: Vector2, radius: f32, n: i32, colour: Color, width: f32) {
    widget
        .draw_arc_ex(at, radius, 0., std::f32::consts::TAU, n, colour)
        .width(width)
        .antialiased(true)
        .done();
}

fn alpha(mut colour: Color, opacity: f32) -> Color {
    colour.a = opacity;
    colour
}

fn stick(widget: &mut Gd<Control>, sampler: &Gd<Object>, left: bool) {
    let inv = widget.get_global_transform_with_canvas().affine_inverse();
    let scale = widget
        .get_global_transform_with_canvas()
        .scale()
        .x
        .max(0.01);
    let radius = num(sampler, "stick_radius") as f32 / scale;
    let plate = ink::theme(widget, "plate");
    let edge = ink::theme(widget, "plate_edge");
    if int(&widget.clone().upcast(), "_move_finger") == -1 {
        let size = widget.get_size();
        let x = size.x * num(sampler, "move_zone") as f32 * 0.45;
        let at = Vector2::new(if left { size.x - x } else { x }, size.y - radius - 48.);
        widget.draw_circle(at, radius, alpha(plate, plate.a * 0.35));
        ring(widget, at, radius, 48, alpha(edge, edge.a * 0.8), 2.);
        widget.draw_circle(at, radius * 0.42, alpha(plate, plate.a * 0.5));
        return;
    }
    let origin = inv * widget.get("_move_origin").to::<Vector2>();
    let offset = inv * widget.get("_move_now").to::<Vector2>() - origin;
    let knob = origin
        + if offset.length() > radius {
            offset.normalized() * radius
        } else {
            offset
        };
    widget.draw_circle(origin, radius, alpha(plate, plate.a * 0.6));
    ring(widget, origin, radius, 48, edge, 2.);
    widget.draw_circle(knob, radius * 0.42, alpha(plate, (plate.a + 0.2).min(1.)));
    let text = ink::theme(widget, "text");
    ring(widget, knob, radius * 0.42, 32, text, 2.);
}

pub(crate) fn draw(widget: &mut Gd<Control>) {
    if !flag(&widget.clone().upcast(), "touch") {
        return;
    }
    let (Some(sampler), Some(prefs)) = (
        obj(&widget.clone().upcast(), "_touch_sampler"),
        obj(&widget.clone().upcast(), "effective"),
    ) else {
        return;
    };
    if flag(&prefs, "stick") {
        stick(widget, &sampler, flag(&prefs, "left_handed"));
    }
    if !flag(&prefs, "autofire") {
        return;
    }
    let Some(buttons) =
        obj(&widget.clone().upcast(), "buttons").and_then(|v| v.try_cast::<Control>().ok())
    else {
        return;
    };
    let Some(button) = buttons
        .get("_buttons")
        .to::<Array<VarDictionary>>()
        .iter_shared()
        .find(|b| b.at("id").stringify() == "fire")
    else {
        return;
    };
    let radius = crate::game_frame::float(&button.at("radius")) as f32
        * num(&buttons.clone().upcast(), "button_scale") as f32;
    if radius <= 0. {
        return;
    }
    let on = obj(&widget.clone().upcast(), "autofire").is_some_and(|fire| flag(&fire, "firing"));
    let colour = if on {
        ink::theme(widget, "highlight")
    } else {
        alpha(ink::theme(widget, "dim"), 0.45)
    };
    ring(
        widget,
        touch::centre(&buttons, &button),
        radius + 6.,
        48,
        colour,
        if on { 3. } else { 2. },
    );
}
