//! Shared game's packet route. The game's node keeps its RPC declarations, channel and counters.
//! Socket sends go straight to Godot's RPC, loopback goes to its callable.

use crate::game_frame::obj;
use crate::net_glue::{add, flag, whole};
use crate::stock::Stock;
use godot::classes::Node;
use godot::prelude::*;

type Obj = Gd<Object>;
static LINK: Stock = Stock::new(
    "gs_game_net_link.gd",
    &[
        "send_snapshot",
        "send_event",
        "send_input",
        "send_request",
        "send_voice",
        "_live",
        "_cost",
        "send_chat",
    ],
);

#[derive(Clone, Copy)]
pub(crate) enum Route {
    Snapshot,
    Event,
    Input,
    Request,
    Voice,
    Props,
    VoiceFrame,
}

impl Route {
    fn names(
        self,
    ) -> (
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
    ) {
        match self {
            Self::Snapshot => (
                "snapshot",
                "send_snapshot",
                "_net_snapshot",
                "receive_snapshot",
                "snapshots_sent",
                "snapshots_received",
            ),
            Self::Event => (
                "event",
                "send_event",
                "_net_event",
                "receive_event",
                "events_sent",
                "events_received",
            ),
            Self::Input => (
                "input",
                "send_input",
                "_net_client_input",
                "receive_input",
                "inputs_sent",
                "inputs_received",
            ),
            Self::Request => (
                "request",
                "send_request",
                "_net_request",
                "receive_request",
                "requests_sent",
                "requests_received",
            ),
            Self::Props => ("props", "send_props", "_net_props", "receive_props", "", ""),
            Self::VoiceFrame => (
                "voice_frame",
                "send_voice_frame",
                "_net_voice_frame",
                "receive_voice_frame",
                "voice_sent",
                "voice_received",
            ),
            Self::Voice => (
                "voice",
                "send_voice",
                "_net_voice",
                "receive_voice",
                "voice_sent",
                "voice_received",
            ),
        }
    }

    fn from_name(name: &StringName) -> Option<Self> {
        match name.to_string().as_str() {
            "snapshot" => Some(Self::Snapshot),
            "event" => Some(Self::Event),
            "input" => Some(Self::Input),
            "request" => Some(Self::Request),
            "voice" => Some(Self::Voice),
            "props" => Some(Self::Props),
            "voice_frame" => Some(Self::VoiceFrame),
            _ => None,
        }
    }

