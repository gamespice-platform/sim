//! `hungry_hunter_brain.gd`'s tick: the bodies and conditions of its three states. The script builds the machine once and
//! names these as the states' callables; nothing of a hunter's thinking runs in script after that.
use super::{Obj, client, flag, hunters, module, obj, pieces};
use crate::gs_npc_ai::{leaves, motion, npc};
use crate::names::{alive, held, names, read};
use crate::npc_steer::wandered;
use godot::prelude::*;
use gs_sim_npcai::steer;

const JITTER: f64 = 0.5;
/// Slower than a chase, so a wandering hunter can be outrun and crept up on.
const WANDER_SHARE: f64 = 0.45;
const FLEE_SHARE: f64 = 1.1;
/// How far ahead a heading is steered at, in world units.
const AHEAD: f32 = 200.0;
/// How near the wall a wanderer turns round.
const EDGE: f32 = 300.0;
/// How far hunters on one player keep from each other: a pack climbs itself otherwise.
const SPACING: f64 = 90.0;

names!(Keys {
    brain,
    delta,
    mass,
    meta,
    now,
    npc,
    seed,
    speed,
    target_id,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// The brain a state's context is for, and its npc.
fn thinker(context: &Obj, k: &Keys) -> Option<(Obj, Obj)> {
    let brain = alive::<Object>(context, &k.brain)?;
    let npc = held::<Object>(&brain, &k.npc)?;
    Some((brain, npc))
}

/// The hunters node. Read every time: it is put in `meta` after the brain is built.
fn link(npc: &Obj, k: &Keys) -> Option<Obj> {
    read::<VarDictionary>(npc, &k.meta)
        .get("hunters")?
        .try_to::<Obj>()
        .ok()
}

/// The living monster the npc is looking at, with the hunters node that knows it.
fn target(npc: &Obj, k: &Keys) -> Option<(Obj, Obj)> {
    let hunters = link(npc, k)?;
    let monster = hunters::candidate(&hunters, &read(npc, &k.target_id))?;
    Some((hunters, monster))
}

/// Both masses and the world's ratio: `(its own, the target's, ratio)`; `None` when the target weighs nothing.
fn weighed(brain: &Obj, npc: &Obj, k: &Keys) -> Option<(f64, f64, f64)> {
    let (hunters, monster) = target(npc, k)?;
    let other = pieces::mass(&monster);
    (other > 0.0).then(|| (read(brain, &k.mass), other, module::eat_ratio(&hunters)))
}

/// Behind the reaction time: a hunter that commits on the tick it first sees somebody surprises everybody.
fn sees_prey(context: &Obj, k: &Keys) -> bool {
    let Some((brain, npc)) = thinker(context, k) else {
        return false;
    };
    npc::has_target(&npc)
        && leaves::reacted(&brain, &npc)
        && weighed(&brain, &npc, k).is_some_and(|(own, other, ratio)| own >= other * ratio)
}

fn near_edge(hunters: &Obj, at: Vector3) -> bool {
    let Some(arena) = obj(hunters, "world").and_then(|world| obj(&world, "arena")) else {
        return false;
    };
    let bounds = arena.get("bounds").to::<Rect2>();
    let end = bounds.position + bounds.size;
    at.x < bounds.position.x + EDGE
        || at.x > end.x - EDGE
        || at.z < bounds.position.y + EDGE
        || at.z > end.y - EDGE
}

/// `to`'s flat direction; zero when it has none.
fn unit(x: f32, z: f32) -> Vector3 {
    Vector3::new(x, 0.0, z)
        .try_normalized()
        .unwrap_or(Vector3::ZERO)
}

/// The machine's callables. The brain holds the object: a `Callable` does not.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimHungryHunterBrain {
    /// The heading a hunter with nobody wanders from.
    #[var]
    angle: f64,
}

#[godot_api]
impl GSSimHungryHunterBrain {
    /// Wandered, not re-rolled, and turned back at the wall.
    #[func]
    fn wander(&mut self, context: Gd<Object>) {
        crate::calls::hit("GSSimHungryHunterBrain.wander");
        KEYS.with(|k| {
            let Some((brain, npc)) = thinker(&context, k) else {
                return;
            };
            if !npc::is_alive(&npc) {
                return;
            }
            let step = (read::<f64>(&context, &k.now) * 4.0) as i64;
            let seed = read::<i64>(&npc, &k.seed).wrapping_add(step);
            self.angle = wandered(self.angle, JITTER, seed);
            let toward = steer::angle_to_direction(self.angle);
            let mut heading = Vector3::new(toward.x, 0.0, toward.z);
            let here = npc::position(&npc);
            if link(&npc, k).is_some_and(|hunters| near_edge(&hunters, here)) {
                heading = unit(-here.x, -here.z);
                self.angle = f64::from(heading.z).atan2(f64::from(heading.x));
            }
            let speed = read::<f64>(&brain, &k.speed) * WANDER_SHARE;
            motion::steer_toward(
                &brain,
                here + heading * AHEAD,
                speed,
                read(&context, &k.delta),
            );
        });
    }

    #[func]
    fn chase(&self, context: Gd<Object>) {
        crate::calls::hit("GSSimHungryHunterBrain.chase");
        KEYS.with(|k| {
            let Some((brain, npc)) = thinker(&context, k) else {
                return;
            };
            let Some((_, monster)) = target(&npc, k) else {
                return;
            };
            motion::steer_with_spacing(
                &brain,
                plane(client::centre(&monster)),
                read(&brain, &k.speed),
                read(&context, &k.delta),
                SPACING,
            );
        });
    }

    #[func]
    fn flee(&self, context: Gd<Object>) {
        crate::calls::hit("GSSimHungryHunterBrain.flee");
        KEYS.with(|k| {
            let Some((brain, npc)) = thinker(&context, k) else {
                return;
            };
            let Some((_, monster)) = target(&npc, k) else {
                return;
            };
            let threat = client::centre(&monster);
            let here = npc::position(&npc);
            let away = unit(here.x - threat.x, here.z - threat.y);
            let speed = read::<f64>(&brain, &k.speed) * FLEE_SHARE;
            motion::steer_toward(
                &brain,
                here + away * AHEAD,
                speed,
                read(&context, &k.delta),
            );
        });
    }

    /// Whether what it is looking at is something it could eat.
    #[func]
    fn sees_prey(&self, context: Gd<Object>) -> bool {
        crate::calls::hit("GSSimHungryHunterBrain.sees_prey");
        KEYS.with(|k| sees_prey(&context, k))
    }

    #[func]
    fn lost_prey(&self, context: Gd<Object>) -> bool {
        crate::calls::hit("GSSimHungryHunterBrain.lost_prey");
        KEYS.with(|k| !sees_prey(&context, k))
    }

    /// Whether what it is looking at could eat it. No reaction time: running away is a reflex.
    #[func]
    fn sees_predator(&self, context: Gd<Object>) -> bool {
        crate::calls::hit("GSSimHungryHunterBrain.sees_predator");
        KEYS.with(|k| {
            let Some((brain, npc)) = thinker(&context, k) else {
                return false;
            };
            npc::has_target(&npc)
                && weighed(&brain, &npc, k)
                    .is_some_and(|(own, other, ratio)| other >= own * ratio)
        })
    }
}

/// A point of the arena in gs-npc's plane.
fn plane(at: Vector2) -> Vector3 {
    Vector3::new(at.x, 0.0, at.y)
}
