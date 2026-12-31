//! The bridge's public entry points. The link can call these directly when a match
//! uses the bridge's own transport, and a game can still bind the same methods.
use super::{GSSimFcTransportNode, Obj};
use crate::fatal_contact::{inbox::GSSimFcInbox, receive::GSSimFcReceive, send::GSSimFcSend};
use crate::fc_tick::bridge::{self, GSSimFcBridge};
use crate::game_frame::obj;
use crate::net_glue::{fail, flag, success};
use godot::prelude::*;

fn failure(bridge: &Obj, reason: &str) -> Variant {
    let Some(mut result) = obj(bridge, "_bridge_result") else {
        return Variant::nil();
    };
    fail(&mut result, &"state".to_variant(), reason)
}

fn inbox(bridge: &Obj) -> Option<Gd<GSSimFcInbox>> {
    bridge.get("_inbox").try_to().ok()
}

fn receive(bridge: &Obj) -> Option<Gd<GSSimFcReceive>> {
    bridge.get("_receive_native").try_to().ok()
}

fn server(bridge: &Obj) -> Option<Gd<GSSimFcBridge>> {
    bridge.get("_bridge_native").try_to().ok()
}

fn deliver(bridge: &Obj, name: &str, args: &[Variant], missing: &str, count: usize) -> Variant {
    let Ok(callback) = bridge.get(name).try_to::<Callable>() else {
        return failure(bridge, missing);
    };
    if !callback.is_valid() {
        return failure(bridge, missing);
    }
    callback.call(args);
    let Some(mut result) = obj(bridge, "_bridge_result") else {
        return Variant::nil();
    };
    success(&mut result, &(count as i64).to_variant())
}

#[godot_api(secondary)]
impl GSSimFcTransportNode {
    #[func(gd_self)]
    fn server_tick(this: Gd<Self>, tick: i64) {
        let bridge = this.upcast::<Object>();
        if let Some(server) = server(&bridge) {
            server.bind().server_tick(bridge, tick);
        }
    }

    #[func(gd_self)]
    fn ensure_game_ticked(this: Gd<Self>, tick: i64) {
        let bridge = this.upcast::<Object>();
        if let Some(server) = server(&bridge) {
            server.bind().ensure_game_ticked(bridge, tick);
        }
    }

    #[func(gd_self)]
    fn _send_ctf(this: Gd<Self>, peer_id: i64, tick: i64, #[opt(default = false)] force: bool) {
        let bridge = this.upcast::<Object>();
        if let Some(server) = server(&bridge) {
            server.bind().send_ctf(bridge, peer_id, tick, force);
        }
    }

    #[func(gd_self)]
    fn _send_teams(this: Gd<Self>, peer_id: i64, tick: i64, #[opt(default = false)] force: bool) {
        let bridge = this.upcast::<Object>();
        if let Some(server) = server(&bridge) {
            server.bind().send_teams(bridge, peer_id, tick, force);
        }
    }

    #[func(gd_self)]
    fn _send_scores(this: Gd<Self>, peer_id: i64, tick: i64, #[opt(default = false)] force: bool) {
        let bridge = this.upcast::<Object>();
        if let Some(server) = server(&bridge) {
            server.bind().send_scores(bridge, peer_id, tick, force);
        }
    }

    #[func(gd_self)]
    fn _send_match_state(this: Gd<Self>, peer_id: i64) {
        bridge::match_state(&this.upcast(), peer_id);
    }

    #[func(gd_self)]
    fn announce_match_state(this: Gd<Self>) {
        bridge::match_state(&this.upcast(), 0);
    }

    #[func(gd_self)]
    fn _heard(this: Gd<Self>, peer_id: i64) {
        let bridge = this.upcast::<Object>();
        if let Some(receiver) = receive(&bridge) {
            receiver.bind().heard(bridge, peer_id);
        }
    }

