//! `GSSimNpcSteps`: how a `GSNpcBrain` moves, turns and stops its body, and what it reads of its target and its tuning.
//!
//! A step waits in the tick's `GSNpcSteering` queue when it is open; a brain with its own `_steer_body` or `face` moves
//! at once and is asked for that part.

use godot::classes::{Node, Node2D, Node3D};
use godot::prelude::*;

use super::director;
use crate::gs_npc_ai::npc;
use crate::names::{held, names, read, read_dict};
use crate::npc_steer::{self, STEER_TOWARD};

names!(Keys {
    candidates = "_dir_candidates",
    def,
    director,
    meta,
    node,
    npc,
    path,
    paths = "_dir_paths",
    steer_toward,
    steering = "_steering",
    target_id,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// The brain's NPC while it is alive.
fn living(k: &Keys, brain: &Gd<Object>) -> Option<Gd<Object>> {
    held::<Object>(brain, &k.npc).filter(npc::is_alive)
}

/// `GSNpcBrain.steer_toward`: a step still queued goes first, then this one is queued or made.
fn toward(k: &Keys, brain: &Gd<Object>, to: Vector3, speed: f64, delta: f64) {
    let Some(node) = living(k, brain).and_then(|npc| held::<Node>(&npc, &k.node)) else {
        return;
    };
    let steering = held::<Object>(brain, &k.steering);
    if let Some(queue) = &steering {
        npc_steer::settle(queue, brain);
        let solid = node.clone().try_cast::<Node3D>().is_ok();
        if (solid || node.clone().try_cast::<Node2D>().is_ok())
            && npc_steer::enqueue(queue, brain, &node, to, speed, delta)
        {
            return;
        }
    }
    npc_steer::step_own(brain, node, to, speed, delta);
}

/// `GSNpcBrain.steer_along_path`.
fn along(k: &Keys, brain: &Gd<Object>, to: Vector3, speed: f64, delta: f64) {
    let Some(npc) = living(k, brain) else {
        return;
    };
    let goal = held::<Object>(brain, &k.director)
        .filter(|_| read(brain, &k.paths))
        .zip(held::<Object>(brain, &k.path))
        .and_then(|(director, path)| director::path_toward(&director, &npc, &path, to))
        .unwrap_or(to);
    if npc_steer::own(brain) & STEER_TOWARD == 0 {
        toward(k, brain, goal, speed, delta);
        return;
    }
    let args = [goal.to_variant(), speed.to_variant(), delta.to_variant()];
    brain.clone().call(&k.steer_toward, &args);
}

/// The brain's living body, with any step it still had queued made.
fn settled_body(k: &Keys, brain: &Gd<Object>) -> Option<Gd<Node>> {
    let npc = living(k, brain)?;
    if let Some(queue) = held::<Object>(brain, &k.steering) {
        npc_steer::settle(&queue, brain);
    }
    held(&npc, &k.node)
}

/// `GSNpcBrain.target_position`.
fn target(k: &Keys, brain: &Gd<Object>) -> Option<Vector3> {
    if !read::<bool>(brain, &k.candidates) {
        return None;
    }
    let npc = held::<Object>(brain, &k.npc).filter(npc::has_target)?;
    let director = held::<Object>(brain, &k.director)?;
    director::candidate(&director, &read(&npc, &k.target_id))
}

/// `GSNpcBrain.tune`.
fn tuned(k: &Keys, brain: &Gd<Object>, key: &StringName) -> Option<f64> {
    let def = held::<Object>(&held::<Object>(brain, &k.npc)?, &k.def)?;
    let raw = read_dict(&def, &k.meta).get(&GString::from(key).to_variant())?;
    raw.try_to::<f64>()
        .ok()
        .or_else(|| raw.try_to::<i64>().ok().map(|whole| whole as f64))
}

/// The stock movement of `GSNpcBrain`, for script: a brain's own hook reaches it through `super`.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcSteps {}

#[godot_api]
impl GSSimNpcSteps {
    /// Moves [param brain]'s body toward [param to] at [param speed], with the tick's other bodies or now.
    #[func]
    fn steer_toward(&self, brain: Gd<Object>, to: Vector3, speed: f64, delta: f64) {
        crate::calls::hit("GSSimNpcSteps.steer_toward");
        KEYS.with(|k| toward(k, &brain, to, speed, delta));
    }

    /// [method steer_toward] along the way the director finds, or straight at [param to] when it finds none.
    #[func]
    fn steer_along_path(&self, brain: Gd<Object>, to: Vector3, speed: f64, delta: f64) {
        crate::calls::hit("GSSimNpcSteps.steer_along_path");
        KEYS.with(|k| along(k, &brain, to, speed, delta));
    }

    /// Turns the body along the horizontal part of [param direction].
    #[func]
    fn face(&self, brain: Gd<Object>, direction: Vector3) {
        let _entered = crate::stock::entered(&brain, "face");
        crate::calls::hit("GSSimNpcSteps.face");
        if let Some(body) = KEYS.with(|k| settled_body(k, &brain)) {
            npc_steer::face_any(body, direction);
        }
    }

    /// Stops the body's horizontal movement.
    #[func]
    fn halt(&self, brain: Gd<Object>) {
        crate::calls::hit("GSSimNpcSteps.halt");
        if let Some(body) = KEYS.with(|k| settled_body(k, &brain)) {
            npc_steer::halt_any(body);
        }
    }

    /// Where the committed target is now, or [param fallback].
    #[func]
    fn target_position(&self, brain: Gd<Object>, fallback: Vector3) -> Vector3 {
        crate::calls::hit("GSSimNpcSteps.target_position");
        KEYS.with(|k| target(k, &brain)).unwrap_or(fallback)
    }

    /// The number under [param key] in the definition's `meta`, or [param fallback].
    #[func]
    fn tune(&self, brain: Gd<Object>, key: StringName, fallback: f64) -> f64 {
        crate::calls::hit("GSSimNpcSteps.tune");
        KEYS.with(|k| tuned(k, &brain, &key)).unwrap_or(fallback)
    }
}
