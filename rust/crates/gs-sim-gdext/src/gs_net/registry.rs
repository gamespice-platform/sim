//! The registry's live tables and the identity's own pose and authority reads.
//! Spawn hooks and owner changes still reach a game that supplies its own methods.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use crate::net_glue::{add, flag, whole};
use crate::net_tables;
use crate::stock::Stock;
use godot::classes::Time;
use godot::prelude::*;

type Obj = Gd<Object>;
mod join;
pub(crate) use join::{change_owner, register};
static IDENTITY: Stock = Stock::new("gs_net_identity.gd", &["_on_unregistered"]);
static BEHAVIOUR: Stock = Stock::new("gs_net_behaviour.gd", &["_net_removed"]);
static REGISTRY: Stock = Stock::new(
    "gs_net_registry.gd",
    &["get_identity", "_table_changed", "_remember_removed"],
);
const REMOVED: usize = 256;

#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSimNetIdentityNode {
    base: Base<Node>,
}

#[godot_api]
impl GSSimNetIdentityNode {
    #[func(gd_self)]
    fn is_registered(this: Gd<Self>) -> bool {
        flag(&this.upcast(), "_registered")
    }

    #[func(gd_self)]
    fn is_predicted(this: Gd<Self>) -> bool {
        flag(&this.upcast(), "predicted")
    }

    #[func(gd_self)]
    fn can_simulate(this: Gd<Self>) -> bool {
        flag(&this.upcast(), "simulates")
    }

    #[func(gd_self)]
    fn should_send(this: Gd<Self>) -> bool {
        let identity = this.upcast::<Object>();
        match whole(&identity, "authority") {
            0 | 2 => flag(&identity, "is_authoritative"),
            1 => flag(&identity, "is_owner"),
            _ => false,
        }
    }

    #[func(gd_self)]
    fn world_position(this: Gd<Self>) -> Vector3 {
        let identity = this.upcast::<Object>();
        if flag(&identity, "_position_frozen") {
            return identity
                .get("_frozen_position")
                .try_to()
                .unwrap_or(Vector3::ZERO);
        }
        let [x, y, z] = crate::net_core::position::entity_position(&identity);
        Vector3::new(x, y, z)
    }

    #[func(gd_self)]
    fn freeze_position(this: Gd<Self>) {
        let mut identity = this.upcast::<Object>();
        identity.set("_position_frozen", &false.to_variant());
        let [x, y, z] = crate::net_core::position::world_position(&identity);
        identity.set("_frozen_position", &Vector3::new(x, y, z).to_variant());
        identity.set("_position_frozen", &true.to_variant());
    }

    #[func(gd_self)]
    fn thaw_position(this: Gd<Self>) {
        this.upcast::<Object>()
            .set("_position_frozen", &false.to_variant());
    }

    #[func(gd_self)]
    fn is_position_frozen(this: Gd<Self>) -> bool {
        flag(&this.upcast(), "_position_frozen")
    }

    #[func(gd_self)]
    fn has_tag(this: Gd<Self>, tag: GString) -> bool {
        this.upcast::<Object>()
            .get("interest_tags")
            .try_to::<PackedStringArray>()
            .is_ok_and(|tags| tags.as_slice().contains(&tag))
    }

    #[func(gd_self)]
    fn _on_unregistered(this: Gd<Self>) {
        removed(&mut this.upcast());
    }
}

fn removed(identity: &mut Obj) {
    if !flag(identity, "_registered") {
        return;
    }
    let net_despawned = identity.get("net_id");
    identity.emit_signal("net_despawned", &[net_despawned]);
    let Ok(behaviours) = identity.get("behaviours").try_to::<AnyArray>() else {
        return;
    };
    for value in behaviours.iter_shared() {
        let Ok(mut behaviour) = value.try_to::<Obj>() else {
            continue;
        };
        if !BEHAVIOUR.extends(&behaviour) || BEHAVIOUR.own(&behaviour) != 0 {
            behaviour.call("_net_removed", &[]);
        }
        if let Some(mut core) = crate::game_frame::obj(&behaviour, "_native_core") {
            if let Ok(mut native) = core.clone().try_cast::<crate::net_core::GSSimNetCore>() {
                native.bind_mut().forget_view(value, -1);
            } else {
                core.call("forget_view", &[value, (-1).to_variant()]);
            }
            behaviour.set("_native_core", &Variant::nil());
        }
    }
    identity.set("_registered", &false.to_variant());
}

fn changed(registry: &mut Obj) {
    registry.set("_all_dirty", &true.to_variant());
    add(registry, "_changes", 1);
}

fn remember(registry: &Obj, id: i64, now: i64) {
    let Ok(mut recent) = registry.get("_recently_removed").try_to::<VarDictionary>() else {
        return;
    };
    recent.set(id, now);
    if recent.len() > REMOVED
        && let Some((oldest, _)) = recent
            .iter_shared()
            .min_by_key(|(_, at)| crate::net_glue::int(at))
    {
        recent.remove(&oldest);
    }
}