    fn client_to_server(self) -> bool {
        matches!(self, Self::Input | Self::Request | Self::VoiceFrame)
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimGameNetLink {
    base: Base<Node>,
}

fn loopback(link: &Obj) -> Callable {
    link.get("loopback")
        .try_to()
        .unwrap_or_else(|_| Callable::invalid())
}

pub(crate) fn reachable(link: &Obj, peer: i64) -> bool {
    static REACH: Stock = Stock::new("playlot_net_link.gd", &["can_reach"]);
    if REACH.own(link) != 0 {
        return link.clone().call("can_reach", vslice![peer]).booleanize();
    }
    loopback(link).is_valid()
        || link.clone().try_cast::<Node>().is_ok_and(|node| {
            node.is_inside_tree()
                && node.get_multiplayer().is_some_and(|mp| {
                    mp.has_multiplayer_peer() && mp.get_peers().as_slice().contains(&(peer as i32))
                })
        })
}
fn live(link: &mut Obj, looped: bool) -> bool {
    let on = looped
        || link.clone().try_cast::<Node>().is_ok_and(|node| {
            node.is_inside_tree()
                && node
                    .get_multiplayer()
                    .is_some_and(|mp| mp.has_multiplayer_peer())
        });
    let server = flag(link, "is_server");

    if flag(link, "_fc_transport") {
        let old = link.get("_link_live");
        if old.is_nil() || old.booleanize() != on {
            link.set("_link_live", &on.to_variant());
            if let Some(mut log) = obj(link, "_transport_log") {
                let mut info = VarDictionary::new();
                info.set("server", server);
                if !on {
                    log.call(
                        "warn",
                        &[
                            link.get("channel"),
                            "sends are being dropped: there is no multiplayer peer".to_variant(),
                            info.to_variant(),
                        ],
                    );
                } else if !old.is_nil() {
                    info.set("dropped", whole(link, "dropped"));
                    log.call(
                        "info",
                        &[
                            link.get("channel"),
                            "the link is live again".to_variant(),
                            info.to_variant(),
                        ],
                    );
                }
            }
        }
        if !on {
            add(link, "dropped", 1);
        }
    } else if flag(link, "_was_live") != on {
        link.set("_was_live", &on.to_variant());
        if let Some(mut log) = obj(link, "_transport_log") {
            let mut info = VarDictionary::new();
            info.set("end", if server { "server" } else { "client" });
            info.set("loopback", looped);
            let message = if on {
                "the link went live"
            } else {
                "the link went quiet"
            };
            log.call(
                "debug",
                &[link.get("channel"), message.to_variant(), info.to_variant()],
            );
        }
    }
    on
}

fn cost(link: &Obj, kind: StringName, direction: i64, payload: &PackedByteArray) {
    let args = [
        kind.to_variant(),
        direction.to_variant(),
        (payload.len() as i64).to_variant(),
    ];
    if LINK.own(link) & 64 != 0 {
        link.clone().call(
            "_cost",
            &[
                args[0].clone(),
                args[1].clone(),
                payload.to_variant(),
            ],
        );
        return;
    }
    let Some(mut profiler) = obj(link, "_transport_profiler") else {
        return;
    };
    let table = profiler.get("_net_cls");
    if table.is_nil() {
        profiler.call("net_cost", &args);
    } else if let Ok(mut table) = table.try_to::<Obj>()
        && flag(&table, "enabled")
    {
        table.call("add", &args);
    }
}

pub(crate) fn send(link: &mut Obj, route: Route, peer: i64, payload: PackedByteArray) {
    let (_, method, _, _, _, _) = route.names();
    let hooks = LINK.own(link);
    static FC: Stock = Stock::new("fc_net_link.gd", &["send_props", "send_voice_frame"]);
    static AIRDRIFT: Stock =
        Stock::new("airdrift_net_link.gd", &["send_voice", "send_voice_frame"]);
    let replaced = match route {
        Route::Props => FC.own(link) & 1 != 0,
        Route::VoiceFrame => {
            FC.own(link) & 2 != 0 || AIRDRIFT.extends(link) && AIRDRIFT.own(link) & 2 != 0
        }
        _ => hooks & (1 << route as u32) != 0,
    };
    if !LINK.extends(link) || replaced {
        if route.client_to_server() {
            link.call(method, &[payload.to_variant()]);
        } else {
            link.call(method, &[peer.to_variant(), payload.to_variant()]);
        }
        return;
    }
    send_stock(link, route, peer, payload);
}

fn send_stock(link: &mut Obj, route: Route, peer: i64, payload: PackedByteArray) {
    let (kind, _, rpc, _, sent, _) = route.names();
    let hooks = LINK.own(link);
    static AIRDRIFT: Stock =
        Stock::new("airdrift_net_link.gd", &["send_voice", "send_voice_frame"]);
    let fc = flag(link, "_fc_transport") || AIRDRIFT.extends(link);
    if (matches!(route, Route::Props) || (fc && matches!(route, Route::Voice))) && peer <= 0 {
        return;
    }
    let back = loopback(link);
    let looped = back.is_valid();
    let on = if hooks & 32 != 0 {
        link.call("_live", &[]).booleanize()
    } else {
        live(link, looped)
    };
    if !on {
        return;
    }
    if !sent.is_empty() {
        add(link, sent, 1);
    }
    let kind = StringName::from(kind);
    cost(
        link,
        if matches!(route, Route::VoiceFrame) {
            StringName::from("voice")
        } else {
            kind.clone()
        },
        1,
        &payload,
    );
    let voice = matches!(route, Route::Voice) && !fc;
    let server = flag(link, "is_server");
    let peer = if route.client_to_server() || (voice && !server) {
        1
    } else {
        peer
    };
    if looped {
        back.call(&[kind.to_variant(), peer.to_variant(), payload.to_variant()]);
    } else if voice && server {
        if peer > 0
            && obj(link, "bridge").is_none_or(|mut bridge| {
                #[cfg(feature = "net_bits")]
                if let Some(ready) = crate::zz_ticks::net::ready(&bridge, peer) {
                    return ready;
                }
                !bridge.has_method("is_peer_ready")
                    || bridge
                        .call("is_peer_ready", &[peer.to_variant()])
                        .booleanize()
            })
        {
            link.call(
                "rpc_id",
                &[
                    peer.to_variant(),
                    StringName::from(rpc).to_variant(),
                    payload.to_variant(),
                ],
            );
        }
    } else if peer == 0 {
        link.call(
            "rpc",
            &[StringName::from(rpc).to_variant(), payload.to_variant()],
        );
    } else {
        link.call(
            "rpc_id",
            &[
                peer.to_variant(),
                StringName::from(rpc).to_variant(),
                payload.to_variant(),
            ],
        );
    }
}

/// Fatal Contact's and Airdrift's bridges take a voice packet alone; every other bridge takes
/// the sender first, looped back or not.
fn names_listener_only(link: &Obj) -> bool {
    static AIRDRIFT: Stock = Stock::new("airdrift_net_link.gd", &[]);
    flag(link, "_fc_transport") || AIRDRIFT.extends(link)
}

fn receive(mut link: Obj, route: Route, peer: i64, payload: PackedByteArray, looped: bool) {
    let bridge = obj(&link, "bridge");
    if looped && bridge.is_none() {
        return;
    }
    let (kind, _, _, method, _, counter) = route.names();
    #[cfg(all(feature = "present", feature = "motor", feature = "net_bits"))]
    if flag(&link, "_fc_transport")
        && crate::fatal_contact::link_in::arrival(&link, route, payload.clone())
    {
        return;
    }
    if !counter.is_empty() {
        add(&mut link, counter, 1);
    }
    cost(
        &link,
        StringName::from(if matches!(route, Route::VoiceFrame) {
            "voice"
        } else {
            kind
        }),
        0,
        &payload,
    );
    let Some(mut bridge) = bridge else { return };
    #[cfg(feature = "present")]
    if flag(&link, "_fc_transport")
        && crate::fatal_contact::receive::incoming(&bridge, route, peer, payload.clone())
    {
        return;
    }
    #[cfg(feature = "net_bits")]
    if crate::zz_ticks::net::incoming(&bridge, route, peer, payload.clone()) {
        return;
    }
    if super::game_io::incoming(&bridge, route, peer, payload.clone()) {
        return;
    }
    if route.client_to_server()
        || (matches!(route, Route::Voice) && !names_listener_only(&link))
    {
        bridge.call(method, &[peer.to_variant(), payload.to_variant()]);
    } else {
        bridge.call(method, &[payload.to_variant()]);
    }
}

#[godot_api]
impl GSSimGameNetLink {
    #[func(gd_self)]
    fn can_reach(this: Gd<Self>, peer_id: i64) -> bool {
        let _entered = crate::stock::entered(&this, "can_reach");
        reachable(&this.upcast(), peer_id)
    }
    #[func(gd_self)]
    fn _live(this: Gd<Self>) -> bool {
        let mut link = this.upcast::<Object>();
        let looped = loopback(&link).is_valid();
        live(&mut link, looped)
    }

    #[func(gd_self)]
    fn _cost(this: Gd<Self>, kind: StringName, sent: i64, payload: PackedByteArray) {
        let _entered = crate::stock::entered(&this, "_cost");
        cost(&this.upcast::<Object>(), kind, sent, &payload);
    }

    #[func(gd_self)]
    fn send_chat(this: Gd<Self>, peer_id: i64, wire: VarDictionary) {
        if let Some(mut bridge) = obj(&this.upcast(), "bridge")
            && !super::game_io::send_chat(&mut bridge, peer_id, &wire)
        {
            bridge.call("send_chat", vslice![peer_id, wire]);
        }
    }
    #[func(gd_self)]
    fn send_snapshot(this: Gd<Self>, peer_id: i64, payload: PackedByteArray) {
        send_stock(
            &mut this.upcast::<Object>(),
            Route::Snapshot,
            peer_id,
            payload,
        );
    }

    #[func(gd_self)]
    fn send_event(this: Gd<Self>, peer_id: i64, payload: PackedByteArray) {
        send_stock(&mut this.upcast::<Object>(), Route::Event, peer_id, payload);
    }

    #[func(gd_self)]
    fn send_input(this: Gd<Self>, payload: PackedByteArray) {
        send_stock(&mut this.upcast::<Object>(), Route::Input, 1, payload);
    }

    #[func(gd_self)]
    fn send_request(this: Gd<Self>, payload: PackedByteArray) {
        send_stock(&mut this.upcast::<Object>(), Route::Request, 1, payload);
    }

    #[func(gd_self)]
    fn send_voice(this: Gd<Self>, peer_id: i64, payload: PackedByteArray) {
        send_stock(&mut this.upcast::<Object>(), Route::Voice, peer_id, payload);
    }

    #[func(gd_self)]
    fn send_props(this: Gd<Self>, peer_id: i64, payload: PackedByteArray) {
        send_stock(&mut this.upcast::<Object>(), Route::Props, peer_id, payload);
    }

    #[func(gd_self)]
    fn send_voice_frame(this: Gd<Self>, payload: PackedByteArray) {
        send_stock(&mut this.upcast::<Object>(), Route::VoiceFrame, 1, payload);
    }

    /// The peer is always taken from Godot's transport for a remote command or request.
    #[func(gd_self)]
    fn ingest(this: Gd<Self>, method: StringName, payload: PackedByteArray) {
        let Some(route) = Route::from_name(&method) else {
            return;
        };
        let peer = if route.client_to_server() || matches!(route, Route::Voice) {
            this.get_multiplayer()
                .map_or(0, |mp| i64::from(mp.get_remote_sender_id()))
        } else {
            1
        };
        receive(this.upcast::<Object>(), route, peer, payload, false);
    }

    #[func(gd_self)]
    fn deliver(this: Gd<Self>, method: StringName, from_peer_id: i64, payload: PackedByteArray) {
        if let Some(route) = Route::from_name(&method) {
            receive(this.upcast::<Object>(), route, from_peer_id, payload, true);
        }
    }
}
