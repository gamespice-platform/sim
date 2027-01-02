//! `PlaylotPlayer._on_simulated`: what changes where a player ends a simulated tick (water, a mod's `post_move_fn`, a toy
//! that throws them, the prop or roundabout that carries them).
//!
//! [method GSSimPlaylotTick.after_move] is connected straight to the controller's `simulated`, so a served row, a client's
//! replay and a suite's own tick all run it with no script call for a player nothing happens to. A hook a class of gs-props
//! or gs-player-controller overrides is called for the players it concerns.

use godot::builtin::{Aabb, AnyArray, AnyDictionary};
use godot::classes::{Node, Node3D, ProjectSettings, RigidBody3D};
use godot::obj::InstanceId;
use godot::prelude::*;

use super::tick::GSSimPlaylotTick;
use super::{child, flag, number, object};
use crate::stock::Stock;

/// `GSFpsState.Mode`.
const MODE_GROUND: i64 = 0;
const MODE_AIR: i64 = 1;
const MODE_NOCLIP: i64 = 2;
/// `PlaylotPlayerBase.MASS_KG`.
const MASS_KG: f64 = 80.0;
/// How near a launcher or a roundabout has to stand to be asked, squared (`GSPropBodyBox`).
const NEAR_SQ: f32 = 9.0;

static SWIM: Stock = Stock::new("gs_fps_swim_mode.gd", &["update", "is_in", "surface_at"]);
/// What a class of `GSPropCarry` may override.
pub(crate) static CARRY: Stock = Stock::new(
    "gs_prop_carry.gd",
    &["ride", "stand", "velocity_at", "prop_under"],
);
static SPAWNER: Stock = Stock::new("gs_prop_spawner.gd", &["prop_for_node"]);
static BOX: Stock = Stock::new("gs_prop_toy_box.gd", &["launch_for", "carry_for"]);
static TOY: Stock = Stock::new("gs_prop_toy.gd", &["launch_for", "carry", "_world_spin"]);
const BOX_LAUNCH: u32 = 1;
const BOX_CARRY: u32 = 2;
const TOY_LAUNCH: u32 = 1;
const TOY_CARRY: u32 = 2 | 4;

/// How fast a toy turns: its row in the swings, or its own variable when it swings itself.
fn spin_of(toy: &Gd<Object>) -> Vector3 {
    let row = toy.get("_row").try_to::<i64>().unwrap_or(-1);
    match toy
        .get("_swings")
        .try_to::<Gd<crate::toy_swings::GSSimToySwings>>()
    {
        Ok(swings) if row >= 0 => swings.bind().spin_of(row),
        _ => super::vector(toy, "_spin"),
    }
}

/// What the after-move reads of a `GSFpsState`, off its packed columns.
pub(crate) struct Feet {
    pub(crate) at: Vector3,
    pub(crate) velocity: Vector3,
    pub(crate) mode: i64,
    pub(crate) ground: i64,
}

impl Feet {
    #[allow(clippy::cast_possible_truncation)] // the columns' own widths
    pub(crate) fn of(state: &Gd<Object>) -> Option<Self> {
        let columns = state.get("_f").try_to::<PackedFloat64Array>().ok()?;
        let f = columns.as_slice();
        if f.len() < 12 {
            return None;
        }
        let vector = |at: usize| Vector3::new(f[at] as f32, f[at + 1] as f32, f[at + 2] as f32);
        Some(Self {
            at: vector(0),
            velocity: vector(3),
            mode: f[9] as i64,
            ground: ((f[11] as i64) << 32) | f[10] as i64,
        })
    }
}

fn length_xz(v: Vector3) -> f32 {
    Vector2::new(v.x, v.z).length()
}

fn kind_of(toy: &Gd<Object>) -> String {
    toy.get("kind").stringify().to_string()
}

/// The `Vector3` under `key` of the dictionary a script hook answered; None for an empty one.
fn answered(value: &Variant, key: &str) -> Option<Vector3> {
    let table = value.try_to::<AnyDictionary>().ok()?;
    table.get(key)?.try_to::<Vector3>().ok()
}

/// The object `id` names, while it lives.
pub(crate) fn instance(id: i64) -> Option<Gd<Object>> {
    Gd::try_from_instance_id(InstanceId::try_from_i64(id)?).ok()
}

