//! Prefab admission, pooling and teardown. A remote id can select only a declared factory
//! or scene, and the entity is attached before registration collects its behaviours.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::codec_state::GSSimNetBehaviourNode;
use super::registry::{self, GSSimNetIdentityNode};
use crate::game_frame::obj;
use crate::net_glue::{at, fail, fail_with, flag, len, success, whole};
use crate::stock::Stock;
use godot::classes::{Node, Node2D, Node3D, PackedScene};
use godot::prelude::*;
use std::collections::VecDeque;

type Obj = Gd<Object>;
static SPAWNER: Stock = Stock::new(
    "gs_net_spawner.gd",
    &[
        "has_prefab",
        "_instantiate",
        "_find_identity",
        "_apply_transform",
        "despawn",
    ],
);
static REGISTRY: Stock = Stock::new(
    "gs_net_registry.gd",
    &["get_identity", "unregister", "owned_by"],
);
static IDENTITY: Stock = Stock::new("gs_net_identity.gd", &["_collect_from"]);

fn collect(identity: &Obj, node: &Gd<Node>, list: &Variant) {
    for child in node.get_children().iter_shared() {
        if child.clone().try_cast::<GSSimNetIdentityNode>().is_ok()
            && child.instance_id() != identity.instance_id()
        {
            continue;
        }
        if child.clone().try_cast::<GSSimNetBehaviourNode>().is_ok() {
            if len(list) < 63 {
                list.call("append", &[child.to_variant()]);
            } else {
                godot_error!(
                    "Entity {} has more than 63 network behaviours",
                    identity.instance_id()
                );
            }
        }
        collect(identity, &child, list);
    }
}

#[godot_api(secondary)]
impl GSSimNetIdentityNode {
    #[func(gd_self)]
    fn _collect_behaviours(this: Gd<Self>) {
        let mut identity = this.upcast::<Object>();
        let list = identity.get("behaviours");
        list.call("clear", &[]);
        identity.set("history_seen", &(-1i64).to_variant());
        let root = identity
            .get("entity")
            .try_to::<Gd<Node>>()
            .unwrap_or_else(|_| identity.clone().cast());
        if IDENTITY.own(&identity) != 0 {
            identity.call("_collect_from", &[root.to_variant()]);
        } else {
            collect(&identity, &root, &list);
        }
        for i in 0..len(&list) {
            if let Ok(mut behaviour) = at(&list, i).try_to::<Obj>() {
                behaviour.set("identity", &identity.to_variant());
            }
        }
        if let Some(mut statics) = obj(&identity, "_identity_statics") {
            crate::net_glue::add(&mut statics, "layout_version", 1);
        }
    }
    #[func(gd_self)]
    fn _collect_from(this: Gd<Self>, node: Gd<Node>) {
        let identity = this.upcast::<Object>();
        collect(&identity, &node, &identity.get("behaviours"));
    }
}

#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSimNetSpawner {
    base: Base<Node>,
}

fn find(node: Gd<Node>) -> Option<Gd<Object>> {
    let mut queue = VecDeque::from([node]);
    while let Some(current) = queue.pop_front() {
        if current.clone().try_cast::<GSSimNetIdentityNode>().is_ok() {
            return Some(current.upcast());
        }
        queue.extend(current.get_children().iter_shared());
    }
    None
}

fn place(identity: &Obj, transform: Transform3D) {
    let Some(entity) = obj(identity, "entity") else {
        return;
    };
    match entity.try_cast::<Node3D>() {
        Ok(mut node) => node.set_global_transform(transform),
        Err(node) => {
            if let Ok(mut node) = node.try_cast::<Node2D>() {
                node.set_global_position(Vector2::new(transform.origin.x, transform.origin.y));
            }
        }
    }
}

fn known(spawner: &Obj, id: &StringName) -> bool {
    ["_prefabs", "_factories"].iter().any(|name| {
        spawner
            .get(*name)
            .call("has", &[id.to_variant()])
            .booleanize()
    })
}

fn prefabs(spawner: &Obj) -> PackedStringArray {
    let mut list = PackedStringArray::new();
    for name in ["_prefabs", "_factories"] {
        if let Ok(table) = spawner.get(name).try_to::<VarDictionary>() {
            for (id, _) in table.iter_shared() {
                list.push(&GString::from(&id.stringify().to_string()));
            }
        }
    }
    list.sort();
    list
}

