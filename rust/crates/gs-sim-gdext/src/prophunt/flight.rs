//! `GSSimPropFlight`: every grenade in the air one tick (`ph_projectiles.gd`), and their drawn nodes one frame
//! (`ph_projectile_view.gd`, `ph_debris.gd`). Launching and going off are events and stay with the script.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Node3D;
use godot::obj::InstanceId;
use godot::prelude::*;

use crate::any_dict;
use crate::gs_combat::resolve::{Cast, Caster};
use crate::names::{held, names, read, write};

type Obj = Gd<Object>;

names!(Keys {
    age_ticks,
    bounces,
    fuse_ticks,
    gravity_scale,
    life_ticks,
    owner_entity,
    passes,
    position,
    radius,
    resting,
    spawn,
    sticks,
    stuck_offset,
    stuck_to,
    velocity,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// How much speed a fused grenade keeps off a bounce, into the surface and along it. Low into it, because a grenade that
/// comes back off a wall at the speed it went in reads as rubber.
const RESTITUTION: f32 = 0.35;
const SURFACE_KEEP: f32 = 0.7;

/// Below this it stops on a floor rather than hopping on the spot. Metres per second.
const REST_SPEED: f32 = 1.2;

/// Bounces before it simply stops: wedged in a corner it would otherwise bounce for its fuse.
const MAX_BOUNCES: i64 = 12;

/// Ticks a thrown grenade ignores its thrower, against one for something with no fuse: a grenade lobbed while running
/// forward is overtaken by its thrower's own hull on the second tick.
const THROWER_GRACE_TICKS: i64 = 8;

/// A drawn grenade's tumble in the air, radians a frame.
const TUMBLE: f32 = 0.2;

fn object(value: &Variant) -> Option<Obj> {
    value.try_to::<Option<Obj>>().ok().flatten()
}

/// The sets `row` does not see this tick. A set it was launched inside is dropped for good once it is out of it.
fn hidden(
    k: &Keys,
    caster: &mut Caster,
    row: &Obj,
    spawn: &Obj,
    age: i64,
    at: Vector3,
) -> Vec<InstanceId> {
    let fused = read::<i64>(spawn, &k.fuse_ticks) > 0;
    let grace = if fused { THROWER_GRACE_TICKS } else { 1 };
    let mut out = Vec::new();
    if age <= grace {
        out.extend(caster.body_of(read(spawn, &k.owner_entity)));
    }
    let mut passes: VarArray = read(row, &k.passes);
    for i in (0..passes.len()).rev() {
        let set = object(&passes.at(i)).map(|set| set.instance_id());
        match set {
            Some(set) if age <= grace || caster.contains(set, at) => out.push(set),
            _ => {
                passes.remove(i);
            }
        }
    }
    out
}

/// A fused one met something: stick to it or bounce off it.
fn touch(k: &Keys, row: &mut Obj, spawn: &Obj, velocity: Vector3, hit: Cast) {
    let mut normal = hit.normal;
    if normal.length_squared() < 0.0001 {
        normal = -velocity.try_normalized().unwrap_or_default();
    }
    // Just off the surface, so the next sweep does not start inside it.
    let position = hit.point + normal * read::<f64>(spawn, &k.radius).max(0.02) as f32;
    write(row, &k.position, position);

    if read::<bool>(row, &k.sticks) {
        write(row, &k.velocity, Vector3::ZERO);
        write(row, &k.resting, true);
        // Thrown at a person (a prop, here), it is on the person.
        if let Some(body) = hit.body {
            write(row, &k.stuck_offset, position - body.get_global_position());
            write(row, &k.stuck_to, body.clone());
        }
        return;
    }

    let into = velocity.dot(normal);
    let along = velocity - normal * into;
    let mut after = along * SURFACE_KEEP - normal * into * RESTITUTION;
    let bounces = read::<i64>(row, &k.bounces) + 1;
    write(row, &k.bounces, bounces);
    if (normal.y > 0.7 && after.length() < REST_SPEED) || bounces >= MAX_BOUNCES {
        after = Vector3::ZERO;
        write(row, &k.resting, true);
    }
    write(row, &k.velocity, after);
}

/// Keeps a stuck one on the body it stuck to.
fn follow(k: &Keys, row: &mut Obj) {
    if row.get(&k.stuck_to).is_nil() {
        return;
    }
    match held::<Node3D>(row, &k.stuck_to).filter(|body| body.is_inside_tree()) {
        Some(body) => {
            let offset: Vector3 = read(row, &k.stuck_offset);
            write(row, &k.position, body.get_global_position() + offset);
        }
        None => row.set(&k.stuck_to, &Variant::nil()),
    }
}

/// One row, one tick. True when it goes off, at its `position`.
fn step(
    k: &Keys,
    caster: &mut Option<Caster>,
    row: &mut Obj,
    spawn: &Obj,
    gravity: f64,
    delta: f64,
) -> bool {
    let age = read::<i64>(row, &k.age_ticks) + 1;
    write(row, &k.age_ticks, age);
    let fuse: i64 = read(spawn, &k.fuse_ticks);
    let mut velocity: Vector3 = read(row, &k.velocity);

    // No fuse and no speed is what gs-weapon gives for a grenade cooked past its fuse in the hand, which means now.
    let due = if fuse > 0 {
        age >= fuse
    } else {
        age <= 1 && velocity == Vector3::ZERO
    };
    if due {
        return true;
    }

    if read::<bool>(row, &k.resting) {
        follow(k, row);
    } else {
        let pull: f64 = read(spawn, &k.gravity_scale);
        if pull > 0.0 {
            velocity.y -= (gravity * pull * delta) as f32;
            write(row, &k.velocity, velocity);
        }
        let from: Vector3 = read(row, &k.position);
        let leap = velocity * delta as f32;
        let far = leap.length();
        let hit = caster.as_mut().filter(|_| far > 0.0).and_then(|caster| {
            let unseen = hidden(k, caster, row, spawn, age, from);
            // A swept segment rather than a point test: a wall is thinner than a fast grenade's step.
            caster.ray(from, leap / far, f64::from(far), &unseen)
        });
        match hit {
            None => write(row, &k.position, from + leap),
            Some(hit) if fuse <= 0 => {
                write(row, &k.position, hit.point);
                return true;
            }
            Some(hit) => touch(k, row, spawn, velocity, hit),
        }
    }
    age >= read::<i64>(spawn, &k.life_ticks)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPropFlight {}

#[godot_api]
impl GSSimPropFlight {
    /// Flies every row of `live` one tick and answers the ones that go off where they now are, newest first.
    #[func]
    pub(crate) fn fly(
        &self,
        live: AnyArray,
        combat: Option<Obj>,
        gravity: f64,
        delta: f64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimPropFlight.fly");
        let mut off = PackedInt32Array::new();
        if live.is_empty() {
            return off;
        }
        let mut caster = combat.as_ref().and_then(Caster::open);
        KEYS.with(|k| {
            for index in (0..live.len()).rev() {
                let Some(mut row) = object(&live.at(index)) else {
                    continue;
                };
                let Some(spawn) = held::<Object>(&row, &k.spawn) else {
                    continue;
                };
                if step(k, &mut caster, &mut row, &spawn, gravity, delta) {
                    off.push(index as i32);
                }
            }
        });
        off
    }

    /// Puts every drawn node of `drawn` (row to node) where its row of `live` is, and frees and forgets the nodes of rows
    /// that are gone. Answers the rows with no node yet, which are the script's to make.
    #[func]
    pub(crate) fn present(&self, live: AnyArray, drawn: AnyDictionary) -> PackedInt32Array {
        crate::calls::hit("GSSimPropFlight.present");
        let mut missing = PackedInt32Array::new();
        let mut shown: Vec<InstanceId> = Vec::with_capacity(live.len());
        KEYS.with(|k| {
            for (index, item) in live.iter_shared().enumerate() {
                let Some(row) = object(&item) else {
                    continue;
                };
                shown.push(row.instance_id());
                let node = drawn
                    .get(&item)
                    .and_then(|v| v.try_to::<Option<Gd<Node3D>>>().ok().flatten());
                let Some(mut node) = node else {
                    missing.push(index as i32);
                    continue;
                };
                node.set_global_position(read(&row, &k.position));
                // A grenade tumbles in the air, which is what a thrown thing does.
                if !read::<bool>(&row, &k.resting) {
                    node.rotate_x(TUMBLE);
                }
            }
        });
        if drawn.len() + missing.len() > shown.len() {
            any_dict::edit(drawn, |drawn| {
                for key in drawn.keys_array().iter_shared() {
                    if object(&key).is_some_and(|row| shown.contains(&row.instance_id())) {
                        continue;
                    }
                    if let Some(mut node) = drawn
                        .remove(&key)
                        .and_then(|v| v.try_to::<Option<Gd<Node3D>>>().ok().flatten())
                    {
                        node.queue_free();
                    }
                }
            });
        }
        missing
    }

    /// Shrinks a burst's pieces to `left` of their life squared, and hides them at none.
    #[func]
    pub(crate) fn shrink(&self, pieces: AnyArray, left: f64) {
        crate::calls::hit("GSSimPropFlight.shrink");
        for item in pieces.iter_shared() {
            let Some(mut piece) = item.try_to::<Option<Gd<Node3D>>>().ok().flatten() else {
                continue;
            };
            piece.set_visible(left > 0.0);
            if left > 0.0 {
                piece.set_scale(Vector3::ONE * (left * left).max(0.01) as f32);
            }
        }
    }
}