/// `GSFpsSwimMode.update`, called only for a player whose waist is in the water and who is not swimming yet.
fn swim(player: &Gd<Object>, state: &Gd<Object>, feet: &Feet) {
    let Some(mut mode) = child(player, "swim") else {
        return;
    };
    if SWIM.own(&mode) == 0 {
        let id = mode.get("mode_id").try_to_relaxed::<i64>().unwrap_or(-1);
        if id < 0 || feet.mode == id || feet.mode == MODE_NOCLIP {
            return;
        }
        let Ok(volumes) = mode.get("volumes").try_to::<AnyArray>() else {
            return;
        };
        if volumes.is_empty() {
            return;
        }
        #[allow(clippy::cast_possible_truncation)] // a Vector3's width
        let waist = feet.at + Vector3::UP * number(&mode.get("waist")).unwrap_or(1.0) as f32;
        if !volumes
            .iter_shared()
            .any(|v| v.try_to::<Aabb>().is_ok_and(|b| b.contains_point(waist)))
        {
            return;
        }
    }
    let Some(motor) = child(player, "controller").and_then(|c| child(&c, "motor")) else {
        return;
    };
    mode.call("update", &[motor.to_variant(), state.to_variant()]);
}

/// `GSPropBody.launch_for`: the velocity a bouncer or a pad under `feet` throws somebody at.
fn toy_launch(toy: &Gd<Object>, feet: Vector3, velocity: Vector3) -> Option<Vector3> {
    if TOY.own(toy) & TOY_LAUNCH != 0 {
        let out = toy
            .clone()
            .call("launch_for", &[feet.to_variant(), velocity.to_variant()])
            .try_to::<Vector3>()
            .ok()?;
        return out.is_finite().then_some(out);
    }
    if velocity.y > 0.5 {
        return None;
    }
    let kind = kind_of(toy);
    if kind != "bouncer" && kind != "pad" {
        return None;
    }
    let frame = toy
        .clone()
        .try_cast::<Node3D>()
        .ok()?
        .get_global_transform();
    let local = frame.affine_inverse() * feet;
    let size = super::vector(toy, "_size");
    if (local.y - size.y).abs() > 0.15 {
        return None;
    }
    let launch = toy
        .get("def")
        .try_to::<AnyDictionary>()
        .ok()
        .and_then(|def| def.get("launch"))
        .and_then(|v| v.try_to::<Vector3>().ok())
        .unwrap_or(Vector3::ZERO);
    if kind == "bouncer" {
        if f64::from(length_xz(local)) > f64::from(size.x) * 0.5 * 0.85 {
            return None;
        }
        return Some(Vector3::new(
            velocity.x,
            launch.y.max(-velocity.y * 0.5),
            velocity.z,
        ));
    }
    if local.x.abs() > size.x * 0.5 || local.z.abs() > size.z * 0.5 {
        return None;
    }
    Some(frame.basis * launch + Vector3::new(velocity.x, 0.0, velocity.z) * 0.25)
}

/// `GSPropBodyBox.launch_for`: the throw and which toy's.
fn launch(toys: &Gd<Object>, feet: Vector3, velocity: Vector3) -> Option<(Vector3, i64)> {
    let all = toys.get("toys").try_to::<AnyArray>().ok()?;
    let listed = toys
        .get("_launchers_of")
        .try_to_relaxed::<i64>()
        .unwrap_or(-1);
    // The box makes its list of launchers in its own script when the toys changed: once a map.
    if BOX.own(toys) & BOX_LAUNCH != 0 || usize::try_from(listed).ok() != Some(all.len()) {
        let out = toys
            .clone()
            .call("launch_for", &[feet.to_variant(), velocity.to_variant()]);
        let index = out.try_to::<AnyDictionary>().ok()?.get("index")?;
        return Some((
            answered(&out, "velocity")?,
            index.try_to_relaxed().unwrap_or(-1),
        ));
    }
    if !child(toys, "rules").is_some_and(|rules| flag(&rules, "enabled")) {
        return None;
    }
    let launchers = toys.get("_launchers").try_to::<AnyArray>().ok()?;
    launchers.iter_shared().find_map(|value| {
        let toy = object(&value)?;
        let at = toy.clone().try_cast::<Node3D>().ok()?.get_global_position();
        if at.distance_squared_to(feet) > NEAR_SQ {
            return None;
        }
        let thrown = toy_launch(&toy, feet, velocity)?;
        Some((thrown, toy.get("index").try_to_relaxed().unwrap_or(-1)))
    })
}

/// `GSPropBody.carry`: how far a turning roundabout moves somebody standing on it.
fn toy_carry(toy: &Gd<Object>, feet: Vector3, delta: f64) -> Option<Vector3> {
    if TOY.own(toy) & TOY_CARRY != 0 {
        let out = toy
            .clone()
            .call("carry", &[feet.to_variant(), delta.to_variant()]);
        return answered(&out, "offset");
    }
    if delta <= 0.0 || kind_of(toy) != "spinner" {
        return None;
    }
    let body = child(toy, "body")?.try_cast::<Node3D>().ok()?;
    let spin = if flag(toy, "authoritative") {
        let basis = toy.clone().try_cast::<Node3D>().ok()?.get_global_basis();
        basis * spin_of(toy)
    } else {
        super::vector(toy, "_shown_spin")
    };
    let spin = f64::from(spin.y);
    if spin.abs() < 0.01 {
        return None;
    }
    let local = feet - body.get_global_position();
    let reach = f64::from(super::vector(toy, "_size").x) * 0.5 + 0.1;
    if f64::from(length_xz(local)) > reach || local.y.abs() > 0.3 {
        return None;
    }
    #[allow(clippy::cast_possible_truncation)] // a Basis' width
    let moved = local.rotated(Vector3::UP, (spin * delta) as f32);
    Some(Vector3::new(moved.x - local.x, 0.0, moved.z - local.z))
}

