//! `GSSimPlaylot`: which of Playlot's bodies, players, debris and doors have any work this tick, one call per stage.
//!
//! It only narrows. The script repeats its own test on what comes back and does the work, and a row that does not
//! read here is handed back too, so the script decides about it as it always did. Only three write, on the
//! bodies they are given: `drive` and `look_at` are a toy NPC's step, `hold_rope` a rope's.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Node3D, RigidBody3D, Script};
use godot::prelude::*;
use gs_sim_math::{Vec3, maxf};
use std::collections::HashMap;

use gs_sim_playlot::{
    RopeEnd, drive, facing, in_box, in_reach, is_due, is_fast, is_near, is_swinging, rope_pull,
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

/// The property names a prop pull reads and writes.
struct PullNames {
    prop: StringName,
    ropes: StringName,
    rope_peers: [StringName; 3],
    size_scale: StringName,
    tint: StringName,
    position: StringName,
    rotation: StringName,
    frozen: StringName,
    scale: StringName,
    net_tint: StringName,
}

impl PullNames {
    fn new() -> Self {
        let name = |text: &str| StringName::from(text);
        Self {
            prop: name("prop"),
            ropes: name("ropes"),
            rope_peers: [
                name("net_rope_peer"),
                name("net_rope1_peer"),
                name("net_rope2_peer"),
            ],
            size_scale: name("size_scale"),
            tint: name("tint"),
            position: name("net_position"),
            rotation: name("net_rotation"),
            frozen: name("net_frozen"),
            scale: name("net_scale"),
            net_tint: name("net_tint"),
        }
    }
}

/// One stock behaviour's pull. False, with nothing written, when its ropes are the script's to describe.
fn pull_one(names: &PullNames, net: &mut Gd<Object>) -> bool {
    let Ok(prop) = net.get(&names.prop).try_to::<Gd<Node3D>>() else {
        return true;
    };
    let roped = prop
        .get(&names.ropes)
        .try_to::<AnyArray>()
        .is_ok_and(|ropes| !ropes.is_empty())
        || names
            .rope_peers
            .iter()
            .any(|peer| net.get(peer).try_to::<i64>().ok() != Some(-1));
    if roped {
        return false;
    }
    let transform = prop.get_global_transform();
    net.set(&names.position, &transform.origin.to_variant());
    net.set(
        &names.rotation,
        &transform.basis.get_quaternion().to_variant(),
    );
    let scale = number(&prop.get(&names.size_scale)).unwrap_or(1.0);
    net.set(&names.scale, &scale.to_variant());
    let tint = prop.get(&names.tint);
    let painted = tint.try_to::<Color>().is_ok_and(|color| color.a > 0.0);
    let packed = if painted {
        tint.call("to_rgba32", &[])
    } else {
        0_i64.to_variant()
    };
    net.set(&names.net_tint, &packed);
    if let Ok(body) = prop.try_cast::<RigidBody3D>() {
        net.set(&names.frozen, &body.is_freeze_enabled().to_variant());
    }
    true
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPlaylot {
    names: Option<Names>,
    pull: Option<PullNames>,
    /// The liquids' splash boxes (low corner, high corner, surface), and who was wet last frame and this one.
    liquids: Vec<(Vector3, Vector3, f32)>,
    wet: HashMap<i64, bool>,
    wet_next: HashMap<i64, bool>,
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

    /// Forgets who was wet and takes the liquids' splash boxes, with each one's surface height.
    #[func]
    fn set_liquids(&mut self, boxes: AnyArray, tops: PackedFloat32Array) {
        crate::calls::hit("GSSimPlaylot.set_liquids");
        self.wet.clear();
        self.liquids = boxes
            .iter_shared()
            .zip(tops.as_slice())
            .filter_map(|(area, top)| {
                let area = area.try_to::<Aabb>().ok()?;
                Some((area.position, area.position + area.size, *top))
            })
            .collect();
    }

    /// Where a body crossed into a liquid since the last call: `players` (id to node), then the `props` (gs-props
    /// instances), then the nodes behind `nets` (id to behaviour with `prop`).
    #[func]
    fn splashes(
        &mut self,
        players: AnyDictionary,
        props: AnyArray,
        nets: AnyDictionary,
    ) -> PackedVector3Array {
        crate::calls::hit("GSSimPlaylot.splashes");
        let node_name = StringName::from("node");
        let prop_name = StringName::from("prop");
        self.wet_next.clear();
        let mut found = Vec::new();
        for (_, player) in players.iter_shared() {
            self.splash(&player, &mut found);
        }
        for instance in props.iter_shared() {
            if let Ok(Some(instance)) = object(&instance) {
                self.splash(&instance.get(&node_name), &mut found);
            }
        }
        for (_, net) in nets.iter_shared() {
            if let Ok(Some(net)) = object(&net) {
                self.splash(&net.get(&prop_name), &mut found);
            }
        }
        std::mem::swap(&mut self.wet, &mut self.wet_next);
        PackedVector3Array::from(found)
    }

    /// Writes each stock behaviour's replicated fields from its prop, as `PlaylotPropNet.pull` does. Returns the ids
    /// left to the script: another script (an NPC's, a vehicle's, a mod's) and a prop with ropes to tell or withdraw.
    #[func]
    fn pull_props(&mut self, nets: AnyDictionary, stock: Gd<Script>) -> PackedInt64Array {
        crate::calls::hit("GSSimPlaylot.pull_props");
        let names = self.pull.get_or_insert_with(PullNames::new);
        let stock = stock.instance_id();
        let mut left = Vec::new();
        for (id, net) in nets.iter_shared() {
            let Ok(id) = id.try_to::<i64>() else {
                continue;
            };
            let Ok(Some(mut net)) = object(&net) else {
                continue;
            };
            let script = net.get_script().map(|script| script.instance_id());
            if script != Some(stock) || !pull_one(names, &mut net) {
                left.push(id);
            }
        }
        PackedInt64Array::from(left)
    }
}

impl GSSimPlaylot {
    /// Notes whether the node in `value` is in a liquid, and where it splashed if it was dry last time.
    fn splash(&mut self, value: &Variant, found: &mut Vec<Vector3>) {
        let Ok(body) = value.try_to::<Gd<Node3D>>() else {
            return;
        };
        if !body.is_inside_tree() {
            return;
        }
        let key = body.instance_id().to_i64();
        // A sleeping body the physics moves has not moved since it was last asked.
        let asleep = body
            .clone()
            .try_cast::<RigidBody3D>()
            .is_ok_and(|rigid| rigid.is_sleeping() && !rigid.is_freeze_enabled());
        if asleep && let Some(&was) = self.wet.get(&key) {
            self.wet_next.insert(key, was);
            return;
        }
        let at = body.get_global_position();
        let surface = self
            .liquids
            .iter()
            .find(|(low, high, _)| in_box(vec3(at), vec3(*low), vec3(*high)))
            .map(|(_, _, top)| *top);
        self.wet_next.insert(key, surface.is_some());
        if let Some(top) = surface
            && self.wet.get(&key) == Some(&false)
        {
            found.push(Vector3::new(at.x, top, at.z));
        }
    }
}
