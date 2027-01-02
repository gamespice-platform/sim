//! Loopback sends use the live room table and a stable recipient list. HTTP responses
//! deliver their messages in order and advance the cursor before emitting any callbacks.
use super::*;
static LOOPBACK: Stock = Stock::new("gs_p2p_signaller_loopback.gd", &["send", "leave"]);
fn board(host: &Obj) -> Option<VarDictionary> {
    // Called on the Variant: the script's room table is a typed Dictionary.
    let board = host
        .get("_rooms")
        .call("get", &[host.get("_code")])
        .try_to::<VarDictionary>()
        .ok()?;
    board.get("peers")?.try_to().ok()
}
fn emit(peer: &Variant, message: &VarDictionary) {
    if let Ok(mut peer) = peer.try_to::<Obj>() {
        peer.emit_signal("received", &[message.to_variant()]);
    }
}
fn loopback(host: &Obj, to: StringName, kind: StringName, payload: VarDictionary) -> Variant {
    let Some(peers) = board(host).filter(|_| host.get("_joined").booleanize()) else {
        return fail(host, "state", "not in a session");
    };
    let id = host.get("id");
    let msg = vdict! {"from"=>&id.stringify(),"kind"=>&GString::from(&kind),"payload"=>&payload.to_variant().call("duplicate",vslice![true])};
    if to.is_empty() {
        for key in peers.keys_array().iter_shared() {
            if key != id
                && let Some(peer) = peers.get(&key)
            {
                emit(&peer, &msg);
            }
        }
    } else if let Some(peer) = peers.get(&to) {
        emit(&peer, &msg);
    } else {
        return fail(host, "invalid", &format!("'{to}' is not in this session"));
    }
    result(host, Variant::nil())
}
pub(super) fn send(host: &mut Obj, to: StringName, kind: StringName, payload: VarDictionary) {
    if LOOPBACK.extends(host) && LOOPBACK.own(host) & 1 == 0 {
        loopback(host, to, kind, payload);
    } else {
        host.call("send", vslice![to, kind, payload]);
    }
}
fn leave(host: &mut Obj) {
    let Some(mut peers) = board(host) else { return };
    let id = host.get("id");
    peers.remove(&id);
    let msg = vdict! {"from"=>&id.stringify(),"kind"=>"left","payload"=>&VarDictionary::new()};
    for key in peers.keys_array().iter_shared() {
        if let Some(peer) = peers.get(&key) {
            emit(&peer, &msg);
        }
    }
    if peers.is_empty() {
        host.get("_rooms").call("erase", &[host.get("_code")]);
    }
    host.set("_joined", &false.to_variant());
}
fn present(host: &mut Obj, body: &Variant) {
    let Ok(body) = body.try_to::<VarDictionary>() else {
        return;
    };
    let Some(peers) = body.get("peers").and_then(|v| v.try_to::<AnyArray>().ok()) else {
        return;
    };
    for id in peers.iter_shared() {
        let message =
            vdict! {"from"=>&id.stringify(),"kind"=>"present","payload"=>&VarDictionary::new()};
        host.emit_signal("received", &[message.to_variant()]);
    }
}
fn deliver(host: &mut Obj, body: &Variant) -> Variant {
    let Ok(body) = body.try_to::<VarDictionary>() else {
        return result(host, 0.to_variant());
    };
    if let Some(cursor) = body
        .get("cursor")
        .and_then(|v| v.try_to_relaxed::<i64>().ok())
    {
        host.set("_cursor", &cursor.to_variant());
    }
    let Some(messages) = body
        .get("messages")
        .and_then(|v| v.try_to::<AnyArray>().ok())
    else {
        return result(host, 0.to_variant());
    };
    for raw in messages.iter_shared() {
        if raw.try_to::<VarDictionary>().is_ok() {
            host.emit_signal("received", &[raw]);
        }
    }
    result(host, (messages.len() as i64).to_variant())
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimP2PSignaller {}
#[godot_api]
impl GSSimP2PSignaller {
    #[func(gd_self)]
    fn _present(this: Gd<Self>, body: Variant) {
        present(&mut this.upcast(), &body);
    }
    #[func(gd_self)]
    fn _deliver(this: Gd<Self>, body: Variant) -> Variant {
        deliver(&mut this.upcast(), &body)
    }
    #[func(gd_self)]
    fn send(this: Gd<Self>, to: StringName, kind: StringName, payload: VarDictionary) -> Variant {
        let host = this.upcast();
        if LOOPBACK.extends(&host) {
            loopback(&host, to, kind, payload)
        } else {
            fail(&host, "unsupported", "this signaller cannot send")
        }
    }
    #[func(gd_self)]
    fn leave(this: Gd<Self>) {
        let mut host = this.upcast();
        if LOOPBACK.extends(&host) {
            leave(&mut host);
        }
    }
}
