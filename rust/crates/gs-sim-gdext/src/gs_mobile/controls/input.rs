//! A mirrored finger keeps its original shift until it lifts.
use super::{
    Control, InputEvent, InputEventScreenDrag, InputEventScreenTouch, MOBILE, Obj, flag, int, num,
    obj, touch,
};
use godot::prelude::*;

fn shifted(event: Gd<InputEvent>, shift: f32) -> Gd<InputEvent> {
    if shift == 0. {
        return event;
    }
    let Some(copy) = event
        .duplicate_resource_ex()
        .done_or_null()
        .and_then(|node| node.try_cast::<InputEvent>().ok())
    else {
        return event;
    };
    if let Ok(mut touch) = copy.clone().try_cast::<InputEventScreenTouch>() {
        let at = touch.get_position() + Vector2::RIGHT * shift;
        touch.set_position(at);
    } else if let Ok(mut drag) = copy.clone().try_cast::<InputEventScreenDrag>() {
        let at = drag.get_position() + Vector2::RIGHT * shift;
        drag.set_position(at);
    }
    copy
}

fn forward(node: &mut Obj, event: Gd<InputEvent>, shift: f32) {
    if MOBILE.own(node) & 256 != 0 {
        node.call("_forward", vslice![event, shift]);
        return;
    }
    let Some(mut sampler) = obj(node, "_touch_sampler") else {
        return;
    };
    let event = shifted(event, shift);
    node.set("_forwarding", &true.to_variant());
    #[cfg(all(
        feature = "killview",
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present"
    ))]
    crate::player_controller::sampler::mouse_motion(sampler, event);
    #[cfg(not(all(
        feature = "killview",
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present"
    )))]
    sampler.call("handle_event", vslice![event]);
    node.set("_forwarding", &false.to_variant());
}

fn press(widget: &mut Gd<Control>, event: Gd<InputEventScreenTouch>) {
    let index = event.get_index();
    let mut shifts = widget.get("_shift").to::<VarDictionary>();
    if !event.is_pressed() {
        if let Some(shift) = shifts.get(index) {
            forward(&mut widget.clone().upcast(), event.upcast(), shift.to());
            shifts.remove(index);
            if i64::from(index) == int(&widget.clone().upcast(), "_move_finger") {
                widget.set("_move_finger", &(-1i64).to_variant());
                widget.queue_redraw();
            } else if i64::from(index) == int(&widget.clone().upcast(), "_look_finger") {
                widget.set("_look_finger", &(-1i64).to_variant());
            }
        }
        return;
    }
    let at = event.get_position();
    if let Some(mut buttons) =
        obj(&widget.clone().upcast(), "buttons").and_then(|v| v.try_cast::<Control>().ok())
        && touch::contains_point(&mut buttons, at)
    {
        return;
    }
    let ignore = widget.get("ignore_fn").to::<Callable>();
    if ignore.is_valid() && touch::contains(&ignore, at) {
        return;
    }
    let Some(sampler) = obj(&widget.clone().upcast(), "_touch_sampler") else {
        return;
    };
    let Some(prefs) = obj(&widget.clone().upcast(), "effective") else {
        return;
    };
    let width = widget
        .get_viewport()
        .map_or(1152., |v| v.get_visible_rect().size.x);
    let zone = num(&sampler, "move_zone").clamp(0.05, 0.95) as f32;
    let left = flag(&prefs, "left_handed");
    let moving = if left {
        at.x >= width * (1. - zone)
    } else {
        at.x < width * zone
    };
    if !flag(&prefs, if moving { "stick" } else { "drag" }) {
        return;
    }
    let shift = if !left {
        0.
    } else if moving {
        -width * (1. - zone)
    } else {
        width * zone
    };
    shifts.set(index, shift);
    if moving && int(&widget.clone().upcast(), "_move_finger") == -1 {
        widget.set("_move_finger", &index.to_variant());
        widget.set("_move_origin", &at.to_variant());
        widget.set("_move_now", &at.to_variant());
        widget.queue_redraw();
    } else if !moving && int(&widget.clone().upcast(), "_look_finger") == -1 {
        widget.set("_look_finger", &index.to_variant());
    }
    forward(&mut widget.clone().upcast(), event.upcast(), shift);
}

pub(crate) fn input(widget: &mut Gd<Control>, event: Gd<InputEvent>) {
    if !flag(&widget.clone().upcast(), "touch")
        || obj(&widget.clone().upcast(), "_touch_sampler").is_none()
    {
        return;
    }
    if let Ok(touch) = event.clone().try_cast::<InputEventScreenTouch>() {
        press(widget, touch);
    } else if let Ok(drag) = event.try_cast::<InputEventScreenDrag>() {
        let index = drag.get_index();
        let Some(shift) = widget.get("_shift").to::<VarDictionary>().get(index) else {
            return;
        };
        let at = drag.get_position();
        if i64::from(index) == int(&widget.clone().upcast(), "_move_finger") && at.is_finite() {
            widget.set("_move_now", &at.to_variant());
            widget.queue_redraw();
        }
        forward(&mut widget.clone().upcast(), drag.upcast(), shift.to());
    }
}

pub(super) fn drop_fingers(node: &mut Obj) {
    let mut shifts = node.get("_shift").to::<VarDictionary>();
    for index in shifts.keys_array().iter_shared() {
        let mut up = InputEventScreenTouch::new_gd();
        up.set_index(index.to());
        up.set_pressed(false);
        forward(node, up.upcast(), 0.);
    }
    shifts.clear();
    node.set("_move_finger", &(-1i64).to_variant());
    node.set("_look_finger", &(-1i64).to_variant());
    if let Some(mut buttons) = obj(node, "buttons").and_then(|v| v.try_cast::<Control>().ok()) {
        touch::release(&mut buttons);
    }
}