/// `GSPropBodyBox.toy_of`: the toy a collider belongs to.
fn toy_of(collider: &Gd<Object>) -> Option<Gd<Object>> {
    if !collider.has_meta("gs_prop_toy") {
        return None;
    }
    object(&collider.get_meta("gs_prop_toy"))
}

/// `GSPropBodyBox.carry_for`: the roundabout underfoot, or near when the feet are on nothing known.
fn spun(
    toys: &Gd<Object>,
    feet: Vector3,
    delta: f64,
    ground: Option<&Gd<Object>>,
    id: i64,
) -> Option<Vector3> {
    if BOX.own(toys) & BOX_CARRY != 0 {
        let out = toys.clone().call(
            "carry_for",
            &[feet.to_variant(), delta.to_variant(), id.to_variant()],
        );
        return answered(&out, "offset");
    }
    if id != 0 {
        let toy = toy_of(ground?)?;
        if !child(toys, "rules").is_some_and(|rules| flag(&rules, "enabled"))
            || kind_of(&toy) != "spinner"
        {
            return None;
        }
        return toy_carry(&toy, feet, delta);
    }
    if !child(toys, "rules").is_some_and(|rules| flag(&rules, "enabled")) {
        return None;
    }
    let all = toys.get("toys").try_to::<AnyArray>().ok()?;
    all.iter_shared().find_map(|value| {
        let toy = object(&value)?;
        let at = toy.clone().try_cast::<Node3D>().ok()?.get_global_position();
        if at.distance_squared_to(feet) >= NEAR_SQ || kind_of(&toy) != "spinner" {
            return None;
        }
        toy_carry(&toy, feet, delta)
    })
}

/// `GSPropCarry.prop_under`: the rideable prop the collider belongs to.
pub(crate) fn prop_under(spawner: &Gd<Object>, ground: &Gd<Object>) -> Option<Gd<Object>> {
    let node = ground.clone().try_cast::<Node>().ok()?;
    let prop = if SPAWNER.own(spawner) == 0 {
        let props = spawner.get("_props").try_to::<AnyDictionary>().ok()?;
        let mut walk = Some(node);
        loop {
            let at = walk?;
            if let Some(found) = props
                .get(at.instance_id().to_i64())
                .and_then(|v| object(&v))
            {
                break found;
            }
            walk = at.get_parent();
        }
    } else {
        object(&spawner.clone().call("prop_for_node", &[node.to_variant()]))?
    };
    (flag(&prop, "alive") && flag(&child(&prop, "def")?, "rideable")).then_some(prop)
}

/// The loose body of the prop under somebody.
fn ridden(spawner: &Gd<Object>, ground: &Gd<Object>) -> Option<Gd<RigidBody3D>> {
    let prop = prop_under(spawner, ground)?;
    let body = child(&prop, "node")?.try_cast::<RigidBody3D>().ok()?;
    (!body.is_freeze_enabled()).then_some(body)
}

/// `GSPropCarry.ride`: the player's weight on the prop, and how far it carries them this tick.
#[allow(clippy::cast_possible_truncation)] // a Vector3's width
pub(crate) fn surf(
    carry: &Gd<Object>,
    feet: Vector3,
    mass: f64,
    delta: f64,
    ground: Option<&Gd<Object>>,
    id: i64,
) -> Vector3 {
    if CARRY.own(carry) != 0 {
        return carry
            .clone()
            .call(
                "ride",
                &[
                    id.to_variant(),
                    feet.to_variant(),
                    mass.to_variant(),
                    delta.to_variant(),
                ],
            )
            .try_to()
            .unwrap_or(Vector3::ZERO);
    }
    if let Some(mut body) = ground.and_then(|g| ridden(&child(carry, "_spawner")?, g)) {
        let lever = feet - body.get_global_position();
        let gravity =
            number(&ProjectSettings::singleton().get_setting("physics/3d/default_gravity"))
                .unwrap_or(9.8);
        let weight = mass * gravity * number(&carry.get("weight_scale")).unwrap_or(0.6) * delta;
        body.apply_impulse_ex(Vector3::DOWN * weight as f32)
            .position(lever)
            .done();
        let mut velocity = body.get_linear_velocity() + body.get_angular_velocity().cross(lever);
        let most = number(&carry.get("max_carry_speed")).unwrap_or(60.0) as f32;
        if velocity.length() > most {
            velocity = velocity.normalized_or_zero() * most;
        }
        let lift = velocity * delta as f32;
        if lift != Vector3::ZERO {
            return lift;
        }
    }
    child(carry, "toys")
        .and_then(|toys| spun(&toys, feet, delta, ground, id))
        .unwrap_or(Vector3::ZERO)
}

