//! The start of the roster's turns for one tick (`fc_roster_turn.gd`): which parts of a turn run, and how near a volume a
//! resting player's look reaches.

use godot::prelude::*;

use super::{as_object, float, global, object};

const HULLS: i64 = 1;
const MECHANICS: i64 = 2;
const ACTS: i64 = 4;
const VITALS: i64 = 8;
const LEAN: i64 = 16;

fn filled(of: &Gd<Object>, field: &str) -> bool {
    let held = of.get(field);
    !held.is_nil() && !held.call("is_empty", &[]).booleanize()
}

/// Whether `map` has a volume that moves a player who stands still.
pub(super) fn acts(map: &Gd<Object>) -> bool {
    object(map, "mechanics").is_some_and(|mechanics| {
        ["pushes", "gravity", "conveyors"]
            .iter()
            .any(|field| filled(&mechanics, field))
    })
}

/// The height a player of an imported map falls out below; none on a built-in one.
pub(super) fn bottom(map: &Gd<Object>) -> f64 {
    let imported = !map.get("manifest_path").to_string().is_empty();
    if !imported || !filled(map, "spawns") {
        return f64::NEG_INFINITY;
    }
    map.get("bounds")
        .try_to::<Aabb>()
        .map_or(f64::NEG_INFINITY, |bounds| f64::from(bounds.position.y))
}

fn make(turn: &mut Gd<Object>) -> Option<Gd<Object>> {
    static TURN: crate::stock::Stock =
        crate::stock::Stock::new("fc_roster_turn.gd", &["make_native"]);
    if !TURN.extends(turn) || TURN.own(turn) != 0 {
        return as_object(&turn.call("make_native", &[]));
    }
    let mut native = crate::roster_turn::GSSimRosterTurn::new_gd();
    native
        .bind_mut()
        .setup(Callable::invalid(), 1 << 8, 1 << 9, 1.0);
    if let Some(mut script) = turn.get_script() {
        script.set("_newest", &native.instance_id().to_i64().to_variant());
    }
    turn.set("_native", &native.to_variant());
    Some(native.upcast())
}

/// The native pass told about this tick, or `None` when it is off, gs-sim lacks it or the script has to look on.
pub(super) fn begin(
    turn: &mut Gd<Object>,
    tick: i64,
    delta: f64,
    map: &Variant,
    hulls: Variant,
    anchors: Variant,
) -> Option<Gd<Object>> {
    let body = global("res://game/fc_player_sim.gd")?;
    if hulls.is_nil() || turn.get("_missing").booleanize() || body.get("head_verify").booleanize() {
        return None;
    }
    let native = match object(turn, "_native") {
        Some(native) => native,
        None => make(turn)?,
    };
    let map = as_object(map)?;
    let mut gates = HULLS + VITALS;
    if body.get("lean_tick").booleanize() {
        gates += LEAN;
    }
    if !map.get("mechanics").is_nil() {
        gates += MECHANICS;
        if acts(&map) {
            gates += ACTS;
        }
    }
    let bottom = bottom(&map);
    let mut rows = native
        .clone()
        .try_cast::<crate::roster_turn::GSSimRosterTurn>()
        .ok()?;
    rows.bind_mut()
        .begin(tick, delta, gates, bottom, hulls.try_to().ok()?, anchors);
    let tunables = super::asks::tunables()?;
    let near = global("res://game/fc_volume_prefilter.gd")?;
    let lift = float(&tunables.get("avatar_crouch_zone_lift_units")).max(0.0)
        * float(&tunables.get("avatar_unit_metres"));
    rows.bind_mut().rests(
        lift,
        near.get("BELOW").try_to().ok()?,
        near.get("ABOVE").try_to().ok()?,
    );
    Some(native)
}
