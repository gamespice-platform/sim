//! A pointer measures from the whole monster. A touch takes priority over the
//! movement stick, then the mouse. One command is sampled for each clock tick.
use super::{Obj, flag, num, obj};
use crate::stock::Stock;
use godot::classes::{Camera2D, DisplayServer, Input, InputMap, Node};
use godot::prelude::*;
pub(super) static SAMPLER: Stock = Stock::new(
    "hungry_input.gd",
    &["sample", "_pointer", "_held", "_monster"],
);
fn held(sampler: &Obj, field: &str) -> bool {
    let action = sampler.get(field).to::<StringName>();
    !action.is_empty()
        && InputMap::singleton().has_action(&action)
        && Input::singleton().is_action_pressed(&action)
}
fn pointer(sampler: &Obj, origin: Vector2, reach: f32) -> Vector2 {
    let camera = sampler.get("camera").try_to::<Gd<Camera2D>>().ok();
    if flag(sampler, "_touching_screen")
        && let Some(camera) = &camera
    {
        return camera.get_canvas_transform().affine_inverse()
            * sampler.get("_touch_at").to::<Vector2>();
    }
    let action = |key: &str| sampler.get(key).to::<StringName>();
    let stick = Input::singleton().get_vector(
        &action("move_left"),
        &action("move_right"),
        &action("move_up"),
        &action("move_down"),
    );
    if stick.length_squared() > 0.04 {
        return origin + stick.limit_length(Some(1.0)) * reach;
    }
    if DisplayServer::singleton().get_name() != "headless"
        && let Some(camera) = camera.filter(|c| c.is_inside_tree())
    {
        return camera.get_global_mouse_position();
    }
    origin
}
pub(super) fn sample(sampler: &Obj, delta: f64) -> Option<Obj> {
    let own = SAMPLER.own(sampler);
    if !SAMPLER.extends(sampler) || own & 1 != 0 {
        return sampler.clone().call("sample", vslice![delta]).try_to().ok();
    }
    let mut command = obj(sampler, "_command_type")?
        .call("new", &[])
        .try_to::<Obj>()
        .ok()?;
    if flag(sampler, "suspended") || !sampler.clone().try_cast::<Node>().ok()?.is_inside_tree() {
        return Some(command);
    }
    let reach = num(sampler, "max_reach");
    if let Ok(source) = sampler.get("command_source").try_to::<Callable>()
        && source.is_valid()
    {
        if let Ok(mut supplied) = source.call(&[]).try_to::<Obj>()
            && supplied.is_class("GSSim2DCommand")
        {
            crate::gs_2d::command::sanitise(&mut supplied, reach);
            return Some(supplied);
        }
        return Some(command);
    }
    let touch = obj(sampler, "touch");
    let active = |field: &str| touch.as_ref().is_some_and(|touch| flag(touch, field));
    let button = |field: &str| {
        if own & 4 == 0 {
            held(sampler, field)
        } else {
            sampler
                .clone()
                .call("_held", vslice![sampler.get(field)])
                .booleanize()
        }
    };
    let mut buttons = 0i64;
    for (bit, pressed) in [
        (
            8,
            button("split_button") || button("split_click") || active("split_held"),
        ),
        (
            1,
            button("action_button") || button("action_click") || active("throw_held"),
        ),
        (4, button("boost_button") || active("boost_held")),
        (16, button("eject_button") || active("eject_held")),
    ] {
        if pressed {
            buttons |= bit;
        }
    }
    command.set("buttons", &buttons.to_variant());
    let monster = if own & 8 != 0 {
        sampler.clone().call("_monster", &[]).try_to().ok()
    } else {
        super::client::source(sampler)
    };
    let Some(monster) = monster.filter(|m| flag(m, "alive")) else {
        return Some(command);
    };
    let origin = super::client::centre(&monster);
    let at = if own & 2 != 0 {
        sampler.clone().call("_pointer", vslice![origin]).to()
    } else {
        pointer(sampler, origin, reach as f32)
    };
    let offset = at - origin;
    command.set(
        "aim",
        &(if offset.length_squared() > 0.000001 {
            offset.normalized()
        } else {
            Vector2::ZERO
        })
        .to_variant(),
    );
    command.set("reach", &f64::from(offset.length()).min(reach).to_variant());
    crate::gs_2d::command::sanitise(&mut command, reach);
    Some(command)
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimHungrySampler {}
#[godot_api]
impl GSSimHungrySampler {
    #[func]
    fn sample(&self, sampler: Obj, delta: f64) -> Option<Obj> {
        let _entered = crate::stock::entered(&sampler, "sample");
        sample(&sampler, delta)
    }
}