/// `PlaylotPlayer._ride_prop`: carried by what is underfoot. Written into the state as well as the node, since the next move
/// starts from the state.
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)] // a tick rate and a Vector3's width
fn ride(player: &mut Gd<Object>, state: &mut Gd<Object>, feet: &Feet) {
    let Some(carry) = child(player, "carry") else {
        return;
    };
    let rate = child(player, "controller")
        .and_then(|c| c.get("tick_rate").try_to_relaxed::<i64>().ok())
        .unwrap_or(1)
        .max(1);
    let step = 1.0 / rate as f64;
    let ground = instance(feet.ground);
    let enabled = player
        .get("carry_enabled_fn")
        .try_to::<Callable>()
        .ok()
        .filter(Callable::is_valid);
    // Asked only of somebody standing on something that could carry them, or a class that wants every rider.
    let mirrored = ground
        .as_ref()
        .filter(|g| g.has_meta("mirror_velocity") && g.is_class("Node"))
        .and_then(|g| g.get_meta("mirror_velocity").try_to::<Vector3>().ok());
    let candidate = CARRY.own(&carry) != 0
        || mirrored.is_some()
        || ground
            .as_ref()
            .and_then(|g| ridden(&child(&carry, "_spawner")?, g))
            .is_some();
    let surfing = candidate && enabled.is_none_or(|f| f.call(&[]).booleanize());
    let mut lift = if surfing {
        surf(&carry, feet.at, MASS_KG, step, ground.as_ref(), feet.ground)
    } else {
        child(&carry, "toys")
            .and_then(|toys| spun(&toys, feet.at, step, ground.as_ref(), feet.ground))
            .unwrap_or(Vector3::ZERO)
    };
    if surfing
        && lift == Vector3::ZERO
        && let Some(velocity) = mirrored
    {
        lift = velocity * step as f32;
    }
    if lift == Vector3::ZERO {
        return;
    }
    let at = feet.at + lift;
    state.set("position", &at.to_variant());
    place(player, at);
    let carried = number(&player.get("carried_metres")).unwrap_or(0.0) + f64::from(lift.length());
    player.set("carried_metres", &carried.to_variant());
}

/// Puts the node on its feet; a node already there is not touched.
pub(crate) fn place(player: &Gd<Object>, at: Vector3) {
    if let Ok(mut node) = player.clone().try_cast::<Node3D>()
        && node.get_global_position() != at
    {
        node.set_global_position(at);
    }
}

#[godot_api(secondary)]
impl GSSimPlaylotTick {
    /// The controller's `simulated`, bound to its player: the node put on the feet, then the water, `post_move_fn`, the toy
    /// that throws and the prop that carries, in that order. A run timer is fed after this and sees where the player ended.
    #[func]
    fn after_move(&self, _tick: i64, state: Option<Gd<Object>>, player: Option<Gd<Object>>) {
        crate::calls::hit("GSSimPlaylotTick.after_move");
        let (Some(mut state), Some(mut player)) = (state, player) else {
            return;
        };
        let Some(feet) = Feet::of(&state) else {
            return;
        };
        place(&player, feet.at);
        let riding = flag(&player, "riding");
        if !riding {
            swim(&player, &state, &feet);
        }
        if let Ok(hook) = player.get("post_move_fn").try_to::<Callable>()
            && hook.is_valid()
        {
            hook.call(&[player.to_variant(), state.to_variant()]);
        }
        if riding {
            return;
        }
        // The water and the hook may have moved them or changed their mode.
        let Some(feet) = Feet::of(&state) else {
            return;
        };
        if feet.mode != MODE_GROUND {
            return;
        }
        if let Some((velocity, index)) =
            child(&player, "toys").and_then(|toys| launch(&toys, feet.at, feet.velocity))
        {
            state.set("velocity", &velocity.to_variant());
            // At once, as a jump leaves the ground, or the motor's ground snap holds them down.
            state.set("mode", &MODE_AIR.to_variant());
            state.set("time_since_grounded", &1000.0.to_variant());
            if let Ok(bounced) = player.get("bounced_fn").try_to::<Callable>()
                && bounced.is_valid()
            {
                bounced.call(&[index.to_variant()]);
            }
            return;
        }
        ride(&mut player, &mut state, &feet);
    }
}
