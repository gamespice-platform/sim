//! Sorted movement modifiers shared by the controller, motor and round walkers.
use crate::game_frame::{num, obj};
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::prelude::*;
type Obj = Gd<Object>;
static FPS: Stock = Stock::new(
    "gs_fps_controller.gd",
    &["has_modifier", "add_modifier", "remove_modifier"],
);
static MOTOR: Stock = Stock::new(
    "gs_fps_motor_base.gd",
    &[
        "has_modifier",
        "modifier_index",
        "add_modifier",
        "remove_modifier",
    ],
);
pub(crate) fn index(motor: &mut Obj, id: &StringName) -> i64 {
    if MOTOR.own(motor) & 2 != 0 {
        return motor.call("modifier_index", vslice![*id]).to();
    }
    motor
        .get("_modifier_order")
        .to::<Array<StringName>>()
        .iter_shared()
        .position(|key| key == *id)
        .map_or(-1, |i| i as i64)
}
pub(crate) fn has(controller: &mut Obj, id: &StringName) -> bool {
    if !FPS.extends(controller) || FPS.own(controller) & 1 != 0 {
        return controller.call("has_modifier", vslice![*id]).booleanize();
    }
    let (Some(mut motor), Some(state)) = (obj(controller, "motor"), obj(controller, "state"))
    else {
        return false;
    };
    contains(&mut motor, &state, id)
}
fn contains(motor: &mut Obj, state: &Obj, id: &StringName) -> bool {
    let entries = state.get("modifiers").to::<Array<Vector2i>>();
    if entries.is_empty() {
        return false;
    }
    if MOTOR.own(motor) & 1 != 0 {
        return motor
            .call("has_modifier", vslice![*state, *id])
            .booleanize();
    }
    let index = index(motor, id);
    entries
        .iter_shared()
        .any(|entry| i64::from(entry.x) == index)
}
pub(crate) fn change(controller: &mut Obj, id: &StringName, add: bool) -> bool {
    if !FPS.extends(controller) || FPS.own(controller) & (if add { 2 } else { 4 }) != 0 {
        return controller
            .call(
                if add {
                    "add_modifier"
                } else {
                    "remove_modifier"
                },
                vslice![*id],
            )
            .booleanize();
    }
    let (Some(mut motor), Some(mut state)) = (obj(controller, "motor"), obj(controller, "state"))
    else {
        return false;
    };
    if MOTOR.own(&motor) & (if add { 4 } else { 8 }) != 0 {
        return motor
            .call(
                if add {
                    "add_modifier"
                } else {
                    "remove_modifier"
                },
                vslice![state, *id],
            )
            .booleanize();
    }
    apply(&mut motor, &mut state, id, add)
}
fn unknown(id: &StringName) {
    if let Some(mut log) = crate::zz_tick::global("GSLog") {
        let more = vdict! { "id" => id.to_string() };
        log.call("warn", vslice!["fps.motor", "unknown modifier", more]);
    }
}
fn apply(motor: &mut Obj, state: &mut Obj, id: &StringName, add: bool) -> bool {
    let index = index(motor, id) as i32;
    if index < 0 {
        if add {
            unknown(id);
        }
        return false;
    }
    let mut entries = state.get("modifiers").to::<Array<Vector2i>>();
    let slot = entries
        .iter_shared()
        .take_while(|entry| entry.x < index)
        .count();
    let present = entries.get(slot).is_some_and(|entry| entry.x == index);
    if !add {
        if present {
            entries.remove(slot);
        }
        return present;
    }
    let Some(def) = motor
        .get("modifier_defs")
        .to::<AnyDictionary>()
        .get(id)
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        unknown(id);
        return false;
    };
    let duration = num(&def, "duration_sec");
    let expiry = if duration > 0. {
        whole(state, "tick") + (duration * num(motor, "_tick_rate_hint")).ceil() as i64
    } else {
        -1
    };
    let entry = Vector2i::new(index, expiry as i32);
    if present {
        if !flag(&def, "refreshable") {
            return false;
        }
        entries.set(slot, entry);
        return true;
    }
    entries.insert(slot, entry);
    let impulse = def.get("impulse").to::<Vector3>();
    let clear = flag(&def, "impulse_clears_velocity");
    if clear || impulse != Vector3::ZERO {
        let velocity = if clear {
            Vector3::ZERO
        } else {
            state.get("velocity").to::<Vector3>()
        };
        state.set("velocity", &(velocity + impulse).to_variant());
    }
    if impulse.y > 0. {
        state.set("mode", &1i64.to_variant());
        state.set("time_since_grounded", &1000f64.to_variant());
    }
    true
}
/// The admin speed (or gravity) step of `steps` that `controller` is on, else 1.
pub(crate) fn step(controller: &mut Obj, steps: &[f64], speed: bool) -> f64 {
    // No modifier at all is the usual case, and every step's name is built only to be found absent.
    let bare = obj(controller, "state")
        .is_none_or(|state| state.get("modifiers").to::<Array<Vector2i>>().is_empty());
    if bare {
        return 1.0;
    }
    let kind = if speed { "speed" } else { "gravity" };
    steps
        .iter()
        .copied()
        .find(|step| {
            let id = format!("admin_{kind}_{}", (step * 100.0).round() as i64);
            has(controller, &StringName::from(&id))
        })
        .unwrap_or(1.0)
}
#[derive(GodotClass)]
#[class(base=RefCounted,init,tool)]
pub struct GSSimFpsModifiers {}
#[godot_api]
impl GSSimFpsModifiers {
    /// `GSFpsAdminModifiers._step_of`: the admin speed (or gravity) step of [param steps] that [param controller] is on, else 1.
    #[func]
    fn step_of(mut controller: Obj, steps: PackedFloat64Array, speed: bool) -> f64 {
        crate::calls::hit("GSSimFpsModifiers.step_of");
        step(&mut controller, steps.as_slice(), speed)
    }
    #[func]
    fn has_modifier(&self, mut motor: Obj, state: Obj, id: StringName) -> bool {
        crate::calls::hit("GSSimFpsModifiers.has_modifier");
        let _entered = crate::stock::entered(&motor, "has_modifier");
        contains(&mut motor, &state, &id)
    }
    #[func]
    fn add_modifier(&self, mut motor: Obj, mut state: Obj, id: StringName) -> bool {
        crate::calls::hit("GSSimFpsModifiers.add_modifier");
        apply(&mut motor, &mut state, &id, true)
    }
    #[func]
    fn remove_modifier(&self, mut motor: Obj, mut state: Obj, id: StringName) -> bool {
        crate::calls::hit("GSSimFpsModifiers.remove_modifier");
        apply(&mut motor, &mut state, &id, false)
    }
}
