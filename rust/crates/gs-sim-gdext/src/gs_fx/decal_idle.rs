//! Idle decal nodes of the effect desk, per scene: outside the tree, put back to their scene's look when reused.

use std::collections::HashMap;

use godot::classes::{Decal, Node3D, PackedScene};
use godot::prelude::*;

#[derive(Default)]
pub(crate) struct DecalIdle {
    idle: HashMap<GString, Vec<Gd<Node>>>,
    looks: HashMap<GString, Gd<Node>>,
}

impl DecalIdle {
    pub(crate) fn take(&mut self, scene: &GString) -> Option<Gd<Node>> {
        let list = self.idle.get_mut(scene)?;
        while let Some(node) = list.pop() {
            if node.is_instance_valid() {
                return Some(node);
            }
        }
        None
    }

    /// False when the scene's list is full (`most` 0 is no limit); the node stays the caller's.
    pub(crate) fn keep(&mut self, node: &Gd<Node>, scene: &GString, most: i64) -> bool {
        let list = self.idle.entry(scene.clone()).or_default();
        if most > 0 && list.len() as i64 >= most {
            return false;
        }
        list.push(node.clone());
        true
    }

    pub(crate) fn fill(
        &mut self,
        scene: &GString,
        packed: &Gd<PackedScene>,
        count: i64,
        most: i64,
    ) -> i64 {
        let mut added = 0;
        for _ in 0..count {
            let Some(node) = packed.instantiate() else {
                break;
            };
            if !self.keep(&node, scene, most) {
                node.free();
                break;
            }
            added += 1;
        }
        added
    }

    pub(crate) fn reset(&mut self, node: &mut Gd<Node>, scene: &GString, packed: &Gd<PackedScene>) {
        if self.looks.get(scene).is_none_or(|p| !p.is_instance_valid()) {
            let Some(look) = packed.instantiate() else {
                return;
            };
            self.looks.insert(scene.clone(), look);
        }
        let look = self.looks[scene].clone();
        if let (Ok(mut to), Ok(from)) = (
            node.clone().try_cast::<Node3D>(),
            look.clone().try_cast::<Node3D>(),
        ) {
            to.set_visible(from.is_visible());
        }
        reset_children(node, &look);
    }

    pub(crate) fn count(&self, scene: &GString) -> i64 {
        if scene.is_empty() {
            return self.idle.values().map(|l| l.len() as i64).sum();
        }
        self.idle.get(scene).map_or(0, |l| l.len() as i64)
    }

    /// Everything held, for the caller to free with nothing borrowed.
    pub(crate) fn drain(&mut self) -> Vec<Gd<Node>> {
        let mut out: Vec<Gd<Node>> = self.idle.drain().flat_map(|(_, list)| list).collect();
        out.extend(self.looks.drain().map(|(_, look)| look));
        out
    }
}

fn reset_children(node: &Gd<Node>, look: &Gd<Node>) {
    for i in 0..node.get_child_count().min(look.get_child_count()) {
        let (Some(child), Some(model)) = (node.get_child(i), look.get_child(i)) else {
            continue;
        };
        if let (Ok(mut d), Ok(m)) = (
            child.clone().try_cast::<Decal>(),
            model.clone().try_cast::<Decal>(),
        ) {
            d.set_size(m.get_size());
            d.set_modulate(m.get_modulate());
            d.set_albedo_mix(m.get_albedo_mix());
            d.set_emission_energy(m.get_emission_energy());
            d.set_upper_fade(m.get_upper_fade());
            d.set_lower_fade(m.get_lower_fade());
        }
        if let (Ok(mut to), Ok(from)) = (
            child.clone().try_cast::<Node3D>(),
            model.clone().try_cast::<Node3D>(),
        ) {
            to.set_transform(from.get_transform());
            to.set_visible(from.is_visible());
        }
        reset_children(&child, &model);
    }
}
