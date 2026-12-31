//! `GSSimNpcSteer`: a tick's NPC bodies steered and turned in one call.
//!
//! gs-npc's `GSNpcBrain.steer_toward` and `face` for a list of bodies, one after another in the list's
//! order, so a body meets the ones before it where they already moved to, as the script's do.

use crate::names::{alive, names, read, write};
use godot::builtin::AnyArray;
use godot::builtin::math::ApproxEq;
use godot::classes::{CharacterBody2D, CharacterBody3D, Node2D, Node3D, RigidBody2D, RigidBody3D};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_npcai::steer;

pub(crate) fn math(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

pub(crate) fn godot_vec(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

pub(crate) fn wandered(angle: f64, jitter: f64, seed: i64) -> f64 {
    steer::wander(angle, jitter, seed.to_variant().hash_u32())
}

/// A steering brain's whole decision: the seek to `goal`, a wander from `angle` when it is `Vector3::INF`, with 0.6 of
/// `apart`. Answers the flat unit direction, or zero, and the wander angle.
pub(crate) fn wish(
    here: Vector3,
    goal: Vector3,
    apart: Vector3,
    angle: f64,
    jitter: f64,
    seed: i64,
) -> (Vector3, f64) {
    let (wanted, angle) = if goal.x.is_finite() {
        (steer::seek(math(here), math(goal)), angle)
    } else {
        let angle = wandered(angle, jitter, seed);
        (steer::angle_to_direction(angle), angle)
    };
    let dir = wanted + math(apart).scale(0.6);
    let flat = Vec3::new(dir.x, 0.0, dir.z);
    if f64::from(flat.length()) > 0.001 {
        (godot_vec(flat.normalized()), angle)
    } else {
        (Vector3::ZERO, angle)
    }
}

/// The horizontal way from `at` to `to`; `None` when they are as good as above one another.
fn heading(at: Vector3, to: Vector3) -> Option<Vec3> {
    let d = to - at;
    let flat = Vec3::new(d.x, 0.0, d.z);
    (f64::from(flat.length()) >= 0.001).then(|| flat.normalized())
}

/// A walker's velocity for this step: the wanted horizontal, and gravity or the floor on `y`.
fn walk(velocity_y: f32, heading: Vec3, speed: f64, on_floor: bool, delta: f64) -> Vector3 {
    let wanted = heading.scale(speed);
    let y = if on_floor {
        0.0
    } else {
        (f64::from(velocity_y) - 9.8 * delta) as f32
    };
    Vector3::new(wanted.x, y, wanted.z)
}

/// Turns `body` along `heading` from where it is now, as `GSNpcBrain.face`.
fn face(body: &mut Gd<Node3D>, heading: Vec3) {
    if f64::from(heading.length()) < 0.001 {
        return;
    }
    let ahead = heading.normalized();
    let origin = body.get_global_position();
    let target = origin + Vector3::new(ahead.x, ahead.y, ahead.z);
    if origin.is_finite() && !target.approx_eq(&origin) {
        body.look_at(target);
    }
}

/// One body's step toward `to`, without its turn; the way it went, or `None` when it is there already.
fn move_one(body: &mut Gd<Node3D>, to: Vector3, speed: f64, delta: f64) -> Option<Vec3> {
    let way = heading(body.get_global_position(), to)?;
    if let Ok(mut walker) = body.clone().try_cast::<CharacterBody3D>() {
        let (y, floor) = (walker.get_velocity().y, walker.is_on_floor());
        walker.set_velocity(walk(y, way, speed, floor, delta));
        walker.move_and_slide();
    } else if let Ok(mut rigid) = body.clone().try_cast::<RigidBody3D>() {
        let wanted = way.scale(speed);
        // `y` stays the body's own, or gravity and every impulse would be cancelled.
        let y = rigid.get_linear_velocity().y;
        rigid.set_linear_velocity(Vector3::new(wanted.x, y, wanted.z));
    } else {
        let step = way.scale(speed).scale(delta);
        let at = body.get_global_position();
        body.set_global_position(at + Vector3::new(step.x, step.y, step.z));
    }
    Some(way)
}

/// One body's step toward `to` and its turn; false when it is there already.
fn steer_one(mut body: Gd<Node3D>, to: Vector3, speed: f64, delta: f64) -> bool {
    let Some(way) = move_one(&mut body, to, speed, delta) else {
        return false;
    };
    face(&mut body, way);
    true
}

/// One step of a 2D or 3D body; without `turn`, the unit way a 3D one went (zero: it was there already, or is 2D).
pub(crate) fn step_any(node: Gd<Node>, to: Vector3, speed: f64, delta: f64, turn: bool) -> Vector3 {
    let mut body = match node.try_cast::<Node3D>() {
        Ok(body) => body,
        Err(node) => {
            if let Ok(body) = node.try_cast::<Node2D>() {
                steer_flat(body, to, speed, delta);
            }
            return Vector3::ZERO;
        }
    };
    let Some(way) = move_one(&mut body, to, speed, delta) else {
        return Vector3::ZERO;
    };
    if turn {
        face(&mut body, way);
        return Vector3::ZERO;
    }
    godot_vec(way)
}

/// Turns a 2D or 3D body along the horizontal part of `direction`.
pub(crate) fn face_any(node: Gd<Node>, direction: Vector3) {
    let flat = Vec3::new(direction.x, 0.0, direction.z);
    if f64::from(flat.length()) < 0.001 {
        return;
    }
    match node.try_cast::<Node3D>() {
        Ok(mut body) => face(&mut body, flat),
        Err(node) => {
            if let Ok(mut body) = node.try_cast::<Node2D>() {
                body.set_global_rotation(flat.z.atan2(flat.x));
            }
        }
    }
}

/// Stops a body's horizontal movement; a rigid or walking 3D body keeps its `y`.
pub(crate) fn halt_any(node: Gd<Node>) {
    let node = match node.try_cast::<CharacterBody3D>() {
        Ok(mut walker) => {
            let y = walker.get_velocity().y;
            walker.set_velocity(Vector3::new(0.0, y, 0.0));
            return;
        }
        Err(node) => node,
    };
    let node = match node.try_cast::<RigidBody3D>() {
        Ok(mut rigid) => {
            let y = rigid.get_linear_velocity().y;
            rigid.set_linear_velocity(Vector3::new(0.0, y, 0.0));
            return;
        }
        Err(node) => node,
    };
    match node.try_cast::<RigidBody2D>() {
        Ok(mut rigid) => rigid.set_linear_velocity(Vector2::ZERO),
        Err(node) => {
            if let Ok(mut walker) = node.try_cast::<CharacterBody2D>() {
                walker.set_velocity(Vector2::ZERO);
            }
        }
    }
}

/// A 2D body's step toward `to`, whose `x` and `z` are the plane's; false when it is there already.
fn steer_flat(mut body: Gd<Node2D>, to: Vector3, speed: f64, delta: f64) -> bool {
    let at = body.get_global_position();
    let Some(way) = heading(Vector3::new(at.x, 0.0, at.y), to) else {
        return false;
    };
    let wanted = way.scale(speed);
    let velocity = Vector2::new(wanted.x, wanted.z);
    if let Ok(mut rigid) = body.clone().try_cast::<RigidBody2D>() {
        rigid.set_linear_velocity(velocity);
    } else if let Ok(mut walker) = body.clone().try_cast::<CharacterBody2D>() {
        walker.set_velocity(velocity);
        walker.move_and_slide();
    } else {
        let step = wanted.scale(delta);
        body.set_global_position(at + Vector2::new(step.x, step.z));
    }
    body.set_global_rotation(way.z.atan2(way.x));
    true
}

/// Which bodies a call steers.
#[derive(Clone, Copy, PartialEq)]
enum Bodies {
    Solid,
    Any,
}

fn steer_all(
    bodies: Bodies,
    nodes: &VarArray,
    targets: &[Vector3],
    speeds: &[f64],
    deltas: &[f64],
) -> i64 {
    let n = nodes.len();
    if targets.len() != n || speeds.len() != n || deltas.len() != n {
        return -1;
    }
    let mut steered = 0;
    for (i, ((&to, &speed), &delta)) in targets.iter().zip(speeds).zip(deltas).enumerate() {
        let Some(node) = nodes.get(i) else {
            continue;
        };
        if let Ok(Some(body)) = node.try_to::<Option<Gd<Node3D>>>() {
            steered += i64::from(steer_one(body, to, speed, delta));
        } else if bodies == Bodies::Any
            && let Ok(Some(body)) = node.try_to::<Option<Gd<Node2D>>>()
        {
            steered += i64::from(steer_flat(body, to, speed, delta));
        }
    }
    steered
}

names!(Queued { slot = "_steer_slot", npc, alive, node });

/// `GSNpcSteering.flush`: takes out what was settled, asked again or died since, moves the rest in order and frees
/// their slots. Answers the bodies moved, or -1 when the lists do not match.
fn flush(
    brains: &AnyArray,
    nodes: &AnyArray,
    targets: &[Vector3],
    speeds: &[f64],
    deltas: &[f64],
) -> i64 {
    let keys = Queued::default();
    let mut waiting = Vec::with_capacity(brains.len());
    let mut bodies = VarArray::new();
    for (i, (brain, node)) in brains.iter_shared().zip(nodes.iter_shared()).enumerate() {
        let brain = brain
            .try_to::<Option<Gd<Object>>>()
            .ok()
            .flatten()
            .filter(|brain| {
                read::<i64>(brain, &keys.slot) == i as i64
                    && alive::<Object>(brain, &keys.npc).is_some_and(|npc| {
                        read::<bool>(&npc, &keys.alive)
                            && alive::<Object>(&npc, &keys.node).is_some()
                    })
            });
        bodies.push(&brain.as_ref().map_or_else(Variant::nil, |_| node));
        waiting.extend(brain);
    }
    let steered = steer_all(Bodies::Any, &bodies, targets, speeds, deltas);
    for mut brain in waiting {
        write(&mut brain, &keys.slot, -1_i64);
    }
    steered
}

const FACE: u32 = 1;
const STEER_BODY: u32 = 1 << 1;
pub(crate) const STEER_TOWARD: u32 = 1 << 2;

static BRAIN: crate::stock::Stock =
    crate::stock::Stock::new("gs_npc_brain.gd", &["face", "_steer_body", "steer_toward"]);

/// Which of its steering methods a brain's class has its own of.
pub(crate) fn own(brain: &Gd<Object>) -> u32 {
    BRAIN.own(brain)
}

crate::names::names!(Queue {
    append,
    face,
    set,
    steer_slot = "_steer_slot",
    steer_body = "_steer_body",
    brains = "_brains",
    nodes = "_nodes",
    targets = "_targets",
    speeds = "_speeds",
    deltas = "_deltas",
    settled,
    enabled,
    open = "_open",
    native_steered,
});

thread_local! {
    static QUEUE: Queue = Queue::default();
}

/// `GSNpcSteering.begin`: collects this tick's steers when it is enabled.
pub(crate) fn open_queue(steering: &Gd<Object>) {
    QUEUE.with(|k| {
        let on: bool = read(steering, &k.enabled);
        write(&mut steering.clone(), &k.open, on);
    });
}

/// `GSNpcSteering.flush`: moves every queued body, in the order the brains asked, and empties the queue.
pub(crate) fn flush_queue(steering: &Gd<Object>) {
    QUEUE.with(|k| {
        let mut steering = steering.clone();
        write(&mut steering, &k.open, false);
        let mut brains = crate::names::read_array(&steering, &k.brains);
        if brains.is_empty() {
            return;
        }
        let mut nodes = crate::names::read_array(&steering, &k.nodes);
        let targets: PackedVector3Array = read(&steering, &k.targets);
        let speeds: PackedFloat64Array = read(&steering, &k.speeds);
        let deltas: PackedFloat64Array = read(&steering, &k.deltas);
        let moved = flush(
            &brains,
            &nodes,
            targets.as_slice(),
            speeds.as_slice(),
            deltas.as_slice(),
        );
        let steered = read::<i64>(&steering, &k.native_steered) + moved.max(0);
        write(&mut steering, &k.native_steered, steered);
        brains.clear();
        nodes.clear();
        write(&mut steering, &k.targets, PackedVector3Array::new());
        write(&mut steering, &k.speeds, PackedFloat64Array::new());
        write(&mut steering, &k.deltas, PackedFloat64Array::new());
    });
}

/// Queues `brain`'s step; false when it must move now: the queue is shut, or its class moves or turns the body itself.
pub(crate) fn enqueue(
    steering: &Gd<Object>,
    brain: &Gd<Object>,
    node: &Gd<Node>,
    to: Vector3,
    speed: f64,
    delta: f64,
) -> bool {
    QUEUE.with(|k| {
        if !read::<bool>(steering, &k.open) || own(brain) & (FACE | STEER_BODY) != 0 {
            return false;
        }
        let brains = steering.get(&k.brains);
        let slot = brains.try_to::<AnyArray>().map_or(0, |rows| rows.len());
        write(&mut brain.clone(), &k.steer_slot, slot as i64);
        brains.call(&k.append, &[brain.to_variant()]);
        for (row, value) in [
            (&k.nodes, node.to_variant()),
            (&k.targets, to.to_variant()),
            (&k.speeds, speed.to_variant()),
            (&k.deltas, delta.to_variant()),
        ] {
            steering.get(row).call(&k.append, &[value]);
        }
        true
    })
}

/// `GSNpcBrain._steer_body`: the step, then the turn. A brain with its own `face` is asked for the turn.
fn step_brain(brain: &Gd<Object>, node: Gd<Node>, to: Vector3, speed: f64, delta: f64) {
    let turn = own(brain) & FACE == 0;
    let way = step_any(node, to, speed, delta, turn);
    if way != Vector3::ZERO {
        QUEUE.with(|k| brain.clone().call(&k.face, &[way.to_variant()]));
    }
}

/// [`step_brain`], or the brain's own `_steer_body`.
pub(crate) fn step_own(brain: &Gd<Object>, node: Gd<Node>, to: Vector3, speed: f64, delta: f64) {
    if own(brain) & STEER_BODY == 0 {
        step_brain(brain, node, to, speed, delta);
        return;
    }
    let args = [to.to_variant(), speed.to_variant(), delta.to_variant()];
    QUEUE.with(|k| brain.clone().call(&k.steer_body, &args));
}

/// `brain`'s queued step, taken out of the queue and made now, so what comes after it finds the body moved.
pub(crate) fn settle(steering: &Gd<Object>, brain: &Gd<Object>) {
    let due = QUEUE.with(|k| {
        let slot: i64 = read(brain, &k.steer_slot);
        let at = usize::try_from(slot).ok()?;
        write(&mut brain.clone(), &k.steer_slot, -1_i64);
        let brains = steering.get(&k.brains);
        let mine = brains.try_to::<AnyArray>().ok()?.get(at)? == brain.to_variant();
        if !mine {
            return None;
        }
        let nodes = steering.get(&k.nodes);
        let node = nodes.try_to::<AnyArray>().ok()?.get(at)?;
        let gone = [slot.to_variant(), Variant::nil()];
        brains.call(&k.set, &gone);
        nodes.call(&k.set, &gone);
        let settled: i64 = read(steering, &k.settled);
        write(&mut steering.clone(), &k.settled, settled + 1);
        let targets: PackedVector3Array = read(steering, &k.targets);
        let speeds: PackedFloat64Array = read(steering, &k.speeds);
        let deltas: PackedFloat64Array = read(steering, &k.deltas);
        Some((
            node.try_to::<Option<Gd<Node>>>().ok().flatten()?,
            targets.get(at)?,
            speeds.get(at)?,
            deltas.get(at)?,
        ))
    });
    if let Some((node, to, speed, delta)) = due {
        step_own(brain, node, to, speed, delta);
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcSteer {}

#[godot_api]
impl GSSimNpcSteer {
    /// The next wander from [param angle]: `[angle, x, z]` of the new heading.
    #[func]
    fn wander(&self, angle: f64, jitter: f64, seed: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimNpcSteer.wander");
        let next = wandered(angle, jitter, seed);
        let d = steer::angle_to_direction(next);
        PackedFloat64Array::from([next, f64::from(d.x), f64::from(d.z)].as_slice())
    }

    /// The push away from [param others] within [param radius]; see `gs_sim_npcai::steer::separate`.
    #[func]
    fn separate(
        &self,
        here: Vector3,
        others: PackedVector3Array,
        radius: f64,
        tie_break: Vector3,
    ) -> Vector3 {
        crate::calls::hit("GSSimNpcSteer.separate");
        let others = others.as_slice().iter().map(|&v| math(v));
        godot_vec(steer::separate(math(here), others, radius, math(tie_break)))
    }

    /// The seek from [param here] to [param goal] with 0.6 of [param apart], flat and unit.
    #[func]
    fn spaced(&self, here: Vector3, goal: Vector3, apart: Vector3) -> Vector3 {
        crate::calls::hit("GSSimNpcSteer.spaced");
        godot_vec(steer::spaced(math(here), math(goal), math(apart)))
    }

    /// [method separate] off [param others] and [method spaced] toward [param goal], in one call.
    #[func]
    fn chase(
        &self,
        here: Vector3,
        goal: Vector3,
        others: PackedVector3Array,
        radius: f64,
        tie_break: Vector3,
    ) -> Vector3 {
        crate::calls::hit("GSSimNpcSteer.chase");
        let others = others.as_slice().iter().map(|&v| math(v));
        let apart = steer::separate(math(here), others, radius, math(tie_break));
        godot_vec(steer::spaced(math(here), math(goal), apart))
    }

    /// Steers each of [param nodes] toward its entry in [param targets] at its speed (m/s) for its seconds in
    /// [param deltas], in order. A null, freed or non-3D node is passed over. Answers the bodies steered; -1,
    /// with nothing moved, when the lists differ in length.
    #[func]
    fn steer(
        &self,
        nodes: VarArray,
        targets: PackedVector3Array,
        speeds: PackedFloat64Array,
        deltas: PackedFloat64Array,
    ) -> i64 {
        crate::calls::hit("GSSimNpcSteer.steer");
        steer_all(
            Bodies::Solid,
            &nodes,
            targets.as_slice(),
            speeds.as_slice(),
            deltas.as_slice(),
        )
    }

    /// [method steer] for a list that may hold 2D bodies too: those move on the target's `x` and `z`, and
    /// turn to where they go. A null, freed or other node is passed over.
    #[func]
    fn steer_any(
        &self,
        nodes: VarArray,
        targets: PackedVector3Array,
        speeds: PackedFloat64Array,
        deltas: PackedFloat64Array,
    ) -> i64 {
        crate::calls::hit("GSSimNpcSteer.steer_any");
        steer_all(
            Bodies::Any,
            &nodes,
            targets.as_slice(),
            speeds.as_slice(),
            deltas.as_slice(),
        )
    }

    /// Opens a `GSNpcSteering`'s queue when it is enabled, for a host that runs its own tick.
    #[func]
    fn open_queue(&self, steering: Gd<Object>) {
        crate::calls::hit("GSSimNpcSteer.open_queue");
        open_queue(&steering);
    }

    /// `brain`'s queued step, made now, for a gs-npc that settles from script.
    #[func]
    fn settle(&self, steering: Gd<Object>, brain: Gd<Object>) {
        crate::calls::hit("GSSimNpcSteer.settle");
        settle(&steering, &brain);
    }

    /// Moves everything queued on a `GSNpcSteering`, for a host that runs its own tick.
    #[func]
    fn flush_queue(&self, steering: Gd<Object>) {
        crate::calls::hit("GSSimNpcSteer.flush_queue");
        flush_queue(&steering);
    }

    /// Every queued step of a tick; `brains[i]` asked for `nodes[i]`, and is null when it moved ahead of the queue.
    #[func]
    fn flush(
        &self,
        brains: AnyArray,
        nodes: AnyArray,
        targets: PackedVector3Array,
        speeds: PackedFloat64Array,
        deltas: PackedFloat64Array,
    ) -> i64 {
        crate::calls::hit("GSSimNpcSteer.flush");
        flush(
            &brains,
            &nodes,
            targets.as_slice(),
            speeds.as_slice(),
            deltas.as_slice(),
        )
    }

    /// One body's step now, for a brain that moves twice in a tick. With [param turn] a 3D body is turned too;
    /// without it, answers the unit way it went, for a brain with a `face` of its own (`Vector3.ZERO`: it was
    /// there already, or is a 2D body, which turns as it moves).
    #[func]
    fn steer_body(
        &self,
        node: Gd<Node>,
        to: Vector3,
        speed: f64,
        delta: f64,
        turn: bool,
    ) -> Vector3 {
        crate::calls::hit("GSSimNpcSteer.steer_body");
        step_any(node, to, speed, delta, turn)
    }

    /// Turns [param node] along the horizontal part of [param direction].
    #[func]
    fn face_body(&self, node: Gd<Node>, direction: Vector3) {
        crate::calls::hit("GSSimNpcSteer.face_body");
        face_any(node, direction);
    }

    /// Stops [param node]'s horizontal movement.
    #[func]
    fn halt_body(&self, node: Gd<Node>) {
        crate::calls::hit("GSSimNpcSteer.halt_body");
        halt_any(node);
    }

    /// `GSNpcBrain._steer_body`: the step, then the turn. A brain with its own `face` is asked for the turn.
    #[func]
    fn step_brain(&self, brain: Gd<Object>, node: Gd<Node>, to: Vector3, speed: f64, delta: f64) {
        crate::calls::hit("GSSimNpcSteer.step_brain");
        step_brain(&brain, node, to, speed, delta);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heading_is_flat_and_unit() {
        let way = heading(Vector3::new(1.0, 5.0, 1.0), Vector3::new(4.0, -2.0, 5.0));
        assert_eq!(way, Some(Vec3::new(3.0 / 5.0, 0.0, 4.0 / 5.0)));
        assert_eq!(heading(Vector3::ZERO, Vector3::new(0.0, 9.0, 0.0)), None);
        assert_eq!(heading(Vector3::ZERO, Vector3::new(0.0009, 0.0, 0.0)), None);
    }

    #[test]
    fn gravity_is_summed_in_f64() {
        let way = Vec3::new(1.0, 0.0, 0.0);
        let delta = 1.0 / 60.0;
        let falling = walk(-3.3, way, 4.0, false, delta);
        let y = (f64::from(-3.3_f32) - 9.8 * delta) as f32;
        assert_eq!(falling, Vector3::new(4.0, y, 0.0));
        assert_eq!(
            walk(-3.3, way, 4.0, true, delta),
            Vector3::new(4.0, 0.0, 0.0)
        );
    }
}
