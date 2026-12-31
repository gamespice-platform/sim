//! A projectile of Fatal Contact's leaves a weapon: the arm's arc, whom it passes through, and its hand-over to the
//! flight rows and back (`fc_projectiles.gd`, `Flying`).

use crate::flights::GSSimFlights;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

use super::{as_object, float, global, int, object, vec3};

/// Below this speed there is no direction to lift, metres a second.
const STILL: f64 = 0.1;
/// Looking down by this much, nothing is lifted.
const LEVEL_DEG: f64 = 30.0;
const STEEPEST_DEG: f64 = 88.0;

/// The velocity an arm throws at: `loft` degrees of lift on a level or upward throw.
fn lobbed(velocity: Vector3, loft: f64) -> Option<Vector3> {
    let speed = f64::from(velocity.length());
    if speed < STILL {
        return None;
    }
    let flat = Vector2::new(velocity.x, velocity.z);
    let pitch = f64::from(velocity.y).atan2(f64::from(flat.length()));
    let lift = loft.to_radians() * (1.0 + pitch / LEVEL_DEG.to_radians()).clamp(0.0, 1.0);
    let up = (pitch + lift).min(STEEPEST_DEG.to_radians());
    let along = flat.try_normalized().unwrap_or(Vector2::ZERO) * up.cos() as f32;
    Some(Vector3::new(along.x, up.sin() as f32, along.y) * speed as f32)
}

/// A hand grenade leaves with an arm's lift and falls slower than a jumping player, so it can be thrown high without
/// being fired like a shot.
fn lob(layer: &Gd<Object>, spawn: &mut Gd<Object>) {
    let Some(file) = layer.get_script().map(Gd::upcast::<Object>) else {
        return;
    };
    let thrown = file
        .get("THROWN")
        .call("has", &[spawn.get("id")])
        .booleanize();
    if int(&spawn.get("fuse_ticks")) <= 0 || !thrown || meta(spawn, "dropped").is_some() {
        return;
    }
    spawn.set("gravity_scale", &file.get("throw_gravity"));
    let velocity = vec3(&spawn.get("velocity"));
    if let Some(velocity) = lobbed(velocity, float(&file.get("throw_loft"))) {
        spawn.set("velocity", &velocity.to_variant());
    }
}

fn meta(spawn: &Gd<Object>, key: &str) -> Option<Variant> {
    let meta = spawn.get("meta").try_to::<AnyDictionary>().ok()?;
    meta.get(&StringName::from(key))
}

/// What the spawn says of `key`, else the weapon's own `param`.
fn trait_of(layer: &Gd<Object>, spawn: &Gd<Object>, key: &str, param: &str) -> bool {
    if let Some(said) = meta(spawn, key) {
        return said.booleanize();
    }
    let def = object(layer, "catalogue").and_then(|mut all| {
        crate::gs_weapon::inventory::catalogue_def(&mut all, &spawn.get("id").to())
    });
    def.and_then(|def| def.get("params").try_to::<AnyDictionary>().ok())
        .and_then(|params| params.get(&StringName::from(param)))
        .is_some_and(|value| value.booleanize())
}

/// The bodies a projectile launched at the spawn's origin passes through: gs-combat's answer for a shot from the same
/// muzzle. A sweep that starts inside a team-mate would otherwise go off in them at 0 m.
fn passes(combat: &mut Gd<Object>, spawn: &Gd<Object>) -> Option<AnyArray> {
    if !combat.has_method("pass_through_sets") {
        return None;
    }
    let mut class = global("GSShot")?;
    let mut shot = as_object(&class.call("new", &[]))?;
    shot.set("weapon_id", &spawn.get("id"));
    shot.set("attacker", &spawn.get("owner_entity"));
    shot.set("tick", &spawn.get("tick"));
    shot.set("index", &0i64.to_variant());
    shot.set("origin", &spawn.get("origin"));
    #[cfg(feature = "weapon")]
    return crate::gs_combat::resolve::bullets::passes(combat, &shot);
    #[cfg(not(feature = "weapon"))]
    combat
        .call("pass_through_sets", &vslice![shot])
        .try_to()
        .ok()
}

/// Resolve the layer's inner class through its script inheritance chain.
pub(super) fn flying(layer: &Gd<Object>) -> Option<Gd<Object>> {
    let mut script = layer.get_script()?;
    loop {
        if let Some(class) = script
            .get_script_constant_map()
            .get("Flying")
            .and_then(|v| v.try_to::<Gd<Object>>().ok())
        {
            return Some(class);
        }
        script = script.get_base_script()?;
    }
}