    #[func(gd_self)]
    fn receive_input(this: Gd<Self>, peer_id: i64, payload: PackedByteArray) -> Variant {
        let bridge = this.upcast::<Object>();
        let Some(receiver) = receive(&bridge) else {
            return failure(&bridge, "GameSpice Sim is missing or too old.");
        };
        let value = receiver.bind().take(bridge, peer_id, payload, 4);
        value
    }

    #[func(gd_self)]
    fn receive_request(this: Gd<Self>, peer_id: i64, payload: PackedByteArray) -> Variant {
        let bridge = this.upcast::<Object>();
        let Some(net) = obj(&bridge, "net") else {
            return failure(&bridge, "No manager.");
        };
        let Some(result) = obj(&net, "_packet_result") else {
            return Variant::nil();
        };
        static BRIDGE: crate::stock::Stock =
            crate::stock::Stock::new("fc_net_bridge.gd", &["_heard"]);
        if BRIDGE.own(&bridge) != 0 {
            bridge.clone().call("_heard", &[peer_id.to_variant()]);
        } else if let Some(receiver) = receive(&bridge) {
            receiver.bind().heard(bridge, peer_id);
        }
        crate::net_packets::packet(net, payload, peer_id, result)
    }

    #[func(gd_self)]
    fn receive_snapshot(this: Gd<Self>, payload: PackedByteArray) -> Variant {
        let node = this.upcast::<Node>();
        let bridge = node.clone().upcast::<Object>();
        let Some(inbox) = inbox(&bridge) else {
            return failure(&bridge, "GameSpice Sim is missing or too old.");
        };
        let answer = inbox.bind().snapshot(node, payload);
        answer
    }

    #[func(gd_self)]
    fn receive_event(this: Gd<Self>, payload: PackedByteArray) -> Variant {
        let node = this.upcast::<Node>();
        let bridge = node.clone().upcast::<Object>();
        let Some(inbox) = inbox(&bridge) else {
            return failure(&bridge, "GameSpice Sim is missing or too old.");
        };
        let answer = inbox.bind().event(node, payload);
        answer
    }

    #[func(gd_self)]
    fn events_waiting(this: Gd<Self>) -> i64 {
        inbox(&this.upcast()).map_or(0, |inbox| inbox.bind().waiting())
    }

    #[func(gd_self)]
    fn receive_voice(this: Gd<Self>, payload: PackedByteArray) -> Variant {
        deliver(
            &this.upcast(),
            "voice_in_fn",
            &[payload.to_variant()],
            "Nothing here plays voice.",
            payload.len(),
        )
    }

    #[func(gd_self)]
    fn receive_voice_frame(this: Gd<Self>, peer_id: i64, payload: PackedByteArray) -> Variant {
        deliver(
            &this.upcast(),
            "voice_relay_fn",
            &[peer_id.to_variant(), payload.to_variant()],
            "This end does not relay voice.",
            payload.len(),
        )
    }

    #[func(gd_self)]
    fn receive_map(this: Gd<Self>, payload: VarDictionary) -> Variant {
        deliver(
            &this.upcast(),
            "map_in_fn",
            &[payload.to_variant()],
            "This end does not follow maps.",
            payload.len(),
        )
    }

    #[func(gd_self)]
    fn receive_map_report(this: Gd<Self>, peer_id: i64, payload: VarDictionary) -> Variant {
        deliver(
            &this.upcast(),
            "map_report_fn",
            &[peer_id.to_variant(), payload.to_variant()],
            "This end does not host maps.",
            payload.len(),
        )
    }

    #[func(gd_self)]
    fn receive_props(this: Gd<Self>, payload: PackedByteArray) {
        let bridge = this.upcast::<Object>();
        if obj(&bridge, "net").is_some_and(|net| !flag(&net, "is_server"))
            && obj(&bridge, "game").is_some()
            && let Some(side) = obj(&bridge, "_props_net")
        {
            crate::fatal_contact::receive::moved_stock(&side, payload);
        }
    }

