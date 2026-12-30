//! What this library asks of another player's figure every frame, answered from `GSSimFigureSteps`' row: the figure's
//! properties are getters and setters that call back into this library, and `set_support_grip` is script.

use crate::figure_steps::GSSimFigureSteps;
use crate::stock::Stock;
use godot::classes::Node3D;
use godot::prelude::*;

static GRIP: Stock = Stock::new("gs_humanoid_figure_support.gd", &["set_support_grip"]);

/// The list and slot `figure` is a row of.
fn row_of(figure: &Gd<impl Inherits<Object>>) -> Option<(Gd<GSSimFigureSteps>, i32)> {
    let figure = figure.upcast_ref();
    let slot = figure.get("_step_slot").try_to::<i64>().ok()?;
    if slot < 0 {
        return None;
    }
    let steps = figure.get("_step_native").try_to().ok()?;
    Some((steps, slot as i32))
}

/// `_step_seen` and `_step_distance`; None for a figure that is no row.
pub(crate) fn seen(figure: &Gd<impl Inherits<Object>>) -> Option<(bool, f64)> {
    let (mut steps, slot) = row_of(figure)?;
    let mut steps = steps.bind_mut();
    let row = &steps.figure(slot)?.row;
    Some((row.seen, row.distance))
}

/// `anim_step`.
pub(crate) fn step(figure: &Gd<impl Inherits<Object>>) -> Option<i64> {
    let (mut steps, slot) = row_of(figure)?;
    let mut steps = steps.bind_mut();
    Some(steps.figure(slot)?.row.step)
}

/// `_grip_age = 0`; false for a figure that is no row.
pub(crate) fn grip_fresh_now(figure: &mut Gd<impl Inherits<Object>>) -> bool {
    let Some((mut steps, slot)) = row_of(figure) else {
        return false;
    };
    let mut steps = steps.bind_mut();
    let Some(figure) = steps.figure(slot) else {
        return false;
    };
    figure.row.grip_age = 0;
    true
}

/// `set_support_grip(point)`, done here for a figure whose class leaves it as it is; anyone else is called.
pub(crate) fn grip(person: &mut Gd<Object>, point: Vector3, method: &StringName) {
    if GRIP.extends(person) && GRIP.own(person) == 0 && grip_fresh_now(person) {
        let skeleton = person
            .get("_skeleton")
            .try_to::<Gd<Node3D>>()
            .ok()
            .filter(|s| point.is_finite() && s.is_inside_tree());
        let local = skeleton.map_or(Vector3::INF, |s| {
            s.get_global_transform().affine_inverse() * point
        });
        person.set("support_point", &point.to_variant());
        person.set("_support_local", &local.to_variant());
        return;
    }
    person.call(method, &[point.to_variant()]);
}
