//! Join and departure update the authoritative tables before the schema or removal callbacks run.
use super::{registry, schema};
use crate::game_frame::obj;
use crate::net_core::GSSimNetCore;
use crate::net_frame::GSSimNetManagerNode;
use crate::net_glue::{at, flag, len, prop, whole};
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
static MANAGER: Stock = Stock::new(
    "gs_net_manager.gd",
    &["input_buffer_for", "announce_schema", "_ledger_drop"],
);
static BEHAVIOUR: Stock = Stock::new("gs_net_behaviour.gd", &["forget_peer"]);
static REGISTRY: Stock = Stock::new("gs_net_registry.gd", &["take_owned_by", "unregister"]);
static INTEREST: Stock = Stock::new("gs_net_interest.gd", &["forget_peer"]);
static MESSAGES: Stock = Stock::new("gs_net_message_registry.gd", &["forget_peer"]);

pub(crate) fn buffer(manager: &mut Obj, peer: &Variant) -> Variant {
    if MANAGER.own(manager) & 1 != 0 {
        return manager.call("input_buffer_for", std::slice::from_ref(peer));
    }
    make_buffer_if_missing(manager, peer)
}

fn make_buffer(manager: &Obj, peer: &Variant) -> Variant {
    let (Some(mut factory), Some(config)) = (obj(manager, "_buffer_type"), obj(manager, "config"))
    else {
        return Variant::nil();
    };
    let queue = factory.call("new", &[config.get("input_history_ticks")]);
    manager
        .get("_input_buffers")
        .call("set", &[peer.clone(), queue.clone()]);
    queue
}

pub(crate) fn announce(manager: &Obj, id: i64) -> bool {
    let send = manager.get("send_fn");
    if !send.call("is_valid", &[]).booleanize() {
        return false;
    }
    let (Some(mut messages), Some(mut stats), Some(mut probe)) = (
        obj(manager, "messages"),
        obj(manager, "stats"),
        obj(manager, "_packet_probe"),
    ) else {
        return false;
    };
    let payload = schema::payload(&mut messages);
    let size = payload.len() as i64;
    super::game_io::deliver(&send, id, payload, 0);
    crate::net_packets::sent(&mut stats, size, 1, 1);
    crate::net_packets::note_probe(
        &mut probe,
        &StringName::from("schema").to_variant(),
        true,
        size,
    );
    true
}

fn release(manager: &Obj, peer: &Variant) {
    if let Some(mut budget) = obj(manager, "budget") {
        if budget
            .get("_peers")
            .call("has", std::slice::from_ref(peer))
            .booleanize()
        {
            crate::net_tables::record(&mut budget, peer);
        }
    }
}

fn forget_views(registry: &mut Obj, id: i64) {
    let all = crate::net_tables::all(registry);
    for i in 0..len(&all) {
        let behaviours = prop(&at(&all, i), "behaviours");
        for b in 0..len(&behaviours) {
            let value = at(&behaviours, b);
            let Ok(mut behaviour) = value.try_to::<Obj>() else {
                continue;
            };
            if BEHAVIOUR.own(&behaviour) != 0 {
                behaviour.call("forget_peer", &[id.to_variant()]);
            } else if let Ok(mut core) = behaviour.get("_native_core").try_to::<Gd<GSSimNetCore>>()
            {
                core.bind_mut().forget_view(value, id);
            }
        }
    }
}