fn instantiate(
    spawner: &mut Obj,
    id: StringName,
    net_id: i64,
    owner: i64,
    transform: Transform3D,
    tick: i64,
    context: VarDictionary,
) -> Variant {
    let Some(mut result) = obj(spawner, "_spawn_result") else {
        return Variant::nil();
    };
    let hooks = SPAWNER.own(spawner);
    let present = if hooks & 1 != 0 {
        spawner.call("has_prefab", &[id.to_variant()]).booleanize()
    } else {
        known(spawner, &id)
    };
    if !present {
        let names = prefabs(spawner)
            .as_slice()
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        return fail_with(
            &mut result,
            &"invalid".to_variant(),
            &format!("Unknown prefab '{id}'."),
            &format!("registered: {names}"),
        );
    }
    let factory = spawner.get("_factories").call("get", &[id.to_variant()]);
    let node = if let Ok(factory) = factory.try_to::<Callable>() {
        let Ok(node) = factory.call(&[context.to_variant()]).try_to::<Gd<Node>>() else {
            return fail(
                &mut result,
                &"internal".to_variant(),
                &format!("The factory for '{id}' did not return a Node."),
            );
        };
        Some(node)
    } else {
        spawner
            .get("_prefabs")
            .call("get", &[id.to_variant()])
            .try_to::<Gd<PackedScene>>()
            .ok()
            .and_then(|scene| scene.instantiate())
    };
    let Some(mut node) = node else {
        return fail(
            &mut result,
            &"internal".to_variant(),
            &format!("Could not instantiate '{id}'."),
        );
    };
    let identity = if hooks & 4 != 0 {
        spawner
            .call("_find_identity", &[node.to_variant()])
            .try_to::<Obj>()
            .ok()
    } else {
        find(node.clone())
    };
    let Some(mut identity) = identity else {
        node.queue_free();
        return fail(
            &mut result,
            &"invalid".to_variant(),
            &format!("'{id}' produced a node with no GSNetIdentity."),
        );
    };
    identity.set("prefab_id", &id.to_variant());
    identity.set("owner_peer_id", &owner.to_variant());
    if obj(spawner, "_container").is_none()
        && let Some(mut reference) = obj(spawner, "container_ref")
    {
        let container = reference.call(
            "resolve_or_null",
            &[spawner.to_variant(), "net.spawn".to_variant()],
        );
        spawner.set("_container", &container);
    }
    let Ok(mut container) = spawner.get("_container").try_to::<Gd<Node>>() else {
        node.queue_free();
        return fail(
            &mut result,
            &"state".to_variant(),
            "The spawner has no container node.",
        );
    };
    if node.get_parent().as_ref() != Some(&container) {
        if let Some(mut parent) = node.get_parent() {
            parent.remove_child(&node);
        }
        container.add_child(&node);
    }
    if hooks & 8 != 0 {
        spawner.call(
            "_apply_transform",
            &[identity.to_variant(), transform.to_variant()],
        );
    } else {
        place(&identity, transform);
    }
    let Some(mut registry) = obj(spawner, "registry") else {
        node.queue_free();
        return fail(
            &mut result,
            &"state".to_variant(),
            "Spawner has no registry.",
        );
    };
    let registered = registry::register(
        &mut registry,
        Some(identity.clone()),
        net_id,
        tick,
        &spawner.get("config"),
    );
    if !crate::net_glue::prop(&registered, "ok").booleanize() {
        node.queue_free();
        return registered;
    }
    spawner.emit_signal("spawned", &[identity.to_variant()]);
    success(&mut result, &identity.to_variant())
}

fn spawn(
    spawner: &mut Obj,
    id: StringName,
    net_id: i64,
    owner: i64,
    transform: Transform3D,
    tick: i64,
    context: VarDictionary,
) -> Variant {
    if SPAWNER.own(spawner) & 2 != 0 {
        return spawner.call(
            "_instantiate",
            vslice![id, net_id, owner, transform, tick, context],
        );
    }
    instantiate(spawner, id, net_id, owner, transform, tick, context)
}

fn despawn(spawner: &mut Obj, net_id: i64) -> Variant {
    let Some(mut result) = obj(spawner, "_spawn_result") else {
        return Variant::nil();
    };
    let Some(mut registry) = obj(spawner, "registry") else {
        return fail(
            &mut result,
            &"state".to_variant(),
            "Spawner has no registry.",
        );
    };
    let hooks = REGISTRY.own(&registry);
    let identity = if hooks & 1 != 0 {
        registry.call("get_identity", &[net_id.to_variant()])
    } else {
        crate::net_tables::identity(&mut registry, &net_id.to_variant())
    };
    let Ok(identity) = identity.try_to::<Obj>() else {
        return fail(
            &mut result,
            &"invalid".to_variant(),
            &format!("No entity with id {net_id}."),
        );
    };
    spawner.emit_signal("despawned", &[net_id.to_variant()]);
    let node = obj(&identity, "entity").unwrap_or(identity);
    if hooks & 2 != 0 {
        registry.call("unregister", &[net_id.to_variant()]);
    } else {
        registry::unregister(&mut registry, net_id);
    }
    if flag(spawner, "free_on_despawn")
        && node.is_instance_valid()
        && let Ok(mut node) = node.try_cast::<Node>()
    {
        node.queue_free();
    }
    success(&mut result, &net_id.to_variant())
}

