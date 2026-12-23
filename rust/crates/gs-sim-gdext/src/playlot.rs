//! `GSSimPlaylot`: which of Playlot's bodies, players, debris and doors have any work this tick, one call per stage.
//!
//! It only narrows. The script repeats its own test on what comes back and does the work, and a row that does not
//! read here is handed back too, so the script decides about it as it always did. Only three write, on the
//! bodies they are given: `drive` and `look_at` are a toy NPC's step, `hold_rope` a rope's.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Node3D, RigidBody3D};
use godot::prelude::*;
use gs_sim_math::{Vec3, maxf};
use gs_sim_playlot::{
    RopeEnd, drive, facing, in_reach, is_due, is_fast, is_near, is_swinging, rope_pull,
};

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

fn vec3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

/// Whether the body of `prop` is in the spinner's reach; `Err` when the row does not read.
fn prop_in_reach(names: &Names, prop: &Variant, centre: Vec3, reach: f64) -> Result<bool, ()> {
    let prop = object(prop)?.ok_or(())?;
    let Some(node) = object(&prop.get(&names.node))? else {
        return Ok(false);
    };
    let Ok(body) = node.try_cast::<RigidBody3D>() else {
        return Ok(false);
    };
    if !body.is_inside_tree() {
        return Err(());
    }
    Ok(in_reach(vec3(body.get_global_position()), centre, reach))
}

/// Stops `body` turning and points it along `direction`, upright. False when there is no direction.
fn face(body: &mut Gd<RigidBody3D>, direction: Vec3) -> bool {
    let Some(rows) = facing(direction) else {
        return false;
    };
    let rows = rows.map(|r| Vector3::new(r.x, r.y, r.z));
    body.set_angular_velocity(Vector3::ZERO);
    let mut at = body.get_global_transform();
    at.basis = Basis::from_rows(rows[0], rows[1], rows[2]);
    body.set_global_transform(at);
    true
}

fn rope_end(body: &Gd<RigidBody3D>, local: Vector3) -> RopeEnd {
    let inv_mass = if body.is_freeze_enabled() {
        0.0
    } else {
        1.0 / maxf(f64::from(body.get_mass()), 0.001)
    };
    RopeEnd {
        at: vec3(body.to_global(local)),
        centre: vec3(body.get_global_position()),
        linear: vec3(body.get_linear_velocity()),
        angular: vec3(body.get_angular_velocity()),
        inv_mass,
    }
}

/// Gives `body` the impulse `along * size` at the knot of `end`.
fn tug(body: &mut Gd<RigidBody3D>, end: &RopeEnd, along: Vec3, size: f64) {
    let push = along.scale(size);
    let at = end.at - end.centre;
    body.apply_impulse_ex(Vector3::new(push.x, push.y, push.z))
        .position(Vector3::new(at.x, at.y, at.z))
        .done();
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

    /// Where in `props` (gs-props instances) the bodies within `reach` of `centre` along the ground are.
    #[func]
    fn near_bodies(&mut self, props: AnyArray, centre: Vector3, reach: f64) -> PackedInt32Array {
        crate::calls::hit("GSSimPlaylot.near_bodies");
        let names = self.names.get_or_insert_with(Names::new);
        let centre = vec3(centre);
        let found: Vec<i32> = props
            .iter_shared()
            .enumerate()
            .filter(|(_, prop)| prop_in_reach(names, prop, centre, reach).unwrap_or(true))
            .map(|(at, _)| index(at))
            .collect();
        PackedInt32Array::from(found)
    }

    /// The positions of the `nodes` within `radius` of `node`, in order, without `node` itself and any that are gone.
    #[func]
    fn near_nodes(&self, nodes: AnyArray, node: Gd<Node3D>, radius: f64) -> PackedVector3Array {
        crate::calls::hit("GSSimPlaylot.near_nodes");
        let centre = vec3(node.get_global_position());
        let found: Vec<Vector3> = nodes
            .iter_shared()
            .filter_map(|other| object(&other).ok()??.try_cast::<Node3D>().ok())
            .filter(|other| *other != node)
            .map(|other| other.get_global_position())
            .filter(|at| is_near(vec3(*at), centre, radius))
            .collect();
        PackedVector3Array::from(found)
    }

    /// Pulls `body` toward `speed` along `direction` on the ground axes and faces it there. False when it was left alone.
    #[func]
    fn drive(
        &self,
        mut body: Gd<RigidBody3D>,
        direction: Vector3,
        speed: f64,
        delta: f64,
        grip: f64,
    ) -> bool {
        crate::calls::hit("GSSimPlaylot.drive");
        let current = vec3(body.get_linear_velocity());
        let Some(next) = drive(current, vec3(direction), speed, delta, grip) else {
            return false;
        };
        body.set_linear_velocity(Vector3::new(next.x, next.y, next.z));
        face(&mut body, vec3(direction))
    }

    /// Stops `body` turning and points it along `direction`, upright. False when it was left alone.
    #[func]
    fn look_at(&self, mut body: Gd<RigidBody3D>, direction: Vector3) -> bool {
        crate::calls::hit("GSSimPlaylot.look_at");
        face(&mut body, vec3(direction))
    }

    /// Pulls the ends of a rope longer than `length` back together: `a_local` on `a`, and `b_local` on `b`, or a point in the
    /// world when `b` is null. False while it is slack.
    #[func]
    #[allow(clippy::too_many_arguments)] // the rope's own fields, one call a rope
    fn hold_rope(
        &self,
        mut a: Gd<RigidBody3D>,
        b: Option<Gd<RigidBody3D>>,
        a_local: Vector3,
        b_local: Vector3,
        length: f64,
        bias: f64,
        delta: f64,
    ) -> bool {
        crate::calls::hit("GSSimPlaylot.hold_rope");
        let near = rope_end(&a, a_local);
        let far = b.as_ref().map_or_else(
            || RopeEnd {
                at: vec3(b_local),
                centre: vec3(b_local),
                linear: Vec3::new(0.0, 0.0, 0.0),
                angular: Vec3::new(0.0, 0.0, 0.0),
                inv_mass: 0.0,
            },
            |body| rope_end(body, b_local),
        );
        let Some((along, size)) = rope_pull(&near, &far, length, bias, delta) else {
            return false;
        };
        if near.inv_mass > 0.0 {
            tug(&mut a, &near, -along, size);
        }
        if let Some(mut b) = b.filter(|_| far.inv_mass > 0.0) {
            tug(&mut b, &far, along, size);
        }
        true
    }
}