pub(crate) fn unregister(registry: &mut Obj, id: i64) -> Variant {
    let Some(mut result) = crate::game_frame::obj(registry, "_registry_result") else {
        return Variant::nil();
    };
    let Ok(mut table) = registry.get("_by_id").try_to::<VarDictionary>() else {
        return Variant::nil();
    };
    let Some(value) = table.get(id) else {
        return crate::net_glue::fail(
            &mut result,
            &"invalid".to_variant(),
            &format!("No entity with id {id}."),
        );
    };
    table.remove(id);
    let hooks = REGISTRY.own(registry);
    if hooks & 2 != 0 {
        registry.call("_table_changed", &[]);
    } else {
        changed(registry)
    }
    let owners = registry.get("_by_owner");
    let owner = value.try_to::<Obj>().ok().filter(Gd::is_instance_valid);
    if let Some(identity) = &owner {
        let list = owners.call("get", &[identity.get("owner_peer_id")]);
        if !list.is_nil() {
            list.call("erase", &[id.to_variant()]);
            add(registry, "owners_version", 1);
        }
    } else {
        add(registry, "owners_version", 1);
        if let Ok(rows) = owners.try_to::<AnyDictionary>() {
            for (_, list) in rows.iter_shared() {
                list.call("erase", &[id.to_variant()]);
            }
        }
    }
    if hooks & 4 != 0 {
        registry.call("_remember_removed", &[id.to_variant()]);
    } else {
        remember(registry, id, Time::singleton().get_ticks_msec() as i64);
    }
    let held = if let Some(mut identity) = owner {
        if !IDENTITY.extends(&identity) || IDENTITY.own(&identity) != 0 {
            identity.call("_on_unregistered", &[]);
        } else {
            removed(&mut identity)
        }
        identity.to_variant()
    } else {
        Variant::nil()
    };
    registry.emit_signal("unregistered", &[id.to_variant(), held.clone()]);
    crate::net_glue::success(&mut result, &held)
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimNetRegistry {}

#[godot_api]
impl GSSimNetRegistry {
    #[func(gd_self)]
    fn get_identity(this: Gd<Self>, net_id: i64) -> Variant {
        net_tables::identity(&mut this.upcast(), &net_id.to_variant())
    }

    #[func(gd_self)]
    fn has(this: Gd<Self>, net_id: i64) -> bool {
        let mut registry = this.upcast::<Object>();
        let found = if REGISTRY.own(&registry) & 1 != 0 {
            registry.call("get_identity", &[net_id.to_variant()])
        } else {
            net_tables::identity(&mut registry, &net_id.to_variant())
        };
        !found.is_nil()
    }

    #[func(gd_self)]
    fn all(this: Gd<Self>) -> Variant {
        net_tables::all(&mut this.upcast())
    }

    #[func(gd_self)]
    fn predicted(this: Gd<Self>) -> Variant {
        net_tables::predicted(&mut this.upcast())
    }

    #[func(gd_self)]
    fn owned_by(this: Gd<Self>, peer_id: i64) -> Variant {
        owned_by(&mut this.upcast(), peer_id)
    }
    #[func(gd_self)]
    fn take_owned_by(this: Gd<Self>, peer_id: i64) -> Variant {
        take(&mut this.upcast(), peer_id)
    }

    #[func(gd_self)]
    fn _table_changed(this: Gd<Self>) {
        changed(&mut this.upcast())
    }

    #[func(gd_self)]
    fn _remember_removed(this: Gd<Self>, net_id: i64, #[opt(default=-1)] now_ms: i64) {
        let now = if now_ms >= 0 {
            now_ms
        } else {
            Time::singleton().get_ticks_msec() as i64
        };
        remember(&this.upcast(), net_id, now);
    }

    #[func(gd_self)]
    fn unregister(this: Gd<Self>, net_id: i64) -> Variant {
        unregister(&mut this.upcast(), net_id)
    }

    #[func(gd_self)]
    fn was_recently_removed(this: Gd<Self>, net_id: i64) -> bool {
        this.upcast::<Object>()
            .get("_recently_removed")
            .call("has", &[net_id.to_variant()])
            .booleanize()
    }
}

pub(crate) fn owned_by(registry: &mut Obj, peer_id: i64) -> Variant {
    let out = crate::net_glue::empty_like(&registry.get("_all"));
    let ids = registry
        .get("_by_owner")
        .call("get", &[peer_id.to_variant()]);
    if let Ok(ids) = ids.try_to::<AnyArray>() {
        for id in ids.iter_shared() {
            let value = net_tables::identity(registry, &id);
            if !value.is_nil() {
                out.call("append", &[value]);
            }
        }
    }
    out
}

pub(crate) fn take(registry: &mut Obj, peer_id: i64) -> Variant {
    let taken = owned_by(registry, peer_id);
    for i in 0..crate::net_glue::len(&taken) {
        let identity = crate::net_glue::at(&taken, i);
        let id = crate::net_glue::int(&crate::net_glue::prop(&identity, "net_id"));
        unregister(registry, id);
    }
    registry
        .get("_by_owner")
        .call("erase", &[peer_id.to_variant()]);
    add(registry, "owners_version", 1);
    taken
}
