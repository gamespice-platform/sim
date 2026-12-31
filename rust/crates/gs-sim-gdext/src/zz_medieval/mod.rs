//! zz-medieval-weapons: the held weapon's per-frame code.

pub(crate) mod anim;
mod arms;
mod cord;
mod flight;
mod frame;
mod held;

use godot::builtin::VarDictionary;
use godot::prelude::*;

/// A table row's number, whichever of int and float it was written as.
fn number(row: &VarDictionary, key: &str, other: f64) -> f64 {
    row.get(key)
        .and_then(|v| v.try_to_relaxed::<f64>().ok())
        .unwrap_or(other)
}

fn vector(row: &VarDictionary, key: &str) -> Option<Vector3> {
    row.get(key)?.try_to().ok()
}

/// Steps `from` towards `to` by at most `by`.
fn toward(from: f64, to: f64, by: f64) -> f64 {
    if (to - from).abs() <= by {
        to
    } else {
        from + (to - from).signum() * by
    }
}
