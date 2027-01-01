//! `GSSimLinkRtt`: a client link's round trip, which a game's net bridge asks for with every snapshot. A bridge holds
//! it as `GSSimStatic.of(&"GSSimLinkRtt", &"heartbeat").bind(link)`.

use crate::game_frame::float;
use crate::names::names;
use crate::stock::Stock;
use godot::prelude::*;

names!(Keys {
    _ping_ms,
    get_peer,
    get_statistic,
    ping_ms,
    rtt_ms,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

static LINK: Stock = Stock::new("gs_client_link_loading.gd", &["ping_ms", "rtt_ms"]);
const PING: u32 = 1;
const RTT: u32 = 2;
/// ENetPacketPeer.PEER_ROUND_TRIP_TIME. By number, because a web build has no ENet class to name.
const ROUND_TRIP: i64 = 3;

/// The link, unless it is null or freed: a bridge may outlive it.
fn alive(link: &Variant) -> Option<Gd<Node>> {
    link.try_to::<Option<Gd<Node>>>()
        .ok()
        .flatten()
        .filter(|link| link.is_instance_valid())
}

/// The heartbeat's own round trip, 0 until the first one is back. Only a link with its own `ping_ms` is asked.
fn beat(k: &Keys, link: &Gd<Node>) -> f64 {
    let ping = if LINK.extends(link) && LINK.own(link) & PING == 0 {
        link.get(&k._ping_ms)
    } else if link.has_method(&k.ping_ms) {
        link.clone().call(&k.ping_ms, &[])
    } else {
        return 0.0;
    };
    float(&ping).max(0.0)
}

/// ENet's own measure of the connection to the server, right from the handshake on. None off ENet.
fn enet(k: &Keys, link: &Gd<Node>) -> Option<f64> {
    let mut peer = link.get_multiplayer()?.get_multiplayer_peer()?;
    if !peer.has_method(&k.get_peer) {
        return None;
    }
    let server = peer.call(&k.get_peer, &[1_i64.to_variant()]);
    let mut server = server
        .try_to::<Option<Gd<Object>>>()
        .ok()
        .flatten()
        .filter(|server| server.is_instance_valid())?;
    if !server.has_method(&k.get_statistic) {
        return None;
    }
    let trip = float(&server.call(&k.get_statistic, &[ROUND_TRIP.to_variant()]));
    (trip > 0.0).then_some(trip)
}

/// Static round trips of a client link, in milliseconds.
#[derive(GodotClass)]
#[class(base = Object, no_init)]
pub struct GSSimLinkRtt;

#[godot_api]
impl GSSimLinkRtt {
    /// The link's heartbeat ping, 0 until one is back or once the link is gone.
    #[func]
    fn heartbeat(link: Variant) -> f64 {
        crate::calls::hit("GSSimLinkRtt.heartbeat");
        alive(&link).map_or(0.0, |link| KEYS.with(|k| beat(k, &link)))
    }

    /// ENet's measure on ENet, else the heartbeat's. The heartbeat is unknown for the first seconds of a connection and
    /// a clock fed 0 sends its commands too late; ENet knows before the first snapshot.
    #[func]
    fn measured(link: Variant) -> f64 {
        crate::calls::hit("GSSimLinkRtt.measured");
        let Some(mut link) = alive(&link) else {
            return 0.0;
        };
        KEYS.with(|k| {
            if LINK.own(&link) & RTT != 0 {
                return float(&link.call(&k.rtt_ms, &[]));
            }
            enet(k, &link).unwrap_or_else(|| beat(k, &link))
        })
    }
}
