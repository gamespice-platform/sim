//! Reads of a motor state's row. `gs_fps_state.gd` keeps its movement values in one packed `_f` array behind script
//! getters; a read by name runs the getter, so what ticks reads the array instead.

use godot::prelude::*;

/// The columns of a whole row (`gs_fps_columns.gd`).
const COLUMNS: usize = 32;

thread_local! {
    static ROW: StringName = StringName::from("_f");
}

/// [param state]'s [param name] as its getter answers: from the row of a [GSFpsState], or the property of any other state.
pub(crate) fn get(state: &Gd<Object>, name: &str) -> Variant {
    if let Ok(row) = ROW.with(|row| state.get(row)).try_to::<PackedFloat64Array>()
        && let Some(value) = column(row.as_slice(), name)
    {
        return value;
    }
    state.get(name)
}

/// [method get] as a [param T]; `None` when it is of another type.
pub(crate) fn field<T: FromGodot>(state: &Gd<Object>, name: &str) -> Option<T> {
    get(state, name).try_to_relaxed().ok()
}

/// [method get] as a [param T]; the default when it is of another type.
pub(crate) fn value<T: FromGodot + Default>(state: &Gd<Object>, name: &str) -> T {
    field(state, name).unwrap_or_default()
}

/// [method value] of a state held as any class.
pub(crate) fn read<T: FromGodot + Default>(
    state: &Gd<impl Inherits<Object>>,
    name: &str,
) -> T {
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
