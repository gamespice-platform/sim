//! `GSSimViewLights`: a view model's watch over the world's lights, fc-weapons' `aw_view_lights.gd`. The tree's
//! `node_added` reaches it for every node a match adds; anything but a light is dropped here with no script run.

use godot::classes::{DirectionalLight3D, Light3D, Node, SceneTree, Window};
use godot::prelude::*;

/// One view model's watch. It ends with the object: the engine drops a freed object's connections.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimViewLights {
    bit: u32,
    group: StringName,
    own: Base<RefCounted>,
}

#[godot_api]
impl GSSimViewLights {
    /// Every light in `tree` now and each one added from here on, for view layer `layer` (1 to 20): a sun outside
    /// `group` leaves that layer out of its cull mask, any other light goes on the layer.
    #[func]
    pub(crate) fn sweep(&mut self, tree: Gd<SceneTree>, layer: i64, group: StringName) {
        crate::calls::hit("GSSimViewLights.sweep");
        if !(1..=20).contains(&layer) {
            return;
        }
        self.bit = 1 << (layer - 1);
        self.group = group;
        let mut tree = tree;
        let added = self.to_gd().callable("node_added");
        if !tree.is_connected("node_added", &added) {
            tree.connect("node_added", &added);
        }
        // From: get_root is nullable in the desktop API and not in the web build's generated one.
        #[allow(clippy::useless_conversion)]
        let Some(root) = Option::<Gd<Window>>::from(tree.get_root()) else {
            return;
        };
        let lights = root
            .find_children_ex("*")
            .type_("Light3D")
            .recursive(true)
            .owned(false)
            .done();
        for node in lights.iter_shared() {
            self.keep_off(node.instance_id().to_i64());
        }
    }

    /// Start the watch after the view model and its lights have joined the tree.
    #[func]
    pub(crate) fn watch(&mut self, mut view: Gd<Node>, layer: i64, group: StringName) {
        if !view.is_instance_valid() {
            return;
        }
        if view.is_inside_tree()
            && let Some(tree) = view.get_tree()
        {
            self.sweep(tree, layer, group);
        } else if group == "zee_view_light" {
            let added = self
                .to_gd()
                .callable("watch")
                .bindv(&varray![view, layer, group]);
            view.connect_ex("tree_entered", &added).flags(4).done();
        }
    }

    /// Deferred: a view light joins its group after it enters the tree.
    #[func]
    fn node_added(&mut self, node: Gd<Node>) {
        crate::calls::hit("GSSimViewLights.node_added");
        if node.is_class("Light3D") {
            let id = node.instance_id().to_i64();
            self.base_mut()
                .call_deferred("keep_off", &[id.to_variant()]);
        }
    }

    #[func]
    fn keep_off(&mut self, id: i64) {
        crate::calls::hit("GSSimViewLights.keep_off");
        let Some(mut light) = InstanceId::try_from_i64(id)
            .and_then(|id| Gd::<Light3D>::try_from_instance_id(id).ok())
        else {
            return;
        };
        let mask = light.get_cull_mask();
        if mask & self.bit == 0
            || (self.group == "zee_view_light" && light.is_in_group(&self.group))
        {
            return;
        }
        let sun = light.clone().try_cast::<DirectionalLight3D>().is_ok();
        if sun && !light.is_in_group(&self.group) {
            light.set_cull_mask(mask & !self.bit);
        } else {
            let layers = light.get_layer_mask();
            light.set_layer_mask(layers | self.bit);
        }
    }
}
