//! Requests from the movement keys and the lobby. The server supplies each
//! player id from its peer table, including on a key release.
use super::events::{key, text};
use super::{GSSimAirdriftNet, Obj, broadcast, flag, message, obj, whole};
use crate::net_bits::stream::write_text;
use crate::net_glue::int;
use crate::stock::Stock;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};

fn ask(bridge: &Obj, kind: i64, body: &PackedByteArray) {
    if super::BRIDGE.own(bridge) & 4096 != 0 {
        bridge
            .clone()
            .call("_ask", &[kind.to_variant(), body.to_variant()]);
    } else {
        message(bridge, 1, kind, body, true);
    }
}

pub(super) fn index(bridge: &Obj, kind: i64, value: i64) {
    let mut w = Writer::new();
    w.write_varint(value.max(0));
    ask(bridge, kind, &PackedByteArray::from(w.bytes));
}

pub(crate) fn dispatch(handler: &Callable, message: &Variant) -> bool {
    static BRIDGE: Stock = Stock::new("airdrift_net_bridge_world.gd", &["_on_request"]);
    let Some(mut bridge) = handler.object() else {
        return false;
    };
    if !BRIDGE.extends(&bridge)
        || BRIDGE.own(&bridge) != 0
        || handler
            .method_name()
            .is_none_or(|name| name != "_on_request")
    {
        return false;
    }
    let Ok(message) = message.try_to::<Obj>() else {
        return false;
    };
    if crate::net_packets::stock_name(&message).is_none_or(|name| name.stringify() != "g2g.request")
    {
        return false;
    }
    if !obj(&bridge, "net").is_some_and(|net| flag(&net, "is_server")) {
        return true;
    }
    let peer = whole(&message, "sender_peer_id");
    let kind = whole(&message, "kind");
    if kind == 0 {
        bridge.call("_admit", &[peer.to_variant()]);
        return true;
    }
    let session = int(&bridge
        .get("_player_of_peer")
        .call("get", &[peer.to_variant()]));
    if session == 0 {
        return true;
    }
    let id = key(session);
    let Some(mut game) = obj(&bridge, "game") else {
        return true;
    };
    let Ok(body) = message.get("body").try_to::<PackedByteArray>() else {
        return false;
    };
    let mut r = Reader::new(body.as_slice());
    match kind {
        1 => {
            let index = r.read_varint();
            let styles = bridge.get("_style_ids");
            let style = if index < crate::net_glue::len(&styles) {
                styles.call("get", &[index.to_variant()])
            } else {
                StringName::from("normal").to_variant()
            };
            if game.call("set_player_style", &[id, style]).booleanize()
                && let Ok(body) = bridge
                    .call("_join_body", &[session.to_variant()])
                    .try_to::<PackedByteArray>()
            {
                broadcast(&bridge, 1, &body);
            }
        }
        4 => {
            let before = bridge.call("_track_of", std::slice::from_ref(&id));
            game.call("restart", &[id.clone(), r.read_varint().to_variant()]);
            if bridge.call("_track_of", &[id]) != before
                && let Ok(body) = bridge
                    .call("_join_body", &[session.to_variant()])
                    .try_to::<PackedByteArray>()
            {
                broadcast(&bridge, 1, &body);
            }
        }
        5 => {
            if let Ok(rtv) = bridge.get("rtv_fn").try_to::<Callable>()
                && rtv.is_valid()
            {
                rtv.call(&[id]);
            } else {
                game.call("rock_the_vote", &[id]);
            }
        }
        6 => {
            bridge.call("_checkpoint", &[id, r.read_varint().to_variant()]);
        }
        8 => {
            let map = text(&mut r, 64);
            let map = GString::from(map.to_string().trim());
            bridge.call(
                "_on_maps_asked",
                &[peer.to_variant(), session.to_variant(), map.to_variant()],
            );
        }
        9 => {
            bridge.call(
                "_on_spectate_asked",
                &[
                    peer.to_variant(),
                    session.to_variant(),
                    id,
                    r.read_varint().to_variant(),
                ],
            );
        }
        10 => {
            if let Some(mut view) = obj(&bridge, "killview") {
                view.call("skip", &[id]);
            }
        }
        11 | 12 => {
            if let Some(mut weapons) = obj(&game, "weapon_layer") {
                if kind == 11 && body.is_empty() {
                    weapons.call("throw_for", &[id]);
                } else {
                    weapons.call(
                        if kind == 11 { "set_key" } else { "set_use" },
                        &[id, (r.read_varint() != 0).to_variant()],
                    );
                }
            }
        }
        13 => {
            if let Some(mut zones) = obj(&bridge, "zone_host") {
                zones.call("receive", &[peer.to_variant(), body.to_variant()]);
            }
        }
        _ => return false,
    }
    true
}

#[godot_api(secondary)]
impl GSSimAirdriftNet {
    #[func(gd_self)]
    fn ask_ready(this: Gd<Self>) {
        ask(&this.upcast(), 0, &PackedByteArray::new())
    }
    #[func(gd_self)]
    fn ask_style(this: Gd<Self>, style_id: StringName) {
        let bridge = this.upcast::<Object>();
        let style = int(&bridge
            .get("_style_ids")
            .call("find", &[style_id.to_variant()]));
        index(&bridge, 1, style);
    }
    #[func(gd_self)]
    fn ask_track(this: Gd<Self>, track: i64) {
        index(&this.upcast(), 2, track)
    }
    #[func(gd_self)]
    fn ask_restart(this: Gd<Self>, #[opt(default = 0)] mode: i64) {
        index(&this.upcast(), 4, mode)
    }
    #[func(gd_self)]
    fn ask_rtv(this: Gd<Self>) {
        ask(&this.upcast(), 5, &PackedByteArray::new())
    }
    #[func(gd_self)]
    fn ask_checkpoint(this: Gd<Self>, action: i64) {
        index(&this.upcast(), 6, action)
    }
    #[func(gd_self)]
    fn ask_maps(this: Gd<Self>, #[opt(default=GString::new())] id: GString) {
        let mut w = Writer::new();
        write_text(&mut w, &id.to_string(), 64);
        ask(&this.upcast(), 8, &PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn ask_spectate(this: Gd<Self>, step: i64) {
        index(&this.upcast(), 9, step)
    }
    #[func(gd_self)]
    fn ask_respawn(this: Gd<Self>) {
        ask(&this.upcast(), 10, &PackedByteArray::new())
    }
    #[func(gd_self)]
    fn ask_drop_weapon(this: Gd<Self>, #[opt(default = true)] down: bool) {
        index(&this.upcast(), 11, i64::from(down))
    }
    #[func(gd_self)]
    fn ask_use_key(this: Gd<Self>, down: bool) {
        super::use_key(&this.upcast(), down)
    }
    #[func(gd_self)]
    fn ask_zones(this: Gd<Self>, bytes: PackedByteArray) {
        ask(&this.upcast(), 13, &bytes)
    }
}
