//! The transport supplies the peer id. Client requests carry only the intent and its data.
#[cfg(feature = "weapon")]
#[path = "requests/fittings.rs"]
pub(crate) mod fittings;
use super::{GSSimZzNetworkNode, Obj, ask, at, flag, int, obj, real};
use crate::net_bits::stream::write_text;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};

fn text(reader: &mut Reader, limit: i64) -> GString {
    PackedByteArray::from(reader.read_bytes(limit)).get_string_from_utf8()
}

fn player(bridge: &Obj, peer: i64) -> Option<Obj> {
    let game = obj(bridge, "game")?;
    let id = at(&bridge.get("_player_of_peer"), &peer.to_variant()).map_or(0, |v| real(&v) as i64);
    let key = StringName::from(format!("u{id}").as_str()).to_variant();
    crate::zz_asks::player(&game, &key)
}

fn request(mut bridge: Obj, message: Obj) {
    if !obj(&bridge, "net").is_some_and(|net| flag(&net, "is_server")) {
        return;
    }
    let peer = int(&message, "sender_peer_id");
    let Ok(bytes) = message.get("body").try_to::<PackedByteArray>() else {
        return;
    };
    let mut r = Reader::new(bytes.as_slice());
    match int(&message, "kind") {
        0 => {
            bridge.call("_admit", &[peer.to_variant()]);
        }
        1 => {
            let channel = StringName::from(&text(&mut r, 24));
            let line = text(&mut r, 200);
            if !r.exhausted {
                bridge.emit_signal(
                    "say_requested",
                    &[peer.to_variant(), channel.to_variant(), line.to_variant()],
                );
            }
        }
        2 => {
            let direction = r.read_bits(2).clamp(0, 2) - 1;
            if !r.exhausted {
                bridge.call(
                    "_spectate_step",
                    &[peer.to_variant(), direction.to_variant()],
                );
            }
        }
        3 => {
            let id = text(&mut r, 64);
            if !r.exhausted
                && let Some(buyer) = player(&bridge, peer)
                && let Some(mut shop) = obj(&bridge, "game").and_then(|game| obj(&game, "shop"))
            {
                #[cfg(all(
                    feature = "survivors",
                    feature = "zombie",
                    feature = "present",
                    feature = "figure",
                    feature = "volumes",
                    feature = "weapon"
                ))]
                crate::zz::loot::shop::buy(&mut shop, &mut buyer.clone(), &id);
                #[cfg(not(all(
                    feature = "survivors",
                    feature = "zombie",
                    feature = "present",
                    feature = "figure",
                    feature = "volumes",
                    feature = "weapon"
                )))]
                shop.call("buy", &[buyer.to_variant(), id.to_variant()]);
            }
        }
        4 | 5 => {
            let weapon = StringName::from(&text(&mut r, 64));
            let code = r.read_varint();
            if r.exhausted || code < 0 {
                return;
            }
            if int(&message, "kind") == 4 {
                #[cfg(feature = "weapon")]
                fittings::request(&mut bridge, peer, &weapon, code);
                #[cfg(not(feature = "weapon"))]
                bridge.call(
                    "_fit_asked",
                    vslice![peer, vdict! {"id"=>weapon,"code"=>code,"ok"=>true}],
                );
            } else if let Some(mut owner) = player(&bridge, peer)
                && let Some(mut layer) =
                    obj(&bridge, "game").and_then(|game| obj(&game, "weapon_layer"))
            {
                #[cfg(all(
                    feature = "motor",
                    feature = "players",
                    feature = "events",
                    feature = "hull_view",
                    feature = "survivors",
                    feature = "zombie",
                    feature = "weapon"
                ))]
                crate::zz_roster::gear(&mut layer, &mut owner, &weapon, code == 1);
                #[cfg(not(all(
                    feature = "motor",
                    feature = "players",
                    feature = "events",
                    feature = "hull_view",
                    feature = "survivors",
                    feature = "zombie",
                    feature = "weapon"
                )))]
                layer.call("gear", vslice![owner, weapon, code == 1]);
            }
        }
        _ => {}
    }
}

#[godot_api(secondary)]
impl GSSimZzNetworkNode {
    #[func(gd_self)]
    fn _on_request(this: Gd<Self>, message: Obj) {
        if crate::net_packets::stock_name(&message)
            .is_some_and(|name| name.stringify() == "zz.request")
        {
            request(this.upcast(), message);
        }
    }

    #[func(gd_self)]
    fn ask_ready(this: Gd<Self>) {
        ask(this.upcast(), 0, PackedByteArray::from([0u8]));
    }

    #[func(gd_self)]
    fn ask_say(this: Gd<Self>, channel_id: StringName, text: GString) {
        if text.to_string().trim().is_empty() {
            return;
        }
        let mut w = Writer::new();
        write_text(&mut w, &channel_id.to_string(), 24);
        write_text(&mut w, &text.to_string(), 200);
        ask(this.upcast(), 1, PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn ask_buy(this: Gd<Self>, item_id: GString) {
        super::ask_item(this.upcast(), &item_id, None, false);
    }

    #[func(gd_self)]
    fn ask_fit(this: Gd<Self>, weapon_id: StringName, code: i64) {
        super::ask_item(this.upcast(), &GString::from(&weapon_id), Some(code), false);
    }

    #[func(gd_self)]
    fn _rewind_history(this: Gd<Self>, target_tick: f64) {
        let Some(net) = obj(&this.upcast(), "net") else {
            return;
        };
        let (Some(history), Some(mut registry), Some(clock)) = (
            obj(&net, "history"),
            obj(&net, "registry"),
            obj(&net, "clock"),
        ) else {
            return;
        };
        let all = crate::net_tables::all(&mut registry);
        let tick = int(&clock, "tick");
        #[cfg(feature = "net_history")]
        if history
            .clone()
            .try_cast::<crate::gs_net::history_roster::GSSimNetHistoryHost>()
            .is_ok()
        {
            crate::gs_net::history_roster::rewind(history, all.to(), target_tick as i64, tick, 0);
            return;
        }
        history.clone().call(
            "rewind",
            &[all, (target_tick as i64).to_variant(), tick.to_variant()],
        );
    }

    #[func(gd_self)]
    fn _restore_history(this: Gd<Self>) -> i64 {
        let Some(mut history) = obj(&this.upcast(), "net").and_then(|net| obj(&net, "history"))
        else {
            return 0;
        };
        #[cfg(feature = "net_history")]
        if let Ok(native) = history
            .get("_native")
            .try_to::<Gd<crate::net_history::GSSimNetHistory>>()
        {
            return crate::net_history::GSSimNetHistory::restore(native);
        }
        real(&history.call("restore", &[])) as i64
    }
}
