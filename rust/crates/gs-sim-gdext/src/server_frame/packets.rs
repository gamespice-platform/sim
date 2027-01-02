//! The six RPC declarations stay on the scripts for their wire names and channels.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
mod host_calls;
use super::{Obj, nodes::GSSimServerFrameNode, whole};
use crate::any_dict::Opt;
use crate::game_frame::obj;
use crate::stock::Stock;
use godot::classes::{Node, RefCounted};
use godot::prelude::*;
static ENVELOPE: Stock = Stock::new("gs_envelope.gd", &["should_send", "peer_knows", "_note"]);
static SERVER: Stock = Stock::new("gs_server.gd", &["send_kind"]);
static CLIENT: Stock = Stock::new("gs_client_link.gd", &["send_kind"]);
fn fields(owner: &Obj, key: &str) -> VarDictionary {
    owner.get(key).to()
}
fn knows(envelope: &Obj, peer: i64, kind: &StringName) -> bool {
    if matches!(
        kind.to_string().as_str(),
        "signon.challenge" | "signon.credentials" | "signon.disconnect"
    ) {
        return true;
    }
    let Some(entry) = fields(envelope, "_peers").get(peer) else {
        return true;
    };
    entry
        .to::<VarDictionary>()
        .at("kinds")
        .to::<VarDictionary>()
        .contains_key(&GString::from(kind))
}
fn note(envelope: &mut Obj, peer: i64, kind: &StringName, what: &str) {
    if ENVELOPE.own(envelope) & 4 != 0 {
        envelope.call("_note", vslice![peer, *kind, what]);
        return;
    }
    let key = GString::from(&format!("{peer}:{kind}"));
    let mut noted = fields(envelope, "_noted");
    if noted.contains_key(&key) {
        return;
    }
    noted.set(&key, true);
    crate::log_line::line(
        "debug",
        "signon.kinds",
        what,
        &vdict! {"peer"=>peer,"kind"=>kind.to_string()},
    );
}
fn count(envelope: &mut Obj, key: &str) {
    let raised = (whole(envelope, key) + 1).to_variant();
    envelope.set(key, &raised)
}
fn allowed(envelope: &mut Obj, peer: i64, kind: &StringName) -> bool {
    let understood = if ENVELOPE.own(envelope) & 2 != 0 {
        envelope
            .call("peer_knows", vslice![peer, *kind])
            .booleanize()
    } else {
        knows(envelope, peer, kind)
    };
    if !understood {
        count(envelope, "skipped_sends");
        note(
            envelope,
            peer,
            kind,
            "not sent: the peer does not know this kind",
        )
    }
    understood
}
fn route(envelope: &mut Obj, peer: i64, kind: Variant, payload: Variant) -> bool {
    if !matches!(
        kind.get_type(),
        VariantType::STRING | VariantType::STRING_NAME
    ) {
        count(envelope, "dropped_arrivals");
        return false;
    }
    let name = StringName::from(&kind.stringify());
    let handler = fields(envelope, "_kinds")
        .get(&name)
        .and_then(|v| v.to::<VarDictionary>().get("handler"))
        .and_then(|v| v.try_to::<Callable>().ok())
        .filter(Callable::is_valid);
    let Some(handler) = handler else {
        count(envelope, "dropped_arrivals");
        note(
            envelope,
            peer,
            &name,
            "dropped: nothing here handles this kind",
        );
        return false;
    };
    if payload.get_type() != VariantType::DICTIONARY {
        count(envelope, "dropped_arrivals");
        note(
            envelope,
            peer,
            &name,
            "dropped: the payload is not a dictionary",
        );
        return false;
    }
    if host_calls::dispatch(&handler, peer, &name, &payload) {
        return true;
    }
    handler.call(&[peer.to_variant(), payload]);
    true
}
#[derive(GodotClass)]
#[class(base=RefCounted,init,tool)]
pub struct GSSimServerEnvelope {
    base: Base<RefCounted>,
}
#[godot_api]
impl GSSimServerEnvelope {
    #[func(gd_self)]
    fn knows_peer(this: Gd<Self>, peer_id: i64) -> bool {
        fields(&this.upcast(), "_peers").contains_key(peer_id)
    }
    #[func(gd_self)]
    fn peer_knows(this: Gd<Self>, peer_id: i64, kind: StringName) -> bool {
        knows(&this.upcast(), peer_id, &kind)
    }
    #[func(gd_self)]
    fn forget(this: Gd<Self>, peer_id: i64) {
        forget(&this.upcast(), peer_id);
    }
    #[func(gd_self)]
    fn should_send(this: Gd<Self>, peer_id: i64, kind: StringName) -> bool {
        allowed(&mut this.upcast(), peer_id, &kind)
    }
    #[func(gd_self)]
    fn dispatch(this: Gd<Self>, peer_id: i64, kind: Variant, payload: Variant) -> bool {
        route(&mut this.upcast(), peer_id, kind, payload)
    }
}
fn rpc(
    link: &mut Obj,
    peer: i64,
    kind: &StringName,
    payload: VarDictionary,
    lane: i64,
    up: bool,
) -> bool {
    if peer <= 0 {
        return false;
    }
    let Some(remote) = link
        .clone()
        .try_cast::<Node>()
        .ok()
        .and_then(|node| node.get_multiplayer())
        .and_then(|api| api.get_multiplayer_peer())
    else {
        return false;
    };
    if up && remote.get_connection_status().ord() != 2 {
        return false;
    }
    let Some(mut envelope) = obj(link, "envelope") else {
        return false;
    };
    let ok = if ENVELOPE.own(&envelope) & 1 != 0 {
        envelope
            .call("should_send", vslice![peer, *kind])
            .booleanize()
    } else {
        allowed(&mut envelope, peer, kind)
    };
    if !ok {
        return false;
    }
    let method = match (up, lane) {
        (true, 1) => "_gs_up_unreliable",
        (true, 2) => "_gs_up_event",
        (true, _) => "_gs_up",
        (false, 1) => "_gs_down_unreliable",
        (false, 2) => "_gs_down_event",
        _ => "_gs_down",
    };
    link.call(
        "rpc_id",
        vslice![peer, StringName::from(method), GString::from(kind), payload],
    );
    true
}
pub(super) fn forget(envelope: &Obj, peer_id: i64) {
    fields(envelope, "_peers").remove(peer_id);
    let prefix = format!("{peer_id}:");
    let mut noted = fields(envelope, "_noted");
    for key in noted.keys_array().iter_shared() {
        if key.stringify().to_string().starts_with(&prefix) {
            noted.remove(&key);
        }
    }
}
pub(crate) fn send(
    server: &mut Obj,
    peer: i64,
    kind: &StringName,
    payload: VarDictionary,
    lane: i64,
) -> bool {
    if SERVER.own(server) & 1 != 0 {
        return server
            .call("send_kind", vslice![peer, *kind, payload, lane])
            .booleanize();
    }
    rpc(server, peer, kind, payload, lane, false)
}
pub(crate) fn reply(
    client: &mut Obj,
    kind: &StringName,
    payload: VarDictionary,
    lane: i64,
) -> bool {
    if CLIENT.own(client) & 1 != 0 {
        return client
            .call("send_kind", vslice![*kind, payload, lane])
            .booleanize();
    }
    rpc(client, 1, kind, payload, lane, true)
}
#[godot_api(secondary)]
impl GSSimServerFrameNode {
    #[func(gd_self)]
    fn send_kind(
        this: Gd<Self>,
        peer_id: i64,
        kind: StringName,
        #[opt(default=Opt(VarDictionary::new()))] payload: Opt<VarDictionary>,
        #[opt(default = 0)] lane: i64,
    ) -> bool {
        rpc(&mut this.upcast(), peer_id, &kind, payload.0, lane, false)
    }
}
#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSimServerClientLink {
    base: Base<Node>,
}
#[godot_api]
impl GSSimServerClientLink {
    #[func(gd_self)]
    fn send_kind(
        this: Gd<Self>,
        kind: StringName,
        #[opt(default=Opt(VarDictionary::new()))] payload: Opt<VarDictionary>,
        #[opt(default = 0)] lane: i64,
    ) -> bool {
        rpc(&mut this.upcast(), 1, &kind, payload.0, lane, true)
    }
}