fn remove(manager: &Obj, id: i64) -> Variant {
    let peer = id.to_variant();
    let arg = std::slice::from_ref(&peer);
    for table in [
        "_peers",
        "_input_buffers",
        "_acks",
        "_acked_rings",
        "_ack_wired",
        "_peer_added_tick",
        "_starved_ticks",
        "_last_inputs",
    ] {
        manager.get(table).call("erase", arg);
    }
    if let Some(mut limit) = obj(manager, "_message_limiter") {
        limit.call("reset", arg);
    }
    if let Some(mut messages) = obj(manager, "messages") {
        if MESSAGES.own(&messages) != 0 {
            messages.call("forget_peer", arg);
        } else {
            schema::forget(&mut messages, id);
        }
    }
    if let Some(budget) = obj(manager, "budget") {
        budget.get("_peers").call("erase", arg);
    }
    if let Some(mut interest) = obj(manager, "interest") {
        if INTEREST.own(&interest) != 0 {
            interest.call("forget_peer", arg);
        } else {
            for table in ["_cache", "_lingering", "_cap_state"] {
                interest.get(table).call("erase", arg);
            }
        }
    }
    if let Some(mut core) = obj(manager, "_native") {
        if let Ok(mut native) = core.clone().try_cast::<GSSimNetCore>() {
            native.bind_mut().forget_peer(id);
        } else {
            core.call("forget_peer", arg);
        }
    }
    let Some(mut registry) = obj(manager, "registry") else {
        return Variant::nil();
    };
    forget_views(&mut registry, id);
    if REGISTRY.own(&registry) != 0 {
        registry.call("take_owned_by", arg)
    } else {
        registry::take(&mut registry, id)
    }
}

#[godot_api(secondary)]
impl GSSimNetManagerNode {
    #[func(gd_self)]
    fn peers(this: Gd<Self>) -> Array<i64> {
        this.upcast::<Object>()
            .get("_peers")
            .to::<Array<i64>>()
            .duplicate_shallow()
    }

    #[func(gd_self)]
    fn input_buffer_for(this: Gd<Self>, peer_id: i64) -> Variant {
        make_buffer_if_missing(&this.upcast(), &peer_id.to_variant())
    }

    #[func(gd_self)]
    fn local_inputs(this: Gd<Self>) -> Variant {
        this.upcast::<Object>().get("_local_inputs")
    }

    #[func(gd_self)]
    fn announce_schema(this: Gd<Self>, peer_id: i64) -> bool {
        announce(&this.upcast(), peer_id)
    }

    #[func(gd_self)]
    fn _ledger_off(this: Gd<Self>) {
        crate::net_glue::clear_ledger(&mut this.upcast());
    }

    #[func(gd_self)]
    fn _ledger_drop(this: Gd<Self>, peer_id: i64) {
        release(&this.upcast(), &peer_id.to_variant());
    }

    #[func(gd_self)]
    fn add_peer(this: Gd<Self>, peer_id: i64) {
        let mut manager = this.upcast::<Object>();
        let peer = peer_id.to_variant();
        let peers = manager.get("_peers");
        if peers.call("has", std::slice::from_ref(&peer)).booleanize() {
            return;
        }
        peers.call("append", std::slice::from_ref(&peer));
        make_buffer(&manager, &peer);
        manager
            .get("_acks")
            .call("set", &[peer.clone(), 0.to_variant()]);
        manager
            .get("_acked_rings")
            .call("erase", std::slice::from_ref(&peer));
        manager
            .get("_ack_wired")
            .call("set", &[peer.clone(), false.to_variant()]);
        let hooks = MANAGER.own(&manager);
        if hooks & 4 != 0 {
            manager.call("_ledger_drop", std::slice::from_ref(&peer));
        } else {
            release(&manager, &peer);
        }
        manager.get("_peer_added_tick").call(
            "set",
            &[
                peer.clone(),
                whole(&manager, "_last_snapshot_tick").to_variant(),
            ],
        );
        manager
            .get("_starved_ticks")
            .call("set", &[peer.clone(), 0.to_variant()]);
        if flag(&manager, "_running") {
            if hooks & 2 != 0 {
                manager.call("announce_schema", &[peer]);
            } else {
                announce(&manager, peer_id);
            }
        }
    }

    #[func(gd_self)]
    fn remove_peer(this: Gd<Self>, peer_id: i64) -> Variant {
        remove(&this.upcast(), peer_id)
    }
}

fn make_buffer_if_missing(manager: &Obj, peer: &Variant) -> Variant {
    let table = manager.get("_input_buffers");
    if table.call("has", std::slice::from_ref(peer)).booleanize() {
        return table.call("get", std::slice::from_ref(peer));
    }
    make_buffer(manager, peer)
}