    #[func(gd_self)]
    fn encode_event(this: Gd<Self>, kind: i64, body: PackedByteArray) -> PackedByteArray {
        let bridge = this.upcast::<Object>();
        let Ok(sender) = bridge.get("_send_native").try_to::<Gd<GSSimFcSend>>() else {
            return PackedByteArray::new();
        };
        let bytes = sender.bind().encode(bridge, kind, body);
        bytes
    }

    #[func(gd_self)]
    fn drawn_tick(this: Gd<Self>, alpha: f64) -> f64 {
        let Some(net) = obj(&this.upcast(), "net") else {
            return -1.0;
        };
        let Some(clock) = obj(&net, "clock") else {
            return -1.0;
        };
        let Some(interp) = obj(&net, "interpolator") else {
            return -1.0;
        };
        if flag(&net, "is_server") || !crate::net_clock_frame::synced(&clock) {
            return -1.0;
        }
        let delay = crate::game_frame::float(&interp.clone().call("delay_ticks", &[]));
        crate::net_clock_frame::received(&clock) as f64
            + alpha.clamp(-1.0, 2.0)
            + crate::net_clock_frame::receive_slip(&clock, -1.0, -1.0)
            - delay
    }

    #[func(gd_self)]
    fn _bind_feet(this: Gd<Self>) {
        let mut bridge = this.upcast::<Object>();
        let Some(net) = obj(&bridge, "net") else {
            return;
        };
        let interp = net.get("interpolator");
        bridge.set("_feet_asked", &interp);
        if flag(&net, "is_server") {
            return;
        }
        let (Some(mut game), Some(mut feet)) = (obj(&bridge, "game"), obj(&bridge, "_feet")) else {
            return;
        };
        feet.call("watch", &[bridge.to_variant(), interp]);
        game.set("hull_near", &feet.to_variant());
    }

    #[func(gd_self)]
    fn advance_latency(this: Gd<Self>, delta: f64) {
        let bridge = this.upcast::<Object>();
        if let Some(mut latency) = obj(&bridge, "net").and_then(|net| obj(&net, "latency"))
            && crate::net_latency::busy(&latency)
        {
            crate::net_latency::advance(&mut latency, delta);
        }
    }
}

#[cfg(all(feature = "figure", feature = "remote_render"))]
mod client {
    use super::{GSSimFcTransportNode, Obj};
    use crate::fc_client::client_loop::net_tick::GSSimFcClientTick;
    use godot::prelude::*;

    fn client(bridge: &Obj) -> Option<Gd<GSSimFcClientTick>> {
        bridge.get("_client_native").try_to().ok()
    }

    #[godot_api(secondary)]
    impl GSSimFcTransportNode {
        #[func(gd_self)]
        fn client_tick(this: Gd<Self>, tick: i64, moves: Variant, fire: Variant) {
            let bridge = this.upcast::<Object>();
            if let Some(native) = client(&bridge) {
                GSSimFcClientTick::tick(native, bridge, tick, moves, fire);
            }
        }

        #[func(gd_self)]
        fn send_input(this: Gd<Self>, tick: i64, moves: Variant, fire: Variant) {
            let bridge = this.upcast::<Object>();
            if let Some(native) = client(&bridge) {
                GSSimFcClientTick::send(native, bridge, tick, moves, fire);
            }
        }

        #[func(gd_self)]
        fn encode_input(
            this: Gd<Self>,
            tick: i64,
            moves: Variant,
            fire: Variant,
        ) -> PackedByteArray {
            let bridge = this.upcast::<Object>();
            client(&bridge).map_or_else(PackedByteArray::new, |native| {
                GSSimFcClientTick::encode(native, bridge, tick, moves, fire)
            })
        }

        #[func(gd_self)]
        fn draw_frame(this: Gd<Self>, #[opt(default=-1.0)] alpha: f64) {
            crate::fc_client::client_loop::draw_bridge(&this.upcast(), alpha);
        }
    }
}
