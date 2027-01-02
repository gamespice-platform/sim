//! GS2DCommand's held buttons, edge transitions, pointer bounds and intent copies.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use godot::builtin::math::ApproxEq;
use godot::classes::RefCounted;
use godot::prelude::*;
type Obj = Gd<Object>;

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSim2DCommand {
    base: Base<RefCounted>,
}

fn buttons(command: &Obj) -> i64 {
    command.get("buttons").to::<i64>()
}
fn pressed(command: &Obj, previous: Option<Obj>) -> i64 {
    buttons(command) & !previous.as_ref().map_or(0, buttons)
}
pub(crate) fn duplicate(command: &Obj) -> Option<Obj> {
    let mut copy = command
        .get_script()?
        .call("new", &[])
        .try_to::<Obj>()
        .ok()?;
    for key in ["move", "aim", "reach", "buttons"] {
        copy.set(key, &command.get(key));
    }
    Some(copy)
}
/// A fresh `GS2DCommand`.
pub(crate) fn empty() -> Option<Obj> {
    let mut script: Gd<godot::classes::Script> = load("res://addons/gs_2d/core/gs_2d_command.gd");
    script.call("new", &[]).try_to::<Obj>().ok()
}
pub(crate) fn neutral(command: &mut Obj) {
    command.set("move", &Vector2::ZERO.to_variant());
    command.set("reach", &0.0f64.to_variant());
    command.set("buttons", &0i64.to_variant());
}
pub(crate) fn sanitise(command: &mut Obj, max_reach: f64) {
    let movement = command.get("move").to::<Vector2>();
    let aim = command.get("aim").to::<Vector2>();
    let reach = command.get("reach").to::<f64>();
    let movement = if movement.x.is_nan() || movement.y.is_nan() {
        Vector2::ZERO
    } else if movement.length_squared() > 1. {
        movement.normalized()
    } else {
        movement
    };
    let aim = if aim.length_squared() > 0.000001 {
        aim.normalized()
    } else {
        Vector2::ZERO
    };
    let reach = if reach.is_nan() {
        0.
    } else {
        reach.max(0.).min(max_reach)
    };
    let mask = buttons(command) & 255;
    command.set("move", &movement.to_variant());
    command.set("aim", &aim.to_variant());
    command.set("reach", &reach.to_variant());
    command.set("buttons", &mask.to_variant());
}
#[godot_api]
impl GSSim2DCommand {
    #[func(gd_self)]
    fn is_pressed(this: Gd<Self>, button: i64) -> bool {
        buttons(&this.upcast()) & button != 0
    }
    #[func(gd_self)]
    fn set_button(this: Gd<Self>, button: i64, pressed: bool) {
        let mut command = this.upcast::<Object>();
        let before = buttons(&command);
        let after = if pressed {
            before | button
        } else {
            before & !button
        };
        command.set("buttons", &after.to_variant());
    }
    #[func(gd_self)]
    fn pressed_since(this: Gd<Self>, previous: Option<Obj>) -> i64 {
        pressed(&this.upcast(), previous)
    }
    #[func(gd_self)]
    fn just_pressed(this: Gd<Self>, button: i64, previous: Option<Obj>) -> bool {
        pressed(&this.upcast(), previous) & button != 0
    }
    #[func(gd_self)]
    fn neutralise(this: Gd<Self>) {
        neutral(&mut this.upcast());
    }
    #[func(gd_self)]
    fn duplicate_command(this: Gd<Self>) -> Option<Obj> {
        duplicate(&this.upcast())
    }
    #[func(gd_self)]
    fn equals(this: Gd<Self>, other: Option<Obj>) -> bool {
        let Some(other) = other else {
            return false;
        };
        let command = this.upcast::<Object>();
        let reach = command.get("reach").to::<f64>();
        let other_reach = other.get("reach").to::<f64>();
        buttons(&command) == buttons(&other)
            && ["move", "aim"].into_iter().all(|key| {
                command
                    .get(key)
                    .to::<Vector2>()
                    .approx_eq(&other.get(key).to::<Vector2>())
            })
            && (reach == other_reach || (reach - other_reach).abs() < 1e-5 * reach.abs().max(1.))
    }
    #[func(gd_self)]
    fn sanitise(this: Gd<Self>, #[opt(default = 1000.0)] max_reach: f64) {
        sanitise(&mut this.upcast(), max_reach);
    }
}
