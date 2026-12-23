//! `GSSimPlaylot`: which of Playlot's bodies, players, debris and doors have any work this tick, one call per stage.
//!
//! It only narrows. The script repeats its own test on what comes back and does the work, and a row that does not
//! read here is handed back too, so the script decides about it as it always did. Nothing is written.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::RigidBody3D;
use godot::prelude::*;
use gs_sim_playlot::{is_due, is_fast, is_swinging};

/// The names read, made once.
struct Names {
    node: StringName,
    controller: StringName,
    state: StringName,
    velocity: StringName,
    open: Variant,
    t: Variant,
}

impl Names {
    fn new() -> Self {
        Self {
            node: "node".into(),
            controller: "controller".into(),
            state: "state".into(),
            velocity: "velocity".into(),
            open: "open".to_variant(),
            t: "t".to_variant(),
        }
    }
}

/// The live object in `value`: `Ok(None)` for null, `Err` for anything that is not a live object.
fn object(value: &Variant) -> Result<Option<Gd<Object>>, ()> {
    if value.is_nil() {
        return Ok(None);
    }
    match value.try_to::<Gd<Object>>() {
        Ok(found) if found.is_instance_valid() => Ok(Some(found)),
        _ => Err(()),
    }
}

/// A number held as a float or an int, as GDScript's `float()` takes either.
#[allow(clippy::cast_precision_loss)] // what `float(int)` does
fn number(value: &Variant) -> Option<f64> {
    value
        .try_to::<f64>()
        .ok()
        .or_else(|| value.try_to::<i64>().ok().map(|n| n as f64))
}

fn body_velocity(names: &Names, prop: &Variant) -> Result<Option<Vector3>, ()> {
    let Some(prop) = object(prop)? else {
        return Err(());
    };
    let Some(node) = object(&prop.get(&names.node))? else {
        return Ok(None);
    };
    Ok(node
        .try_cast::<RigidBody3D>()
        .ok()
        .map(|body| body.get_linear_velocity()))
}

fn walker_velocity(names: &Names, player: &Variant) -> Option<Vector3> {
    let player = object(player).ok()??;
    let controller = object(&player.get(&names.controller)).ok()??;
    let state = object(&controller.get(&names.state)).ok()??;
    state.get(&names.velocity).try_to::<Vector3>().ok()
}

fn swings(names: &Names, door: &Variant) -> Option<bool> {
    let door = door.try_to::<AnyDictionary>().ok()?;
    let open = door.get(&names.open)?.try_to::<bool>().ok()?;
    Some(is_swinging(open, number(&door.get(&names.t)?)?))
}

fn fast(velocity: Vector3, limit_sq: f64) -> bool {
    is_fast([velocity.x, velocity.y, velocity.z], limit_sq)
}

/// The keys of `rows` whose value `wanted` picks, in order. Keys are instance ids; another kind is left out.
fn picked(rows: &AnyDictionary, mut wanted: impl FnMut(&Variant) -> bool) -> PackedInt64Array {
    let ids: Vec<i64> = rows
        .iter_shared()
        .filter(|(_, value)| wanted(value))
        .filter_map(|(key, _)| key.try_to::<i64>().ok())
        .collect();
    PackedInt64Array::from(ids)
}

fn index(at: usize) -> i32 {
    i32::try_from(at).unwrap_or(i32::MAX)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPlaylot {
    names: Option<Names>,
}

#[godot_api]
impl GSSimPlaylot {
    /// Where in `props` (gs-props instances) the rigid bodies faster than `limit_sq` are.
    #[func]
    fn fast_bodies(&mut self, props: AnyArray, limit_sq: f64) -> PackedInt32Array {
        crate::calls::hit("GSSimPlaylot.fast_bodies");
        let names = self.names.get_or_insert_with(Names::new);
        let found: Vec<i32> = props
            .iter_shared()
            .enumerate()
            .filter(|(_, prop)| match body_velocity(names, prop) {
                Ok(velocity) => velocity.is_some_and(|v| fast(v, limit_sq)),
                Err(()) => true,
            })
            .map(|(at, _)| index(at))
            .collect();
        PackedInt32Array::from(found)
    }

    /// Where in `players`' order the ones moving faster than `limit_sq` are.
    #[func]
    fn fast_walkers(&mut self, players: AnyDictionary, limit_sq: f64) -> PackedInt32Array {
        crate::calls::hit("GSSimPlaylot.fast_walkers");
        let names = self.names.get_or_insert_with(Names::new);
        let found: Vec<i32> = players
            .iter_shared()
            .enumerate()
            .filter(|(_, (_, player))| {
                walker_velocity(names, player).is_none_or(|v| fast(v, limit_sq))
            })
            .map(|(at, _)| index(at))
            .collect();
        PackedInt32Array::from(found)
    }

    /// The ids in `expiry` (id to time) whose time has come.
    #[func]
    fn due(&mut self, expiry: AnyDictionary, now: f64) -> PackedInt64Array {
        crate::calls::hit("GSSimPlaylot.due");
        picked(&expiry, |at| number(at).is_none_or(|at| is_due(at, now)))
    }

    /// The ids in `doors` (id to `{open, t}`) that have not arrived.
    #[func]
    fn swinging(&mut self, doors: AnyDictionary) -> PackedInt64Array {
        crate::calls::hit("GSSimPlaylot.swinging");
        let names = self.names.get_or_insert_with(Names::new);
        picked(&doors, |door| swings(names, door).unwrap_or(true))
    }
}