#[godot_api]
impl GSSimNetSpawner {
    #[func(gd_self)]
    fn has_prefab(this: Gd<Self>, id: StringName) -> bool {
        known(&this.upcast(), &id)
    }
    #[func(gd_self)]
    fn prefab_ids(this: Gd<Self>) -> PackedStringArray {
        prefabs(&this.upcast())
    }
    #[func(gd_self)]
    fn spawn(
        this: Gd<Self>,
        prefab_id: StringName,
        owner_peer_id: i64,
        #[opt(default=Transform3D::IDENTITY)] transform: Transform3D,
        #[opt(default = 0)] tick: i64,
        #[opt(default=crate::any_dict::Opt(VarDictionary::new()))] context: crate::any_dict::Opt<
            VarDictionary,
        >,
    ) -> Variant {
        let mut spawner = this.upcast::<Object>();
        let Some(mut result) = obj(&spawner, "_spawn_result") else {
            return Variant::nil();
        };
        let Some(registry) = obj(&spawner, "registry") else {
            return fail(
                &mut result,
                &"state".to_variant(),
                "Spawner has no registry.",
            );
        };
        if !flag(&registry, "_is_authority") {
            return fail_with(
                &mut result,
                &"forbidden".to_variant(),
                "Only the authority may spawn.",
                "a client spawns by asking the server, not by creating an entity",
            );
        }
        spawn(
            &mut spawner,
            prefab_id,
            0,
            owner_peer_id,
            transform,
            tick,
            context.0,
        )
    }
    #[func(gd_self)]
    fn spawn_remote(
        this: Gd<Self>,
        prefab_id: StringName,
        net_id: i64,
        owner_peer_id: i64,
        transform: Transform3D,
        tick: i64,
        #[opt(default=crate::any_dict::Opt(VarDictionary::new()))] context: crate::any_dict::Opt<
            VarDictionary,
        >,
    ) -> Variant {
        let mut spawner = this.upcast::<Object>();
        if net_id <= 0 {
            let Some(mut result) = obj(&spawner, "_spawn_result") else {
                return Variant::nil();
            };
            return fail(
                &mut result,
                &"invalid".to_variant(),
                "A remote spawn needs a network id.",
            );
        }
        spawn(
            &mut spawner,
            prefab_id,
            net_id,
            owner_peer_id,
            transform,
            tick,
            context.0,
        )
    }
    #[func(gd_self)]
    fn _instantiate(
        this: Gd<Self>,
        prefab_id: StringName,
        net_id: i64,
        owner_peer_id: i64,
        transform: Transform3D,
        tick: i64,
        context: VarDictionary,
    ) -> Variant {
        instantiate(
            &mut this.upcast(),
            prefab_id,
            net_id,
            owner_peer_id,
            transform,
            tick,
            context,
        )
    }
    #[func(gd_self)]
    fn _find_identity(_this: Gd<Self>, node: Gd<Node>) -> Option<Obj> {
        find(node)
    }
    #[func(gd_self)]
    fn _apply_transform(_this: Gd<Self>, identity: Obj, transform: Transform3D) {
        place(&identity, transform)
    }
    #[func(gd_self)]
    fn despawn(this: Gd<Self>, net_id: i64) -> Variant {
        despawn(&mut this.upcast(), net_id)
    }
    #[func(gd_self)]
    fn despawn_owned_by(this: Gd<Self>, peer_id: i64) -> i64 {
        let mut spawner = this.upcast::<Object>();
        let Some(mut registry) = obj(&spawner, "registry") else {
            return 0;
        };
        let owned = if REGISTRY.own(&registry) & 4 != 0 {
            registry.call("owned_by", &[peer_id.to_variant()])
        } else {
            registry::owned_by(&mut registry, peer_id)
        };
        let size = len(&owned);
        let custom = SPAWNER.own(&spawner) & 16 != 0;
        for i in 0..size {
            let Ok(identity) = at(&owned, i).try_to::<Obj>() else {
                continue;
            };
            let id = whole(&identity, "net_id");
            if custom {
                spawner.call("despawn", &[id.to_variant()]);
            } else {
                despawn(&mut spawner, id);
            }
        }
        size
    }
}
