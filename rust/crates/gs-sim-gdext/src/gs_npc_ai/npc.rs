//! What the AI reads of a `GSNpcInstance`, the script asked only for a method its class overrides.

use godot::classes::{Node2D, Node3D};
use godot::prelude::*;

use crate::names::{held, names, read, read_dict};
use crate::stock::Stock;

names!(Keys {
    alive,
    facing,
    has_target,
    is_alive,
    node,
    npcs = "_npcs",
    position,
    target_id,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

const POSITION: u32 = 1;
const FACING: u32 = 1 << 1;
const IS_ALIVE: u32 = 1 << 2;
const HAS_TARGET: u32 = 1 << 3;

static NPCS: Stock = Stock::new(
    "gs_npc_instance.gd",
    &["position", "facing", "is_alive", "has_target"],
);

/// `GSNpcInstance.position`.
pub(crate) fn position(npc: &Gd<Object>) -> Vector3 {
    KEYS.with(|k| {
        if NPCS.own(npc) & POSITION != 0 {
            return npc
                .clone()
                .call(&k.position, &[])
                .try_to()
                .unwrap_or_default();
        }
        body(k, npc).map_or(Vector3::ZERO, |node| stands(&node).0)
    })
}

/// `GSNpcInstance.facing`.
pub(crate) fn facing(npc: &Gd<Object>) -> Vector3 {
    KEYS.with(|k| {
        if NPCS.own(npc) & FACING != 0 {
            return npc
                .clone()
                .call(&k.facing, &[])
                .try_to()
                .unwrap_or(Vector3::FORWARD);
        }
        body(k, npc).map_or(Vector3::FORWARD, |node| stands(&node).1)
    })
}

/// `GSNpcInstance.is_alive`; an object without the method is alive.
pub(crate) fn is_alive(npc: &Gd<Object>) -> bool {
    KEYS.with(|k| {
        if NPCS.own(npc) & IS_ALIVE != 0 {
            return npc.clone().call(&k.is_alive, &[]).booleanize();
        }
        !npc.has_method(&k.is_alive) || body(k, npc).is_some()
    })
}

/// `GSNpcInstance.has_target`.
pub(crate) fn has_target(npc: &Gd<Object>) -> bool {
    KEYS.with(|k| {
        if NPCS.own(npc) & HAS_TARGET != 0 {
            return npc.clone().call(&k.has_target, &[]).booleanize();
        }
        !read::<StringName>(npc, &k.target_id).is_empty()
    })
}

/// `GSNpcSpawner.all_npcs`: every NPC of `spawner` alive, in the order they came.
pub(crate) fn living(spawner: &Gd<Object>) -> Vec<Gd<Object>> {
    KEYS.with(|k| read_dict(spawner, &k.npcs))
        .values_array()
        .iter_shared()
        .filter_map(|npc| npc.try_to::<Gd<Object>>().ok())
        .filter(is_alive)
        .collect()
}

/// `GSNpcSpawner.get_npc`.
pub(crate) fn by_id(spawner: &Gd<Object>, id: i64) -> Option<Gd<Object>> {
    KEYS.with(|k| read_dict(spawner, &k.npcs))
        .get(id)?
        .try_to()
        .ok()
}

fn body(k: &Keys, npc: &Gd<Object>) -> Option<Gd<Object>> {
    read::<bool>(npc, &k.alive)
        .then(|| held::<Object>(npc, &k.node))
        .flatten()
}

/// Where a body stands and faces. A 2D game is measured in the XZ plane.
pub(crate) fn stands(node: &Gd<Object>) -> (Vector3, Vector3) {
    if let Ok(body) = node.clone().try_cast::<Node3D>() {
        let t = body.get_global_transform();
        return (t.origin, -t.basis.col_c().normalized_or_zero());
    }
    if let Ok(body) = node.clone().try_cast::<Node2D>() {
        let p = body.get_global_position();
        let angle = f64::from(body.get_global_rotation());
        return (
            Vector3::new(p.x, 0.0, p.y),
            Vector3::new(angle.cos() as f32, 0.0, angle.sin() as f32),
        );
    }
    (Vector3::ZERO, Vector3::FORWARD)
}
