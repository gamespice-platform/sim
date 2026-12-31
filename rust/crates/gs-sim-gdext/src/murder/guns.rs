//! `GSSimMurderGuns`: the guns lying on the floor, bobbing and turning where they lie, every drawn frame.

use godot::builtin::{AnyDictionary, VarDictionary};
use godot::classes::{Node3D, Time};
use godot::prelude::*;

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimMurderGuns {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimMurderGuns {
    /// Frees the nodes of guns that are gone, poses the rest and returns the drop ids that have no node yet.
    #[func]
    fn frame(&self, drops: AnyDictionary, mut nodes: VarDictionary) -> PackedInt64Array {
        crate::calls::hit("GSSimMurderGuns.frame");
        for id in nodes.keys_array().iter_shared() {
            if !drops.contains_key(&id)
                && let Some(Ok(mut node)) =
                    nodes.remove(&id).map(|held| held.try_to::<Gd<Node3D>>())
            {
                node.queue_free();
            }
        }
        let millis = Time::singleton().get_ticks_msec() as f64;
        let lift = Vector3::new(0.0, (0.25 + 0.05 * (millis / 300.0).sin()) as f32, 0.0);
        let mut missing = PackedInt64Array::new();
        for (id, drop) in drops.iter_shared() {
            let Some(Ok(mut node)) = nodes.get(&id).map(|held| held.try_to::<Gd<Node3D>>()) else {
                if let Ok(id) = id.try_to::<i64>() {
                    missing.push(id);
                }
                continue;
            };
            let at = drop
                .try_to::<VarDictionary>()
                .ok()
                .and_then(|drop| drop.get("at"))
                .and_then(|at| at.try_to::<Vector3>().ok());
            if let Some(at) = at {
                node.set_global_position(at + lift);
            }
            let mut turn = node.get_rotation();
            turn.y = (millis / 800.0) as f32;
            node.set_rotation(turn);
        }
        missing
    }

    /// [method frame], and `client._build_gun(id)` for each gun that has just hit the floor, which puts its node in `nodes`.
    #[func]
    pub(crate) fn draw(&self, client: Gd<Object>, drops: AnyDictionary, nodes: VarDictionary) {
        crate::calls::hit("GSSimMurderGuns.draw");
        let missing = self.frame(drops.clone(), nodes.clone());
        if missing.is_empty() {
            return;
        }
        let mut client = client;
        for id in missing.as_slice() {
            client.call("_build_gun", &[id.to_variant()]);
        }
        self.frame(drops, nodes);
    }
}
