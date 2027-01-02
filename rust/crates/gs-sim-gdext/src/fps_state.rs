//! Reads of a motor state's row. `gs_fps_state.gd` keeps its movement values in one packed `_f` array behind script
//! getters; a read by name runs the getter, so what ticks reads the array instead.

use crate::stock::Stock;
use godot::prelude::*;

static STATE: Stock = Stock::new(
    "gs_fps_state.gd",
    &["copy_from", "duplicate_state", "mark_dirty"],
);
static DRAWN: Stock = Stock::new("gs_fps_controller_render.gd", &["previous_position"]);

/// `GSFpsController.Drive.REMOTE`: its position arrives already interpolated.
const REMOTE: i64 = 2;

/// The columns of a whole row (`gs_fps_columns.gd`).
const COLUMNS: usize = 32;

thread_local! {
    static ROW: StringName = StringName::from("_f");
}

/// [param state]'s [param name] as its getter answers: from the row of a [GSFpsState], or the property of any other state.
pub(crate) fn get(state: &Object, name: &str) -> Variant {
    if let Ok(row) = ROW
        .with(|row| state.get(row))
        .try_to::<PackedFloat64Array>()
        && let Some(value) = column(row.as_slice(), name)
    {
        return value;
    }
    state.get(name)
}

/// [method get] as a [param T]; `None` when it is of another type.
pub(crate) fn field<T: FromGodot>(state: &Object, name: &str) -> Option<T> {
    get(state, name).try_to_relaxed().ok()
}

/// [method get] as a [param T]; the default when it is of another type.
pub(crate) fn value<T: FromGodot + Default>(state: &Object, name: &str) -> T {
    field(state, name).unwrap_or_default()
}

/// [method value] of a state held as any class.
pub(crate) fn read<T: FromGodot + Default>(state: &Gd<impl Inherits<Object>>, name: &str) -> T {
    value(state.upcast_ref(), name)
}

fn column(f: &[f64], name: &str) -> Option<Variant> {
    if f.len() < COLUMNS {
        return None;
    }
    let point = |at: usize| Vector3::new(f[at] as f32, f[at + 1] as f32, f[at + 2] as f32);
    Some(match name {
        "position" => point(0).to_variant(),
        "velocity" => point(3).to_variant(),
        "ground_normal" => point(6).to_variant(),
        "mode" => (f[9] as i64).to_variant(),
        "ground_id" => (((f[11] as i64) << 32) | f[10] as i64).to_variant(),
        "yaw" => f[12].to_variant(),
        "slide_time" => f[17].to_variant(),
        "wall_run_time" => f[22].to_variant(),
        "crouch_fraction" => f[30].to_variant(),
        _ => return None,
    })
}

/// `GSFpsController.previous_position`: where a controller stood a tick ago. A controller that answers it itself is asked.
pub(crate) fn previous_position(controller: &Gd<Object>) -> Option<Vector3> {
    if !DRAWN.extends(controller) || DRAWN.own(controller) != 0 {
        let at = controller.clone().call("previous_position", &[]);
        return at.try_to().ok();
    }
    let whole = |name: &str| controller.get(name).try_to_relaxed::<i64>().ok();
    let of = if whole("drive")? == REMOTE || whole("tick_rate")? <= 0 {
        "state"
    } else {
        "_previous_state"
    };
    let state = controller.get(of).try_to::<Gd<Object>>().ok()?;
    field(&state, "position")
}

/// `GSFpsState.duplicate_state`: a state of its own. A state class that copies itself another way is asked.
pub(crate) fn duplicate(state: &Gd<Object>) -> Option<Gd<Object>> {
    let own = STATE.own(state);
    if STATE.extends(state) && own & 0b11 == 0 {
        // The stock copy is a plain `GSFpsState`, whatever class the state is of.
        let mut script = state.get_script()?;
        while !script.get_path().to_string().ends_with("/gs_fps_state.gd") {
            script = script.get_base_script()?;
        }
        let mut made: Gd<Object> = script.call("new", &[]).try_to().ok()?;
        fill(&mut made, state);
        return Some(made);
    }
    state.clone().call("duplicate_state", &[]).try_to().ok()
}

/// `GSFpsState.copy_from`: `into` takes every value of `from`. A state class that copies another way is asked.
pub(crate) fn copy_into(into: &mut Gd<Object>, from: &Gd<Object>) {
    if STATE.extends(into) && STATE.own(into) & 0b101 == 0 && STATE.extends(from) {
        fill(into, from);
    } else {
        into.call("copy_from", &[from.to_variant()]);
    }
}

fn fill(into: &mut Gd<Object>, from: &Gd<Object>) {
    // A packed array in a Variant is shared: through the typed value the copy gets a row of its own.
    if let Ok(row) = ROW.with(|row| from.get(row)).try_to::<PackedFloat64Array>() {
        ROW.with(|name| into.set(name, &row.to_variant()));
    }
    if !into.get("batch_dirty").booleanize() {
        into.set("batch_dirty", &true.to_variant());
        if let Ok(mut sink) = into.get("batch_sink").try_to::<Gd<Object>>() {
            sink.call("slot_stale", &[into.get("batch_sink_slot")]);
        }
    }
    for name in [
        "pitch",
        "surface",
        "ground_ticks",
        "stamina",
        "stamina_exhausted",
        "stamina_delay_left",
        "sprinting",
        "tick",
    ] {
        into.set(name, &from.get(name));
    }
    let held = from.get("modifiers").try_to::<Array<Vector2i>>();
    let Ok(held) = held else { return };
    let had = into.get("modifiers").try_to::<Array<Vector2i>>();
    if !held.is_empty() || had.is_ok_and(|had| !had.is_empty()) {
        into.set("modifiers", &held.duplicate_shallow().to_variant());
    }
}