/// Launches `spawn` as the new `flying`, for `layer` (fc_projectiles.gd).
pub(crate) fn launch(layer: &mut Gd<Object>, spawn: &mut Gd<Object>, flying: &mut Gd<Object>) {
    let mut combat = object(layer, "_combat");
    let authority = combat
        .as_ref()
        .is_some_and(|combat| combat.get("is_authority").booleanize());
    if authority {
        lob(layer, spawn);
    }
    let sticks = trait_of(layer, spawn, "sticks", "sticks");
    let explodes = trait_of(layer, spawn, "explodes", "explode_on_impact");
    // `mp_teammate_passthrough 2`: team-mates are left out for the whole flight. An older gs-combat has no such rule.
    let every = combat
        .as_ref()
        .and_then(|combat| object(combat, "rules"))
        .is_some_and(|rules| rules.get("pass_through_team_mates") == true.to_variant());
    flying.set("spawn", &spawn.to_variant());
    flying.set("sticks", &sticks.to_variant());
    flying.set("explodes", &explodes.to_variant());
    flying.set("pass_all", &every.to_variant());
    let through = combat
        .as_mut()
        .and_then(|combat| passes(combat, spawn))
        .filter(|sets| !sets.is_empty());
    if let Some(sets) = through.as_ref() {
        flying
            .get("passes")
            .call("append_array", &[sets.to_variant()]);
    }
    if authority
        && let Ok(def_of) = layer.get("def_of").try_to::<Callable>()
        && def_of.is_valid()
    {
        let def = if def_of.method_name() == Some("fired_def".into())
            && let Some(native) = def_of
                .object()
                .and_then(|o| o.try_cast::<super::bullets::GSSimFcBullets>().ok())
            && let Some(game) = object(layer, "_origin_game")
            && def_of.get_bound_arguments_count() == 1
        {
            native.bind().fired_def(spawn.clone(), game).to_variant()
        } else {
            def_of.call(&[spawn.to_variant()])
        };
        flying.set("def", &def);
    }
    if let Some(mut rows) = object(layer, "_rows") {
        let id = int(&rows.get("_next_id")) + 1;
        rows.set("_next_id", &id.to_variant());
        if let Some(mut flights) = object(&rows, "native") {
            enter(&mut flights, id, flying, spawn);
        }
    }
    layer.get("_live").call("append", &[flying.to_variant()]);
    layer.emit_signal("launched", &[spawn.to_variant()]);
}

/// Hands it to the flight rows, which fly it from here on.
fn enter(flights: &mut Gd<Object>, id: i64, flying: &mut Gd<Object>, spawn: &Gd<Object>) {
    let key = id.to_variant();
    let position = spawn.get("origin");
    let velocity = spawn.get("velocity");
    let fuse = int(&spawn.get("fuse_ticks"));
    let times = PackedInt64Array::from([
        int(&flying.get("age_ticks")),
        fuse,
        int(&spawn.get("life_ticks")),
    ]);
    flying.set("position", &position);
    flying.set("velocity", &velocity);
    let Ok(mut rows) = flights.clone().try_cast::<GSSimFlights>() else {
        return;
    };
    let mut rows = rows.bind_mut();
    rows.add_spawn(
        id,
        vec3(&position),
        vec3(&velocity),
        times,
        spawn.clone(),
        false,
    );
    if let Ok(passes) = flying.get("passes").try_to::<AnyArray>()
        && !passes.is_empty()
    {
        rows.set_passing(id, passes, flying.get("pass_all").booleanize());
    }
    if fuse > 0 && !flying.get("explodes").booleanize() {
        rows.set_touch(
            id,
            float(&spawn.get("radius")),
            flying.get("sticks").booleanize(),
        );
    }
    flying.set("rows", &flights.to_variant());
    flying.set("row_id", &key);
}

/// Takes it back from the rows, as far as it has flown.
pub(super) fn leave(flying: &mut Gd<Object>) {
    const FLOWN: [&str; 7] = [
        "stuck_to",
        "stuck_offset",
        "resting",
        "bounces",
        "position",
        "velocity",
        "age_ticks",
    ];
    let Some(mut rows) = object(flying, "rows").and_then(|r| r.try_cast::<GSSimFlights>().ok())
    else {
        return;
    };
    let id = int(&flying.get("row_id"));
    let flown = {
        let mut rows = rows.bind_mut();
        let values = [
            rows.stuck_to(id).to_variant(),
            rows.stuck_offset(id).to_variant(),
            rows.is_resting(id).to_variant(),
            rows.bounces_of(id).to_variant(),
            rows.position_of(id).to_variant(),
            rows.velocity_of(id).to_variant(),
            rows.age_of(id).to_variant(),
        ];
        rows.remove(id);
        values
    };
    flying.set("rows", &Variant::nil());
    for (field, value) in FLOWN.iter().zip(&flown) {
        flying.set(*field, value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_level_throw_is_lifted_and_keeps_its_speed() {
        let out = lobbed(Vector3::new(0.0, 0.0, -10.0), 9.0).unwrap();
        assert!((out.length() - 10.0).abs() < 1e-4);
        assert!((out.y - 10.0 * 9.0_f32.to_radians().sin()).abs() < 1e-4);
    }

    #[test]
    fn a_throw_at_the_feet_is_not_lifted() {
        let down = Vector3::new(0.0, -10.0, -0.1);
        let out = lobbed(down, 9.0).unwrap();
        assert!((out - down).length() < 1e-3);
        assert!(lobbed(Vector3::ZERO, 9.0).is_none());
    }
}

pub(super) fn position(flying: &Gd<Object>) -> Vector3 {
    if let Some(rows) = object(flying, "rows").and_then(|r| r.try_cast::<GSSimFlights>().ok()) {
        return rows.bind().position_of(int(&flying.get("row_id")));
    }
    vec3(&flying.get("position"))
}
pub(super) fn velocity(flying: &Gd<Object>) -> Vector3 {
    if let Some(rows) = object(flying, "rows").and_then(|r| r.try_cast::<GSSimFlights>().ok()) {
        return rows.bind().velocity_of(int(&flying.get("row_id")));
    }
    vec3(&flying.get("velocity"))
}
