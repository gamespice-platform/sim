//! `GSSimTreeWatch`: a system's watch over the nodes a tree gains and loses (`node_added`, `node_removed`). Its script is
//! called for the nodes it asked for; every other node a match adds is dropped here with no script run.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use godot::classes::{
    DirectionalLight3D, GeometryInstance3D, GpuParticles2D, Light3D, Node, ReflectionProbe,
    SceneTree, WorldEnvironment,
};
use godot::prelude::*;

/// A class a node is asked for: a cast for the ones the addons watch, by name for the rest.
enum Kind {
    Geometry,
    Light,
    Sun,
    Environment,
    Probe,
    Particles2D,
    Named(String),
}

impl Kind {
    fn of(name: &GString) -> Self {
        match name.to_string().as_str() {
            "GeometryInstance3D" => Self::Geometry,
            "Light3D" => Self::Light,
            "DirectionalLight3D" => Self::Sun,
            "WorldEnvironment" => Self::Environment,
            "ReflectionProbe" => Self::Probe,
            "GPUParticles2D" => Self::Particles2D,
            _ => Self::Named(name.to_string()),
        }
    }

    fn has(&self, node: &Gd<Node>) -> bool {
        fn cast<T: GodotClass + Inherits<Node>>(node: &Gd<Node>) -> bool {
            node.clone().try_cast::<T>().is_ok()
        }
        match self {
            Self::Geometry => cast::<GeometryInstance3D>(node),
            Self::Light => cast::<Light3D>(node),
            Self::Sun => cast::<DirectionalLight3D>(node),
            Self::Environment => cast::<WorldEnvironment>(node),
            Self::Probe => cast::<ReflectionProbe>(node),
            Self::Particles2D => cast::<GpuParticles2D>(node),
            // A str: the web build's generated API takes a StringName here, the desktop one a GString.
            Self::Named(name) => node.is_class(name.as_str()),
        }
    }
}

/// What a watch asks for; a node any one of the three names is wanted.
#[derive(Default)]
struct Wanted {
    kinds: Vec<Kind>,
    groups: Vec<StringName>,
    scripts: Vec<StringName>,
}

/// One system's watch. It ends with [method stop] or with the object: the engine drops a freed object's connections.
/// Every method takes `&self` and holds no borrow over a callback, which may add nodes or stop the watch.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimTreeWatch {
    wanted: RefCell<Wanted>,
    /// Script instance id to whether it or a script it extends is one of `Wanted::scripts`.
    seen: RefCell<HashMap<InstanceId, bool>>,
    #[init(val = RefCell::new(Callable::invalid()))]
    added: RefCell<Callable>,
    #[init(val = RefCell::new(Callable::invalid()))]
    removed: RefCell<Callable>,
    tree: Cell<Option<InstanceId>>,
    me: Base<RefCounted>,
}

impl GSSimTreeWatch {
    fn wants(&self, node: &Gd<Node>) -> bool {
        let wanted = self.wanted.borrow();
        wanted.kinds.iter().any(|k| k.has(node))
            || wanted.groups.iter().any(|g| node.is_in_group(g))
            || (!wanted.scripts.is_empty() && self.scripted(node, &wanted.scripts))
    }

    fn scripted(&self, node: &Gd<Node>, names: &[StringName]) -> bool {
        let Some(script) = node.get_script() else {
            return false;
        };
        let id = script.instance_id();
        if let Some(&known) = self.seen.borrow().get(&id) {
            return known;
        }
        let mut at = Some(script);
        let mut found = false;
        while let Some(script) = at {
            if names.contains(&script.get_global_name()) {
                found = true;
                break;
            }
            at = script.get_base_script();
        }
        self.seen.borrow_mut().insert(id, found);
        found
    }

    fn tell(&self, to: &RefCell<Callable>, node: Gd<Node>) {
        let call = to.borrow().clone();
        if call.is_valid() && self.wants(&node) {
            if call.method_name().is_some_and(|m| m == "_queue")
                && let Some(owner) = call.object()
                && crate::fx_graphics::queue(owner, &node)
            {
                return;
            }
            call.call(&[node.to_variant()]);
        }
    }
}

#[godot_api]
impl GSSimTreeWatch {
    #[constant]
    const API: i64 = 1;

    /// From here on `added` is called with each node `tree` gains, and `removed` with each it loses, that is one of
    /// `classes` (engine class names), in one of `groups`, or has a script that is or extends one of `scripts`
    /// (global class names). An invalid Callable is not called. Replaces what was watched before.
    #[func]
    fn watch(
        &self,
        tree: Gd<SceneTree>,
        classes: PackedStringArray,
        groups: PackedStringArray,
        scripts: PackedStringArray,
        added: Callable,
        removed: Callable,
    ) {
        crate::calls::hit("GSSimTreeWatch.watch");
        self.stop();
        let names =
            |list: &PackedStringArray| list.as_slice().iter().map(StringName::from).collect();
        *self.wanted.borrow_mut() = Wanted {
            kinds: classes.as_slice().iter().map(Kind::of).collect(),
            groups: names(&groups),
            scripts: names(&scripts),
        };
        self.seen.borrow_mut().clear();
        let mut tree = tree;
        let me = self.to_gd();
        if added.is_valid() {
            tree.connect("node_added", &me.callable("node_added"));
        }
        if removed.is_valid() {
            tree.connect("node_removed", &me.callable("node_removed"));
        }
        *self.added.borrow_mut() = added;
        *self.removed.borrow_mut() = removed;
        self.tree.set(Some(tree.instance_id()));
    }

    /// Calls `each` with `root` and every node under it that [method watch] asks for, a parent before its children.
    /// The nodes are listed first, so `each` may change the tree; one freed meanwhile is passed over.
    #[func]
    fn scan(&self, root: Gd<Node>, each: Callable) {
        crate::calls::hit("GSSimTreeWatch.scan");
        let mut found: Vec<InstanceId> = Vec::new();
        let mut left = vec![root];
        while let Some(node) = left.pop() {
            for i in (0..node.get_child_count()).rev() {
                left.extend(node.get_child(i));
            }
            if self.wants(&node) {
                found.push(node.instance_id());
            }
        }
        for id in found {
            if let Ok(node) = Gd::<Node>::try_from_instance_id(id) {
                each.call(&[node.to_variant()]);
            }
        }
    }

    /// Ends the watch.
    #[func]
    fn stop(&self) {
        crate::calls::hit("GSSimTreeWatch.stop");
        *self.added.borrow_mut() = Callable::invalid();
        *self.removed.borrow_mut() = Callable::invalid();
        let Some(mut tree) = self
            .tree
            .take()
            .and_then(|id| Gd::<SceneTree>::try_from_instance_id(id).ok())
        else {
            return;
        };
        let me = self.to_gd();
        for signal in ["node_added", "node_removed"] {
            let to = me.callable(signal);
            if tree.is_connected(signal, &to) {
                tree.disconnect(signal, &to);
            }
        }
    }

    #[func]
    fn node_added(&self, node: Gd<Node>) {
        crate::calls::hit("GSSimTreeWatch.node_added");
        self.tell(&self.added, node);
    }

    #[func]
    fn node_removed(&self, node: Gd<Node>) {
        crate::calls::hit("GSSimTreeWatch.node_removed");
        self.tell(&self.removed, node);
    }
}
